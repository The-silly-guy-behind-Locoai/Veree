//! The built-in bit operations of `i32` and `i64` (veree-ast tast/bits.rs).

use crate::Checker;
use veree_ast::ast::ExprId;
use veree_ast::tast::{BitOp, TExprId, TExprKind, Ty};
use veree_diagnostics::{Span, codes};

impl Checker<'_> {
    /// `r.op(args)` on an integer `r`.
    pub(crate) fn bits_call(
        &mut self,
        op: BitOp,
        r: TExprId,
        args: &[ExprId],
        span: Span,
    ) -> TExprId {
        let name = op.as_str();
        let wanted = usize::from(op.has_argument());
        if args.len() != wanted {
            let takes = if wanted == 1 {
                "1 argument"
            } else {
                "no arguments"
            };
            let msg = format!("`{name}` takes {takes}, found {}", args.len());
            self.error(codes::BAD_CALL, span, msg);
            self.check_args(args.iter().copied());
            return self.error_expr(span);
        }
        let ty = self.ty_of(r).clone();
        let arg = args.first().map(|a| {
            // The amount of a shift is an i64 whatever is shifted.
            let want = if op.is_shift() { Ty::I64 } else { ty.clone() };
            let v = self.expr(*a, Some(&want));
            self.coerce(v, &want, &format!("the argument of `{name}`"))
        });
        let result = if op == BitOp::CountOnes { Ty::I64 } else { ty };
        self.add(TExprKind::Bits(op, r, arg), result, span)
    }
}
