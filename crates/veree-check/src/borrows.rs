//! Borrows: `&x` and `&mut x` lend a value to one call.
//!
//! A parameter written `x: &T` (or `self`) is lent read-only, and one
//! written `x: &mut T` (or `&mut self`) may have its contents changed;
//! the caller sees the changes. The argument says which: `f(&xs)`,
//! `f(&mut xs)`, or plain `f(xs)` for a parameter that takes ownership.
//! A borrow is never stored, so it needs no lifetimes.

use crate::Checker;
use veree_ast::tast::*;
use veree_ast::{ExprId, ExprKind};
use veree_diagnostics::codes;

impl Checker<'_> {
    /// Check each argument of a call that is wrong already, for the
    /// errors in the arguments only: a `&` there is not another one.
    pub(crate) fn check_args(&mut self, args: impl Iterator<Item = ExprId>) {
        for a in args {
            let value = match &self.ast.expr(a).kind {
                ExprKind::Borrow { inner, .. } => *inner,
                _ => a,
            };
            self.expr(value, None);
        }
    }

    /// The expression to check for argument `a` of `fname`, whose
    /// parameter is passed as `mode`; a missing or extra `&` is reported.
    pub(crate) fn argument(&mut self, a: ExprId, mode: ParamMode, fname: &str) -> ExprId {
        let e = self.ast.expr(a);
        let span = e.span;
        let text = self.text(span);
        let (msg, hint, inner) = match (&e.kind, mode) {
            (
                ExprKind::Borrow {
                    mutable: false,
                    inner,
                },
                ParamMode::Shared,
            ) => return *inner,
            (
                ExprKind::Borrow {
                    mutable: true,
                    inner,
                },
                ParamMode::Mut,
            ) => {
                self.lend_mut(*inner);
                return *inner;
            }
            (_, ParamMode::Owned) if !matches!(e.kind, ExprKind::Borrow { .. }) => return a,
            (ExprKind::Borrow { inner, .. }, ParamMode::Owned) => (
                format!("`{fname}` takes this argument by value, not borrowed"),
                "remove the `&`: the value is copied, or moved if it holds an array".to_string(),
                *inner,
            ),
            (ExprKind::Borrow { inner, .. }, ParamMode::Shared) => (
                format!("`{fname}` borrows this argument without changing it"),
                format!("write `&{}`", self.text(self.ast.expr(*inner).span)),
                *inner,
            ),
            (ExprKind::Borrow { inner, .. }, _) => (
                format!("`{fname}` changes this argument"),
                format!("write `&mut {}`", self.text(self.ast.expr(*inner).span)),
                *inner,
            ),
            (_, ParamMode::Shared) => (
                format!("`{fname}` borrows this argument"),
                format!("write `&{text}`"),
                a,
            ),
            (_, _) => (
                format!("`{fname}` changes this argument"),
                format!("write `&mut {text}`, lending a `var`"),
                a,
            ),
        };
        self.error_hint(codes::BAD_BORROW, span, msg, hint);
        inner
    }

    /// `&mut x`: `x` is a `var` (or a `&mut` parameter) or a field of one.
    pub(crate) fn lend_mut(&mut self, place: ExprId) {
        let mut e = place;
        loop {
            match &self.ast.expr(e).kind {
                ExprKind::Field(base, _) => e = *base,
                ExprKind::Name(_) => break,
                _ => {
                    let span = self.ast.expr(place).span;
                    self.error_hint(
                        codes::BAD_BORROW,
                        span,
                        "a mutable borrow lends a variable or one of its fields",
                        "put the value in a `var` first",
                    );
                    return;
                }
            }
        }
        self.check_mutable(place, "lend with `&mut` the variable");
    }

    /// `x.clone()`: a copy with new arrays. A value without arrays is
    /// copied anyway, so cloning it is an error.
    pub(crate) fn clone_call(&mut self, r: TExprId, span: veree_diagnostics::Span) -> TExprId {
        let ty = self.ty_of(r).clone();
        if self.prog.is_linear(&ty) {
            let msg = format!("a linear {} cannot be copied", self.name(&ty));
            let hint = "a linear value is used up exactly once, so there is never a second one";
            self.error_hint(codes::LINEAR, span, msg, hint);
            return self.error_expr(span);
        }
        if self.prog.is_copy(&ty) && self.in_instance {
            // Written for any type, this one is copied.
            return r;
        }
        if self.prog.is_copy(&ty) && !ty.is_bottom() && !self.has_param(&ty) {
            let msg = format!(
                "values of type `{}` are copied already, so `.clone()` does nothing",
                self.name(&ty)
            );
            self.error_hint(codes::BAD_CALL, span, msg, "remove `.clone()`");
            return self.error_expr(span);
        }
        self.add(TExprKind::Clone(r), ty, span)
    }

    /// `p = ...` where `p` is a borrowed array: it keeps its identity, so
    /// its elements may change but it is not swapped for another array.
    pub(crate) fn check_not_lent(&mut self, target: TExprId) {
        if let TExprKind::Local(l) = self.prog.expr(target).kind
            && self.f.lent.contains(&l)
            && matches!(self.f.locals[l.0 as usize].ty, Ty::Array(_))
        {
            let name = self.f.locals[l.0 as usize].name.clone();
            let span = self.prog.expr(target).span;
            self.error_hint(
                codes::BAD_BORROW,
                span,
                format!("cannot replace the borrowed array `{name}`"),
                "a borrowed array's elements can change and it can grow or shrink, but it cannot be swapped for another array",
            );
        }
    }
}
