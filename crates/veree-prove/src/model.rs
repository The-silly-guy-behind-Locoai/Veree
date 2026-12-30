//! Reading Z3's answers to `(get-value ...)` and printing the values the
//! way Veree writes them.

/// An s-expression.
#[derive(Debug, Clone, PartialEq)]
pub enum Sexp {
    Atom(String),
    List(Vec<Sexp>),
}

/// Parse one s-expression from the start of `text`.
pub fn parse(text: &str) -> Option<Sexp> {
    let tokens = tokenize(text);
    let mut pos = 0;
    parse_at(&tokens, &mut pos)
}

fn tokenize(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(&c) = chars.peek() {
        match c {
            '(' | ')' => {
                out.push(c.to_string());
                chars.next();
            }
            c if c.is_whitespace() => {
                chars.next();
            }
            '|' | '"' => {
                // A quoted symbol or a string: up to the matching quote.
                let quote = c;
                let mut s = String::from(c);
                chars.next();
                for d in chars.by_ref() {
                    s.push(d);
                    if d == quote {
                        break;
                    }
                }
                out.push(s);
            }
            _ => {
                let mut s = String::new();
                while let Some(&d) = chars.peek() {
                    if d.is_whitespace() || d == '(' || d == ')' {
                        break;
                    }
                    s.push(d);
                    chars.next();
                }
                out.push(s);
            }
        }
    }
    out
}

fn parse_at(tokens: &[String], pos: &mut usize) -> Option<Sexp> {
    let t = tokens.get(*pos)?;
    *pos += 1;
    if t == "(" {
        let mut items = Vec::new();
        while tokens.get(*pos)? != ")" {
            items.push(parse_at(tokens, pos)?);
        }
        *pos += 1;
        Some(Sexp::List(items))
    } else {
        Some(Sexp::Atom(t.clone()))
    }
}

/// The values in an answer `((t1 v1) (t2 v2) ...)`, printed for people;
/// `?` where the answer cannot be read.
pub fn parse_values(answer: &str, n: usize) -> Vec<String> {
    let mut out = vec!["?".to_string(); n];
    if let Some(Sexp::List(pairs)) = parse(answer) {
        for (slot, pair) in out.iter_mut().zip(pairs) {
            if let Sexp::List(kv) = pair
                && kv.len() == 2
            {
                *slot = show(&kv[1]);
            }
        }
    }
    out
}

/// A value as Veree would write it, as far as that is possible.
pub fn show(v: &Sexp) -> String {
    match v {
        Sexp::Atom(a) => a.clone(),
        Sexp::List(items) => match items.as_slice() {
            [Sexp::Atom(minus), Sexp::Atom(n)] if minus == "-" => format!("-{n}"),
            _ => {
                let parts: Vec<String> = items.iter().map(show).collect();
                format!("({})", parts.join(" "))
            }
        },
    }
}

/// An integer value printed by [`show`], if it is one.
pub fn int(v: &str) -> Option<i64> {
    v.parse().ok()
}

/// A float value printed by [`show`]: `(fp #b0 #b... #x...)` or one of
/// the special values `(_ +zero 11 53)` and the like.
pub fn float(v: &str) -> Option<f64> {
    let Some(Sexp::List(items)) = parse(v) else {
        return None;
    };
    let atoms: Vec<&str> = items
        .iter()
        .map(|i| match i {
            Sexp::Atom(a) => Some(a.as_str()),
            Sexp::List(_) => None,
        })
        .collect::<Option<_>>()?;
    match atoms.as_slice() {
        ["fp", sign, exp, sig] => {
            let bits = (bits_of(sign)? << 63) | (bits_of(exp)? << 52) | bits_of(sig)?;
            Some(f64::from_bits(bits))
        }
        ["_", "+zero", ..] => Some(0.0),
        ["_", "-zero", ..] => Some(-0.0),
        ["_", "+oo", ..] => Some(f64::INFINITY),
        ["_", "-oo", ..] => Some(f64::NEG_INFINITY),
        ["_", "NaN", ..] => Some(f64::NAN),
        _ => None,
    }
}

/// A bit-vector literal `#b0101` or `#x1f`.
fn bits_of(lit: &str) -> Option<u64> {
    if let Some(b) = lit.strip_prefix("#b") {
        u64::from_str_radix(b, 2).ok()
    } else if let Some(h) = lit.strip_prefix("#x") {
        u64::from_str_radix(h, 16).ok()
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_values() {
        let v = parse_values("((x 5)\n (y (- 3)) (b true))", 3);
        assert_eq!(v, vec!["5", "-3", "true"]);
    }

    #[test]
    fn reads_floats() {
        assert_eq!(float("(fp #b0 #b01111111111 #x0000000000000)"), Some(1.0));
        assert_eq!(float("(fp #b1 #x400 #x8000000000000)"), Some(-3.0));
        assert_eq!(float("(_ -zero 11 53)"), Some(-0.0));
        assert!(float("(_ NaN 11 53)").unwrap().is_nan());
    }
}
