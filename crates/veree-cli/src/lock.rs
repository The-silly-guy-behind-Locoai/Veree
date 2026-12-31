//! `veree.lock`, beside the manifest: for each git package, dependencies of
//! dependencies included, the commit in use and the SHA-256 of its files.
//! `veree fetch` writes it; every other command only reads it, as
//! selfhost/driver/lock.vr does.

use crate::address;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub git: String,
    pub commit: String,
    pub sha256: String,
    /// What the manifests that use it ask for: `branch`, `tag T`, `rev R`.
    pub asked: Vec<String>,
}

impl Entry {
    /// The package's folder, relative to the manifest's.
    pub fn folder(&self) -> String {
        format!(".veree/packages/{}-{}", self.name, &self.commit[..12])
    }
}

/// The entry that answers a dependency.
pub fn find<'a>(lock: &'a [Entry], name: &str, git: &str, ask: &str) -> Option<&'a Entry> {
    lock.iter()
        .find(|e| e.name == name && e.git == git && e.asked.iter().any(|a| a == ask))
}

pub fn write(entries: &[Entry]) -> String {
    let mut entries = entries.to_vec();
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    let mut out = "# Written by `veree fetch`; do not edit.\n".to_string();
    for mut e in entries {
        e.asked.sort();
        e.asked.dedup();
        let asked: Vec<String> = e.asked.iter().map(|a| format!("\"{a}\"")).collect();
        out.push_str(&format!(
            "\n[[package]]\nname = \"{}\"\ngit = \"{}\"\ncommit = \"{}\"\nsha256 = \"{}\"\nasked = [{}]\n",
            e.name,
            e.git,
            e.commit,
            e.sha256,
            asked.join(", ")
        ));
    }
    out
}

/// The entries, or the number of the first line that is wrong. Names and
/// commits become folder names, so they are checked.
pub fn parse(text: &str) -> Result<Vec<Entry>, usize> {
    let mut out: Vec<Entry> = Vec::new();
    // The line of each entry's `[[package]]`.
    let mut starts = Vec::new();
    for (i, raw) in text.split('\n').enumerate() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let n = i + 1;
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[package]]" {
            out.push(Entry::default());
            starts.push(n);
            continue;
        }
        let entry = out.last_mut().ok_or(n)?;
        let (key, value) = line.split_once(" = ").ok_or(n)?;
        if key == "asked" {
            let inner = value
                .strip_prefix("[\"")
                .and_then(|v| v.strip_suffix("\"]"))
                .ok_or(n)?;
            entry.asked = inner.split("\", \"").map(str::to_string).collect();
            continue;
        }
        let value = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .ok_or(n)?;
        let (slot, ok) = match key {
            "name" => (&mut entry.name, veree_parser::is_snake_case(value)),
            "git" => (&mut entry.git, address::is_git_address(value)),
            "commit" => (&mut entry.commit, is_hex(value, &[40, 64])),
            "sha256" => (&mut entry.sha256, is_hex(value, &[64])),
            _ => return Err(n),
        };
        if !ok {
            return Err(n);
        }
        *slot = value.to_string();
    }
    for (i, e) in out.iter().enumerate() {
        let whole = !e.name.is_empty()
            && !e.git.is_empty()
            && !e.commit.is_empty()
            && !e.sha256.is_empty()
            && !e.asked.is_empty();
        if !whole || out[..i].iter().any(|k| k.name == e.name) {
            return Err(starts[i]);
        }
    }
    Ok(out)
}

fn is_hex(s: &str, lengths: &[usize]) -> bool {
    lengths.contains(&s.len()) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_it_writes() {
        let e = Entry {
            name: "log".into(),
            git: "file:///x".into(),
            commit: "a".repeat(40),
            sha256: "b".repeat(64),
            asked: vec!["tag v1.0.0".into(), "branch".into()],
        };
        let text = write(std::slice::from_ref(&e));
        let back = parse(&text).ok().expect("a lock file");
        assert_eq!(write(&back), text);
        assert_eq!(
            parse(&text.replace("name = \"log\"", "name = \"../x\"")).err(),
            Some(4)
        );
        assert_eq!(
            parse(&format!("{text}{}", &text[text.find("\n[[").unwrap()..])).err(),
            Some(10)
        );
    }
}
