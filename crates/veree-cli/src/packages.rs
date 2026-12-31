//! Packages: the program's `veree.toml` and those of its dependencies, read
//! before any module. They decide where a module path leads (`log.fmt` is
//! `fmt.vr` in the folder of dependency `log`), which packages each
//! package may use (its own dependencies only), and, after checking,
//! whether each dependency keeps to the effects its user allowed.
//!
//! A git dependency is a folder under `.veree/packages/` that `veree
//! fetch` filled; which one, the lock file says. Nothing here runs git.

use crate::load::Program;
use crate::manifest::{self, Manifest};
use std::collections::BTreeSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use veree_ast::tast::TProgram;
use veree_diagnostics::{Code, Diagnostic, SourceFile, Sources, Span, codes};

/// Every manifest of a program: the program's own first, when it has one.
#[derive(Default)]
pub struct Packages {
    pub list: Vec<Package>,
    pub errors: Vec<Wrong>,
}

/// An error at a place in the manifest of package `pkg`.
pub struct Wrong {
    pub pkg: usize,
    pub at: Range<usize>,
    pub code: Code,
    pub message: String,
    pub hint: Option<String>,
}

pub struct Package {
    /// `None` for the program's own package.
    pub name: Option<String>,
    /// The package's folder, relative to the main file's folder.
    pub dir: PathBuf,
    pub text: String,
    pub manifest: Option<Manifest>,
    /// The manifest's index in the program's files, once added.
    pub file: Option<usize>,
    /// Where it was fetched from, for a git package and its own folders.
    pub git: Option<Pin>,
}

#[derive(Clone)]
pub struct Pin {
    pub url: String,
    pub commit: String,
    /// The fetched folder: its path dependencies must stay inside.
    pub root: PathBuf,
    /// Who asked for it and for what, for messages.
    pub by: String,
    pub ask: String,
}

impl Package {
    pub(crate) fn manifest_name(&self) -> String {
        slashed(&self.dir.join("veree.toml"))
    }

    pub(crate) fn own_name(&self) -> String {
        self.name
            .clone()
            .or_else(|| self.manifest.as_ref().map(|m| m.name.clone()))
            .unwrap_or_default()
    }
}

impl Packages {
    pub(crate) fn add(
        &mut self,
        name: Option<String>,
        dir: PathBuf,
        text: String,
        git: Option<Pin>,
    ) -> usize {
        let i = self.list.len();
        let manifest = match manifest::parse(&text) {
            Ok(m) => Some(m),
            Err((at, msg)) => {
                self.wrong(i, &at, codes::BAD_MANIFEST, msg, "");
                None
            }
        };
        self.list.push(Package {
            name,
            dir,
            text,
            manifest,
            file: None,
            git,
        });
        i
    }

    /// The name in the program's own manifest.
    fn root_name(&self) -> Option<&str> {
        let root = self.package(None)?;
        root.manifest.as_ref().map(|m| m.name.as_str())
    }

    fn package(&self, name: Option<&str>) -> Option<&Package> {
        self.list.iter().find(|p| p.name.as_deref() == name)
    }

    /// Where module `path`, used from a file of package `from`, lives: its
    /// package and its file, relative to the main file's folder. `Err`
    /// holds a message and a hint.
    pub fn locate(
        &self,
        from: Option<&str>,
        path: &str,
    ) -> Result<(Option<String>, String), (String, String)> {
        let (first, rest) = path.split_once('.').unwrap_or((path, ""));
        let deps: Vec<&str> = self
            .package(from)
            .and_then(|p| p.manifest.as_ref())
            .map(|m| m.deps.iter().map(|d| d.name.as_str()).collect())
            .unwrap_or_default();
        // The program's own package is reachable by its name too.
        let me = from.or_else(|| self.root_name());
        let target = if me == Some(first) {
            self.package(from)
        } else if deps.contains(&first) {
            self.package(Some(first))
        } else {
            None
        };
        if let Some(pkg) = target {
            if rest.is_empty() {
                let msg = format!("`{path}` is a package, not a module");
                return Err((msg, format!("use one of its modules: `use {path}.NAME`")));
            }
            let file = pkg.dir.join(format!("{}.vr", rest.replace('.', "/")));
            return Ok((pkg.name.clone(), slashed(&file)));
        }
        let here = match from {
            Some(p) => format!("package `{p}`"),
            None => "this program".to_string(),
        };
        if self.package(Some(first)).is_some() {
            let msg = format!("{here} does not list `{first}` as a dependency");
            return Err((
                msg,
                format!("add `{first}` under `[deps]` in its veree.toml"),
            ));
        }
        if let Some(p) = from {
            let msg = format!("package `{p}` can use only its own modules and its dependencies");
            return Err((
                msg,
                format!("name a module `{p}.NAME`, or add a dependency to its veree.toml"),
            ));
        }
        Ok((None, format!("{}.vr", path.replace('.', "/"))))
    }

    /// Add the manifests to the program's files, after the modules, and
    /// turn their errors into diagnostics.
    pub fn add_files(&mut self, sources: &mut Sources) -> Vec<Diagnostic> {
        for p in &mut self.list {
            let base = sources.next_base();
            sources
                .files
                .push(SourceFile::new(p.manifest_name(), p.text.clone()).with_base(base));
            p.file = Some(sources.files.len() - 1);
        }
        self.errors
            .iter()
            .map(|w| {
                let span = self.span(sources, w.pkg, &w.at);
                let d = Diagnostic::new(w.code, span, w.message.clone());
                match &w.hint {
                    Some(hint) => d.with_hint(hint.clone()),
                    None => d,
                }
            })
            .collect()
    }

    fn span(&self, sources: &Sources, i: usize, at: &Range<usize>) -> Span {
        let base = self.list[i].file.map_or(0, |f| sources.files[f].base) as usize;
        Span::new(base + at.start, base + at.end)
    }
}

/// Each dependency's effects against what its user's manifest allows.
pub fn permissions(program: &Program, prog: &TProgram) -> Vec<Diagnostic> {
    let modules = program.asts.len();
    let mut used: std::collections::BTreeMap<&str, BTreeSet<&str>> = Default::default();
    for (i, f) in prog.fns.iter().enumerate() {
        // Calling C needs the user's yes even when the package says its
        // function is pure: that is only the package's word.
        let external = prog.externs.contains_key(&veree_ast::tast::FnId(i as u32));
        let file = (0..modules)
            .rev()
            .find(|&i| program.sources.files[i].base <= f.span.start)
            .unwrap_or(0);
        if let Some(p) = &program.packages[file] {
            used.entry(p).or_default().extend(
                f.effects
                    .iter()
                    .map(|e| e.as_str())
                    .chain(external.then_some("ffi")),
            );
        }
    }
    let mut out = Vec::new();
    let packages = &program.manifests;
    for (i, pkg) in packages.list.iter().enumerate() {
        let Some(m) = &pkg.manifest else { continue };
        for d in &m.deps {
            for e in used.get(d.name.as_str()).into_iter().flatten() {
                if d.effects.iter().any(|a| a == e) {
                    continue;
                }
                let span = packages.span(&program.sources, i, &d.span);
                let version = packages
                    .package(Some(&d.name))
                    .and_then(|p| p.manifest.as_ref())
                    .map_or(String::new(), |m| format!(" {}", m.version));
                let msg = format!(
                    "package `{}`{version} uses the effect `{e}`, which {} does not allow",
                    d.name,
                    pkg.manifest_name()
                );
                let hint = format!(
                    "if that is expected, run `veree approve {} {e}` in {}",
                    d.name,
                    match slashed(&pkg.dir).as_str() {
                        "" => "this folder".to_string(),
                        dir => dir.to_string(),
                    }
                );
                out.push(Diagnostic::new(codes::EFFECT_NOT_ALLOWED, span, msg).with_hint(hint));
            }
        }
    }
    out
}

/// A path with `/` between its parts, and without `.` parts.
pub(crate) fn slashed(p: &Path) -> String {
    let parts: Vec<String> = p
        .components()
        .filter(|c| !matches!(c, std::path::Component::CurDir))
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let joined = parts.join("/");
    match joined.strip_prefix("//") {
        Some(rest) => format!("/{rest}"),
        None => joined,
    }
}

/// `a/b/../c` as `a/c`; leading `..` parts stay.
pub(crate) fn normal(p: &Path) -> PathBuf {
    let mut out: Vec<std::path::Component> = Vec::new();
    for c in p.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir
                if out
                    .last()
                    .is_some_and(|l| matches!(l, std::path::Component::Normal(_))) =>
            {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out.iter().collect()
}
