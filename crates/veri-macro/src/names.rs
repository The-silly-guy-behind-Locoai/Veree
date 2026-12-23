//! The names a macro body declares, which each expansion renames.

use veri_ast::*;

/// The names a macro body declares: `let` and `var`, loop variables,
/// quantified variables and the locals of `match` arms.
pub(crate) fn declared(ast: &Ast, body: &MacroBody, out: &mut Vec<String>) {
    match body {
        MacroBody::Expr(e) => expr_names(ast, *e, out),
        MacroBody::Block(b) | MacroBody::Code(FnDecl { body: b, .. }) => block_names(ast, *b, out),
    }
}

fn block_names(ast: &Ast, b: BlockId, out: &mut Vec<String>) {
    for s in &ast.block(b).stmts {
        match &s.kind {
            StmtKind::Let { name, value, .. } => {
                out.push(name.text.clone());
                expr_names(ast, *value, out);
            }
            StmtKind::Assign { target, value, .. } => {
                expr_names(ast, *target, out);
                expr_names(ast, *value, out);
            }
            StmtKind::Expr(e) | StmtKind::Assert(e) | StmtKind::Contract(_, e) => {
                expr_names(ast, *e, out)
            }
            StmtKind::Return(Some(e)) => expr_names(ast, *e, out),
            StmtKind::Examples(b) | StmtKind::Scope(b) | StmtKind::Spawn(b) => {
                block_names(ast, *b, out)
            }
            _ => {}
        }
    }
}

fn expr_names(ast: &Ast, e: ExprId, out: &mut Vec<String>) {
    match &ast.expr(e).kind {
        ExprKind::For { kind, body } => {
            match kind {
                ForKind::Each { var, .. } | ForKind::Range { var, .. } => {
                    out.push(var.text.clone())
                }
                _ => {}
            }
            block_names(ast, *body, out);
        }
        ExprKind::Quantified { var, body, .. } => {
            out.push(var.text.clone());
            expr_names(ast, *body, out);
        }
        ExprKind::Lambda { params, body, .. } => {
            out.extend(params.iter().map(|p| p.name.text.clone()));
            expr_names(ast, *body, out);
        }
        ExprKind::If {
            branches,
            else_block,
        } => {
            for (_, b) in branches {
                block_names(ast, *b, out);
            }
            if let Some(b) = else_block {
                block_names(ast, *b, out);
            }
        }
        ExprKind::Match { arms, .. } => {
            for m in arms {
                if let Member::Item { item, .. } = m {
                    if let Pattern::Variant {
                        bindings: Some(bs), ..
                    } = &item.pattern
                    {
                        for b in bs {
                            out.push(b.rename.as_ref().unwrap_or(&b.field).text.clone());
                        }
                    }
                    block_names(ast, item.body, out);
                }
            }
        }
        ExprKind::Unsafe(b) => block_names(ast, *b, out),
        _ => {}
    }
}
