//! `veree.toml`, the package manifest, next to a program's main file:
//!
//! ```toml
//! [package]
//! name = "shop"
//! version = "1.2.0"
//!
//! [deps]
//! log = { path = "../log", effects = ["io"] }
//! web = { git = "https://example.com/web", tag = "v1.2.0" }
//! ```
//!
//! The format is the part of TOML a manifest needs: sections, `key =
//! value` lines, strings, arrays of strings and one-line tables. A
//! dependency is a folder with its own `veree.toml`, given by `path`, or
//! a git repository, given by `git` with an optional `tag` or `rev` (see
//! fetch.rs); `effects` lists what its code may do (none when left out).

use crate::address;
use std::ops::Range;

pub struct Manifest {
    pub name: String,
    pub version: Version,
    pub deps: Vec<Dep>,
}

#[derive(Clone)]
pub struct Dep {
    pub name: String,
    pub source: Source,
    pub effects: Vec<String>,
    /// The dependency's line, for errors.
    pub span: Range<usize>,
    /// The `effects` array, brackets included, if there is one.
    pub effects_span: Option<Range<usize>>,
    /// The `tag = "..."` or `rev = "..."` field, if there is one.
    pub ask_span: Option<Range<usize>>,
}

/// Where a dependency comes from.
#[derive(Clone, PartialEq, Eq)]
pub enum Source {
    Path(String),
    Git { url: String, ask: Ask },
}

/// Which commit of a git repository is wanted.
#[derive(Clone, PartialEq, Eq)]
pub enum Ask {
    /// The newest commit of the default branch.
    Branch,
    Tag(String),
    Rev(String),
}

impl Ask {
    /// How the lock file and messages write it.
    pub fn text(&self) -> String {
        match self {
            Ask::Branch => "branch".to_string(),
            Ask::Tag(t) => format!("tag {t}"),
            Ask::Rev(r) => format!("rev {r}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl Version {
    pub fn parse(s: &str) -> Option<Version> {
        let parts: Vec<u64> = s
            .split('.')
            .map(|p| p.parse().ok())
            .collect::<Option<_>>()?;
        match parts.as_slice() {
            [major, minor, patch] => Some(Version {
                major: *major,
                minor: *minor,
                patch: *patch,
            }),
            _ => None,
        }
    }
}

/// An error in a manifest: where (byte offsets) and what.
pub type Error = (Range<usize>, String);

enum Value {
    Str(String),
    List(Vec<String>),
    Table(Vec<(String, Value, Range<usize>)>),
}

pub fn parse(text: &str) -> Result<Manifest, Error> {
    let mut section = String::new();
    let (mut name, mut version) = (None, None);
    let mut deps = Vec::new();
    let mut offset = 0;
    for raw in text.split_inclusive('\n') {
        let start = offset;
        offset += raw.len();
        let line = strip_comment(raw).trim_end();
        let span = start..start + line.len();
        if line.trim().is_empty() {
            continue;
        }
        if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            if s != "package" && s != "deps" {
                return Err((
                    span,
                    format!("unknown section `[{s}]`; the sections are `[package]` and `[deps]`"),
                ));
            }
            section = s.to_string();
            continue;
        }
        let Some((key, value)) = line.split_once(" = ") else {
            return Err((span, "expected `key = value`".into()));
        };
        let at = start + key.len() + 3;
        let mut p = ValueParser {
            text: value,
            pos: 0,
            base: at,
        };
        let value = p.value()?;
        if p.pos != value_len(p.text) {
            return Err((
                at + p.pos..span.end,
                "unexpected text after the value".into(),
            ));
        }
        match (section.as_str(), key) {
            ("package", "name") => name = Some(string(value, &span, "the package name")?),
            ("package", "version") => {
                let v = string(value, &span, "the version")?;
                let parsed = Version::parse(&v);
                version = Some(
                    parsed.ok_or((span.clone(), format!("`{v}` is not a version like `1.2.0`")))?,
                );
            }
            ("deps", dep) => deps.push(dependency(dep, value, span)?),
            ("", _) => return Err((span, "a key must be inside `[package]` or `[deps]`".into())),
            (s, k) => return Err((span, format!("unknown key `{k}` in `[{s}]`"))),
        }
    }
    let end = text.len()..text.len();
    Ok(Manifest {
        name: name.ok_or((
            end.clone(),
            "`[package]` needs `name = \"...\"`".to_string(),
        ))?,
        version: version.ok_or((end, "`[package]` needs `version = \"1.0.0\"`".to_string()))?,
        deps,
    })
}

fn dependency(name: &str, value: Value, span: Range<usize>) -> Result<Dep, Error> {
    let Value::Table(fields) = value else {
        return Err((
            span,
            format!("dependency `{name}` must be a table: `{{ path = \"...\" }}`"),
        ));
    };
    let (mut path, mut git, mut tag, mut rev) = (None, None, None, None);
    let (mut effects, mut effects_span, mut ask_span) = (Vec::new(), None, None);
    for (key, value, at) in fields {
        match (key.as_str(), value) {
            ("path", Value::Str(s)) => path = Some(s),
            ("git", Value::Str(s)) => git = Some((s, at)),
            ("tag", Value::Str(s)) => {
                tag = Some((s, at.clone()));
                ask_span = Some(at);
            }
            ("rev", Value::Str(s)) => {
                rev = Some((s, at.clone()));
                ask_span = Some(at);
            }
            ("effects", Value::List(list)) => {
                effects = list;
                effects_span = Some(at);
            }
            (k, _) => {
                return Err((
                    at,
                    format!(
                        "dependency `{name}` takes `path`, `git`, `tag`, `rev` and `effects`, not `{k}`"
                    ),
                ));
            }
        }
    }
    let wrong =
        |at: &Range<usize>, what: String| Err((at.clone(), format!("dependency `{name}`{what}")));
    let source = match (path, git) {
        (Some(_), Some(_)) => return wrong(&span, " takes `path` or `git`, not both".into()),
        (None, None) => return wrong(&span, " needs `path = \"...\"` or `git = \"...\"`".into()),
        (Some(path), None) => {
            if tag.is_some() || rev.is_some() {
                return wrong(
                    &span,
                    ": `tag` and `rev` go with `git`, not with `path`".into(),
                );
            }
            Source::Path(path)
        }
        (None, Some((url, at))) => {
            // The name becomes part of a folder name.
            if !veree_parser::is_snake_case(name) {
                let msg = format!(
                    "`{name}` is not a package name: use lower case and `_`, like `my_tool`"
                );
                return Err((span, msg));
            }
            if !address::is_git_address(&url) {
                let what = format!(
                    ": `{url}` is not a git address; use https://, ssh://, file:// or git@host:path"
                );
                return wrong(&at, what);
            }
            let ask = match (tag, rev) {
                (Some(_), Some(_)) => {
                    return wrong(&span, " takes `tag` or `rev`, not both".into());
                }
                (Some((tag, at)), None) => {
                    if !address::is_tag(&tag) {
                        return wrong(&at, format!(": `{tag}` is not a tag name"));
                    }
                    Ask::Tag(tag)
                }
                (None, Some((rev, at))) => {
                    if !address::is_rev(&rev) {
                        let what =
                            format!(": `{rev}` is not a commit; write 7 to 64 of its hex digits");
                        return wrong(&at, what);
                    }
                    Ask::Rev(rev)
                }
                (None, None) => Ask::Branch,
            };
            Source::Git { url, ask }
        }
    };
    Ok(Dep {
        name: name.to_string(),
        source,
        effects,
        span,
        effects_span,
        ask_span,
    })
}

fn string(value: Value, span: &Range<usize>, what: &str) -> Result<String, Error> {
    match value {
        Value::Str(s) => Ok(s),
        _ => Err((span.clone(), format!("{what} must be a string"))),
    }
}

/// The line without a `#` comment (outside strings).
fn strip_comment(line: &str) -> &str {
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

fn value_len(s: &str) -> usize {
    s.trim_end().len()
}

struct ValueParser<'a> {
    text: &'a str,
    pos: usize,
    /// Offset of `text` in the manifest.
    base: usize,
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

    fn value(&mut self) -> Result<Value, Error> {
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

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "[package]\nname = \"app\"\nversion = \"1.0.0\"\n\n[deps]\nlog = { path = \"../log\" }  # logging\nnet = { path = \"../net\", effects = [\"io\"] }\n";

    #[test]
    fn reads_a_manifest() {
        let m = parse(TEXT).expect("a valid manifest");
        assert_eq!(
            (m.name.as_str(), m.version.to_string()),
            ("app", "1.0.0".into())
        );
        assert_eq!(m.deps.len(), 2);
        assert_eq!(m.deps[1].effects, ["io"]);
    }

    #[test]
    fn rejects_what_it_does_not_know() {
        for bad in [
            "[package]\nname = \"a\"\nversion = \"1.0.0\"\nedition = \"x\"\n",
            "[tools]\n",
            "[package]\nname = \"a\"\n",
            "[package]\nname = \"a\"\nversion = \"1.0.0\"\n[deps]\nx = { path = \"p\", url = \"u\" }\n",
            "[package]\nname = \"a\"\nversion = \"1.0.0\"\n[deps]\nx = { path = \"p\", git = \"https://h/x\" }\n",
            "[package]\nname = \"a\"\nversion = \"1.0.0\"\n[deps]\nx = { git = \"-u\" }\n",
            "[package]\nname = \"a\"\nversion = \"1.0.0\"\n[deps]\nx = \"1.0\"\n",
        ] {
            assert!(parse(bad).is_err(), "accepted:\n{bad}");
        }
    }
}
