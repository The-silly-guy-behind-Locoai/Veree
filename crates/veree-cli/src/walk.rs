//! Finding every manifest of a program: the program's own, then those of
//! its dependencies, direct or not. Where a git dependency is comes from
//! the caller, which reads veree.lock (here) or fetches it (fetch.rs).

use crate::lock::{self, Entry};
use crate::manifest::{Ask, Dep, Source};
use crate::packages::{Packages, Pin, Wrong, normal, slashed};
use std::ops::Range;
use std::path::{Path, PathBuf};
use veree_diagnostics::{Code, codes};

/// Why a git dependency has no folder.
pub enum Lack {
    /// Report it at the dependency's line.
    Error(Code, String, String),
    /// `veree fetch` cannot go on.
    Stop(String),
}

/// Gives the folder of a git dependency (name, address, what is asked):
/// from the lock file, or by fetching it.
pub type Fetch<'a> = dyn FnMut(&str, &str, &Ask) -> Result<Entry, Lack> + 'a;

const RUN_FETCH: &str = "run `veree fetch`";

/// The manifests reachable from `dir/veree.toml`; none when there is no
/// such file. Git dependencies are where `veree.lock` says.
pub fn read_packages(dir: &Path) -> Packages {
    let text = std::fs::read_to_string(dir.join("veree.lock")).unwrap_or_default();
    let lock = lock::parse(&text);
    let mut from_lock = |name: &str, url: &str, ask: &Ask| {
        let lock = lock.as_ref().map_err(|line| {
            let msg = format!("veree.lock is not valid (line {line})");
            let hint = "restore it from version control, or delete it and run `veree fetch`";
            Lack::Error(codes::BAD_LOCK, msg, hint.to_string())
        })?;
        let Some(e) = lock::find(lock, name, url, &ask.text()) else {
            let msg = format!("veree.lock has no commit for dependency `{name}`");
            return Err(Lack::Error(codes::NOT_FETCHED, msg, RUN_FETCH.to_string()));
        };
        if !dir.join(e.folder()).join("veree.toml").is_file() {
            let msg = format!(
                "dependency `{name}` is not fetched: there is no {}/veree.toml",
                e.folder()
            );
            return Err(Lack::Error(codes::NOT_FETCHED, msg, RUN_FETCH.to_string()));
        }
        Ok(e.clone())
    };
    match walk(dir, &mut from_lock) {
        Ok(p) => p,
        Err(_) => unreachable!("reading the lock file never stops the walk"),
    }
}

/// Read the manifests from `dir/veree.toml` on, asking `fetch` for the
/// folders of git dependencies.
pub fn walk(dir: &Path, fetch: &mut Fetch) -> Result<Packages, String> {
    let mut p = Packages::default();
    let Ok(text) = std::fs::read_to_string(dir.join("veree.toml")) else {
        return Ok(p);
    };
    p.add(None, PathBuf::new(), text, None);
    let mut i = 0;
    while i < p.list.len() {
        let deps = match &p.list[i].manifest {
            Some(m) => m.deps.clone(),
            None => Vec::new(),
        };
        for dep in deps {
            p.dependency(dir, i, &dep, fetch)?;
        }
        i += 1;
    }
    Ok(p)
}

impl Packages {
    pub(crate) fn wrong(
        &mut self,
        pkg: usize,
        at: &Range<usize>,
        code: Code,
        message: String,
        hint: &str,
    ) {
        self.errors.push(Wrong {
            pkg,
            at: at.clone(),
            code,
            message,
            hint: (!hint.is_empty()).then(|| hint.to_string()),
        });
    }

    /// Where dependency `dep` of package `i` is, and its pin.
    fn folder(
        &mut self,
        i: usize,
        dep: &Dep,
        fetch: &mut Fetch,
    ) -> Result<Option<(PathBuf, Option<Pin>)>, String> {
        let name = &dep.name;
        let parent = self.list[i].git.clone();
        match &dep.source {
            Source::Path(path) => {
                let sub = normal(&self.list[i].dir.join(path));
                if let Some(pin) = &parent {
                    let inside = !Path::new(path).is_absolute() && sub.starts_with(&pin.root);
                    if !inside {
                        let msg = format!(
                            "dependency `{name}` of a fetched package leaves its folder: {path}"
                        );
                        self.wrong(i, &dep.span, codes::PACKAGE_LEAVES, msg, "");
                        return Ok(None);
                    }
                }
                Ok(Some((sub, parent)))
            }
            Source::Git { url, ask } => {
                let remote = parent
                    .as_ref()
                    .is_some_and(|p| !p.url.starts_with("file://"));
                if remote && url.starts_with("file://") {
                    let msg = format!(
                        "dependency `{name}`: a package from the network may not use a repository on this computer"
                    );
                    self.wrong(i, &dep.span, codes::PACKAGE_LEAVES, msg, "");
                    return Ok(None);
                }
                match fetch(name, url, ask) {
                    Ok(e) => {
                        let root = PathBuf::from(e.folder());
                        let pin = Pin {
                            url: url.clone(),
                            commit: e.commit,
                            root: root.clone(),
                            by: self.list[i].own_name(),
                            ask: ask.text(),
                        };
                        Ok(Some((root, Some(pin))))
                    }
                    Err(Lack::Error(code, msg, hint)) => {
                        self.wrong(i, &dep.span, code, msg, &hint);
                        Ok(None)
                    }
                    Err(Lack::Stop(msg)) => Err(msg),
                }
            }
        }
    }

    fn dependency(
        &mut self,
        dir: &Path,
        i: usize,
        dep: &Dep,
        fetch: &mut Fetch,
    ) -> Result<(), String> {
        let Some((sub, pin)) = self.folder(i, dep, fetch)? else {
            return Ok(());
        };
        let name = &dep.name;
        if let Some(known) = self.list.iter().find(|k| k.name.as_deref() == Some(name)) {
            match (&known.git, &pin) {
                (Some(a), Some(b)) if a.url == b.url && a.commit != b.commit => {
                    let msg = format!(
                        "two packages need different commits of `{name}` from {}: `{}` asks for {} ({}), `{}` asks for {} ({})",
                        a.url,
                        a.by,
                        a.ask,
                        &a.commit[..12],
                        b.by,
                        b.ask,
                        &b.commit[..12],
                    );
                    self.wrong(i, &dep.span, codes::COMMIT_CONFLICT, msg, "");
                }
                _ => {
                    let other = known.git.as_ref().map(|g| &g.url);
                    if known.dir != sub || other != pin.as_ref().map(|g| &g.url) {
                        let msg = format!(
                            "two dependencies are called `{name}`: {} and {}",
                            place(&known.dir, &known.git),
                            place(&sub, &pin)
                        );
                        self.wrong(i, &dep.span, codes::BAD_MANIFEST, msg, "");
                    }
                }
            }
            return Ok(());
        }
        // What messages call the place: the address, or the written path.
        let shown = match &dep.source {
            Source::Path(path) => path.clone(),
            Source::Git { url, .. } => url.clone(),
        };
        match std::fs::read_to_string(dir.join(&sub).join("veree.toml")) {
            Ok(text) => {
                let j = self.add(Some(name.clone()), sub, text, pin);
                let own = self.list[j].manifest.as_ref().map(|m| m.name.clone());
                if own.as_ref().is_some_and(|own| own != name) {
                    let msg = format!(
                        "the package in {shown} is called `{}`, not `{name}`",
                        own.unwrap_or_default()
                    );
                    self.wrong(i, &dep.span, codes::BAD_MANIFEST, msg, "");
                }
            }
            Err(_) => {
                let msg = format!("dependency `{name}` has no veree.toml in {shown}");
                self.wrong(i, &dep.span, codes::BAD_MANIFEST, msg, "");
            }
        }
        Ok(())
    }
}

/// A package's place in messages.
fn place(dir: &Path, pin: &Option<Pin>) -> String {
    match pin {
        Some(pin) => pin.url.clone(),
        None => slashed(dir),
    }
}
