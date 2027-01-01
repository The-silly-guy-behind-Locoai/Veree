//! Expressions. [`FnGen::expr`] emits any statements an expression needs
//! and returns a JavaScript expression for its value. The returned
//! expression has no side effects and cannot trap, so it is safe to use
//! later.

use crate::FnGen;
use veree_ast::tast::*;

impl FnGen<'_, '_> {
    pub fn expr(&mut self, id: TExprId) -> String {
        let e = self.prog.expr(id);
        let ty = e.ty.clone();
        let span = e.span;
        match &e.kind {
            TExprKind::Int(i) => int_literal(*i, &self.prog.base(&ty)),
            TExprKind::Float(f) => format!("({f:?})"),
            TExprKind::Bool(b) => b.to_string(),
            TExprKind::Str(s) => self.lit(s),
            TExprKind::Unit => "0".into(),
            TExprKind::Interp(parts) => self.interp(parts),
            TExprKind::Local(l) => self.local(*l),
            TExprKind::Call(f, args) => self.call(id, *f, args),
            TExprKind::Print(v) => {
                let s = self.text_of(*v);
                self.line(&format!("printBytes({s});"));
                "0".into()
            }
            TExprKind::Neg(v) => {
                let s = self.expr(*v);
                let base = self.prog.base(&ty);
                match base {
                    Ty::F64 => format!("(-{s})"),
                    _ if !self.keeps(Check::Op(id)) => {
                        if base == Ty::I32 {
                            self.bind(&format!("(0 - {s})"))
                        } else {
                            self.bind(&format!("(-{s})"))
                        }
                    }
                    _ => {
                        let call = format!("veree_neg_{}({s}, {})", suffix(&base), self.loc(span));
                        self.bind(&call)
                    }
                }
            }
            TExprKind::Not(v) => format!("(!{})", self.expr(*v)),
            TExprKind::Arith(op, l, r) => {
                let ls = self.expr(*l);
                let rs = self.expr(*r);
                let base = self.prog.base(&ty);
                self.arith(*op, &base, &ls, &rs, self.keeps(Check::Op(id)), span)
            }
            TExprKind::Compare(op, l, r) => {
                let operand_ty = self.prog.expr(*l).ty.clone();
                let ls = self.expr(*l);
                let rs = self.expr(*r);
                self.compare(*op, &operand_ty, &ls, &rs)
            }
            TExprKind::Chain(operands, ops) => self.chain(operands, ops),
            TExprKind::And(l, r) => self.logic(*l, *r, true),
            TExprKind::Or(l, r) => self.logic(*l, *r, false),
            TExprKind::Implies(l, r) => {
                let ls = self.expr(*l);
                let t = self.bind(&format!("!{ls}"));
                self.line(&format!("if (!{t}) {{"));
                self.indent += 1;
                let rs = self.expr(*r);
                self.line(&format!("{t} = {rs};"));
                self.indent -= 1;
                self.line("}");
                t
            }
            TExprKind::Len(base) => format!("BigInt({}.length)", self.expr(*base)),
            TExprKind::Is(v, tag) => format!("({}[0] === {tag})", self.expr(*v)),
            TExprKind::Field(base, i) => format!("{}[{i}]", self.expr(*base)),
            TExprKind::Wrap(v) | TExprKind::Unwrap(v) => self.expr(*v),
            TExprKind::Near(a, b, tol) => {
                let a = self.expr(*a);
                let a = self.bind(&a);
                let b = self.expr(*b);
                let b = self.bind(&b);
                let tol = self.expr(*tol);
                format!("(Math.abs({a} - {b}) <= {tol})")
            }
            TExprKind::Steps => "(veree_steps - veree_start)".into(),
            TExprKind::Refine(v) => {
                let s = self.expr(*v);
                if self.keeps(Check::Refine(id)) {
                    let t = self.bind(&s);
                    self.refine_check(&ty, &t, span);
                    t
                } else {
                    s
                }
            }
            TExprKind::Convert(v) => {
                let from = self.prog.base(&self.prog.expr(*v).ty);
                let s = self.expr(*v);
                match (from, self.prog.base(&ty)) {
                    (Ty::I32, Ty::I64) => format!("BigInt({s})"),
                    (Ty::I64, Ty::F64 | Ty::I32) => format!("Number({s})"),
                    _ => s,
                }
            }
            TExprKind::TryInto(v) => {
                let from = self.prog.base(&self.prog.expr(*v).ty);
                let s = self.expr(*v);
                let Ty::Option(inner) = &ty else {
                    unreachable!("try_into returns an Option")
                };
                let value = match (from, self.prog.base(inner)) {
                    (Ty::I64, Ty::I32) => format!("veree_try_i32({s})"),
                    (Ty::I32, Ty::I64) => format!("[1, BigInt({s})]"),
                    _ => format!("[1, {s}]"),
                };
                self.bind(&value)
            }
            TExprKind::Quantified { .. } => self.quantified(id),
            TExprKind::Error => unreachable!("checked programs contain no errors"),
            TExprKind::Array(_)
            | TExprKind::Index(..)
            | TExprKind::Slice(..)
            | TExprKind::Push(..)
            | TExprKind::Pop(_)
            | TExprKind::Join(..)
            | TExprKind::Struct(_)
            | TExprKind::Variant(..)
            | TExprKind::CtEq(..)
            | TExprKind::Clone(_)
            | TExprKind::ReadLine
            | TExprKind::Random(..)
            | TExprKind::Byte(..)
            | TExprKind::Bits(..)
            | TExprKind::Now
            | TExprKind::TableKey
            | TExprKind::System(..)
            | TExprKind::Text(..) => self.value(id),
            TExprKind::Task(op, args) => self.task_op(*op, args, span),
            _ => {
                // Statements and block expressions.
                if matches!(ty, Ty::Unit | Ty::Never) {
                    self.emit_into(id, None);
                    return "0".into();
                }
                let t = self.temp();
                self.line(&format!("let {t};"));
                self.emit_into(id, Some(&t));
                t
            }
        }
    }

    /// `ls op rs` on numbers of type `base`, checked unless proved.
    pub fn arith(
        &mut self,
        op: ArithOp,
        base: &Ty,
        ls: &str,
        rs: &str,
        checked: bool,
        span: veree_diagnostics::Span,
    ) -> String {
        if *base == Ty::F64 {
            return self.bind(&format!("({ls} {} {rs})", symbol(op)));
        }
        if !checked {
            // Proved in range: plain arithmetic is exact here.
            let value = match (op, base) {
                (ArithOp::Div, Ty::I32) => format!("(Math.trunc({ls} / {rs}) | 0)"),
                (ArithOp::Rem, Ty::I32) => format!("(({ls} % {rs}) | 0)"),
                _ => format!("({ls} {} {rs})", symbol(op)),
            };
            return self.bind(&value);
        }
        let name = match op {
            ArithOp::Add => "add",
            ArithOp::Sub => "sub",
            ArithOp::Mul => "mul",
            ArithOp::Div => "div",
            ArithOp::Rem => "rem",
        };
        let call = format!(
            "veree_{name}_{}({ls}, {rs}, {})",
            suffix(base),
            self.loc(span)
        );
        self.bind(&call)
    }

    fn compare(&self, op: CmpOp, operand_ty: &Ty, ls: &str, rs: &str) -> String {
        // Numbers, bool and () compare with operators; everything else
        // structurally.
        let base = self.prog.base(operand_ty);
        if !matches!(base, Ty::I32 | Ty::I64 | Ty::F64 | Ty::Bool | Ty::Unit) {
            let eq = format!("veree_eq({ls}, {rs})");
            return if op == CmpOp::Eq {
                eq
            } else {
                format!("(!{eq})")
            };
        }
        let sym = match op {
            CmpOp::Eq => "===",
            CmpOp::Ne => "!==",
            CmpOp::Lt => "<",
            CmpOp::Le => "<=",
            CmpOp::Gt => ">",
            CmpOp::Ge => ">=",
        };
        format!("({ls} {sym} {rs})")
    }

    /// `a < b <= c`: later operands are evaluated only while the chain
    /// holds, and each operand only once.
    fn chain(&mut self, operands: &[TExprId], ops: &[CmpOp]) -> String {
        let result = self.temp();
        self.line(&format!("let {result} = false;"));
        let operand_ty = self.prog.expr(operands[0]).ty.clone();
        let first = self.expr(operands[0]);
        let mut left = self.bind(&first);
        let opened = self.indent;
        for (op, next) in ops.iter().zip(&operands[1..]) {
            let r = self.expr(*next);
            let right = self.bind(&r);
            let test = self.compare(*op, &operand_ty, &left, &right);
            self.line(&format!("if ({test}) {{"));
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
    fn logic(&mut self, l: TExprId, r: TExprId, is_and: bool) -> String {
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
        let t = self.bind(&ls);
        let test = if is_and { t.clone() } else { format!("!{t}") };
        self.line(&format!("if ({test}) {{"));
        self.out.push_str(&rhs_code);
        self.indent += 1;
        self.line(&format!("{t} = {rs};"));
        self.indent -= 1;
        self.line("}");
        t
    }

    /// Check the value `value` against the predicate of refinement type
    /// `ty`, with the interpreter's message.
    pub fn refine_check(&mut self, ty: &Ty, value: &str, span: veree_diagnostics::Span) {
        if let Some(r) = self.prog.refinement(ty) {
            let loc = self.loc(span);
            let msg = format!(
                "refinement of `{}` failed: {}",
                self.prog.ty_name(ty),
                r.text
            );
            let call = format!("v_{}({loc}, {value})", crate::fn_name(self.prog, r.pred));
            self.line(&format!(
                "veree_check({call}, {loc}, {});",
                crate::js_string(&msg)
            ));
        }
    }
}

fn int_literal(i: i64, ty: &Ty) -> String {
    match ty {
        Ty::I32 if i < 0 => format!("({i})"),
        Ty::I32 => i.to_string(),
        Ty::F64 => format!("({})", i as f64),
        _ if i < 0 => format!("({i}n)"),
        _ => format!("{i}n"),
    }
}

pub(crate) fn suffix(ty: &Ty) -> &'static str {
    if *ty == Ty::I32 { "i32" } else { "i64" }
}

pub(crate) fn symbol(op: ArithOp) -> &'static str {
    match op {
        ArithOp::Add => "+",
        ArithOp::Sub => "-",
        ArithOp::Mul => "*",
        ArithOp::Div => "/",
        ArithOp::Rem => "%",
    }
}
