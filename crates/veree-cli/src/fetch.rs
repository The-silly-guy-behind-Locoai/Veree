//! Getting git dependencies: `veree fetch`, and `add`, `remove` and
//! `packages`, which change and show a manifest's dependencies. A fetched
//! package is in `.veree/packages/NAME-SHORTCOMMIT/`; veree.lock records
//! its commit and the SHA-256 of its files.

use crate::lock::{self, Entry};
use crate::manifest::{self, Ask, Manifest, Source, Version};
use crate::packages::{Lack, Packages, walk};
use crate::{Outcome, address, edit, git};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use veree_ast::ast::{ItemKind, Member};
use veree_diagnostics::{SourceFile, Sources, render_text};

struct Fetcher {
    dir: PathBuf,
    old: Vec<Entry>,
    new: Vec<Entry>,
    locked: bool,
    /// The names of the packages written to disk.
    fetched: Vec<String>,
    clones: usize,
}

/// What a fetch found: the manifests and the lock file's new entries.
pub(crate) struct Synced {
    pub packages: Packages,
    pub lock: Vec<Entry>,
    pub fetched: Vec<String>,
}

/// Fetch everything the manifest in `dir` needs, keeping the commits of
/// `old`. With `locked`, nothing that `old` does not name.
pub(crate) fn sync(dir: &Path, old: Vec<Entry>, locked: bool) -> Result<Synced, String> {
    let mut f = Fetcher {
        dir: dir.to_path_buf(),
        old,
        new: Vec::new(),
        locked,
        fetched: Vec::new(),
        clones: 0,
    };
    let mut packages = walk(dir, &mut |name, url, ask| {
        f.entry(name, url, ask).map_err(Lack::Stop)
    })?;
    if !packages.errors.is_empty() {
        let mut sources = Sources { files: Vec::new() };
        let diags = packages.add_files(&mut sources);
        return Err(render_text(&diags, &sources));
    }
    Ok(Synced {
        packages,
        lock: f.new,
        fetched: f.fetched,
    })
}

impl Fetcher {
    fn entry(&mut self, name: &str, url: &str, ask: &Ask) -> Result<Entry, String> {
        let asked = ask.text();
        if let Some(e) = lock::find(&self.new, name, url, &asked) {
            return Ok(e.clone());
        }
        let entry = match lock::find(&self.old, name, url, &asked) {
            Some(e) => {
                let e = Entry {
                    asked: vec![asked],
                    ..e.clone()
                };
                self.ensure(&e)?;
                e
            }
            None if self.locked => {
                return Err(format!(
                    "veree.lock would change: it has no commit for `{name}` ({asked})"
                ));
            }
            None => self.resolve(name, url, ask)?,
        };
        let same = |k: &&mut Entry| k.name == entry.name && k.commit == entry.commit;
        match self.new.iter_mut().find(same) {
            Some(known) if known.git == entry.git => known.asked.extend(entry.asked.clone()),
            _ => self.new.push(entry.clone()),
        }
        Ok(entry)
    }

    /// Run `work` on a bare clone of `url`, which is removed afterwards.
    fn with_clone<T>(
        &mut self,
        url: &str,
        work: impl FnOnce(&mut Self, &Path) -> Result<T, String>,
    ) -> Result<T, String> {
        self.clones += 1;
        let folder = self.dir.join(".veree");
        std::fs::create_dir_all(&folder)
            .map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
        let repo = folder.join(format!("clone-{}-{}", std::process::id(), self.clones));
        let done = git::clone(url, &repo).and_then(|()| work(self, &repo));
        let _ = std::fs::remove_dir_all(&repo);
        done
    }

    /// Ask the repository which commit `ask` means, and fetch it.
    fn resolve(&mut self, name: &str, url: &str, ask: &Ask) -> Result<Entry, String> {
        self.with_clone(url, |f, repo| {
            let what = match ask {
                Ask::Branch => "HEAD".to_string(),
                Ask::Tag(t) => format!("refs/tags/{t}"),
                Ask::Rev(r) => r.clone(),
            };
            let commit = git::commit(repo, &what)
                // A branch can be named like a commit.
                .filter(|c| match ask {
                    Ask::Rev(r) => c.starts_with(&r.to_ascii_lowercase()),
                    _ => true,
                })
                .ok_or_else(|| format!("{url} has no {}", ask.text()))?;
            let files = git::files(repo, &commit).map_err(|e| format!("package `{name}`: {e}"))?;
            let entry = Entry {
                name: name.to_string(),
                git: url.to_string(),
                sha256: git::hash(&files),
                asked: vec![ask.text()],
                commit,
            };
            let known = f
                .old
                .iter()
                .find(|e| e.name == entry.name && e.git == entry.git && e.commit == entry.commit);
            if known.is_some_and(|k| k.sha256 != entry.sha256) {
                return Err(differs(&entry));
            }
            f.install(&entry, &files)?;
            Ok(entry)
        })
    }

    /// The folder of a locked entry, holding the files it records.
    fn ensure(&mut self, e: &Entry) -> Result<(), String> {
        if self.dir.join(e.folder()).exists() {
            return self.check_folder(e);
        }
        self.with_clone(&e.git, |f, repo| {
            if git::commit(repo, &e.commit).as_deref() != Some(&e.commit) {
                return Err(format!("{} has no commit {}", e.git, e.commit));
            }
            let files =
                git::files(repo, &e.commit).map_err(|m| format!("package `{}`: {m}", e.name))?;
            if git::hash(&files) != e.sha256 {
                return Err(differs(e));
            }
            f.install(e, &files)
        })
    }

    fn check_folder(&self, e: &Entry) -> Result<(), String> {
        let found = git::on_disk(&self.dir.join(e.folder()))
            .map_err(|m| format!("package `{}`: {m}", e.name))?;
        if git::hash(&found) == e.sha256 {
            return Ok(());
        }
        Err(format!(
            "the files in {0} do not match the SHA-256 in veree.lock; delete that folder and run `veree fetch`",
            e.folder()
        ))
    }

    /// Write the files to the entry's folder, all or nothing.
    fn install(&mut self, e: &Entry, files: &[git::File]) -> Result<(), String> {
        let folder = self.dir.join(e.folder());
        if folder.exists() {
            return self.check_folder(e);
        }
        let part = folder.with_extension(format!("part-{}", std::process::id()));
        let written = write_files(&part, files)
            .and_then(|()| std::fs::rename(&part, &folder))
            .map_err(|m| format!("cannot write {}: {m}", e.folder()));
        if written.is_err() {
            let _ = std::fs::remove_dir_all(&part);
        }
        self.fetched.push(e.name.clone());
        written
    }
}

fn differs(e: &Entry) -> String {
    format!(
        "the files of `{}` at commit {} do not match the SHA-256 in veree.lock",
        e.name, e.commit
    )
}

fn write_files(root: &Path, files: &[git::File]) -> std::io::Result<()> {
    std::fs::create_dir_all(root)?;
    for (path, data) in files {
        let at = root.join(path);
        if let Some(parent) = at.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Two names that differ only in case are one file on some disks.
        let mut file = std::fs::File::create_new(at)?;
        std::io::Write::write_all(&mut file, data)?;
    }
    Ok(())
}

pub(crate) fn failure(message: String) -> Outcome {
    // Diagnostics come drawn already.
    let stderr = if message.starts_with('[') {
        message
    } else {
        format!("error: {message}\n")
    };
    Outcome {
        stderr,
        code: crate::EXIT_ERRORS,
        ..Outcome::default()
    }
}

/// The manifest in `dir`: its text and what it says.
pub(crate) fn manifest_in(dir: &Path) -> Result<(String, Manifest), String> {
    let text = std::fs::read_to_string(dir.join("veree.toml"))
        .map_err(|_| "there is no veree.toml in this folder".to_string())?;
    let m = manifest::parse(&text).map_err(|(_, msg)| format!("veree.toml: {msg}"))?;
    Ok((text, m))
}

pub(crate) fn read_lock(dir: &Path) -> Result<Vec<Entry>, String> {
    let text = std::fs::read_to_string(dir.join("veree.lock")).unwrap_or_default();
    lock::parse(&text).map_err(|line| {
        format!(
            "veree.lock is not valid (line {line}); restore it from version control, or delete it"
        )
    })
}

pub(crate) fn write_lock(dir: &Path, entries: &[Entry]) -> Result<(), String> {
    let path = dir.join("veree.lock");
    let old = std::fs::read_to_string(&path).ok();
    let done = if entries.is_empty() {
        match old {
            Some(_) => std::fs::remove_file(&path),
            None => Ok(()),
        }
    } else {
        let new = lock::write(entries);
        if old.as_ref() == Some(&new) {
            return Ok(());
        }
        std::fs::write(&path, new)
    };
    done.map_err(|e| format!("cannot write veree.lock: {e}"))
}

pub(crate) fn short(e: &Entry) -> &str {
    &e.commit[..12]
}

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
        let packages = crate::packages::read_packages(dir);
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

/// The version a fetched entry's manifest gives.
pub(crate) fn version_of(dir: &Path, e: &Entry) -> Option<Version> {
    let file = SourceFile::new(
        "veree.toml",
        std::fs::read_to_string(dir.join(e.folder()).join("veree.toml")).ok()?,
    );
    manifest::parse(&file.text).ok().map(|m| m.version)
}
