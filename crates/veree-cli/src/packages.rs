//! Packages: the program's `veree.toml` and those of its dependencies, read
//! before any module. They decide where a module path leads (`log.fmt` is
//! `fmt.vr` in the folder of dependency `log`), which packages each
//! package may use (its own dependencies only), and, after checking,
//! whether each dependency keeps to the effects its user allowed.

use crate::load::Program;
use crate::manifest::{self, Manifest};
use std::collections::BTreeSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use veree_ast::tast::TProgram;
use veree_diagnostics::{Diagnostic, SourceFile, Sources, Span, codes};

/// Every manifest of a program: the program's own first, when it has one.
#[derive(Default)]
pub struct Packages {
    pub list: Vec<Package>,
    /// Errors in manifests: package index, place in its text, message.
    pub errors: Vec<(usize, Range<usize>, String)>,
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
}

impl Package {
    fn manifest_name(&self) -> String {
        slashed(&self.dir.join("veree.toml"))
    }
}

/// The manifests reachable from `dir/veree.toml`; none when there is no
/// such file.
pub fn read_packages(dir: &Path) -> Packages {
    let mut p = Packages::default();
    let Ok(text) = std::fs::read_to_string(dir.join("veree.toml")) else {
        return p;
    };
    p.add(None, PathBuf::new(), text);
    let mut i = 0;
    while i < p.list.len() {
        let deps: Vec<_> = match &p.list[i].manifest {
            Some(m) => m
                .deps
                .iter()
                .map(|d| (d.name.clone(), d.path.clone(), d.span.clone()))
                .collect(),
            None => Vec::new(),
        };
        for (name, path, span) in deps {
            let sub = normal(&p.list[i].dir.join(&path));
            if let Some(known) = p.list.iter().find(|k| k.name.as_deref() == Some(&name)) {
                if known.dir != sub {
                    let msg = format!(
                        "two dependencies are called `{name}`: {} and {}",
                        slashed(&known.dir),
                        slashed(&sub)
                    );
                    p.errors.push((i, span, msg));
                }
                continue;
            }
            match std::fs::read_to_string(dir.join(&sub).join("veree.toml")) {
                Ok(text) => {
                    let j = p.add(Some(name.clone()), sub, text);
                    let own = p.list[j].manifest.as_ref().map(|m| m.name.clone());
                    if own.as_ref().is_some_and(|own| *own != name) {
                        let msg = format!(
                            "the package in {} is called `{}`, not `{name}`",
                            path,
                            own.unwrap_or_default()
                        );
                        p.errors.push((i, span, msg));
                    }
                }
                Err(_) => {
                    let msg = format!("dependency `{name}` has no veree.toml in {path}");
                    p.errors.push((i, span, msg));
                }
            }
        }
        i += 1;
    }
    p
}

impl Packages {
    fn add(&mut self, name: Option<String>, dir: PathBuf, text: String) -> usize {
        let i = self.list.len();
        let manifest = match manifest::parse(&text) {
            Ok(m) => Some(m),
            Err((at, msg)) => {
                self.errors.push((i, at, msg));
                None
            }
        };
        self.list.push(Package {
            name,
            dir,
            text,
            manifest,
            file: None,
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
            .map(|(i, at, msg)| {
                let span = self.span(sources, *i, at);
                Diagnostic::new(codes::BAD_MANIFEST, span, msg.clone())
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
    let new = match manifest::approve(&text, dep, effect) {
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
        .and_then(|()| std::fs::write(dir.join("main.vr"), main));
    match written {
        Ok(()) => crate::Outcome::ok(format!("created package `{name}` in {}\n", dir.display())),
        Err(e) => fail(format!("cannot create {}: {e}", dir.display())),
    }
}
