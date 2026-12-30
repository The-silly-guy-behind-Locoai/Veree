//! Arithmetic with overflow checks, comparisons, and assignment.

use crate::eval::{Flow, Frame, Interp};
use crate::value::Value;
use std::cmp::Ordering;
use veree_ast::tast::*;
use veree_diagnostics::Span;

fn op_symbol(op: ArithOp) -> &'static str {
    match op {
        ArithOp::Add => "+",
        ArithOp::Sub => "-",
        ArithOp::Mul => "*",
        ArithOp::Div => "/",
        ArithOp::Rem => "%",
    }
}

impl Interp<'_> {
    pub fn arith(
        &self,
        op: ArithOp,
        l: Value,
        r: Value,
        ty: &Ty,
        span: Span,
    ) -> Result<Value, Flow> {
        if *ty == Ty::F64 {
            let (a, b) = (l.float(), r.float());
            return Ok(Value::Float(match op {
                ArithOp::Add => a + b,
                ArithOp::Sub => a - b,
                ArithOp::Mul => a * b,
                ArithOp::Div => a / b,
                ArithOp::Rem => a % b,
            }));
        }
        let (a, b) = (l.int(), r.int());
        if matches!(op, ArithOp::Div | ArithOp::Rem) && b == 0 {
            return Err(self.trap(span, "division by zero"));
        }
        let result = match op {
            ArithOp::Add => a.checked_add(b),
            ArithOp::Sub => a.checked_sub(b),
            ArithOp::Mul => a.checked_mul(b),
            ArithOp::Div => a.checked_div(b),
            ArithOp::Rem => a.checked_rem(b),
        };
        self.fit(result, ty, span, op_symbol(op))
    }

    pub fn negate(&self, v: Value, ty: &Ty, span: Span) -> Result<Value, Flow> {
        if *ty == Ty::F64 {
            return Ok(Value::Float(-v.float()));
        }
        self.fit(v.int().checked_neg(), ty, span, "-")
    }

    /// Check that an integer result exists and fits its type.
    fn fit(&self, result: Option<i64>, ty: &Ty, span: Span, sym: &str) -> Result<Value, Flow> {
        let ok = match (result, ty) {
            (Some(v), Ty::I32) => i32::try_from(v).is_ok(),
            (Some(_), _) => true,
            (None, _) => false,
        };
        match result {
            Some(v) if ok => Ok(Value::Int(v)),
            _ => Err(self.trap(
                span,
                format!(
                    "integer overflow in `{sym}` ({})",
                    if *ty == Ty::I32 { "i32" } else { "i64" }
                ),
            )),
        }
    }

    /// `target op= value`. The target's indices are evaluated first, then
    /// the value; then the bounds are checked and the store happens.
    pub fn assign(
        &mut self,
        frame: &mut Frame,
        target: TExprId,
        op: Option<ArithOp>,
        value: TExprId,
        at: Span,
    ) -> Result<(), Flow> {
        let mut steps = Vec::new();
        let root = self.place(frame, target, &mut steps)?;
        let v = self.eval(frame, value)?;
        let ty = self.prog.expr(target).ty.clone();
        let base = match self.prog.refinement(&ty) {
            Some(_) => self.prog.base(&ty),
            None => ty.clone(),
        };
        let span = self.prog.expr(target).span;
        let mut slot = std::mem::replace(&mut frame[root.0 as usize], Value::Unit);
        let result = self.store(&mut slot, &steps, v, op, &base, span);
        frame[root.0 as usize] = slot;
        let new = result?;
        // `p += 1` on a refinement type: the new value is checked (a trap
        // ends the program, so checking after the store is the same).
        if op.is_some() {
            self.refined(&ty, new, at)?;
        }
        Ok(())
    }

    /// Store `v` into a place (a local or a field of one).
    pub fn write_place(
        &mut self,
        frame: &mut Frame,
        target: TExprId,
        v: Value,
    ) -> Result<(), Flow> {
        let target = match self.prog.expr(target).kind {
            TExprKind::Unwrap(inner) => inner,
            _ => target,
        };
        let mut steps = Vec::new();
        let root = self.place(frame, target, &mut steps)?;
        let ty = self.prog.expr(target).ty.clone();
        let span = self.prog.expr(target).span;
        let mut slot = std::mem::replace(&mut frame[root.0 as usize], Value::Unit);
        let result = self.store(&mut slot, &steps, v, None, &ty, span);
        frame[root.0 as usize] = slot;
        result.map(|_| ())
    }

    /// Walk a place expression down to its root local, recording the field
    /// and index steps (indices evaluated now, left to right).
    fn place(
        &mut self,
        frame: &mut Frame,
        id: TExprId,
        steps: &mut Vec<(Step, Span)>,
    ) -> Result<LocalId, Flow> {
        let e = self.prog.expr(id);
        match &e.kind {
            TExprKind::Local(l) => Ok(*l),
            TExprKind::Field(base, i) => {
                let root = self.place(frame, *base, steps)?;
                steps.push((Step::Field(*i as usize), e.span));
                Ok(root)
            }
            TExprKind::Index(base, index) => {
                let root = self.place(frame, *base, steps)?;
                let i = self.eval(frame, *index)?.int();
                steps.push((Step::Index(i), e.span));
                Ok(root)
            }
            _ => unreachable!("checked program: assignment to a place"),
        }
    }

    fn store(
        &self,
        slot: &mut Value,
        steps: &[(Step, Span)],
        v: Value,
        op: Option<ArithOp>,
        ty: &Ty,
        span: Span,
    ) -> Result<Value, Flow> {
        let Some(((step, step_span), rest)) = steps.split_first() else {
            *slot = match op {
                None => v,
                Some(op) => self.arith(op, slot.clone(), v, ty, span)?,
            };
            return Ok(slot.clone());
        };
        match (step, slot) {
            (Step::Field(i), Value::Struct(fields)) => {
                self.store(&mut fields[*i], rest, v, op, ty, span)
            }
            (Step::Index(i), Value::Array(items)) => {
                let items = items.clone();
                let mut items = items.borrow_mut();
                let k = self.bounds(*i, items.len(), *step_span)?;
                self.store(&mut items[k], rest, v, op, ty, span)
            }
            _ => unreachable!("checked program: place matches its value"),
        }
    }
}

enum Step {
    Field(usize),
    Index(i64),
}

/// Compare two values of the same comparable type.
pub fn compare(op: CmpOp, l: &Value, r: &Value) -> bool {
    match op {
        CmpOp::Eq => return crate::collections::equal(l, r),
        CmpOp::Ne => return !crate::collections::equal(l, r),
        _ => {}
    }
    let ord = match (l, r) {
        (Value::Int(a), Value::Int(b)) => a.partial_cmp(b),
        (Value::Float(a), Value::Float(b)) => a.partial_cmp(b),
        (Value::Bool(a), Value::Bool(b)) => a.partial_cmp(b),
        (Value::Str(a), Value::Str(b)) => a.partial_cmp(b),
        (Value::Unit, Value::Unit) => Some(Ordering::Equal),
        _ => unreachable!("checked program: comparable values"),
    };
    match op {
        CmpOp::Eq => ord == Some(Ordering::Equal),
        CmpOp::Ne => ord != Some(Ordering::Equal),
        CmpOp::Lt => ord == Some(Ordering::Less),
        CmpOp::Le => matches!(ord, Some(Ordering::Less | Ordering::Equal)),
        CmpOp::Gt => ord == Some(Ordering::Greater),
        CmpOp::Ge => matches!(ord, Some(Ordering::Greater | Ordering::Equal)),
    }
}
