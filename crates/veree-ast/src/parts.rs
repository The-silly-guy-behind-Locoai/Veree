//! The direct parts of a parsed expression or statement: the
//! expressions and blocks under it, in source order. For passes that
//! look for one kind of node anywhere in the tree.

use crate::*;

/// A part of an expression or statement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Expr(ExprId),
    Block(BlockId),
}

/// The parts directly under expression `id`.
pub fn expr_parts(ast: &Ast, id: ExprId) -> Vec<Part> {
    use Part::{Block, Expr};
    match &ast.expr(id).kind {
        ExprKind::Int(_)
        | ExprKind::Float(..)
        | ExprKind::Bool(_)
        | ExprKind::Unit
        | ExprKind::Name(_) => vec![],
        ExprKind::Str(pieces) => pieces
            .iter()
            .filter_map(|p| match p {
                StrPiece::Expr(e) => Some(Expr(*e)),
                StrPiece::Text(_) => None,
            })
            .collect(),
        ExprKind::Unary(_, e)
        | ExprKind::Borrow { inner: e, .. }
        | ExprKind::Measure { arg: e, .. }
        | ExprKind::Field(e, _)
        | ExprKind::Is(e, _)
        | ExprKind::Lambda { body: e, .. }
        | ExprKind::Splice(e) => vec![Expr(*e)],
        ExprKind::Binary(_, l, r) | ExprKind::Index(l, r) => vec![Expr(*l), Expr(*r)],
        ExprKind::Chain(first, rest) => std::iter::once(*first)
            .chain(rest.iter().map(|(_, e)| *e))
            .map(Expr)
            .collect(),
        ExprKind::Call { args, .. } => args.iter().map(|a| Expr(a.value)).collect(),
        ExprKind::MacroCall { args, .. } | ExprKind::Array(args) => {
            args.iter().map(|a| Expr(*a)).collect()
        }
        ExprKind::MethodCall { recv, args, .. } => std::iter::once(*recv)
            .chain(args.iter().copied())
            .map(Expr)
            .collect(),
        ExprKind::Slice(base, lo, hi) => std::iter::once(*base)
            .chain(lo.iter().copied())
            .chain(hi.iter().copied())
            .map(Expr)
            .collect(),
        ExprKind::If {
            branches,
            else_block,
        } => {
            let mut out = Vec::new();
            for (c, b) in branches {
                out.push(Expr(*c));
                out.push(Block(*b));
            }
            out.extend(else_block.map(Block));
            out
        }
        ExprKind::Match {
            scrutinee, arms, ..
        } => std::iter::once(Expr(*scrutinee))
            .chain(arms.iter().filter_map(|m| match m {
                Member::Item { item, .. } => Some(Block(item.body)),
                Member::Comment { .. } => None,
            }))
            .collect(),
        ExprKind::For { kind, body } => {
            let mut out = match kind {
                ForKind::Forever => vec![],
                ForKind::While(c) => vec![Expr(*c)],
                ForKind::Each { iter, .. } => vec![Expr(*iter)],
                ForKind::Range { lo, hi, .. } => vec![Expr(*lo), Expr(*hi)],
            };
            out.push(Block(*body));
            out
        }
        ExprKind::Unsafe(b) | ExprKind::Quote(b) => vec![Block(*b)],
        ExprKind::Quantified { lo, hi, body, .. } => vec![Expr(*lo), Expr(*hi), Expr(*body)],
    }
}

/// The parts directly under a statement.
pub fn stmt_parts(stmt: &Stmt) -> Vec<Part> {
    use Part::{Block, Expr};
    match &stmt.kind {
        StmtKind::Let { value, .. } => vec![Expr(*value)],
        StmtKind::Assign { target, value, .. } => vec![Expr(*target), Expr(*value)],
        StmtKind::Expr(e) | StmtKind::Assert(e) | StmtKind::Contract(_, e) => vec![Expr(*e)],
        StmtKind::Return(e) => e.iter().map(|e| Expr(*e)).collect(),
        StmtKind::Examples(b) | StmtKind::Scope(b) | StmtKind::Spawn(b) => vec![Block(*b)],
        StmtKind::Break | StmtKind::Continue | StmtKind::Comment(_) => vec![],
    }
}

/// The parts of every statement of a block.
pub fn block_parts(ast: &Ast, id: BlockId) -> Vec<Part> {
    ast.block(id).stmts.iter().flat_map(stmt_parts).collect()
}

/// The expressions `{x}` of a `quote:` block splices in, outermost
/// first; splices of a `quote:` inside it belong to that one.
pub fn splices(ast: &Ast, body: BlockId) -> Vec<ExprId> {
    let mut out = Vec::new();
    let mut todo: Vec<Part> = block_parts(ast, body);
    todo.reverse();
    while let Some(p) = todo.pop() {
        let parts = match p {
            Part::Block(b) => block_parts(ast, b),
            Part::Expr(e) => match &ast.expr(e).kind {
                ExprKind::Splice(inner) => {
                    out.push(*inner);
                    continue;
                }
                ExprKind::Quote(_) => continue,
                _ => expr_parts(ast, e),
            },
        };
        todo.extend(parts.into_iter().rev());
    }
    out
}
