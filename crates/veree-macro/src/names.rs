//! The names a macro body declares, which each expansion renames.

use veree_ast::parts::{Part, block_parts, expr_parts};
use veree_ast::*;

/// The names a macro body declares, however deep: `let` and `var`, loop
/// variables, quantified variables, the parameters of lambdas and the
/// locals of `match` arms.
pub(crate) fn declared(ast: &Ast, body: &MacroBody, out: &mut Vec<String>) {
    let mut todo = vec![match body {
        MacroBody::Expr(e) => Part::Expr(*e),
        MacroBody::Block(b) | MacroBody::Code(FnDecl { body: b, .. }) => Part::Block(*b),
    }];
    while let Some(part) = todo.pop() {
        match part {
            Part::Block(b) => {
                for s in &ast.block(b).stmts {
                    if let StmtKind::Let { name, .. } = &s.kind {
                        out.push(name.text.clone());
                    }
                }
                todo.extend(block_parts(ast, b));
            }
            Part::Expr(e) => {
                expr_names(&ast.expr(e).kind, out);
                todo.extend(expr_parts(ast, e));
            }
        }
    }
}

/// The names expression `e` itself declares for its parts.
fn expr_names(e: &ExprKind, out: &mut Vec<String>) {
    match e {
        ExprKind::For {
            kind: ForKind::Each { var, .. } | ForKind::Range { var, .. },
            ..
        }
        | ExprKind::Quantified { var, .. } => out.push(var.text.clone()),
        ExprKind::Lambda { params, .. } => {
            out.extend(params.iter().map(|p| p.name.text.clone()));
        }
        ExprKind::Match { arms, .. } => {
            for m in arms {
                if let Member::Item { item, .. } = m
                    && let Pattern::Variant {
                        bindings: Some(bs), ..
                    } = &item.pattern
                {
                    let local = |b: &Binding| b.rename.as_ref().unwrap_or(&b.field).text.clone();
                    out.extend(bs.iter().map(local));
                }
            }
        }
        _ => {}
    }
}
