//! Functions on text from outside the program: the only ways to turn an
//! `Untrusted[Str]` into something a program may use, and the one to make
//! text of bytes. The interpreter (veree-interp src/text.rs) and the C
//! runtime implement them alike.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextOp {
    /// `Html.escape(s)`: `&`, `<`, `>`, `"` and `'` become `&amp;`,
    /// `&lt;`, `&gt;`, `&quot;` and `&#39;`.
    EscapeHtml,
    /// `Sql.quote(s)`: an SQL string literal, `'` doubled inside quotes.
    QuoteSql,
    /// `ShellArg.quote(s)`: one shell word in single quotes, each `'`
    /// written as `'\''`.
    QuoteShell,
    /// `SafePath.check(s)`: `Some(s)` for a relative path whose parts
    /// are not empty, `.` or `..`, with no `\` or NUL; else `None`.
    CheckPath,
    /// `s.to_i64()`: `Some(n)` for an optional `-` and decimal digits
    /// that fit in i64, nothing else; else `None`.
    ParseInt,
    /// `Str.from_bytes(xs)`, of an `[i64]`: `Some` of the text with these
    /// bytes if they are valid UTF-8, else `None`. It counts as text from
    /// outside, whose bytes a program may have read one by one.
    FromBytes,
}

impl TextOp {
    /// How the function is written, for messages.
    pub fn as_str(self) -> &'static str {
        match self {
            TextOp::EscapeHtml => "Html.escape",
            TextOp::QuoteSql => "Sql.quote",
            TextOp::QuoteShell => "ShellArg.quote",
            TextOp::CheckPath => "SafePath.check",
            TextOp::ParseInt => "to_i64",
            TextOp::FromBytes => "Str.from_bytes",
        }
    }
}
