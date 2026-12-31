//! Packages: the program's `veree.toml` and those of its dependencies, read
//! before any module. They decide where a module path leads (`log.fmt` is
//! `fmt.vr` in the folder of dependency `log`), which packages each
//! package may use (its own dependencies only), and, after checking,
//! whether each dependency keeps to the effects its user allowed.
//!
//! A git dependency is a folder under `.veree/packages/` that `veree
//! fetch` filled; which one, the lock file says. Nothing here runs git.

use crate::load::Program;
use crate::lock::{self, Entry};
use crate::manifest::{self, Ask, Dep, Manifest, Source};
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

impl Package {
    fn manifest_name(&self) -> String {
        slashed(&self.dir.join("veree.toml"))
    }

    fn own_name(&self) -> String {
        self.name
            .clone()
            .or_else(|| self.manifest.as_ref().map(|m| m.name.clone()))
            .unwrap_or_default()
    }
}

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
    fn wrong(&mut self, pkg: usize, at: &Range<usize>, code: Code, message: String, hint: &str) {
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

impl Packages {
    fn add(&mut self, name: Option<String>, dir: PathBuf, text: String, git: Option<Pin>) -> usize {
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
    for f in &prog.fns {
        let file = (0..modules)
            .rev()
            .find(|&i| program.sources.files[i].base <= f.span.start)
            .unwrap_or(0);
        if let Some(p) = &program.packages[file] {
            used.entry(p)
                .or_default()
                .extend(f.effects.iter().map(|e| e.as_str()));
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
fn slashed(p: &Path) -> String {
    let parts: Vec<String> = p
        .components()
        .filter(|c| !matches!(c, std::path::Component::CurDir))
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.join("/")
}

/// `a/b/../c` as `a/c`; leading `..` parts stay.
fn normal(p: &Path) -> PathBuf {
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

/// `veree approve dep effect`: allow `dep` the effect in the manifest at
/// `path`.
pub fn approve(path: &Path, dep: &str, effect: &str) -> crate::Outcome {
    let fail = |msg: String| crate::Outcome {
        stderr: format!("error: {msg}\n"),
        code: crate::EXIT_ERRORS,
        ..crate::Outcome::default()
    };
    if !veree_check::EFFECTS.contains(&effect) {
        let all: Vec<String> = veree_check::EFFECTS
            .iter()
            .map(|e| format!("`{e}`"))
            .collect();
        return fail(format!(
            "`{effect}` is not an effect; the effects are {}",
            all.join(", ")
        ));
    }
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => return fail(format!("cannot read {}: {e}", path.display())),
    };
    let new = match crate::edit::approve(&text, dep, effect) {
        Ok(new) => new,
        Err(msg) => return fail(msg),
    };
    match std::fs::write(path, new) {
        Ok(()) => crate::Outcome::ok(format!(
            "{}: `{dep}` may now use `{effect}`\n",
            path.display()
        )),
        Err(e) => fail(format!("cannot write {}: {e}", path.display())),
    }
}

/// `veree new name`: a folder `name` with a manifest and a main file that
/// checks, runs and passes `veree test`.
pub fn new_package(dir: &Path) -> crate::Outcome {
    let fail = |msg: String| crate::Outcome {
        stderr: format!("error: {msg}\n"),
        code: crate::EXIT_ERRORS,
        ..crate::Outcome::default()
    };
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !veree_parser::is_snake_case(&name) {
        return fail(format!(
            "`{name}` is not a package name: use lower case and `_`, like `my_tool`"
        ));
    }
    if dir.exists() {
        return fail(format!("{} already exists", dir.display()));
    }
    let manifest = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n");
    let main = "\
# Run with `veree run main.vr`, test with `veree test main.vr`.

## The line the program prints; keep the example in step with it.
fn greeting(who: Str) -> Str:
    examples: greeting(\"Veree\") == \"Hello, Veree!\"
    \"Hello, {who}!\"

fn main(): print(greeting(\"world\"))
";
    let written = std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(dir.join("veree.toml"), manifest))
        .and_then(|()| std::fs::write(dir.join("main.vr"), main))
        .and_then(|()| std::fs::write(dir.join(".gitignore"), ".veree/packages/\n"));
    match written {
        Ok(()) => crate::Outcome::ok(format!("created package `{name}` in {}\n", dir.display())),
        Err(e) => fail(format!("cannot create {}: {e}", dir.display())),
    }
}
