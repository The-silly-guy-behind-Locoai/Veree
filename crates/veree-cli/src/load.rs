//! Loading a program's files: the file given on the command line, then
//! every module its `use` lines name, directly or not.
//!
//! `use a.b` names the file `a/b.vr` in the directory of the file given on
//! the command line, which must start with `module a.b`. When `a` is a
//! dependency in `veree.toml` (see packages.rs), the file is `b.vr` in that
//! dependency's folder instead. Each file gets its own range of offsets
//! (see [`Sources`]), so a span names its file; manifests come last.
//! Modules under `std` come from the standard library built into the
//! compiler (crates/veree-std), as files named `std/NAME.vr`.

use crate::packages::Packages;
use crate::walk::read_packages;
use veree_ast::{Ast, ItemKind};
use veree_diagnostics::{Diagnostic, SourceFile, Sources, Span, codes};

/// A program's files with their syntax trees, in load order (the file
/// given on the command line first).
pub struct Program {
    pub sources: Sources,
    /// Each file's tree as written: what `veree fmt` prints.
    pub asts: Vec<Ast>,
    /// Each file's tree with its macro calls expanded: what is checked.
    pub expanded: Vec<Ast>,
    /// Each file's module path (empty for the first file).
    pub names: Vec<String>,
    /// Each file's `use` lines: alias and index of the module.
    pub uses: Vec<Vec<(String, usize)>>,
    /// Each file's package: `None` for the program's own.
    pub packages: Vec<Option<String>>,
    /// The manifests, read before the modules.
    pub manifests: Packages,
}

impl Program {
    /// The files as the checker takes them.
    pub fn modules(&self) -> Vec<veree_check::Module<'_>> {
        (0..self.asts.len())
            .map(|i| veree_check::Module {
                name: self.names[i].clone(),
                ast: &self.expanded[i],
                src: &self.sources.files[i].text,
                base: self.sources.files[i].base,
                uses: self.uses[i].clone(),
            })
            .collect()
    }
}

/// Parse `root` and every module it uses. On failure, returns the files
/// read so far (to render the errors) and every error found.
pub fn load(root: &SourceFile) -> Result<Program, (Sources, Vec<Diagnostic>)> {
    match load_unexpanded(root)? {
        (program, errors) if errors.is_empty() => Ok(program),
        (program, errors) => Err((program.sources, errors)),
    }
}

/// Like [`load`], but a program whose macros do not expand is returned
/// with the errors of its macros (and `expanded` empty).
pub fn load_unexpanded(
    root: &SourceFile,
) -> Result<(Program, Vec<Diagnostic>), (Sources, Vec<Diagnostic>)> {
    let parsed = veree_parser::parse_at(&root.text, 0);
    let mut dir = root
        .path
        .as_ref()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_default();
    // A module given as the main file (to test or check it alone) finds
    // the modules it uses from the folder its own path starts in.
    let mut main_path = None;
    if let Ok(ast) = &parsed {
        if module_depth(ast) > 1 {
            // `code.vr` given inside its own folder has the folder "".
            let here = if dir.as_os_str().is_empty() { "." } else { "" };
            dir = std::fs::canonicalize(dir.join(here)).unwrap_or(dir);
        }
        for _ in 1..module_depth(ast) {
            dir = dir.parent().map(|d| d.to_path_buf()).unwrap_or_default();
        }
        main_path = ast.items.iter().find_map(|item| match &item.kind {
            ItemKind::Module { path, .. } => Some(path.text.clone()),
            _ => None,
        });
    }
    let manifests = read_packages(&dir);
    let mut l = Loader {
        dir,
        program: Program {
            sources: Sources::one(root.clone().with_base(0)),
            asts: Vec::new(),
            expanded: Vec::new(),
            names: vec![String::new()],
            uses: vec![Vec::new()],
            packages: vec![None],
            manifests,
        },
        diags: Vec::new(),
        stack: Vec::new(),
        files: Vec::new(),
        main_path,
    };
    match parsed {
        Ok(ast) => l.program.asts.push(ast),
        Err(d) => return Err((l.program.sources, d)),
    }
    if l.program.manifests.errors.is_empty() {
        l.uses_of(0);
    }
    let manifest_errors = l.program.manifests.add_files(&mut l.program.sources);
    l.diags.extend(manifest_errors);
    if !l.diags.is_empty() {
        return Err((l.program.sources, l.diags));
    }
    match veree_macro::expand(
        &l.program.asts,
        &l.program.uses,
        &l.program.names,
        &l.program.sources,
    ) {
        Ok(expanded) => {
            l.program.expanded = expanded;
            Ok((l.program, Vec::new()))
        }
        Err(d) => Ok((l.program, d)),
    }
}

/// How many names the file's `module` line has (`a.b`: 2), or 0.
fn module_depth(ast: &veree_ast::Ast) -> usize {
    ast.items
        .iter()
        .find_map(|item| match &item.kind {
            ItemKind::Module { path, .. } => Some(path.text.split('.').count()),
            _ => None,
        })
        .unwrap_or(0)
}

struct Loader {
    dir: std::path::PathBuf,
    program: Program,
    diags: Vec<Diagnostic>,
    /// Module paths being loaded, to find cycles.
    stack: Vec<String>,
    /// The files being loaded, innermost last.
    files: Vec<usize>,
    /// The `module` line of the main file, if it has one: a module of the
    /// program that uses this path means the main file.
    main_path: Option<String>,
}

impl Loader {
    /// Load the modules that file `i` uses, and record its aliases.
    fn uses_of(&mut self, i: usize) {
        let uses: Vec<(String, Span)> = self.program.asts[i]
            .items
            .iter()
            .filter_map(|item| match &item.kind {
                ItemKind::Use { path, .. } => Some((path.text.clone(), path.span)),
                _ => None,
            })
            .collect();
        self.stack.push(self.program.names[i].clone());
        self.files.push(i);
        for (path, span) in uses {
            let alias = path.rsplit('.').next().unwrap_or(&path).to_string();
            if self.program.uses[i].iter().any(|(a, _)| *a == alias) {
                let msg = format!("a module called `{alias}` is already used");
                self.error(
                    codes::DUPLICATE,
                    span,
                    msg,
                    "use each module once; two modules used by one file need different last names",
                );
                continue;
            }
            if let Some(m) = self.module(&path, span) {
                self.program.uses[i].push((alias, m));
            }
        }
        self.stack.pop();
        self.files.pop();
    }

    /// The file whose `use` lines are being loaded.
    fn current(&self) -> usize {
        *self.files.last().expect("a file is being loaded")
    }

    /// The index of module `path`, loading it on first use. Modules of one
    /// package may use each other in a cycle; packages may not.
    fn module(&mut self, path: &str, span: Span) -> Option<usize> {
        let own = self.program.packages[self.current()].is_none();
        if own && self.main_path.as_deref() == Some(path) {
            return Some(0);
        }
        if let Some(pos) = self.stack.iter().position(|p| p == path) {
            let m = self.files[pos];
            if self.program.packages[m] == self.program.packages[self.current()] {
                return Some(m);
            }
            let mut cycle: Vec<&str> = self.stack[pos..].iter().map(|s| s.as_str()).collect();
            cycle.push(path);
            let msg = format!(
                "modules of different packages use each other in a cycle: {}",
                cycle.join(" -> ")
            );
            self.error(
                codes::BAD_MODULE,
                span,
                msg,
                "packages cannot depend on each other in a cycle; move what both need into a third package",
            );
            return None;
        }
        if let Some(m) = self.program.names.iter().position(|n| n == path) {
            return Some(m);
        }
        let (package, rel, text) = if path == "std" || path.starts_with("std.") {
            let Some(text) = veree_std::source(path) else {
                let msg = format!("the standard library has no module `{path}`");
                let hint = format!("its modules are {}", veree_std::paths().join(", "));
                self.error(codes::BAD_MODULE, span, msg, &hint);
                return None;
            };
            (None, veree_std::file_name(path), text.to_string())
        } else {
            self.read_module(path, span)?
        };
        self.add_module(path, package, rel, text)
    }

    /// Find module `path` in the program's folder or a dependency's, and
    /// read it: its package, file name and text.
    fn read_module(&mut self, path: &str, span: Span) -> Option<(Option<String>, String, String)> {
        let from = self.program.packages[self.current()].clone();
        let (package, rel) = match self.program.manifests.locate(from.as_deref(), path) {
            Ok(found) => found,
            Err((msg, hint)) => {
                self.error(codes::BAD_MODULE, span, msg, &hint);
                return None;
            }
        };
        let text = match std::fs::read_to_string(self.dir.join(&rel)) {
            Ok(text) => text,
            Err(_) => {
                let msg = format!("cannot find module `{path}`: there is no file {rel}");
                let hint = match &package {
                    Some(p) => {
                        format!("a module `{p}.a` lives in `a.vr` in the folder of package `{p}`")
                    }
                    None => {
                        "a module `a.b` lives in `a/b.vr`, next to the program's main file".into()
                    }
                };
                self.error(codes::BAD_MODULE, span, msg, &hint);
                return None;
            }
        };
        Some((package, rel, text))
    }

    /// Add module `path`, read from file `rel`, and load what it uses.
    fn add_module(
        &mut self,
        path: &str,
        package: Option<String>,
        rel: String,
        text: String,
    ) -> Option<usize> {
        let base = self.program.sources.next_base();
        let file = SourceFile::new(rel.clone(), text).with_base(base);
        self.program.sources.files.push(file);
        let m = self.program.names.len();
        self.program.names.push(path.to_string());
        self.program.uses.push(Vec::new());
        self.program.packages.push(package);
        let text = &self.program.sources.files[m].text;
        let ast = match veree_parser::parse_at(text, base) {
            Ok(ast) => ast,
            Err(d) => {
                self.diags.extend(d);
                Ast::default()
            }
        };
        let declared = ast.items.iter().find_map(|item| match &item.kind {
            ItemKind::Comment(_) | ItemKind::Level(_) => None,
            ItemKind::Module { path, .. } => Some(Some(path.text.clone())),
            _ => Some(None),
        });
        self.program.asts.push(ast);
        if declared.flatten().as_deref() != Some(path) {
            let msg = format!("{rel} must start with `module {path}`");
            let hint =
                format!("put `module {path}` on its first line, after `@level` if it has one");
            self.error(
                codes::BAD_MODULE,
                Span::new(base as usize, base as usize),
                msg,
                &hint,
            );
        }
        self.uses_of(m);
        Some(m)
    }

    fn error(&mut self, code: veree_diagnostics::Code, span: Span, msg: String, hint: &str) {
        self.diags
            .push(Diagnostic::new(code, span, msg).with_hint(hint.to_string()));
    }
}
