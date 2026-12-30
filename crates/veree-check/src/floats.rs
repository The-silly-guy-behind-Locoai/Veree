//! Checked floats: `==` and `!=` never compare floats, because rounding
//! makes exact equality almost always a bug. `a.near(b, tolerance)` is
//! the comparison, and it is false when either side is NaN.

use crate::Checker;
use veree_ast::ExprId;
use veree_ast::tast::*;
use veree_diagnostics::{Span, codes};

impl Checker<'_> {
    /// Whether `ty` is a float or holds one somewhere.
    pub(crate) fn holds_float(&self, ty: &Ty) -> bool {
        self.holds(ty, |t| match t {
            Ty::F64 => true,
            Ty::Measure(base, _) => **base == Ty::F64,
            _ => false,
        })
    }

    /// Whether `ty`, or a type somewhere inside it, satisfies `leaf`.
    pub(crate) fn holds(&self, ty: &Ty, leaf: fn(&Ty) -> bool) -> bool {
        fn go(c: &Checker, ty: &Ty, leaf: fn(&Ty) -> bool, depth: usize) -> bool {
            if depth > 32 {
                return false;
            }
            if leaf(ty) {
                return true;
            }
            let go = |t: &Ty| go(c, t, leaf, depth + 1);
            match ty {
                Ty::Array(t) | Ty::Option(t) | Ty::Secret(t) | Ty::Untrusted(t) => go(t),
                Ty::Result(t, e) => go(t) || go(e),
                Ty::Fn(ps, r) => ps.iter().any(go) || go(r),
                Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => match c.prog.type_def(*id) {
                    TypeDef::Struct { fields, .. } => fields.iter().any(|f| go(&f.ty)),
                    TypeDef::Sum { variants, .. } => {
                        variants.iter().any(|v| v.fields.iter().any(|f| go(&f.ty)))
                    }
                    TypeDef::Distinct { base, .. } => go(base),
                },
                _ => false,
            }
        }
        go(self, ty, leaf, 0)
    }

    /// `a == b` or `a != b` on values of type `ty`.
    pub(crate) fn check_float_equality(&mut self, ty: &Ty, sym: &str, span: Span) {
        if self.holds(ty, |t| matches!(t, Ty::Fn(..))) {
            let msg = format!("`{sym}` does not compare function values");
            let hint = "compare what the functions give for the same arguments";
            self.error_hint(codes::BAD_FN_VALUE, span, msg, hint);
            return;
        }
        if !self.holds_float(ty) {
            return;
        }
        let plain = matches!(ty.plain(), Ty::F64);
        let (msg, hint) = if plain {
            (
                format!(
                    "`{sym}` does not compare floats: rounding makes exact equality unreliable"
                ),
                "compare with a tolerance: `a.near(b, 0.000001)`".to_string(),
            )
        } else {
            (
                format!(
                    "`{sym}` does not compare {}, which holds floats",
                    self.name(ty)
                ),
                "compare the parts you need, with `.near(b, tolerance)` for the floats".to_string(),
            )
        };
        self.error_hint(codes::FLOAT_EQUALITY, span, msg, hint);
    }

    /// `a.near(b, tolerance)`: whether `a` and `b` differ by at most
    /// `tolerance`. All three have the same float type.
    pub(crate) fn near_call(&mut self, r: TExprId, args: &[ExprId], span: Span) -> TExprId {
        let ty = self.ty_of(r).clone();
        let [b, tol] = args else {
            self.error_hint(
                codes::BAD_CALL,
                span,
                "`near` takes the other value and a tolerance",
                "write `a.near(b, 0.000001)`",
            );
            return self.error_expr(span);
        };
        let bv = self.expr(*b, Some(&ty));
        self.require(bv, &ty, "the value `near` compares with");
        let tv = self.expr(*tol, Some(&ty));
        self.require(tv, &ty, "the tolerance of `near`");
        self.add(TExprKind::Near(r, bv, tv), Ty::Bool, span)
    }
}
