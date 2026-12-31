//! `veree update [NAME]`: move git dependencies on. One that names a tag,
//! or nothing, goes to the newest version tag with the same major number;
//! without version tags, to the newest commit of its branch or tag. One
//! pinned by `rev` stays.

use crate::deps::{change, newest_tag, tag_version};
use crate::fetch::{failure, manifest_in, read_lock, short, version_of};
use crate::lock::Entry;
use crate::manifest::{Ask, Source};
use crate::{Outcome, edit, git};
use std::path::Path;

pub fn update(dir: &Path, only: Option<&str>) -> Outcome {
    run(dir, only).map_or_else(failure, Outcome::ok)
}

fn run(dir: &Path, only: Option<&str>) -> Result<String, String> {
    let (text, m) = manifest_in(dir)?;
    let old = read_lock(dir)?;
    let mut lock = old.clone();
    let mut manifest = text.clone();
    let mut said = String::new();
    let mut direct = false;
    for d in &m.deps {
        if only.is_some_and(|n| n != d.name) {
            continue;
        }
        let Source::Git { url, ask } = &d.source else {
            continue;
        };
        direct = true;
        if let Ask::Rev(rev) = ask {
            said.push_str(&format!("`{}` is pinned to rev {rev}\n", d.name));
            continue;
        }
        let tags = git::tags(url)?;
        let locked = old.iter().find(|e| e.name == d.name);
        let current = match ask {
            Ask::Tag(t) => tag_version(t),
            _ => None,
        }
        .or_else(|| version_of(dir, locked?));
        if newest_tag(&tags, None).is_none() {
            lock.retain(|e| e.name != d.name);
            continue;
        }
        let Some((best, tag)) = newest_tag(&tags, current.map(|v| v.major)) else {
            continue;
        };
        let newer = match ask {
            Ask::Tag(t) => tag_version(t).is_none_or(|v| best > v),
            _ => true,
        };
        if newer {
            manifest = edit::set_tag(&manifest, &d.name, &tag)?;
        }
    }
    // Packages that follow a branch for another package move too.
    let follows = |e: &Entry| e.asked == ["branch"] && !m.deps.iter().any(|d| d.name == e.name);
    match only {
        None => lock.retain(|e| !follows(e)),
        Some(name) if !direct => {
            let Some(e) = old.iter().find(|e| e.name == name) else {
                return Err(format!("`{name}` is not a git dependency"));
            };
            if !follows(e) {
                return Err(format!(
                    "the version of `{name}` is chosen by the package that depends on it"
                ));
            }
            lock.retain(|e| e.name != name);
        }
        Some(_) => {}
    }
    let synced = change(dir, &text, &manifest, lock)?;
    let mut moved = false;
    for new in &synced.lock {
        let before = old.iter().find(|e| e.name == new.name);
        if before.is_some_and(|b| b.commit == new.commit) {
            continue;
        }
        moved = true;
        let shown = |e: &Entry| {
            let version = version_of(dir, e).map_or("?".to_string(), |v| v.to_string());
            format!("{version} ({})", short(e))
        };
        let from = before.map_or("new".to_string(), shown);
        said.push_str(&format!("`{}` {from} -> {}\n", new.name, shown(new)));
    }
    if !moved {
        said.push_str("everything is up to date\n");
    }
    Ok(said)
}
