//! `if`, `match`, loops with their invariants and measures, and quantifiers.

use crate::eval::{Flow, Frame, Interp, R};
use crate::value::Value;
use veree_ast::tast::*;

impl Interp<'_> {
    pub fn control(&mut self, frame: &mut Frame, id: TExprId) -> R {
        let e = self.prog.expr(id);
        let discard = e.ty == Ty::Unit;
        let value = match &e.kind {
            TExprKind::If(branches, else_block) => {
                let mut chosen = *else_block;
                for (cond, block) in branches {
                    if self.eval(frame, *cond)?.bool() {
                        chosen = Some(*block);
                        break;
                    }
                }
                match chosen {
                    Some(block) => self.eval(frame, block)?,
                    None => Value::Unit,
                }
            }
            TExprKind::Match(scrutinee, arms) => {
                let Value::Variant(tag, fields) = self.eval(frame, *scrutinee)? else {
                    unreachable!("checked program: match on a variant")
                };
                let arm = arms
                    .iter()
                    .find(|arm| match &arm.pattern {
                        TPattern::Tag { tag: t, .. } => *t == tag,
                        TPattern::Wildcard => true,
                    })
                    .expect("checked program: match is exhaustive");
                if let TPattern::Tag { bindings, .. } = &arm.pattern {
                    for (field, local) in bindings {
                        frame[local.0 as usize] = fields[*field as usize].clone();
                    }
                }
                self.eval(frame, arm.body)?
            }
            TExprKind::Loop {
                kind,
                invariants,
                decreases,
                body,
            } => {
                self.run_loop(frame, kind, invariants, decreases.as_ref(), *body)?;
                Value::Unit
            }
            TExprKind::Quantified {
                forall,
                var,
                lo,
                hi,
                body,
            } => {
                let lo = self.eval(frame, *lo)?.int();
                let hi = self.eval(frame, *hi)?.int();
                let mut i = lo;
                let mut answer = *forall;
                while i < hi {
                    self.step()?;
                    frame[var.0 as usize] = Value::Int(i);
                    if self.eval(frame, *body)?.bool() != *forall {
                        answer = !*forall;
                        break;
                    }
                    i += 1;
                }
                Value::Bool(answer)
            }
            _ => unreachable!("control handles if, match, loops and quantifiers"),
        };
        Ok(if discard { Value::Unit } else { value })
    }

    fn run_loop(
        &mut self,
        frame: &mut Frame,
        kind: &TLoop,
        invariants: &[TContract],
        decreases: Option<&TContract>,
        body: TExprId,
    ) -> Result<(), Flow> {
        // Ranges and arrays are evaluated once, before the first iteration.
        let array_span = match kind {
            TLoop::Each { array, .. } => self.prog.expr(*array).span,
            _ => veree_diagnostics::Span::new(0, 0),
        };
        let (mut next, end, array) = match kind {
            TLoop::Range { lo, hi, .. } => {
                let lo = self.eval(frame, *lo)?.int();
                let hi = self.eval(frame, *hi)?.int();
                (lo, hi, None)
            }
            TLoop::Each { array, .. } => {
                let Value::Array(items) = self.eval(frame, *array)? else {
                    unreachable!("checked program: for-each over an array")
                };
                let len = items.borrow().len() as i64;
                (0, len, Some(items))
            }
            _ => (0, 0, None),
        };
        let mut measure: Option<i64> = None;
        loop {
            self.step()?;
            match kind {
                TLoop::Forever => {}
                TLoop::While(cond) => {
                    if !self.eval(frame, *cond)?.bool() {
                        return Ok(());
                    }
                }
                TLoop::Range { var, .. } => {
                    if next >= end {
                        return Ok(());
                    }
                    frame[var.0 as usize] = Value::Int(next);
                    next += 1;
                }
                TLoop::Each { var, .. } => {
                    if next >= end {
                        return Ok(());
                    }
                    // The length is read once; each element is read when its
                    // turn comes, so a `pop` inside the loop is caught.
                    let items = array.as_ref().expect("array of a for-each loop");
                    let k = self.bounds(next, items.borrow().len(), array_span)?;
                    frame[var.0 as usize] = items.borrow()[k].clone();
                    next += 1;
                }
            }
            for c in invariants {
                if !self.spec_eval(frame, c.cond)?.bool() {
                    return Err(self.trap(c.span, format!("invariant failed: {}", c.text)));
                }
            }
            if let Some(c) = decreases {
                let m = self.spec_eval(frame, c.cond)?.int();
                if m < 0 {
                    return Err(self.trap(
                        c.span,
                        format!("decreases failed: `{}` is negative ({m})", c.text),
                    ));
                }
                if let Some(prev) = measure
                    && m >= prev
                {
                    let msg = format!(
                        "decreases failed: `{}` did not decrease (was {prev}, now {m})",
                        c.text
                    );
                    return Err(self.trap(c.span, msg));
                }
                measure = Some(m);
            }
            if self.spec == 0 {
                self.done += 1;
            }
            match self.eval(frame, body) {
                Ok(_) | Err(Flow::Continue) => {}
                Err(Flow::Break) => return Ok(()),
                Err(other) => return Err(other),
            }
        }
    }
}
