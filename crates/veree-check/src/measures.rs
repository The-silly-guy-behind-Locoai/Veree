//! `decreases` at the start of a function body: a measure of the
//! parameters that every call the function makes of itself must keep at
//! least 0 and bring down, so the recursion ends.
//!
//! Each such call `f(a, b)` is lowered, once the body is checked, into
//! `{ let a' = a; let b' = b; assert 0 <= m(a', b') < m(params); f(a', b') }`
//! with an `Assert` whose contract names the function (`TContract.recursion`).
//! Every backend already runs that, the prover proves it like any other
//! assertion, and the Lean export reads it as the guard of the recursive
//! call. The arguments are put in `let`s first so that each is evaluated
//! once, in order; only arguments the function owns can be, so the measure
//! may read only parameters it owns. A copy of parameter `n` is named
//! `n__next`, which no other local of the function can be.

use crate::Checker;
use veree_ast::ExprId;
use veree_ast::tast::*;
use veree_diagnostics::{Span, codes};

impl Checker<'_> {
    /// Check a function's `decreases` line, given its parameters.
    pub(crate) fn fn_measure(
        &mut self,
        e: ExprId,
        span: Span,
        params: &[(LocalId, ParamMode)],
    ) -> TContract {
        let m = self.measure(e, span);
        let mut stack = vec![m.cond];
        while let Some(id) = stack.pop() {
            if let TExprKind::Local(l) = self.prog.expr(id).kind
                && !params.contains(&(l, ParamMode::Owned))
            {
                let name = self.f.locals[l.0 as usize].name.clone();
                self.error_hint(
                    codes::BAD_BORROW,
                    self.ast.expr(e).span,
                    format!("`decreases` of a function reads only parameters it owns, not `{name}`"),
                    "a borrowed parameter cannot be copied before each recursive call; pass it by value, or measure something else",
                );
                break;
            }
            stack.extend(veree_ast::walk::children(&self.prog, id));
        }
        m
    }

    /// Lower every call that function `id`, named `name`, makes of itself
    /// in `body`, given the measure `e` (checked as `measure`).
    pub(crate) fn lower_recursion(
        &mut self,
        id: FnId,
        body: TExprId,
        e: ExprId,
        measure: &TContract,
        name: &str,
        params: &[(LocalId, ParamMode)],
    ) {
        let mut calls = Vec::new();
        let mut stack = vec![body];
        while let Some(at) = stack.pop() {
            if matches!(self.prog.expr(at).kind, TExprKind::Call(f, _) if f == id) {
                calls.push(at);
            }
            stack.extend(veree_ast::walk::children(&self.prog, at));
        }
        // An `unsafe:` block's body is reachable through its lowered form too.
        calls.sort_by_key(|c| c.0);
        calls.dedup();
        for call in calls {
            self.lower_call(call, e, measure, name, params);
        }
    }

    fn lower_call(
        &mut self,
        call: TExprId,
        e: ExprId,
        measure: &TContract,
        name: &str,
        params: &[(LocalId, ParamMode)],
    ) {
        let TExprKind::Call(f, args) = self.prog.expr(call).kind.clone() else {
            return;
        };
        let (span, ty) = (self.prog.expr(call).span, self.prog.expr(call).ty.clone());
        let mut stmts = Vec::new();
        let mut values = Vec::new();
        let mut scope = Vec::new();
        for (&(param, mode), &arg) in params.iter().zip(&args) {
            if mode != ParamMode::Owned {
                values.push(arg);
                continue;
            }
            let local = self.f.locals[param.0 as usize].clone();
            let copy = self.hidden_local(&format!("{}__next", local.name), local.ty.clone());
            stmts.push(self.add(TExprKind::Let(copy, arg), Ty::Unit, span));
            values.push(self.add(TExprKind::Local(copy), local.ty, span));
            scope.push((self.f.locals[param.0 as usize].name.clone(), copy));
        }
        self.f.scopes.push(scope);
        let next = self.measure(e, span).cond;
        self.f.scopes.pop();
        let now = self.measure(e, span).cond;
        let int = self.prog.expr(now).ty.clone();
        let zero = self.add(TExprKind::Int(0), int, span);
        let cond = self.add(
            TExprKind::Chain(vec![zero, next, now], vec![CmpOp::Le, CmpOp::Lt]),
            Ty::Bool,
            span,
        );
        let check = TContract {
            cond,
            text: measure.text.clone(),
            span,
            trusted: false,
            recursion: Some(name.to_string()),
        };
        stmts.push(self.add(TExprKind::Assert(check), Ty::Unit, span));
        stmts.push(self.add(TExprKind::Call(f, values), ty, span));
        self.prog.exprs[call.0 as usize].kind = TExprKind::Block(stmts);
    }
}
