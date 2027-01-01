//! Expressions. [`FnGen::expr`] leaves the value of an expression on the
//! stack (nothing for `!`, after which the stack is unreachable).

use crate::encode::Val;
use crate::encode::op::*;
use crate::func::FnGen;
use crate::{Derived, host, layout};
use veree_ast::tast::*;
use veree_diagnostics::Span;

impl FnGen<'_, '_> {
    pub fn expr(&mut self, id: TExprId) {
        let e = self.prog.expr(id);
        let ty = e.ty.clone();
        let span = e.span;
        match &e.kind {
            TExprKind::Int(i) => match self.val(&ty) {
                Some(Val::I64) => self.c().i64_const(*i),
                Some(Val::F64) => self.c().f64_const(*i as f64),
                _ => self.c().i32_const(*i as i32),
            },
            TExprKind::Float(f) => self.c().f64_const(*f),
            TExprKind::Bool(b) => self.c().i32_const(i32::from(*b)),
            TExprKind::Str(s) => {
                let a = self.cx.str(s);
                self.c().i32_const(a);
            }
            TExprKind::Unit => self.c().i32_const(0),
            TExprKind::Interp(parts) => self.interp(parts),
            TExprKind::Local(l) => self.get(*l),
            TExprKind::Call(f, args) => self.call(id, *f, args),
            TExprKind::Print(v) => {
                self.text_of(*v);
                self.c().call(host::PRINT);
                self.c().i32_const(0);
            }
            TExprKind::Neg(v) => {
                self.expr(*v);
                self.neg(&self.prog.base(&ty), self.keeps(Check::Op(id)), span);
            }
            TExprKind::Not(v) => {
                self.expr(*v);
                self.c().op(I32_EQZ);
            }
            TExprKind::Arith(op, l, r) => {
                self.expr(*l);
                self.expr(*r);
                let base = self.prog.base(&ty);
                self.arith_op(*op, &base, self.keeps(Check::Op(id)), span);
            }
            TExprKind::Compare(op, l, r) => {
                let operand_ty = self.ty(*l);
                self.expr(*l);
                self.expr(*r);
                self.compare(*op, &operand_ty);
            }
            TExprKind::Chain(operands, ops) => self.chain(operands, ops),
            TExprKind::And(l, r) | TExprKind::Or(l, r) => {
                let is_and = matches!(e.kind, TExprKind::And(..));
                self.expr(*l);
                self.if_(Some(Val::I32));
                if is_and {
                    self.expr(*r);
                    self.c().else_();
                    self.c().i32_const(0);
                } else {
                    self.c().i32_const(1);
                    self.c().else_();
                    self.expr(*r);
                }
                self.end();
            }
            TExprKind::Implies(l, r) => {
                self.expr(*l);
                self.if_(Some(Val::I32));
                self.expr(*r);
                self.c().else_();
                self.c().i32_const(1);
                self.end();
            }
            TExprKind::Len(base) => {
                self.expr(*base);
                self.c().load(Val::I32, 0);
                self.c().op(I64_EXTEND_I32_U);
            }
            TExprKind::Is(v, tag) => {
                self.expr(*v);
                self.c().load(Val::I32, 0);
                self.c().i32_const(*tag as i32);
                self.c().op(I32_EQ);
            }
            TExprKind::Field(base, i) => {
                let fty = layout::struct_fields(self.prog, &self.ty(*base))[*i as usize]
                    .ty
                    .clone();
                self.expr(*base);
                let v = self.slot(&fty);
                self.c().load(v, 8 * i);
            }
            TExprKind::Wrap(v) | TExprKind::Unwrap(v) => self.expr(*v),
            TExprKind::Near(a, b, tol) => {
                self.expr(*a);
                self.expr(*b);
                self.c().op(F64_SUB);
                self.c().op(F64_ABS);
                self.expr(*tol);
                self.c().op(F64_LE);
            }
            TExprKind::Steps => {
                let start = self.start.expect("steps are counted");
                self.c().global_get(crate::global::STEPS);
                self.c().local_get(start);
                self.c().op(I64_SUB);
            }
            TExprKind::Clone(v) => {
                self.expr(*v);
                let f = self.cx.derived(Derived::Clone, &ty);
                self.c().call(f);
            }
            TExprKind::Refine(v) => {
                self.expr(*v);
                if self.keeps(Check::Refine(id)) {
                    let t = self.stash(self.slot(&ty));
                    self.refine_check(&ty, t, span);
                    self.c().local_get(t);
                }
            }
            TExprKind::Convert(v) => {
                let from = self.val(&self.ty(*v));
                self.expr(*v);
                self.convert(from, self.val(&ty));
            }
            TExprKind::TryInto(v) => self.try_into(*v, &ty),
            TExprKind::Array(_)
            | TExprKind::Index(..)
            | TExprKind::Slice(..)
            | TExprKind::Push(..)
            | TExprKind::Pop(_)
            | TExprKind::Join(..)
            | TExprKind::Struct(_)
            | TExprKind::Variant(..)
            | TExprKind::CtEq(..)
            | TExprKind::ReadLine
            | TExprKind::Random(..)
            | TExprKind::Byte(..)
            | TExprKind::Bits(..)
            | TExprKind::Now
            | TExprKind::TableKey
            | TExprKind::System(..)
            | TExprKind::Text(..) => self.value(id),
            TExprKind::Task(op, args) => self.task_op(*op, args, &ty, span),
            TExprKind::Scope(body) => self.expr(*body),
            TExprKind::Spawn(body) => self.spawn(*body, span),
            TExprKind::Error => unreachable!("checked programs contain no errors"),
            _ => self.stmt(id),
        }
        if ty == Ty::Never {
            self.c().op(UNREACHABLE);
        }
    }

    /// Emit `id` where a value of type `want` is expected: a value left by
    /// an expression used as a `()` statement is dropped.
    pub fn expr_as(&mut self, id: TExprId, want: &Ty) {
        self.expr(id);
        let have = self.ty(id);
        if have == Ty::Never || have == *want {
            return;
        }
        match want {
            Ty::Unit => {
                self.c().op(DROP);
                self.c().i32_const(0);
            }
            Ty::Never => {
                self.c().op(DROP);
                self.c().op(UNREACHABLE);
            }
            _ => {}
        }
    }

    /// `-x` for the operand on the stack.
    fn neg(&mut self, ty: &Ty, checked: bool, span: Span) {
        if *ty == Ty::F64 {
            self.c().op(F64_NEG);
            return;
        }
        let v = self.slot(ty);
        if checked {
            let loc = self.cx.loc(span);
            let f = if v == Val::I32 {
                self.cx.rt.neg_i32
            } else {
                self.cx.rt.neg_i64
            };
            self.c().i32_const(loc);
            self.c().call(f);
            return;
        }
        let t = self.stash(v);
        if v == Val::I32 {
            self.c().i32_const(0);
            self.c().local_get(t);
            self.c().op(I32_SUB);
        } else {
            self.c().i64_const(0);
            self.c().local_get(t);
            self.c().op(I64_SUB);
        }
    }

    /// `l op r` for the operands on the stack; integer traps are checked
    /// at `span` when `checked`.
    pub fn arith_op(&mut self, op: ArithOp, ty: &Ty, checked: bool, span: Span) {
        let i = match op {
            ArithOp::Add => 0,
            ArithOp::Sub => 1,
            ArithOp::Mul => 2,
            ArithOp::Div => 3,
            ArithOp::Rem => 4,
        };
        if *ty == Ty::F64 {
            if op == ArithOp::Rem {
                self.c().call(host::F64_REM);
            } else {
                self.c().op([F64_ADD, F64_SUB, F64_MUL, F64_DIV][i]);
            }
            return;
        }
        let is32 = self.slot(ty) == Val::I32;
        if checked {
            let loc = self.cx.loc(span);
            let f = if is32 {
                self.cx.rt.arith_i32[i]
            } else {
                self.cx.rt.arith_i64[i]
            };
            self.c().i32_const(loc);
            self.c().call(f);
        } else if is32 {
            self.c()
                .op([I32_ADD, I32_SUB, I32_MUL, I32_DIV_S, I32_REM_S][i]);
        } else {
            self.c()
                .op([I64_ADD, I64_SUB, I64_MUL, I64_DIV_S, I64_REM_S][i]);
        }
    }

    /// Compare the two operands on the stack: numbers, bool and `()` with
    /// instructions, everything else with the type's equality function.
    pub fn compare(&mut self, op: CmpOp, operand_ty: &Ty) {
        let base = self.prog.base(operand_ty);
        let ops = match base {
            Ty::I64 => [I64_EQ, I64_NE, I64_LT_S, I64_LE_S, I64_GT_S, I64_GE_S],
            Ty::F64 => [F64_EQ, F64_NE, F64_LT, F64_LE, F64_GT, F64_GE],
            Ty::I32 | Ty::Bool | Ty::Unit => {
                [I32_EQ, I32_NE, I32_LT_S, I32_LE_S, I32_GT_S, I32_GE_S]
            }
            _ => {
                let f = self.cx.derived(Derived::Eq, operand_ty);
                self.c().call(f);
                if op == CmpOp::Ne {
                    self.c().op(I32_EQZ);
                }
                return;
            }
        };
        let i = match op {
            CmpOp::Eq => 0,
            CmpOp::Ne => 1,
            CmpOp::Lt => 2,
            CmpOp::Le => 3,
            CmpOp::Gt => 4,
            CmpOp::Ge => 5,
        };
        self.c().op(ops[i]);
    }

    /// `a < b <= c`: later operands are evaluated only while the chain
    /// holds, and each operand only once.
    fn chain(&mut self, operands: &[TExprId], ops: &[CmpOp]) {
        let operand_ty = self.ty(operands[0]);
        let v = self.slot(&operand_ty);
        let result = self.temp(Val::I32);
        self.c().i32_const(0);
        self.c().local_set(result);
        self.expr(operands[0]);
        let mut left = self.stash(v);
        for (op, next) in ops.iter().zip(&operands[1..]) {
            self.expr(*next);
            let right = self.stash(v);
            self.c().local_get(left);
            self.c().local_get(right);
            self.compare(*op, &operand_ty);
            self.if_(None);
            left = right;
        }
        self.c().i32_const(1);
        self.c().local_set(result);
        for _ in ops {
            self.end();
        }
        self.c().local_get(result);
    }

    /// Convert the number on the stack between value types.
    fn convert(&mut self, from: Option<Val>, to: Option<Val>) {
        match (from, to) {
            (Some(Val::I32), Some(Val::I64)) => self.c().op(I64_EXTEND_I32_S),
            (Some(Val::I32), Some(Val::F64)) => self.c().op(F64_CONVERT_I32_S),
            (Some(Val::I64), Some(Val::F64)) => self.c().op(F64_CONVERT_I64_S),
            (Some(Val::I64), Some(Val::I32)) => self.c().op(I32_WRAP_I64),
            _ => {}
        }
    }

    /// `x.try_into[T]()`: `Some` if the value fits in `T`.
    fn try_into(&mut self, v: TExprId, ty: &Ty) {
        let Ty::Option(inner) = ty else {
            unreachable!("try_into returns an Option")
        };
        let from = self.val(&self.ty(v));
        self.expr(v);
        let x = self.stash(from.unwrap_or(Val::I32));
        let fits = self.temp(Val::I32);
        if **inner == Ty::I32 && from == Some(Val::I64) {
            self.c().local_get(x);
            self.c().i64_const(i64::from(i32::MIN));
            self.c().op(I64_GE_S);
            self.c().local_get(x);
            self.c().i64_const(i64::from(i32::MAX));
            self.c().op(I64_LE_S);
            self.c().op(I32_AND);
        } else {
            self.c().i32_const(1);
        }
        self.c().local_set(fits);
        self.c().local_get(x);
        let to = self.val(inner);
        self.convert(from, to);
        let value = self.stash(to.unwrap_or(Val::I32));
        self.option(fits, value, inner);
    }

    /// Push a new `Option` box: tag from i32 temporary `tag`, value from
    /// temporary `value` (stored either way; read only for `Some`).
    pub fn option(&mut self, tag: u32, value: u32, inner: &Ty) {
        let p = self.alloc(16);
        let v = self.slot(inner);
        self.c().local_get(p);
        self.c().local_get(tag);
        self.c().store(Val::I32, 0);
        self.c().local_get(p);
        self.c().local_get(value);
        self.c().store(v, 8);
        self.c().local_get(p);
    }

    /// Check the value in temporary `t` against the predicate of
    /// refinement type `ty`, with the interpreter's message.
    pub fn refine_check(&mut self, ty: &Ty, t: u32, span: Span) {
        if let Some(r) = self.prog.refinement(ty) {
            let loc = self.cx.loc(span);
            let pred = self.cx.user[r.pred.0 as usize].expect("predicate").0;
            let msg = format!(
                "refinement of `{}` failed: {}",
                self.prog.ty_name(ty),
                r.text
            );
            self.c().i32_const(loc);
            self.c().local_get(t);
            self.c().call(pred);
            self.check(span, &msg);
        }
    }
}
