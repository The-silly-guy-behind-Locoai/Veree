//! Code macros: `macro fn name(a: Str) -> Str:` is a function that runs
//! at compile time on the source text of a call's arguments. The text it
//! gives back is parsed (as one expression where a value is wanted, as
//! statements on a line of its own) and put in place of the call. Each
//! parameter and the result may also be a `Syntax` tree instead of text
//! (`macro fn name(a: Syntax) -> Syntax:`); a tree given back is written
//! out as code and parsed the same way. A `macro fn` with other types is
//! a helper the others may call.

use std::collections::HashMap;
use veree_ast::tast::{FnId, TProgram, Ty};
use veree_ast::*;
use veree_diagnostics::{Diagnostic, Sources, Span, codes};

/// How many calls and loop iterations one run of a code macro may take.
pub const STEPS: u64 = 1_000_000;

/// The checked code macros of each module that has any, by module.
pub(crate) type Programs = HashMap<usize, TProgram>;

/// The files of a program, as `expand` takes them.
pub(crate) struct Files<'a> {
    pub asts: &'a [Ast],
    pub uses: &'a [Vec<(String, usize)>],
    pub names: &'a [String],
    pub sources: &'a Sources,
}

/// Check the code macros of every file: each file's code macros make one
/// program of plain functions, so they may call each other, and the
/// functions of the standard library modules the file uses. Returns the
/// programs that checked and the errors of the others.
pub(crate) fn check_all(files: &Files) -> (Programs, Vec<Diagnostic>) {
    let mut programs = HashMap::new();
    let mut diags = Vec::new();
    for (m, ast) in files.asts.iter().enumerate() {
        let mut only = ast.clone();
        only.items = ast
            .items
            .iter()
            .filter_map(|i| match &i.kind {
                ItemKind::Macro(MacroDecl {
                    body: MacroBody::Code(f),
                    ..
                }) => Some(Item {
                    kind: ItemKind::Fn(f.clone()),
                    public: false,
                    ..i.clone()
                }),
                _ => None,
            })
            .collect();
        if only.items.is_empty() {
            continue;
        }
        let library = std_modules(files, m);
        let place = |i: usize| library.iter().position(|&l| l == i).map(|p| p + 1);
        let uses_of = |i: usize| -> Vec<(String, usize)> {
            let all = files.uses.get(i).map_or(&[][..], |u| &u[..]);
            all.iter()
                .filter_map(|(alias, j)| place(*j).map(|p| (alias.clone(), p)))
                .collect()
        };
        let module = |i: usize, name: String, ast| veree_check::Module {
            name,
            ast,
            src: &files.sources.files[i].text,
            base: files.sources.files[i].base,
            uses: uses_of(i),
        };
        let mut modules = vec![module(m, String::new(), &only)];
        for &l in &library {
            modules.push(module(l, files.names[l].clone(), &files.asts[l]));
        }
        match veree_check::check_modules(&modules) {
            Ok(prog) => {
                let file = &files.sources.files[m];
                let failed = examples(&prog, files.sources, file.base, file.end());
                if failed.is_empty() {
                    programs.insert(m, prog);
                }
                diags.extend(failed);
            }
            Err(d) => diags.extend(d),
        }
    }
    (programs, diags)
}

/// The standard library modules file `m` uses, directly or through
/// each other: the code its code macros may call.
fn std_modules(files: &Files, m: usize) -> Vec<usize> {
    let is_std = |i: usize| files.names.get(i).is_some_and(|n| n.starts_with("std."));
    let mut found: Vec<usize> = Vec::new();
    let mut todo = vec![m];
    while let Some(i) = todo.pop() {
        for (_, j) in files.uses.get(i).map_or(&[][..], |u| &u[..]) {
            if is_std(*j) && !found.contains(j) {
                found.push(*j);
                todo.push(*j);
            }
        }
    }
    found.sort();
    found
}

/// Run the `examples:` of the code macros of the file from `start` to
/// `end` (nothing else would): the errors for those that fail.
fn examples(prog: &TProgram, sources: &Sources, start: u32, end: u32) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    for e in &prog.examples {
        let span = prog.func(e.func).span;
        if span.start < start || span.start > end {
            continue;
        }
        let mut sink = std::io::sink();
        let why = match veree_interp::run_nullary(prog, sources, &mut sink, e.func, STEPS) {
            Ok(Some(false)) => "it is false".to_string(),
            Ok(_) => continue,
            Err(veree_interp::Stop::Trap(t)) => t.message,
            Err(veree_interp::Stop::OutOfSteps) => format!("it runs for more than {STEPS} steps"),
            Err(veree_interp::Stop::Exit(code)) => format!("it exits with code {code}"),
        };
        let msg = format!("an example of the code macro `{}` fails: {why}", e.function);
        diags.push(Diagnostic::new(codes::BAD_MACRO, span, msg));
    }
    diags
}

/// A call's argument as a code macro may take it.
pub(crate) struct Arg {
    pub text: String,
    pub tree: syntax::Tree,
}

/// Whether `ty` is code: `Str` (as text) or `Syntax` (as a tree).
fn is_code(prog: &TProgram, ty: &Ty) -> bool {
    match ty {
        Ty::Str => true,
        Ty::Struct(id) => prog.types[id.0 as usize].name() == syntax::SYNTAX_TYPE,
        _ => false,
    }
}

/// Run code macro `name` of a checked program on the arguments and
/// parse what it gives: the parsed file and the block of statements.
pub(crate) fn generate(
    prog: &TProgram,
    sources: &Sources,
    name: &str,
    args: &[Arg],
    span: Span,
) -> Result<(Ast, BlockId), Diagnostic> {
    let fail = |msg: String| Diagnostic::new(codes::BAD_MACRO, span, msg);
    let Some(f) = prog.fns.iter().position(|t| t.name == name) else {
        return Err(fail(format!("the code macro `{name}` was not checked")));
    };
    let t = &prog.fns[f];
    let params: Vec<&Ty> = t
        .params
        .iter()
        .map(|p| &t.locals[p.0 as usize].ty)
        .collect();
    if !params.iter().all(|ty| is_code(prog, ty)) || !is_code(prog, &t.ret) {
        let msg = format!(
            "`{name}!` is called as a macro, so it must take `Str` or `Syntax` arguments and give a `Str` or a `Syntax`"
        );
        return Err(fail(msg).with_hint(
            "its arguments are the call's arguments as source text or as trees, and it gives code",
        ));
    }
    let given: Vec<veree_interp::Code> = params
        .iter()
        .zip(args)
        .map(|(ty, a)| match ty {
            Ty::Str => veree_interp::Code::Text(a.text.clone()),
            _ => veree_interp::Code::Tree(a.tree.clone()),
        })
        .collect();
    let got = veree_interp::run_macro(prog, sources, FnId(f as u32), &given, STEPS);
    let text = match got {
        Ok(veree_interp::Code::Text(text)) => text,
        Ok(veree_interp::Code::Tree(tree)) => match veree_ast::unparse(&tree) {
            Ok(text) => text,
            Err(e) => {
                return Err(fail(format!(
                    "`{name}!` gave a tree that is not code: {}",
                    e.message
                )));
            }
        },
        Err(veree_interp::Stop::Trap(t)) => {
            return Err(fail(format!("`{name}!` stopped: {}", t.message)));
        }
        Err(veree_interp::Stop::OutOfSteps) => {
            return Err(fail(format!("`{name}!` ran for more than {STEPS} steps"))
                .with_hint("a code macro must finish quickly"));
        }
        Err(veree_interp::Stop::Exit(code)) => {
            return Err(fail(format!("`{name}!` exited with code {code}")));
        }
    };
    let mut src = String::from("fn veree_macro():\n");
    for line in text.lines() {
        if !line.is_empty() {
            src.push_str("    ");
        }
        src.push_str(line);
        src.push('\n');
    }
    if text.trim().is_empty() {
        src.push_str("    ()\n");
    }
    // The text on one line, for messages.
    let shown = text.trim().replace('\n', "\\n");
    let parsed = veree_parser::parse(&src).map_err(|d| {
        let first = d.first().map_or(String::new(), |d| d.message.clone());
        fail(format!(
            "`{name}!` gave `{shown}`, which does not parse: {first}"
        ))
    })?;
    let body = match parsed.items.first().map(|i| &i.kind) {
        Some(ItemKind::Fn(f)) if parsed.items.len() == 1 => f.body,
        _ => {
            let msg = format!("`{name}!` gave `{shown}`, which is not code for a body");
            return Err(fail(msg));
        }
    };
    Ok((parsed, body))
}

/// The expression of a generated block that is one expression.
pub(crate) fn single(ast: &Ast, body: BlockId) -> Option<ExprId> {
    match ast.block(body).stmts.as_slice() {
        [s] => match s.kind {
            StmtKind::Expr(e) => Some(e),
            _ => None,
        },
        _ => None,
    }
}
