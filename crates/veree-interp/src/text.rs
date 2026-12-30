//! Input and the functions on text from outside the program (see
//! veree-ast tast/text.rs). The C runtime implements the same rules.

use crate::value::Value;
use std::rc::Rc;
use veree_ast::tast::TextOp;

/// `read_line()`: the next line without its end (`\n` or `\r\n`), or
/// `None` at the end of the input.
pub fn read_line(input: &mut dyn std::io::BufRead) -> Value {
    let mut bytes = Vec::new();
    match input.read_until(b'\n', &mut bytes) {
        Ok(0) | Err(_) => Value::Variant(0, vec![]),
        Ok(_) => {
            if bytes.last() == Some(&b'\n') {
                bytes.pop();
                if bytes.last() == Some(&b'\r') {
                    bytes.pop();
                }
            }
            let line = String::from_utf8_lossy(&bytes).into_owned();
            Value::Variant(1, vec![Value::Str(Rc::from(line))])
        }
    }
}

/// `Str.from_bytes`: the text with these bytes, if they are valid UTF-8.
pub fn from_bytes(bytes: &[Value]) -> Value {
    let byte = |v: &Value| match v {
        Value::Int(n) => u8::try_from(*n).ok(),
        _ => unreachable!("checked program: a byte is an i64"),
    };
    let bytes: Option<Vec<u8>> = bytes.iter().map(byte).collect();
    match bytes.map(String::from_utf8) {
        Some(Ok(text)) => Value::Variant(1, vec![Value::Str(Rc::from(text))]),
        _ => Value::Variant(0, vec![]),
    }
}

/// Apply a text function to `s`.
pub fn apply(op: TextOp, s: &str) -> Value {
    let text = |t: String| Value::Str(Rc::from(t));
    match op {
        TextOp::EscapeHtml => {
            let mut out = String::with_capacity(s.len());
            for c in s.chars() {
                match c {
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    '"' => out.push_str("&quot;"),
                    '\'' => out.push_str("&#39;"),
                    c => out.push(c),
                }
            }
            text(out)
        }
        TextOp::QuoteSql => text(format!("'{}'", s.replace('\'', "''"))),
        TextOp::QuoteShell => text(format!("'{}'", s.replace('\'', "'\\''"))),
        TextOp::CheckPath => {
            let ok = !s.is_empty()
                && !s.starts_with('/')
                && !s.contains(['\\', '\0'])
                && s.split('/').all(|part| !matches!(part, "" | "." | ".."));
            if ok {
                Value::Variant(1, vec![text(s.to_string())])
            } else {
                Value::Variant(0, vec![])
            }
        }
        TextOp::ParseInt => {
            let digits = s.strip_prefix('-').unwrap_or(s);
            let ok = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
            match s.parse::<i64>() {
                Ok(n) if ok => Value::Variant(1, vec![Value::Int(n)]),
                _ => Value::Variant(0, vec![]),
            }
        }
        TextOp::FromBytes => unreachable!("made of an array: `from_bytes`"),
    }
}
