//! Anti-slop rules: code that checks but that nobody should ship. Dead
//! code (unused variables, parameters, imports and private functions),
//! stubs (empty bodies) and filler comments (comments that only repeat
//! the next line). Errors at `checked` and `proved`, warnings at `sketch`.
//!
//! The rules read the syntax tree of a file that has already checked, so
//! every name is known to be valid; names resolve by scope (see walk.rs).

mod comments;
mod shapes;
mod views;
mod walk;

use veree_ast::ExternItem;
use veree_ast::*;
use veree_diagnostics::{Diagnostic, Span, codes};
use walk::{Found, Kind, Walk};

pub use views::theme_uses;

/// The findings for one file. `sketch` makes them warnings. `theme_used`
/// holds the theme names other files' styles use (see [`theme_uses`]).
pub fn slop(
    ast: &Ast,
    src: &str,
    base: u32,
    sketch: bool,
    theme_used: &[String],
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let fns = functions(ast);
    for f in &fns {
        unused_locals(&f.found, &mut out);
        for span in &f.found.todos {
            out.push(
                Diagnostic::new(codes::STUB, *span, "`todo()` marks code not written yet")
                    .with_hint("write the code; `todo()` is allowed only at `@level sketch`"),
            );
        }
        if let Some(name) = &f.stub {
            out.push(
                Diagnostic::new(
                    codes::STUB,
                    name.span,
                    format!("`{}` has an empty body", f.name),
                )
                .with_hint("write the body; an empty body is allowed only at `@level sketch`"),
            );
        }
    }
    unused_functions(&fns, &mut out);
    let mut calls = std::collections::BTreeMap::new();
    for f in &fns {
        for (name, n) in &f.found.call_count {
            *calls.entry(name.clone()).or_insert(0) += n;
        }
    }
    shapes::wrappers(ast, &calls, &mut out);
    shapes::duplicates(ast, src, base, &mut out);
    unstated(ast, &mut out);
    views::unused_theme(ast, theme_used, &mut out);
    unused_imports(ast, src, base, &mut out);
    comments::filler(src, base, &mut out);
    out.sort_by_key(|d| d.span.start);
    if sketch {
        out = out.into_iter().map(Diagnostic::as_warning).collect();
    }
    out
}

/// What a function or method is, for the rule on unused functions.
#[derive(PartialEq)]
enum Role {
    /// Reached from outside: `main`, `pub`, an `impl Trait` method, a law
    /// or a refinement predicate.
    Root,
    /// A private top-level function, called as `f(x)`.
    Function,
    /// A private method or associated function, called as `x.f()`.
    Method,
}

struct Func {
    name: String,
    role: Role,
    span: Span,
    found: Found,
    /// The name, when the body is empty.
    stub: Option<Name>,
}

fn functions(ast: &Ast) -> Vec<Func> {
    let mut out = Vec::new();
    for item in &ast.items {
        match &item.kind {
            ItemKind::Fn(decl) => {
                let root = item.public || decl.name.text == "main";
                let role = if root { Role::Root } else { Role::Function };
                out.push(function(ast, decl, decl.name.text.clone(), role, false));
            }
            ItemKind::Impl {
                target,
                trait_name,
                fns,
                ..
            } => {
                for m in fns {
                    let Member::Item { item: decl, .. } = m else {
                        continue;
                    };
                    let name = format!("{}.{}", target.text, decl.name.text);
                    let in_trait = trait_name.is_some();
                    let role = if decl.public || in_trait {
                        Role::Root
                    } else {
                        Role::Method
                    };
                    out.push(function(ast, decl, name, role, in_trait));
                }
            }
            ItemKind::Trait { name, members, .. } => {
                for m in members {
                    if let Member::Item {
                        item: TraitItem::Law { params, body, .. },
                        ..
                    } = m
                    {
                        let mut w = Walk::new(ast);
                        declare_params(&mut w, params);
                        w.block(*body);
                        out.push(root(name, w.found));
                    }
                }
            }
            ItemKind::Test {
                body,
                name_span,
                name,
                params,
            } => {
                let mut w = Walk::new(ast);
                declare_params(&mut w, params);
                w.block(*body);
                let name = Name {
                    text: format!("test {name:?}"),
                    span: *name_span,
                };
                out.push(root(&name, w.found));
            }
            // What a macro's code calls, the program calls where the macro
            // is used. Its own names are not judged.
            ItemKind::Macro(m) => {
                let mut w = Walk::new(ast);
                w.quoted = true;
                match &m.body {
                    MacroBody::Expr(e) => w.expr(*e),
                    MacroBody::Block(b) => w.block(*b),
                    MacroBody::Code(d) => w.block(d.body),
                }
                let found = Found {
                    calls: w.found.calls,
                    methods: w.found.methods,
                    call_count: w.found.call_count,
                    ..Found::default()
                };
                out.push(root(&m.name, found));
            }
            ItemKind::View(v) => {
                let mut w = Walk::new(ast);
                views::view(&mut w, v);
                let found = w.found;
                out.push(Func {
                    name: v.name.text.clone(),
                    role: Role::Root,
                    span: v.name.span,
                    found,
                    stub: None,
                });
            }
            // What the contracts of an extern function call is called.
            ItemKind::Extern {
                library, members, ..
            } => {
                let mut w = Walk::new(ast);
                for m in members {
                    if let Member::Item {
                        item: ExternItem::Fn { decl, .. },
                        ..
                    } = m
                    {
                        w.block(decl.body);
                    }
                }
                let found = Found {
                    calls: w.found.calls,
                    methods: w.found.methods,
                    call_count: w.found.call_count,
                    ..Found::default()
                };
                out.push(root(library, found));
            }
            ItemKind::Distinct {
                name,
                pred: Some(pred),
                ..
            } => {
                let mut w = Walk::new(ast);
                w.expr(*pred);
                out.push(root(name, w.found));
            }
            _ => {}
        }
    }
    out
}

/// A `pub fn` with neither `ensures` nor `examples:` states no purpose.
/// Functions with effects are left alone: their purpose is the effect.
fn unstated(ast: &Ast, out: &mut Vec<Diagnostic>) {
    let mut public: Vec<&FnDecl> = Vec::new();
    for item in &ast.items {
        match &item.kind {
            ItemKind::Fn(d) if item.public => public.push(d),
            ItemKind::Impl {
                fns,
                trait_name: None,
                ..
            } => public.extend(fns.iter().filter_map(|m| match m {
                Member::Item { item: d, .. } if d.public => Some(d),
                _ => None,
            })),
            _ => {}
        }
    }
    for d in public {
        if d.name.text == "main" || !d.effects.is_empty() {
            continue;
        }
        let stated = ast.block(d.body).stmts.iter().any(|s| {
            matches!(
                s.kind,
                StmtKind::Contract(ContractKind::Ensures, _) | StmtKind::Examples(_)
            )
        });
        if !stated {
            out.push(
                Diagnostic::new(
                    codes::NO_SPEC,
                    d.name.span,
                    format!("public function `{}` has no `ensures` and no `examples:`", d.name.text),
                )
                .with_hint("say what it does: add an `ensures` line, or `examples:` with calls and their results"),
            );
        }
    }
}

fn root(name: &Name, found: Found) -> Func {
    Func {
        name: name.text.clone(),
        role: Role::Root,
        span: name.span,
        found,
        stub: None,
    }
}

fn function(ast: &Ast, decl: &FnDecl, name: String, role: Role, in_trait: bool) -> Func {
    let mut w = Walk::new(ast);
    // A trait fixes the parameters of its methods.
    if !in_trait {
        declare_params(&mut w, &decl.params);
    }
    w.block(decl.body);
    let empty = ast.block(decl.body).stmts.iter().all(|s| match &s.kind {
        StmtKind::Comment(_) | StmtKind::Contract(..) => true,
        StmtKind::Expr(e) => matches!(ast.expr(*e).kind, ExprKind::Unit),
        _ => false,
    });
    Func {
        name,
        role,
        span: decl.name.span,
        found: w.found,
        stub: empty.then(|| decl.name.clone()),
    }
}

fn declare_params(w: &mut Walk, params: &[Param]) {
    for p in params.iter().filter(|p| p.name.text != "self") {
        w.declare(&p.name, Kind::Param);
    }
}

fn unused_locals(found: &Found, out: &mut Vec<Diagnostic>) {
    for l in found.locals.iter().filter(|l| !l.read && l.name != "_") {
        let n = &l.name;
        let (message, hint) = match l.kind {
            Kind::Loop => continue,
            Kind::Param if l.written => continue,
            Kind::Param => (
                format!("parameter `{n}` is never used"),
                "remove the parameter, or use it".to_string(),
            ),
            Kind::Let if l.written => (
                format!("`{n}` is assigned but never read"),
                format!("remove `{n}` and its assignments"),
            ),
            Kind::Let => (format!("`{n}` is never used"), format!("remove `{n}`")),
            Kind::Binding => (
                format!("`{n}` is bound but never used"),
                "leave the field out of the pattern".to_string(),
            ),
            Kind::Quantifier => (
                format!("`{n}` is never used in its quantifier"),
                "the condition does not depend on the variable; remove the quantifier".to_string(),
            ),
        };
        out.push(Diagnostic::new(codes::UNUSED, l.span, message).with_hint(hint));
    }
}

/// Private functions and methods that nothing reached from a root calls.
/// Calls are matched by name, so two methods of the same name count as one.
fn unused_functions(fns: &[Func], out: &mut Vec<Diagnostic>) {
    let mut live: Vec<bool> = fns.iter().map(|f| f.role == Role::Root).collect();
    let mut todo: Vec<usize> = (0..fns.len()).filter(|&i| live[i]).collect();
    while let Some(i) = todo.pop() {
        let found = &fns[i].found;
        for (j, g) in fns.iter().enumerate() {
            let called = match g.role {
                Role::Root => false,
                Role::Function => found.calls.contains(&g.name),
                Role::Method => found.methods.contains(method_name(&g.name)),
            };
            if called && !live[j] {
                live[j] = true;
                todo.push(j);
            }
        }
    }
    for (f, _) in fns.iter().zip(&live).filter(|(_, l)| !**l) {
        let what = if f.role == Role::Method {
            "method"
        } else {
            "function"
        };
        out.push(
            Diagnostic::new(
                codes::UNUSED,
                f.span,
                format!("private {what} `{}` is never called", f.name),
            )
            .with_hint("remove it, or call it; a function other files use must be `pub`"),
        );
    }
}

fn method_name(qualified: &str) -> &str {
    qualified.rsplit('.').next().unwrap_or(qualified)
}

/// `use a.b` where `b` appears nowhere else in the file.
fn unused_imports(ast: &Ast, src: &str, base: u32, out: &mut Vec<Diagnostic>) {
    let mut rest = src.to_string();
    let mut uses = Vec::new();
    for item in &ast.items {
        if let ItemKind::Use { path, .. } = &item.kind {
            let local = (item.span.start - base) as usize..(item.span.end - base) as usize;
            rest.replace_range(local.clone(), &" ".repeat(local.len()));
            uses.push(path);
        }
    }
    let used = comments::idents(&rest);
    for path in uses {
        let alias = method_name(&path.text);
        if !used.contains(alias) {
            out.push(
                Diagnostic::new(
                    codes::UNUSED,
                    path.span,
                    format!("nothing from module `{}` is used", path.text),
                )
                .with_hint("remove the `use` line"),
            );
        }
    }
}
