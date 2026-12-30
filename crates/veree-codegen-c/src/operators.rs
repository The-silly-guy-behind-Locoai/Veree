//! Comparisons, comparison chains, and `and`/`or`.

use crate::{FnGen, bare};
use veree_ast::tast::*;

impl FnGen<'_> {
    pub(crate) fn compare(&self, op: CmpOp, operand_ty: &Ty, ls: &str, rs: &str) -> String {
        let base = match operand_ty {
            Ty::Distinct(id) => match self.prog.type_def(*id) {
                TypeDef::Distinct { base, .. } => base.clone(),
                _ => unreachable!("distinct id"),
            },
            t => t.clone(),
        };
        // Numbers, bool and () compare with C operators; everything else
        // structurally, with the type's equality function.
        if !matches!(base, Ty::I32 | Ty::I64 | Ty::F64 | Ty::Bool | Ty::Unit) {
            let eq = format!("{}({ls}, {rs})", crate::types::eq_fn(self.prog, operand_ty));
            return if op == CmpOp::Eq {
                eq
            } else {
                format!("(!{eq})")
            };
        }
        let sym = match op {
            CmpOp::Eq => "==",
            CmpOp::Ne => "!=",
            CmpOp::Lt => "<",
            CmpOp::Le => "<=",
            CmpOp::Gt => ">",
            CmpOp::Ge => ">=",
        };
        format!("({ls} {sym} {rs})")
    }

    /// `a < b <= c`: later operands are evaluated only while the chain
    /// holds, and each operand only once.
    pub(crate) fn chain(&mut self, operands: &[TExprId], ops: &[CmpOp]) -> String {
        let result = self.temp();
        self.line(&format!("bool {result} = false;"));
        let operand_ty = self.prog.expr(operands[0]).ty.clone();
        let first = self.expr(operands[0]);
        let mut left = self.bind(&operand_ty, &first);
        let opened = self.indent;
        for (op, next) in ops.iter().zip(&operands[1..]) {
            let r = self.expr(*next);
            let right = self.bind(&operand_ty, &r);
            let test = self.compare(*op, &operand_ty, &left, &right);
            self.line(&format!("if ({}) {{", bare(&test)));
            self.indent += 1;
            left = right;
        }
        self.line(&format!("{result} = true;"));
        while self.indent > opened {
            self.indent -= 1;
            self.line("}");
        }
        result
    }

    /// `and` / `or`: the right side is evaluated only when needed.
    pub(crate) fn logic(&mut self, l: TExprId, r: TExprId, is_and: bool) -> String {
        let ls = self.expr(l);
        let saved = std::mem::take(&mut self.out);
        self.indent += 1;
        let rs = self.expr(r);
        self.indent -= 1;
        let rhs_code = std::mem::replace(&mut self.out, saved);
        if rhs_code.is_empty() {
            let sym = if is_and { "&&" } else { "||" };
            return format!("({ls} {sym} {rs})");
        }
        let t = self.bind(&Ty::Bool, &ls);
        let test = if is_and { t.clone() } else { format!("!{t}") };
        self.line(&format!("if ({}) {{", bare(&test)));
        self.out.push_str(&rhs_code);
        self.indent += 1;
        self.line(&format!("{t} = {rs};"));
        self.indent -= 1;
        self.line("}");
        t
    }
}
