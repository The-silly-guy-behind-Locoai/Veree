//! Filler comments: a one-line comment whose words all appear on the line
//! after it, such as `# add the item to items` above `items.push(item)`.
//! It tells the reader nothing the code does not.

use std::collections::BTreeSet;
use veree_diagnostics::{Diagnostic, Span, codes, trim_end, trim_start};
use veree_lexer::{StrPart, TokenKind};

/// Words that carry no meaning of their own in a comment.
const STOP: &[&str] = &[
    "a", "an", "the", "to", "of", "for", "in", "on", "and", "or", "is", "are", "it", "its", "this",
    "that", "then", "with", "by", "from", "as", "at", "be", "into", "each", "every", "all",
];

pub fn filler(src: &str, base: u32, out: &mut Vec<Diagnostic>) {
    let lines: Vec<&str> = src.split_inclusive('\n').collect();
    let is_comment = |l: &str| trim_start(l).starts_with('#');
    let mut offset = 0;
    for (i, line) in lines.iter().enumerate() {
        let start = offset;
        offset += line.len();
        let alone = is_comment(line)
            && !(i > 0 && is_comment(lines[i - 1]))
            && lines
                .get(i + 1)
                .is_some_and(|n| !is_comment(n) && !trim_start(n).is_empty());
        if !alone {
            continue;
        }
        let text = trim_start(trim_end(line)).trim_start_matches('#');
        let said: BTreeSet<String> = words(text)
            .into_iter()
            .filter(|w| !STOP.contains(&w.as_str()))
            .collect();
        let next = words(lines[i + 1]);
        let repeated = |w: &String| {
            next.contains(w)
                || next.contains(&format!("{w}s"))
                || w.strip_suffix('s').is_some_and(|s| next.contains(s))
        };
        if !said.is_empty() && said.iter().all(repeated) {
            let indent = line.len() - trim_start(line).len();
            let end = start + trim_end(line).len();
            let span = Span::new(base as usize + start + indent, base as usize + end);
            out.push(
                Diagnostic::new(
                    codes::FILLER_COMMENT,
                    span,
                    "this comment only repeats the next line",
                )
                .with_hint("remove it, or say why the code does what it does"),
            );
        }
    }
}

/// The lower-case words of a text: runs of ASCII letters and digits and of
/// the characters beyond ASCII, with
/// `snake_case` and `PascalCase` names split into their parts too.
fn words(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for run in text.split(|c: char| c.is_ascii() && !c.is_ascii_alphanumeric()) {
        if run.is_empty() {
            continue;
        }
        out.insert(run.to_ascii_lowercase());
        let mut part = String::new();
        for c in run.chars() {
            if c.is_ascii_uppercase() && !part.is_empty() {
                out.insert(std::mem::take(&mut part).to_ascii_lowercase());
            }
            part.push(c);
        }
        out.insert(part.to_ascii_lowercase());
    }
    out
}

/// Every identifier in a source text, string interpolations included.
pub fn idents(text: &str) -> BTreeSet<String> {
    fn walk(tokens: &[veree_lexer::Token], out: &mut BTreeSet<String>) {
        for t in tokens {
            match &t.kind {
                TokenKind::Ident(s) => {
                    out.insert(s.clone());
                }
                TokenKind::Str(parts) => {
                    for p in parts {
                        if let StrPart::Code(inner, _) = p {
                            walk(inner, out);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(&veree_lexer::lex(text).0, &mut out);
    out
}
