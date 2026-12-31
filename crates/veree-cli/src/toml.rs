//! The part of TOML a manifest needs: `key = value` lines, strings,
//! arrays of strings, one-line tables and `#` comments.

use crate::manifest::Error;
use std::ops::Range;

pub enum Value {
    Str(String),
    List(Vec<String>),
    Table(Vec<(String, Value, Range<usize>)>),
}

/// The line without a `#` comment (outside strings).
pub fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_str = !in_str,
            '#' if !in_str => return &line[..i],
            _ => {}
        }
    }
    line
}

pub fn value_len(s: &str) -> usize {
    s.trim_end().len()
}

pub struct ValueParser<'a> {
    pub text: &'a str,
    pub pos: usize,
    /// Offset of `text` in the manifest.
    pub base: usize,
}

impl ValueParser<'_> {
    fn err<T>(&self, msg: &str) -> Result<T, Error> {
        let at = self.base + self.pos;
        Err((at..at + 1, msg.to_string()))
    }

    fn peek(&self) -> Option<char> {
        self.text[self.pos..].chars().next()
    }

    fn spaces(&mut self) {
        while self.peek() == Some(' ') {
            self.pos += 1;
        }
    }

    fn eat(&mut self, c: char) -> bool {
        self.spaces();
        let ok = self.peek() == Some(c);
        if ok {
            self.pos += 1;
        }
        ok
    }

    pub fn value(&mut self) -> Result<Value, Error> {
        self.spaces();
        match self.peek() {
            Some('"') => Ok(Value::Str(self.string()?)),
            Some('[') => {
                self.pos += 1;
                let mut items = Vec::new();
                if !self.eat(']') {
                    loop {
                        self.spaces();
                        items.push(self.string()?);
                        if self.eat(']') {
                            break;
                        }
                        if !self.eat(',') {
                            return self.err("expected `,` or `]`");
                        }
                    }
                }
                Ok(Value::List(items))
            }
            Some('{') => {
                self.pos += 1;
                let mut fields = Vec::new();
                loop {
                    self.spaces();
                    let start = self.pos;
                    let key: String = self.text[self.pos..]
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    if key.is_empty() {
                        return self.err("expected a key");
                    }
                    self.pos += key.len();
                    if !self.eat('=') {
                        return self.err("expected `=`");
                    }
                    let value = self.value()?;
                    fields.push((key, value, self.base + start..self.base + self.pos));
                    if self.eat('}') {
                        break;
                    }
                    if !self.eat(',') {
                        return self.err("expected `,` or `}`");
                    }
                }
                Ok(Value::Table(fields))
            }
            _ => self.err("expected a string, a list or a table"),
        }
    }

    fn string(&mut self) -> Result<String, Error> {
        if self.peek() != Some('"') {
            return self.err("expected a string");
        }
        self.pos += 1;
        let rest = &self.text[self.pos..];
        let Some(end) = rest.find('"') else {
            return self.err("this string has no closing `\"`");
        };
        let s = rest[..end].to_string();
        self.pos += end + 1;
        Ok(s)
    }
}
