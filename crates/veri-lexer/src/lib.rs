//! Lexer: source text to tokens.
//!
//! Indentation becomes explicit `Indent` and `Dedent` tokens, as in Python.
//! Inside `()` and `[]` line breaks and indentation are ignored. Comments are
//! kept as tokens so that the formatter can preserve them.

mod lexer;
mod token;

pub use token::{Keyword, StrPart, Token, TokenKind};

use veri_diagnostics::Diagnostic;

/// Split `src` into tokens. Returns every token it could read and every
/// error it found; the token list always ends with `Eof`.
pub fn lex(src: &str) -> (Vec<Token>, Vec<Diagnostic>) {
    lexer::Lexer::new(src, 0, src.len(), false).run()
}

/// Render tokens one per line, for `veri tokens` and golden tests.
pub fn dump_tokens(tokens: &[Token]) -> String {
    let mut out = String::new();
    for t in tokens {
        dump_one(&mut out, t, 0);
    }
    out
}

fn dump_one(out: &mut String, t: &Token, depth: usize) {
    use std::fmt::Write;
    let pad = "  ".repeat(depth);
    let span = format!("{}..{}", t.span.start, t.span.end);
    let text = match &t.kind {
        TokenKind::Ident(s) => format!("Ident {s}"),
        TokenKind::Int(v) => format!("Int {v}"),
        TokenKind::Float(_, text) => format!("Float {text}"),
        TokenKind::Comment { text, doc } => {
            let kind = if *doc { "DocComment" } else { "Comment" };
            format!("{kind} {text:?}")
        }
        TokenKind::Keyword(k) => format!("Keyword {}", k.as_str()),
        TokenKind::Str(parts) => {
            let _ = writeln!(out, "{pad}{span} Str");
            for p in parts {
                match p {
                    StrPart::Text(s) => {
                        let _ = writeln!(out, "{pad}  Text {s:?}");
                    }
                    StrPart::Code(tokens, _) => {
                        let _ = writeln!(out, "{pad}  Code");
                        for inner in tokens {
                            dump_one(out, inner, depth + 2);
                        }
                    }
                }
            }
            return;
        }
        TokenKind::Newline => "Newline".into(),
        TokenKind::Indent => "Indent".into(),
        TokenKind::Dedent => "Dedent".into(),
        TokenKind::Eof => "Eof".into(),
        other => format!("Punct {}", other.punct_text()),
    };
    let _ = writeln!(out, "{pad}{span} {text}");
}

#[cfg(test)]
mod tests;
