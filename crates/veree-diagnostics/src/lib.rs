//! Diagnostics shared by every compiler stage.
//!
//! A [`Diagnostic`] is plain data: a stable [`Code`], a message, the source
//! [`Span`] it points at, and an optional hint. It renders as readable text
//! ([`render_text`]) or as JSON ([`render_json`]).

pub mod codes;
mod render;
mod source;

pub use codes::Code;
pub use render::{render_json, render_text};
pub use source::{SourceFile, Sources};

/// A byte range in one source file. `end` is exclusive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Span {
        Span {
            start: start as u32,
            end: end as u32,
        }
    }

    /// The smallest span that covers both `self` and `other`.
    pub fn to(self, other: Span) -> Span {
        Span {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }

    pub fn range(self) -> std::ops::Range<usize> {
        self.start as usize..self.end as usize
    }
}

/// One error found in a program.
#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub code: Code,
    pub message: String,
    pub span: Span,
    pub hint: Option<String>,
    pub severity: Severity,
}

/// Whether a diagnostic stops the program. Warnings come only from rules
/// that a `sketch` file relaxes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

impl Diagnostic {
    pub fn new(code: Code, span: Span, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            code,
            message: message.into(),
            span,
            hint: None,
            severity: Severity::Error,
        }
    }

    pub fn as_warning(mut self) -> Diagnostic {
        self.severity = Severity::Warning;
        self
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Diagnostic {
        self.hint = Some(hint.into());
        self
    }
}

/// The blanks of Veree: other characters that show as nothing are text.
const BLANKS: [char; 4] = [' ', '\t', '\r', '\n'];

/// `text` without the blanks at its start.
pub fn trim_start(text: &str) -> &str {
    text.trim_start_matches(BLANKS)
}

/// `text` without the blanks at its end.
pub fn trim_end(text: &str) -> &str {
    text.trim_end_matches(BLANKS)
}

/// `text` with each run of blanks made one space, and none at its ends.
pub fn one_line(text: &str) -> String {
    let words = text.split(BLANKS).filter(|w| !w.is_empty());
    words.collect::<Vec<_>>().join(" ")
}

/// Text in quotes, as syntax trees, token lists and reports show it: `"`,
/// `\\`, line breaks and tabs escaped, every other character as it is.
/// (Rust's debug format escapes by the Unicode tables of its version.)
pub fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out + "\""
}

/// A string literal of Veree whose value is `text`.
pub fn str_literal(text: &str) -> String {
    quoted(text).replace('{', "\\{").replace('}', "\\}")
}

#[cfg(test)]
mod tests {
    use super::{one_line, quoted, str_literal, trim_end};

    #[test]
    fn only_ascii_blanks_are_blanks() {
        assert_eq!(one_line(" a\n  b\u{3000} "), "a b\u{3000}");
        assert_eq!(trim_end("a\u{a0}\t\n"), "a\u{a0}");
    }

    #[test]
    fn only_quotes_backslashes_and_breaks_are_escaped() {
        assert_eq!(quoted("a\"\\\n\t\r"), "\"a\\\"\\\\\\n\\t\\r\"");
        assert_eq!(quoted("日本 e\u{301}{}"), "\"日本 e\u{301}{}\"");
        assert_eq!(str_literal("{x}"), "\"\\{x\\}\"");
    }
}
