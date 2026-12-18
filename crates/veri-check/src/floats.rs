//! Checked floats: `==` and `!=` never compare floats, because rounding
//! makes exact equality almost always a bug. `a.near(b, tolerance)` is
//! the comparison, and it is false when either side is NaN.

use crate::Checker;
use veri_ast::ExprId;
use veri_ast::tast::*;
use veri_diagnostics::{Span, codes};

impl Checker<'_> {
    /// Whether `ty` is a float or holds one somewhere.
    pub(crate) fn holds_float(&self, ty: &Ty) -> bool {
        fn go(c: &Checker, ty: &Ty, depth: usize) -> bool {
            if depth > 32 {
                return false;
            }
            match ty {
                Ty::F64 => true,
                Ty::Measure(base, _) => **base == Ty::F64,
                Ty::Array(t) | Ty::Option(t) => go(c, t, depth + 1),
                Ty::Result(t, e) => go(c, t, depth + 1) || go(c, e, depth + 1),
                Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => match c.prog.type_def(*id) {
                    TypeDef::Struct { fields, .. } => {
                        fields.iter().any(|f| go(c, &f.ty, depth + 1))
                    }
                    TypeDef::Sum { variants, .. } => variants
                        .iter()
                        .any(|v| v.fields.iter().any(|f| go(c, &f.ty, depth + 1))),
                    TypeDef::Distinct { base, .. } => go(c, base, depth + 1),
                },
                _ => false,
            }
        }
        go(self, ty, 0)
    }

    /// `a == b` or `a != b` on values of type `ty`.
    pub(crate) fn check_float_equality(&mut self, ty: &Ty, sym: &str, span: Span) {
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
