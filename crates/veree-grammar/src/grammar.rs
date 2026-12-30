//! A context-free grammar over characters, built in Rust and printed as
//! GBNF (the grammar format of llama.cpp and other inference engines).

use std::fmt::Write;

/// A grammar expression.
#[derive(Clone, Debug)]
pub enum E {
    /// Exact text.
    Lit(String),
    /// One character in (or, negated, not in) the inclusive ranges.
    Class {
        ranges: Vec<(char, char)>,
        negated: bool,
    },
    /// Another rule, by name.
    Ref(String),
    Seq(Vec<E>),
    Alt(Vec<E>),
    Star(Box<E>),
    Plus(Box<E>),
    Opt(Box<E>),
}

pub fn lit(s: &str) -> E {
    E::Lit(s.to_string())
}

pub fn r(name: &str) -> E {
    E::Ref(name.to_string())
}

/// A sequence; empty literals (such as no indentation) are left out.
pub fn seq(items: Vec<E>) -> E {
    E::Seq(
        items
            .into_iter()
            .filter(|e| !matches!(e, E::Lit(s) if s.is_empty()))
            .collect(),
    )
}

pub fn alt(items: Vec<E>) -> E {
    E::Alt(items)
}

pub fn star(e: E) -> E {
    E::Star(Box::new(e))
}

pub fn plus(e: E) -> E {
    E::Plus(Box::new(e))
}

pub fn opt(e: E) -> E {
    E::Opt(Box::new(e))
}

/// A character class from `(low, high)` ranges.
pub fn class(ranges: &[(char, char)]) -> E {
    E::Class {
        ranges: ranges.to_vec(),
        negated: false,
    }
}

/// Any character except those listed.
pub fn not(chars: &str) -> E {
    E::Class {
        ranges: chars.chars().map(|c| (c, c)).collect(),
        negated: true,
    }
}

/// Rules in order; the first is the start rule.
#[derive(Default)]
pub struct Grammar {
    pub rules: Vec<(String, E)>,
}

impl Grammar {
    pub fn rule(&mut self, name: &str, e: E) {
        debug_assert!(
            !self.rules.iter().any(|(n, _)| n == name),
            "rule {name} defined twice"
        );
        self.rules.push((name.to_string(), e));
    }

    /// The grammar as GBNF, starting with `root`.
    pub fn gbnf(&self) -> String {
        let mut out = String::new();
        for (name, e) in &self.rules {
            let _ = writeln!(out, "{name} ::= {}", show(e, false));
        }
        out
    }
}

fn show(e: &E, nested: bool) -> String {
    match e {
        E::Lit(s) => format!("\"{}\"", escape(s)),
        E::Class { ranges, negated } => {
            let mut s = String::from("[");
            if *negated {
                s.push('^');
            }
            for (lo, hi) in ranges {
                s.push_str(&class_char(*lo));
                if hi != lo {
                    s.push('-');
                    s.push_str(&class_char(*hi));
                }
            }
            s.push(']');
            s
        }
        E::Ref(n) => n.clone(),
        E::Seq(items) => {
            let parts: Vec<String> = items.iter().map(|i| show(i, true)).collect();
            let s = parts.join(" ");
            if nested && items.len() > 1 {
                format!("({s})")
            } else {
                s
            }
        }
        E::Alt(items) => {
            let parts: Vec<String> = items.iter().map(|i| show(i, false)).collect();
            let s = parts.join(" | ");
            if nested { format!("({s})") } else { s }
        }
        E::Star(i) => format!("{}*", show(i, true)),
        E::Plus(i) => format!("{}+", show(i, true)),
        E::Opt(i) => format!("{}?", show(i, true)),
    }
}

fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn class_char(c: char) -> String {
    match c {
        '\n' => "\\n".into(),
        '\t' => "\\t".into(),
        '\\' => "\\\\".into(),
        ']' => "\\]".into(),
        '^' => "\\^".into(),
        '-' => "\\-".into(),
        '"' => "\"".into(),
        c => c.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read GBNF back, as an inference engine would: alternation binds
    /// loosest, then sequence, then the postfix operators.
    fn parse(text: &str) -> Grammar {
        let mut g = Grammar::default();
        for line in text
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty())
        {
            let (name, body) = line.split_once(" ::= ").expect("a rule");
            let chars: Vec<char> = body.chars().collect();
            let mut at = 0;
            let e = alternation(&chars, &mut at);
            assert_eq!(at, chars.len(), "rule {name} parsed to the end");
            g.rule(name, e);
        }
        g
    }

    fn alternation(c: &[char], at: &mut usize) -> E {
        let mut items = vec![sequence(c, at)];
        while c[*at..].starts_with(&[' ', '|', ' ']) {
            *at += 3;
            items.push(sequence(c, at));
        }
        if items.len() == 1 {
            items.pop().unwrap()
        } else {
            E::Alt(items)
        }
    }

    fn sequence(c: &[char], at: &mut usize) -> E {
        let mut items = vec![postfix(c, at)];
        while *at < c.len() && c[*at] == ' ' && !c[*at..].starts_with(&[' ', '|', ' ']) {
            *at += 1;
            items.push(postfix(c, at));
        }
        if items.len() == 1 {
            items.pop().unwrap()
        } else {
            E::Seq(items)
        }
    }

    fn postfix(c: &[char], at: &mut usize) -> E {
        let mut e = atom(c, at);
        while *at < c.len() {
            e = match c[*at] {
                '*' => E::Star(Box::new(e)),
                '+' => E::Plus(Box::new(e)),
                '?' => E::Opt(Box::new(e)),
                _ => break,
            };
            *at += 1;
        }
        e
    }

    fn atom(c: &[char], at: &mut usize) -> E {
        match c[*at] {
            '(' => {
                *at += 1;
                let e = alternation(c, at);
                assert_eq!(c[*at], ')');
                *at += 1;
                e
            }
            '"' => {
                *at += 1;
                let mut s = String::new();
                while c[*at] != '"' {
                    if c[*at] == '\\' {
                        *at += 1;
                        s.push(match c[*at] {
                            'n' => '\n',
                            't' => '\t',
                            x => x,
                        });
                    } else {
                        s.push(c[*at]);
                    }
                    *at += 1;
                }
                *at += 1;
                E::Lit(s)
            }
            '[' => {
                let start = *at;
                *at += 1;
                while c[*at] != ']' {
                    if c[*at] == '\\' {
                        *at += 1;
                    }
                    *at += 1;
                }
                *at += 1;
                // Kept as text: the printer writes classes one way only.
                E::Ref(c[start..*at].iter().collect())
            }
            _ => {
                let start = *at;
                while *at < c.len() && (c[*at].is_ascii_alphanumeric() || c[*at] == '-') {
                    *at += 1;
                }
                assert!(*at > start, "an atom at {start}");
                E::Ref(c[start..*at].iter().collect())
            }
        }
    }

    #[test]
    fn gbnf_reads_back_as_written() {
        let text = crate::veree::veree().gbnf();
        let again = parse(&text).gbnf();
        assert_eq!(text, again);
    }
}
