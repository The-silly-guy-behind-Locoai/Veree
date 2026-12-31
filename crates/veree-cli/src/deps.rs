//! `veree fetch`, `add`, `remove` and `packages`: the commands that change
//! and show a manifest's dependencies.

use crate::fetch::{Synced, failure, manifest_in, read_lock, short, sync, write_lock};
use crate::lock::{self, Entry};
use crate::manifest::{Source, Version};
use crate::{Outcome, address, edit, git};
use std::collections::BTreeSet;
use std::path::Path;
use veree_ast::ast::{ItemKind, Member};

/// `veree fetch [--locked]`.
pub fn fetch(dir: &Path, locked: bool) -> Outcome {
    let run = || -> Result<String, String> {
        manifest_in(dir)?;
        let old = read_lock(dir)?;
        let synced = sync(dir, old.clone(), locked)?;
        if locked && lock::write(&synced.lock) != lock::write(&old) {
            return Err("veree.lock would change; run `veree fetch` without --locked".into());
        }
        write_lock(dir, &synced.lock)?;
        let mut out = String::new();
        for e in &synced.lock {
            if synced.fetched.contains(&e.name) {
                out.push_str(&format!("fetched `{}` (commit {})\n", e.name, short(e)));
            }
        }
        if out.is_empty() {
            out = "everything is here\n".to_string();
        }
        Ok(out)
    };
    run().map_or_else(failure, Outcome::ok)
}

/// The newest tag that is a version (`1.2.0` or `v1.2.0`), of the major
/// version given.
pub(crate) fn newest_tag(tags: &[String], major: Option<u64>) -> Option<(Version, String)> {
    tags.iter()
        .filter_map(|t| Some((tag_version(t)?, t.clone())))
        .filter(|(v, _)| major.is_none_or(|m| v.major == m))
        .max()
}

pub(crate) fn tag_version(tag: &str) -> Option<Version> {
    Version::parse(tag.strip_prefix('v').unwrap_or(tag))
}

/// The dependency line `add` writes, after its checks.
fn new_line(
    dir: &Path,
    name: &str,
    source: &str,
    tag: Option<&str>,
    rev: Option<&str>,
) -> Result<String, String> {
    if !veree_parser::is_snake_case(name) {
        return Err(format!(
            "`{name}` is not a package name: use lower case and `_`, like `my_tool`"
        ));
    }
    if tag.is_some() && rev.is_some() {
        return Err("give `--tag` or `--rev`, not both".into());
    }
    if !address::is_git_address(source) {
        let odd = source.starts_with('-')
            || source.starts_with("git@")
            || source.contains("://")
            || source.contains("::")
            || source.contains(['"', '\n']);
        if odd {
            return Err(format!(
                "`{source}` is not a git address; use https://, ssh://, file:// or git@host:path"
            ));
        }
        if tag.is_some() || rev.is_some() {
            return Err("`--tag` and `--rev` go with a git address, not with a folder".into());
        }
        if !dir.join(source).join("veree.toml").is_file() {
            return Err(format!(
                "there is no package in {source}: it has no veree.toml"
            ));
        }
        return Ok(format!("{name} = {{ path = \"{source}\" }}"));
    }
    let ask = match (tag, rev) {
        (Some(t), _) if !address::is_tag(t) => return Err(format!("`{t}` is not a tag name")),
        (_, Some(r)) if !address::is_rev(r) => {
            return Err(format!(
                "`{r}` is not a commit; write 7 to 64 of its hex digits"
            ));
        }
        (Some(t), _) => format!(", tag = \"{t}\""),
        (_, Some(r)) => format!(", rev = \"{r}\""),
        (None, None) => newest_tag(&git::tags(source)?, None)
            .map_or(String::new(), |(_, t)| format!(", tag = \"{t}\"")),
    };
    Ok(format!("{name} = {{ git = \"{source}\"{ask} }}"))
}

/// The effects written on the functions of the package in `dir`: what a
/// user of it may have to allow. Its files are parsed, never run.
fn declared_effects(dir: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for rel in crate::publish::vr_files(dir, Path::new("")) {
        let Ok(text) = std::fs::read_to_string(dir.join(rel)) else {
            continue;
        };
        let Ok(ast) = veree_parser::parse_at(&text, 0) else {
            continue;
        };
        for item in &ast.items {
            if matches!(item.kind, ItemKind::Extern { .. }) {
                out.insert("ffi".to_string());
            }
            let fns = match &item.kind {
                ItemKind::Fn(f) => vec![f],
                ItemKind::Impl { fns, .. } => fns
                    .iter()
                    .filter_map(|m| match m {
                        Member::Item { item, .. } => Some(item),
                        Member::Comment { .. } => None,
                    })
                    .collect(),
                _ => Vec::new(),
            };
            for f in fns {
                out.extend(f.effects.iter().map(|e| e.text.clone()));
            }
        }
    }
    out
}

/// What `add` says about the dependency it wrote.
fn added(dir: &Path, name: &str, synced: &Synced) -> String {
    let package = synced
        .packages
        .list
        .iter()
        .find(|p| p.name.as_deref() == Some(name));
    let Some(package) = package else {
        return format!("added `{name}`\n");
    };
    let version = package
        .manifest
        .as_ref()
        .map_or(String::new(), |m| format!(" {}", m.version));
    let place = match &package.git {
        Some(pin) if pin.ask == "branch" => format!("commit {}", &pin.commit[..12]),
        Some(pin) => format!("{}, commit {}", pin.ask, &pin.commit[..12]),
        None => format!("folder {}", package.dir.display()),
    };
    let mut out = format!("added `{name}`{version} ({place})\n");
    let effects = declared_effects(&dir.join(&package.dir));
    if effects.is_empty() {
        out.push_str("its functions use no effects\n");
        return out;
    }
    out.push_str("its functions use effects that are not allowed yet; if that is expected, run:\n");
    for e in effects {
        out.push_str(&format!("  veree approve {name} {e}\n"));
    }
    out
}

/// `veree add NAME SOURCE [--tag T | --rev C]`.
pub fn add(dir: &Path, name: &str, source: &str, tag: Option<&str>, rev: Option<&str>) -> Outcome {
    let run = || -> Result<String, String> {
        let (text, m) = manifest_in(dir)?;
        if m.deps.iter().any(|d| d.name == name) {
            return Err(format!("veree.toml already has a dependency `{name}`"));
        }
        let old = read_lock(dir)?;
        let line = new_line(dir, name, source, tag, rev)?;
        let synced = change(dir, &text, &edit::add(&text, &line), old)?;
        Ok(added(dir, name, &synced))
    };
    run().map_or_else(failure, Outcome::ok)
}

/// Write manifest `new` and fetch for it; put `text` back if that fails.
pub(crate) fn change(
    dir: &Path,
    text: &str,
    new: &str,
    lock: Vec<Entry>,
) -> Result<Synced, String> {
    let path = dir.join("veree.toml");
    let write =
        |t: &str| std::fs::write(&path, t).map_err(|e| format!("cannot write veree.toml: {e}"));
    write(new)?;
    let done = sync(dir, lock, false).and_then(|s| write_lock(dir, &s.lock).map(|()| s));
    if done.is_err() {
        write(text)?;
    }
    done
}

/// `veree remove NAME`.
pub fn remove(dir: &Path, name: &str) -> Outcome {
    let run = || -> Result<String, String> {
        let (text, _) = manifest_in(dir)?;
        let new = edit::remove(&text, name)?;
        let old = read_lock(dir)?;
        let synced = change(dir, &text, &new, old.clone())?;
        // The folders nothing names any more.
        for e in &old {
            if !synced.lock.iter().any(|k| k.folder() == e.folder()) {
                let _ = std::fs::remove_dir_all(dir.join(e.folder()));
            }
        }
        Ok(format!("removed `{name}`\n"))
    };
    run().map_or_else(failure, Outcome::ok)
}

/// `veree packages`: each dependency, direct or not. Reads only.
pub fn list_packages(dir: &Path) -> Outcome {
    let run = || -> Result<String, String> {
        manifest_in(dir)?;
        let packages = crate::walk::read_packages(dir);
        let mut out = String::new();
        for user in &packages.list {
            let Some(m) = &user.manifest else { continue };
            for d in &m.deps {
                let found = packages
                    .list
                    .iter()
                    .find(|p| p.name.as_deref() == Some(&d.name));
                let version = found
                    .and_then(|p| p.manifest.as_ref())
                    .map_or("(not fetched)".to_string(), |m| m.version.to_string());
                let source = match &d.source {
                    Source::Path(path) => format!("folder {path}"),
                    Source::Git { url, ask } => {
                        let commit = found
                            .and_then(|p| p.git.as_ref())
                            .map_or(String::new(), |g| format!(" at {}", &g.commit[..12]));
                        format!("git {url} {}{commit}", ask.text())
                    }
                };
                let effects = if d.effects.is_empty() {
                    "none".to_string()
                } else {
                    d.effects.join(", ")
                };
                let by = match &user.name {
                    Some(n) => format!(", used by `{n}`"),
                    None => String::new(),
                };
                out.push_str(&format!(
                    "{} {version}: {source}; effects allowed: {effects}{by}\n",
                    d.name
                ));
            }
        }
        if out.is_empty() {
            out = "no dependencies\n".to_string();
        }
        Ok(out)
    };
    run().map_or_else(failure, Outcome::ok)
}
