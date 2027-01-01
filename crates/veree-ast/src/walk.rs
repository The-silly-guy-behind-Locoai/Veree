//! Walking the typed AST.

use crate::tast::*;

/// The direct sub-expressions of `id`, in evaluation order.
pub fn children(prog: &TProgram, id: TExprId) -> Vec<TExprId> {
    let contract = |c: &TContract| c.cond;
    match &prog.expr(id).kind {
        TExprKind::Int(_)
        | TExprKind::Float(_)
        | TExprKind::Bool(_)
        | TExprKind::Str(_)
        | TExprKind::Unit
        | TExprKind::ReadLine
        | TExprKind::Now
        | TExprKind::TableKey
        | TExprKind::Steps
        | TExprKind::Todo
        | TExprKind::Local(_)
        | TExprKind::Break
        | TExprKind::Continue
        | TExprKind::Closure(Closure::Named(_))
        | TExprKind::Extern(_)
        | TExprKind::Error => vec![],
        TExprKind::Closure(Closure::Lambda { captures, .. }) => captures.clone(),
        TExprKind::Closure(Closure::Call(callee, args)) => std::iter::once(*callee)
            .chain(args.iter().copied())
            .collect(),
        TExprKind::Interp(parts) => parts
            .iter()
            .filter_map(|p| match p {
                TInterp::Value(v) => Some(*v),
                TInterp::Text(_) => None,
            })
            .collect(),
        TExprKind::Call(_, args)
        | TExprKind::Array(args)
        | TExprKind::Block(args)
        | TExprKind::System(_, args) => args.clone(),
        TExprKind::Struct(fields) | TExprKind::Variant(_, fields) => fields.clone(),
        TExprKind::Chain(items, _) => items.clone(),
        TExprKind::Print(a)
        | TExprKind::Neg(a)
        | TExprKind::Not(a)
        | TExprKind::Len(a)
        | TExprKind::Pop(a)
        | TExprKind::Is(a, _)
        | TExprKind::Field(a, _)
        | TExprKind::Wrap(a)
        | TExprKind::Refine(a)
        | TExprKind::Clone(a)
        | TExprKind::Unwrap(a)
        | TExprKind::Convert(a)
        | TExprKind::TryInto(a)
        | TExprKind::Let(_, a)
        | TExprKind::Scope(a)
        | TExprKind::Spawn(a)
        | TExprKind::Text(_, a) => vec![*a],
        TExprKind::Task(_, args) => args.clone(),
        TExprKind::Arith(_, a, b)
        | TExprKind::Compare(_, a, b)
        | TExprKind::CtEq(a, b)
        | TExprKind::And(a, b)
        | TExprKind::Or(a, b)
        | TExprKind::Index(a, b)
        | TExprKind::Push(a, b)
        | TExprKind::Random(a, b)
        | TExprKind::Byte(a, b)
        | TExprKind::Join(a, b)
        | TExprKind::Implies(a, b)
        | TExprKind::Assign(a, _, b) => vec![*a, *b],
        TExprKind::Near(a, b, c) | TExprKind::Hash(a, b, c) => vec![*a, *b, *c],
        TExprKind::Bits(_, a, b) => [*a].into_iter().chain(*b).collect(),
        TExprKind::Slice(a, lo, hi) => {
            let mut v = vec![*a];
            v.extend(lo.iter().chain(hi.iter()).copied());
            v
        }
        TExprKind::If(branches, otherwise) => {
            let mut v = Vec::new();
            for (c, b) in branches {
                v.push(*c);
                v.push(*b);
            }
            v.extend(otherwise.iter().copied());
            v
        }
        TExprKind::Match(s, arms) => {
            let mut v = vec![*s];
            v.extend(arms.iter().map(|a| a.body));
            v
        }
        TExprKind::Loop {
            kind,
            invariants,
            decreases,
            body,
        } => {
            let mut v = match kind {
                TLoop::Forever => vec![],
                TLoop::While(c) => vec![*c],
                TLoop::Each { array, .. } => vec![*array],
                TLoop::Range { lo, hi, .. } => vec![*lo, *hi],
            };
            v.extend(invariants.iter().map(contract));
            v.extend(decreases.iter().map(contract));
            v.push(*body);
            v
        }
        TExprKind::Return(v) => v.iter().copied().collect(),
        TExprKind::Assert(c) => vec![c.cond],
        TExprKind::Quantified { lo, hi, body, .. } => vec![*lo, *hi, *body],
        // The body is inside `lowered`.
        TExprKind::Unsafe { lowered, .. } => vec![*lowered],
    }
}
