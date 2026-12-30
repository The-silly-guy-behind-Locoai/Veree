//! Resource contracts. `ensures alloc 0` promises that the function
//! allocates no memory, and neither does anything it calls: checked here,
//! over the typed AST. `steps` in a contract is the work the function has
//! done (loop iterations started and calls made, callees included); it is
//! counted at runtime and proved like any other value by `veree prove`.

use crate::Checker;
use std::collections::BTreeMap;
use veree_ast::ExprKind;
use veree_ast::tast::*;
use veree_ast::walk::children;
use veree_diagnostics::{Span, codes};

impl Checker<'_> {
    /// `ensures alloc 0`.
    pub(crate) fn alloc_contract(
        &mut self,
        e: veree_ast::ExprId,
        span: Span,
        before: Option<Span>,
    ) -> Option<Span> {
        if !matches!(self.ast.expr(e).kind, ExprKind::Int(0)) {
            let msg = "only `ensures alloc 0` is supported: a function allocates nothing, or it is not limited";
            self.error(codes::RESOURCE, self.ast.expr(e).span, msg);
            return before;
        }
        if before.is_some() {
            self.error(codes::RESOURCE, span, "`ensures alloc 0` is written twice");
        }
        Some(span)
    }

    /// `ensures stack <= N`; whether it holds is known only for native
    /// code (veree-codegen-native src/stack.rs).
    pub(crate) fn stack_contract(
        &mut self,
        e: veree_ast::ExprId,
        span: Span,
        before: Option<(i64, Span)>,
    ) -> Option<(i64, Span)> {
        if self.lookup("stack").is_some() {
            let msg = "`ensures stack <= N` is about the memory a call takes, so a variable named `stack` cannot appear there";
            self.error_hint(codes::RESOURCE, span, msg, "rename the variable");
            return before;
        }
        if before.is_some() {
            self.error(codes::RESOURCE, span, "`ensures stack` is written twice");
        }
        match self.ast.expr(e).kind {
            ExprKind::Int(n) => Some((i64::try_from(n).unwrap_or(i64::MAX), span)),
            _ => before,
        }
    }

    /// `steps` in a contract.
    pub(crate) fn steps(&mut self, span: Span) -> TExprId {
        if self.lookup("steps").is_some() {
            let msg = "in a contract, `steps` is the work the function has done, so a variable named `steps` cannot appear there";
            self.error_hint(codes::RESOURCE, span, msg, "rename the variable");
            return self.error_expr(span);
        }
        if self.f.no_steps {
            let msg = "`steps` counts the work done so far, so it means nothing in `requires` or `decreases`";
            let hint = "bound it in `ensures` or in a loop `invariant`";
            self.error_hint(codes::RESOURCE, span, msg, hint);
            return self.error_expr(span);
        }
        self.add(TExprKind::Steps, Ty::I64, span)
    }

    /// Every function with `ensures alloc 0` allocates nothing, and calls
    /// only functions that allocate nothing.
    pub(crate) fn check_allocs(&mut self) {
        // Where each function first allocates, directly or by a call.
        let mut allocs: BTreeMap<u32, (Span, String)> = BTreeMap::new();
        loop {
            let mut changed = false;
            for (i, f) in self.prog.fns.iter().enumerate() {
                if allocs.contains_key(&(i as u32)) {
                    continue;
                }
                if let Some(site) = first_alloc(&self.prog, f.body, &allocs) {
                    allocs.insert(i as u32, site);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for (i, f) in self.prog.fns.iter().enumerate() {
            let (Some(_), Some((span, what))) = (f.no_alloc, allocs.get(&(i as u32))) else {
                continue;
            };
            let msg = format!("`{}` promises `alloc 0`, but {what}", f.name);
            let hint = "remove the allocation, or the `ensures alloc 0` line";
            let d = veree_diagnostics::Diagnostic::new(codes::RESOURCE, *span, msg).with_hint(hint);
            self.diags.push(d);
        }
        self.diags
            .dedup_by(|a, b| a.span == b.span && a.message == b.message);
    }
}

/// The first place in `id` that allocates, with what it is.
fn first_alloc(
    prog: &TProgram,
    id: TExprId,
    allocs: &BTreeMap<u32, (Span, String)>,
) -> Option<(Span, String)> {
    let e = prog.expr(id);
    let what = match &e.kind {
        // Contracts are a specification; `--proved` builds leave them out.
        TExprKind::Assert(_) | TExprKind::Quantified { .. } => return None,
        TExprKind::Array(_) => Some("this array literal allocates".to_string()),
        TExprKind::Push(..) => Some("`push` may allocate to grow the array".into()),
        TExprKind::Slice(..) if matches!(e.ty, Ty::Array(_)) => {
            Some("this slice copies into a new array".into())
        }
        TExprKind::Interp(_) => Some("building this string allocates".into()),
        TExprKind::Join(..) => Some("`join` allocates the joined string".into()),
        TExprKind::ReadLine => Some("`read_line` allocates the line".into()),
        TExprKind::Text(
            op @ (TextOp::EscapeHtml | TextOp::QuoteSql | TextOp::QuoteShell | TextOp::FromBytes),
            _,
        ) => Some(format!("`{}` allocates the new text", op.as_str())),
        TExprKind::Clone(_) if !prog.is_copy(&e.ty) => {
            Some("`.clone()` allocates new arrays".into())
        }
        // Which function a value calls is known only when it runs.
        TExprKind::Closure(Closure::Call(..)) => {
            Some("a call of a function value may allocate".into())
        }
        // A copy of a function value is kept in an array (closures/lower.rs).
        TExprKind::Closure(Closure::Lambda { captures, .. })
            if captures
                .iter()
                .any(|c| matches!(prog.expr(*c).ty, Ty::Fn(..))) =>
        {
            Some("a function value that holds another allocates".into())
        }
        TExprKind::Call(f, _) if allocs.contains_key(&f.0) => Some(format!(
            "it calls `{}`, which allocates",
            prog.func(*f).name
        )),
        _ => None,
    };
    if let Some(w) = what {
        return Some((e.span, w));
    }
    children(prog, id)
        .into_iter()
        .find_map(|c| first_alloc(prog, c, allocs))
}
