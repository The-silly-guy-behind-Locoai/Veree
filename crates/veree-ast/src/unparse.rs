//! Source code from a `Syntax` tree: the lines of a block's statements,
//! or one expression. Operands that are operations themselves are put in
//! parentheses; the parser drops them again.

use crate::syntax::Tree;

/// A tree that is not code: a node of a kind the dump has no line for,
/// or with the wrong number of kids.
#[derive(Clone, Debug, PartialEq)]
pub struct UnparseError {
    pub message: String,
}

type R<T> = Result<T, UnparseError>;

fn bad<T>(t: &Tree) -> R<T> {
    let line = if t.text.is_empty() {
        t.kind.clone()
    } else {
        format!("{} {}", t.kind, t.text)
    };
    let kids = match t.kids.len() {
        1 => "1 kid".to_string(),
        n => format!("{n} kids"),
    };
    Err(UnparseError {
        message: format!("the node `{line}` with {kids} is not code"),
    })
}

/// The code of a tree: one expression, or a block's statements, as lines
/// indented by four spaces a level.
pub fn unparse(t: &Tree) -> Result<String, UnparseError> {
    let mut out = Vec::new();
    if t.kind == "Block" {
        for s in &t.kids {
            stmt(s, 0, &mut out)?;
        }
    } else {
        stmt(t, 0, &mut out)?;
    }
    Ok(out.join("\n") + "\n")
}

fn pad(depth: usize) -> String {
    "    ".repeat(depth)
}

fn kid(t: &Tree, i: usize) -> R<&Tree> {
    t.kids.get(i).map_or_else(|| bad(t), Ok)
}

fn one(t: &Tree) -> R<&Tree> {
    match t.kids.as_slice() {
        [k] => Ok(k),
        _ => bad(t),
    }
}

/// A block's lines after a header that ends with `:`.
fn block(t: &Tree, depth: usize, out: &mut Vec<String>) -> R<()> {
    if t.kind != "Block" || t.kids.is_empty() {
        return bad(t);
    }
    for s in &t.kids {
        stmt(s, depth, out)?;
    }
    Ok(())
}

fn stmt(t: &Tree, depth: usize, out: &mut Vec<String>) -> R<()> {
    let p = pad(depth);
    let lower = |k: &str| k.to_lowercase();
    match t.kind.as_str() {
        "Let" | "Var" => {
            let head = format!("{p}{} {} = ", lower(&t.kind), t.text);
            value(one(t)?, &head, depth, out)
        }
        "Assign" => {
            let head = format!("{p}{} {} ", expr(kid(t, 0)?)?, t.text);
            value(kid(t, 1)?, &head, depth, out)
        }
        "Return" if t.kids.is_empty() => {
            out.push(format!("{p}return"));
            Ok(())
        }
        "Return" | "Assert" | "Requires" | "Ensures" | "Invariant" | "Decreases" | "Trusted" => {
            let word = match t.text.as_str() {
                "" => lower(&t.kind),
                rest => format!("{} {rest}", lower(&t.kind)),
            };
            value(one(t)?, &format!("{p}{word} "), depth, out)
        }
        "Break" | "Continue" => {
            out.push(format!("{p}{}", lower(&t.kind)));
            Ok(())
        }
        "Examples" | "Scope" | "Spawn" => {
            out.push(format!("{p}{}:", lower(&t.kind)));
            block(one(t)?, depth + 1, out)
        }
        "Comment" | "DocComment" => {
            let hashes = if t.kind == "Comment" { "#" } else { "##" };
            let text = unquote(&t.text).map_or_else(|| bad(t), Ok)?;
            out.push(format!("{p}{hashes} {text}").trim_end().to_string());
            Ok(())
        }
        _ => value(t, &p, depth, out),
    }
}

/// An expression after `head` (a statement's start): a block expression
/// gives its header there and its blocks on the lines after.
fn value(t: &Tree, head: &str, depth: usize, out: &mut Vec<String>) -> R<()> {
    let inner = depth + 1;
    match t.kind.as_str() {
        "If" => {
            let mut word = "if";
            let mut kids = t.kids.iter();
            while let Some(k) = kids.next() {
                match k.kind.as_str() {
                    "Cond" => {
                        let lead = if word == "if" {
                            head.to_string()
                        } else {
                            pad(depth)
                        };
                        out.push(format!("{lead}{word} {}:", expr(one(k)?)?));
                        block(kids.next().map_or_else(|| bad(t), Ok)?, inner, out)?;
                        word = "elif";
                    }
                    "Else" if word == "elif" => {
                        out.push(format!("{}else:", pad(depth)));
                        block(one(k)?, inner, out)?;
                    }
                    _ => return bad(t),
                }
            }
            if word == "if" { bad(t) } else { Ok(()) }
        }
        "Match" => {
            out.push(format!("{head}match {}:", expr(kid(t, 0)?)?));
            for arm in &t.kids[1..] {
                if arm.kind == "Arm" {
                    out.push(format!("{}{}:", pad(inner), arm.text));
                    block(one(arm)?, inner + 1, out)?;
                } else {
                    stmt(arm, inner, out)?;
                }
            }
            Ok(())
        }
        "For" => {
            let (how, var) = t.text.split_once(' ').unwrap_or((&t.text, ""));
            let n = t.kids.len();
            let header = match (how, n) {
                ("forever", 1) => "for".to_string(),
                ("while", 2) => format!("for {}", expr(&t.kids[0])?),
                ("each", 2) => format!("for {var} in {}", expr(&t.kids[0])?),
                ("range", 3) => {
                    format!("for {var} in {}..{}", atom(&t.kids[0])?, atom(&t.kids[1])?)
                }
                _ => return bad(t),
            };
            out.push(format!("{head}{header}:"));
            block(&t.kids[n - 1], inner, out)
        }
        "Unsafe" => {
            out.push(format!("{head}unsafe:"));
            block(one(t)?, inner, out)
        }
        _ => {
            out.push(format!("{head}{}", expr(t)?));
            Ok(())
        }
    }
}

/// An operand: in parentheses when it is an operation itself.
fn atom(t: &Tree) -> R<String> {
    let e = expr(t)?;
    let loose = matches!(
        t.kind.as_str(),
        "Binary" | "Chain" | "Is" | "Not" | "Neg" | "Borrow" | "Forall" | "Exists" | "Lambda"
    );
    Ok(if loose { format!("({e})") } else { e })
}

fn list(kids: &[Tree]) -> R<String> {
    let parts: R<Vec<String>> = kids.iter().map(expr).collect();
    Ok(parts?.join(", "))
}

/// One expression on one line.
fn expr(t: &Tree) -> R<String> {
    let k = &t.kids;
    let s = match (t.kind.as_str(), k.len()) {
        ("Int" | "Float" | "Bool" | "Name", 0) => t.text.clone(),
        ("Unit", 0) => "()".into(),
        ("Str", _) => {
            let mut s = String::from("\"");
            for piece in k {
                match piece.kind.as_str() {
                    "Text" => {
                        let raw = unquote(&piece.text).map_or_else(|| bad(piece), Ok)?;
                        s.push_str(&escape(&raw));
                    }
                    _ => s.push_str(&format!("{{{}}}", expr(piece)?)),
                }
            }
            s.push('"');
            s
        }
        ("Neg", 1) => format!("-{}", atom(&k[0])?),
        ("Not", 1) => format!("not {}", atom(&k[0])?),
        ("Borrow", 1) => match t.text.as_str() {
            "" => format!("&{}", atom(&k[0])?),
            _ => format!("&mut {}", atom(&k[0])?),
        },
        ("Binary", 2) => format!("{} {} {}", atom(&k[0])?, t.text, atom(&k[1])?),
        ("Chain", n) if n >= 2 => {
            let ops: Vec<&str> = t.text.split(' ').collect();
            if ops.len() != n - 1 {
                return bad(t);
            }
            let mut s = atom(&k[0])?;
            for (op, e) in ops.iter().zip(&k[1..]) {
                s.push_str(&format!(" {op} {}", atom(e)?));
            }
            s
        }
        ("Measure", 1) => format!("{}({})", t.text, expr(&k[0])?),
        ("MacroCall", _) => format!("{}!({})", t.text, list(k)?),
        ("Call", _) => {
            let mut args = Vec::new();
            for a in k {
                args.push(if a.kind == "Arg" {
                    format!("{}: {}", a.text, expr(one(a)?)?)
                } else {
                    expr(a)?
                });
            }
            format!("{}({})", t.text, args.join(", "))
        }
        ("MethodCall", n) if n >= 1 => {
            format!("{}.{}({})", atom(&k[0])?, t.text, list(&k[1..])?)
        }
        ("Field", 1) => format!("{}.{}", atom(&k[0])?, t.text),
        ("Index", 2) => format!("{}[{}]", atom(&k[0])?, expr(&k[1])?),
        ("Slice", n) if n >= 1 => {
            let (lo, hi) = t.text.split_once("..").unwrap_or(("", ""));
            let mut rest = k[1..].iter();
            let mut bound = |has: bool| -> R<String> {
                match (has, rest.next()) {
                    (false, _) => Ok(String::new()),
                    (true, Some(b)) => expr(b),
                    (true, None) => bad(t),
                }
            };
            let lo = bound(lo == "lo")?;
            let hi = bound(hi == "hi")?;
            format!("{}[{lo}..{hi}]", atom(&k[0])?)
        }
        ("Is", 1) => format!("{} is {}", atom(&k[0])?, t.text),
        ("Array", _) => format!("[{}]", list(k)?),
        ("Forall" | "Exists", 3) => format!(
            "{} {} in {}..{}: {}",
            t.kind.to_lowercase(),
            t.text,
            atom(&k[0])?,
            atom(&k[1])?,
            expr(&k[2])?
        ),
        // `Lambda (x: i64) -> i64`; a result of `()` is not written.
        ("Lambda", 1) => {
            let head = t.text.strip_suffix(" -> ()").unwrap_or(&t.text);
            format!("fn{head}: {}", expr(&k[0])?)
        }
        _ => return bad(t),
    };
    Ok(s)
}

/// The text of a Rust-quoted string as the dump writes it; `None` for
/// characters a Veree string cannot hold (`\0`, `\u{...}`).
fn unquote(text: &str) -> Option<String> {
    let inner = text.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            c @ ('\\' | '"' | '\'') => out.push(c),
            _ => return None,
        }
    }
    Some(out)
}

/// Text as a Veree string literal writes it.
fn escape(text: &str) -> String {
    let mut s = String::new();
    for c in text.chars() {
        match c {
            '\\' => s.push_str("\\\\"),
            '"' => s.push_str("\\\""),
            '{' => s.push_str("\\{"),
            '}' => s.push_str("\\}"),
            '\n' => s.push_str("\\n"),
            '\t' => s.push_str("\\t"),
            '\r' => s.push_str("\\r"),
            c => s.push(c),
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn back(dump: &str) -> String {
        unparse(&Tree::from_dump(dump)).unwrap()
    }

    #[test]
    fn prints_expressions() {
        let d = "Binary *\n  Binary +\n    Name a\n    Int 1\n  Call f\n    Arg x\n      Str\n        Text \"a\\\"{\"\n";
        assert_eq!(back(d), "(a + 1) * f(x: \"a\\\"\\{\")\n");
    }

    #[test]
    fn prints_blocks() {
        let d = "Block\n  Var t\n    Int 0\n  For range i\n    Int 0\n    Name n\n    Block\n      Assign +=\n        Name t\n        Name i\n  If\n    Cond\n      Name ok\n    Block\n      Call print\n        Name t\n    Else\n      Block\n        Break\n";
        let want =
            "var t = 0\nfor i in 0..n:\n    t += i\nif ok:\n    print(t)\nelse:\n    break\n";
        assert_eq!(back(d), want);
    }

    #[test]
    fn refuses_what_is_not_code() {
        let t = Tree::from_dump("Binary +\n  Name a\n");
        assert!(unparse(&t).is_err());
    }
}
