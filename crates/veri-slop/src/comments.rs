//! Filler comments: a one-line comment whose words all appear on the line
//! after it, such as `# add the item to items` above `items.push(item)`.
//! It tells the reader nothing the code does not.

use std::collections::BTreeSet;
use veri_diagnostics::{Diagnostic, Span, codes};
use veri_lexer::{StrPart, TokenKind};

/// Words that carry no meaning of their own in a comment.
const STOP: &[&str] = &[
    "a", "an", "the", "to", "of", "for", "in", "on", "and", "or", "is", "are", "it", "its", "this",
    "that", "then", "with", "by", "from", "as", "at", "be", "into", "each", "every", "all",
];

pub fn filler(src: &str, base: u32, out: &mut Vec<Diagnostic>) {
    let lines: Vec<&str> = src.split_inclusive('\n').collect();
    let is_comment = |l: &str| l.trim_start().starts_with('#');
    let mut offset = 0;
    for (i, line) in lines.iter().enumerate() {
        let start = offset;
        offset += line.len();
        let alone = is_comment(line)
            && !(i > 0 && is_comment(lines[i - 1]))
            && lines
                .get(i + 1)
                .is_some_and(|n| !is_comment(n) && !n.trim().is_empty());
        if !alone {
            continue;
        }
        let text = line.trim().trim_start_matches('#');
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
            let indent = line.len() - line.trim_start().len();
            let end = start + line.trim_end().len();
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

/// The lower-case words of a text: runs of letters and digits, with
/// `snake_case` and `PascalCase` names split into their parts too.
fn words(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for run in text.split(|c: char| !c.is_alphanumeric()) {
        if run.is_empty() {
            continue;
        }
        out.insert(run.to_lowercase());
        let mut part = String::new();
        for c in run.chars() {
            if c.is_uppercase() && !part.is_empty() {
                out.insert(std::mem::take(&mut part).to_lowercase());
            }
            part.push(c);
        }
        out.insert(part.to_lowercase());
    }
    out
}

/// Every identifier in a source text, string interpolations included.
pub fn idents(text: &str) -> BTreeSet<String> {
    fn walk(tokens: &[veri_lexer::Token], out: &mut BTreeSet<String>) {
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
    walk(&veri_lexer::lex(text).0, &mut out);
    out
}
