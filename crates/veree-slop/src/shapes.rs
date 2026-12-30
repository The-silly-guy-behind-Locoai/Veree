//! Rules on the shape of functions: a body copied from another function,
//! and a private function that only passes its arguments on and is
//! called once.

use std::collections::BTreeMap;
use veree_ast::*;
use veree_diagnostics::{Diagnostic, codes};

/// The fewest lines a body must have for a copy of it to be reported.
const MIN_LINES: usize = 3;

/// Top-level functions and methods with their full names.
fn decls(ast: &Ast) -> Vec<(String, &FnDecl, bool)> {
    let mut out = Vec::new();
    for item in &ast.items {
        match &item.kind {
            ItemKind::Fn(d) => out.push((d.name.text.clone(), d, item.public)),
            ItemKind::Impl { target, fns, .. } => {
                for m in fns {
                    if let Member::Item { item: d, .. } = m {
                        out.push((format!("{}.{}", target.text, d.name.text), d, d.public));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// A function whose body is the same text as an earlier one's, comments
/// and indentation left out.
pub fn duplicates(ast: &Ast, src: &str, base: u32, out: &mut Vec<Diagnostic>) {
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for (name, d, _) in decls(ast) {
        let span = ast.block(d.body).span;
        let text = &src[(span.start - base) as usize..(span.end - base) as usize];
        let lines: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect();
        if lines.len() < MIN_LINES {
            continue;
        }
        let key = lines.join("\n");
        match seen.get(&key) {
            Some(first) => out.push(
                Diagnostic::new(
                    codes::DUPLICATE_BODY,
                    d.name.span,
                    format!("`{name}` has the same body as `{first}`"),
                )
                .with_hint(format!(
                    "keep one of them and call it; if only the types differ, make `{first}` generic"
                )),
            ),
            None => {
                seen.insert(key, name);
            }
        }
    }
}

/// A private function whose body only calls another function with its
/// own parameters, in order, and which is called from one place.
pub fn wrappers(ast: &Ast, calls: &BTreeMap<String, usize>, out: &mut Vec<Diagnostic>) {
    for item in &ast.items {
        let ItemKind::Fn(d) = &item.kind else {
            continue;
        };
        if item.public || d.name.text == "main" || calls.get(&d.name.text) != Some(&1) {
            continue;
        }
        let stmts: Vec<&Stmt> = ast
            .block(d.body)
            .stmts
            .iter()
            .filter(|s| !matches!(s.kind, StmtKind::Comment(_)))
            .collect();
        let [only] = stmts.as_slice() else {
            continue;
        };
        let StmtKind::Expr(e) = &only.kind else {
            continue;
        };
        let ExprKind::Call { callee, args } = &ast.expr(*e).kind else {
            continue;
        };
        let passes = args.len() == d.params.len()
            && callee.text != d.name.text
            && args.iter().zip(&d.params).all(|(a, p)| {
                a.name.is_none() && names(ast, a.value).is_some_and(|n| n == p.name.text)
            });
        if passes {
            out.push(
                Diagnostic::new(
                    codes::ONE_USE_WRAPPER,
                    d.name.span,
                    format!(
                        "`{}` only passes its arguments to `{}`, and is called once",
                        d.name.text, callee.text
                    ),
                )
                .with_hint(format!(
                    "call `{}` where `{}` is called, and remove `{}`",
                    callee.text, d.name.text, d.name.text
                )),
            );
        }
    }
}

/// The name `e` is, or lends: `x`, `&x` or `&mut x`.
fn names(ast: &Ast, e: ExprId) -> Option<&str> {
    match &ast.expr(e).kind {
        ExprKind::Name(n) => Some(n),
        ExprKind::Borrow { inner, .. } => names(ast, *inner),
        _ => None,
    }
}
