//! Getting git dependencies, and reading and writing veree.lock. A fetched
//! package is in `.veree/packages/NAME-SHORTCOMMIT/`; veree.lock records
//! its commit and the SHA-256 of its files.

use crate::lock::{self, Entry};
use crate::manifest::{self, Ask, Manifest, Version};
use crate::packages::Packages;
use crate::walk::{Lack, walk};
use crate::{Outcome, git};
use std::path::{Path, PathBuf};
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

/// The version a fetched entry's manifest gives.
pub(crate) fn version_of(dir: &Path, e: &Entry) -> Option<Version> {
    let file = SourceFile::new(
        "veree.toml",
        std::fs::read_to_string(dir.join(e.folder()).join("veree.toml")).ok()?,
    );
    manifest::parse(&file.text).ok().map(|m| m.version)
}
