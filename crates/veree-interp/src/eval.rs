//! Evaluating expressions. Evaluation order is always left to right.

use crate::value::Value;
use crate::{MAX_CALL_DEPTH, trap_message};
use std::io::Write;
use veree_ast::tast::*;
use veree_diagnostics::{Sources, Span};

/// Why evaluation stopped early.
pub enum Flow {
    Return(Value),
    Break,
    Continue,
    /// A runtime error, with its full message.
    Trap(String),
    /// The step budget ran out (only when one was given).
    OutOfSteps,
    /// The explorer stops a task at its next event (sched.rs).
    Yield,
    /// `exit(code)` ends the program.
    Exit(i32),
}

pub type R = Result<Value, Flow>;

pub struct Interp<'a> {
    pub prog: &'a TProgram,
    pub file: &'a Sources,
    pub input: &'a mut dyn std::io::BufRead,
    pub out: &'a mut dyn Write,
    pub depth: usize,
    /// Calls and loop iterations left, if the run is limited.
    pub steps: Option<u64>,
    /// After a call: the final values of its `&mut` parameters, by
    /// position, for the caller to store back.
    pub lent_back: Vec<(usize, Value)>,
    /// Loop iterations started and calls made so far, for `steps`.
    pub done: i64,
    /// `done` when each active call started, innermost last.
    pub starts: Vec<i64>,
    /// Above zero while a contract is checked: nothing is counted there.
    pub spec: u32,
    /// Locks the running task holds.
    pub held: u32,
    /// Set while the concurrency explorer runs a task.
    pub sched: Option<crate::sched::Sched>,
    /// Random numbers and the clock.
    pub outside: &'a mut crate::Outside,
    /// Set for `test` blocks: keep the sides of a comparison that fails.
    pub explain: bool,
    /// The sides of the comparison that failed, as they are written.
    pub comparison: Option<(String, String)>,
    /// The ports and connections of a server.
    pub(crate) net: crate::net::Net,
}

/// One call's local slots.
pub type Frame = Vec<Value>;

impl<'a> Interp<'a> {
    pub fn new(
        prog: &'a TProgram,
        file: &'a Sources,
        input: &'a mut dyn std::io::BufRead,
        out: &'a mut dyn Write,
        outside: &'a mut crate::Outside,
        steps: Option<u64>,
    ) -> Interp<'a> {
        Interp {
            prog,
            file,
            input,
            out,
            depth: 0,
            steps,
            lent_back: Vec::new(),
            done: 0,
            starts: Vec::new(),
            spec: 0,
            held: 0,
            sched: None,
            outside,
            explain: false,
            comparison: None,
            net: Default::default(),
        }
    }

    pub fn trap(&self, span: Span, msg: impl AsRef<str>) -> Flow {
        Flow::Trap(trap_message(self.file, span, msg.as_ref()))
    }

    /// Check a value against the predicate of refinement type `ty` (any
    /// other type has none).
    pub fn refined(&mut self, ty: &Ty, v: Value, span: Span) -> R {
        if let Some(r) = self.prog.refinement(ty) {
            let (pred, text) = (r.pred, r.text.clone());
            if !self.call(pred, vec![v.clone()], span)?.bool() {
                let msg = format!("refinement of `{}` failed: {text}", self.prog.ty_name(ty));
                return Err(self.trap(span, msg));
            }
        }
        Ok(v)
    }

    /// Spend one step of a limited run.
    pub fn step(&mut self) -> Result<(), Flow> {
        match &mut self.steps {
            Some(0) => Err(Flow::OutOfSteps),
            Some(n) => {
                *n -= 1;
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Evaluate a contract's expression, without counting steps.
    pub fn spec_eval(&mut self, frame: &mut Frame, id: TExprId) -> R {
        self.spec += 1;
        let v = self.eval(frame, id);
        self.spec -= 1;
        v
    }

    /// Call a function: check `requires`, save `old` values, run the body,
    /// then check `ensures`.
    pub fn call(&mut self, id: FnId, args: Vec<Value>, call_site: Span) -> R {
        let f = self.prog.func(id);
        self.step()?;
        if self.spec == 0 {
            self.done += 1;
        }
        self.starts.push(self.done);
        if self.depth >= MAX_CALL_DEPTH {
            return Err(self.trap(
                call_site,
                format!("stack overflow: more than {MAX_CALL_DEPTH} nested calls"),
            ));
        }
        self.depth += 1;
        let mut frame: Frame = vec![Value::Unit; f.locals.len()];
        for (slot, value) in f.params.iter().zip(args) {
            frame[slot.0 as usize] = value;
        }
        for c in &f.requires {
            if !self.spec_eval(&mut frame, c.cond)?.bool() {
                let msg = format!("requires of `{}` failed: {}", f.name, c.text);
                return Err(self.trap(call_site, msg));
            }
        }
        for (slot, e) in &f.olds {
            frame[slot.0 as usize] = self.spec_eval(&mut frame, *e)?;
        }
        let result = match self.eval(&mut frame, f.body) {
            Ok(v) | Err(Flow::Return(v)) => v,
            Err(other) => return Err(other),
        };
        let result = if f.ret == Ty::Unit {
            Value::Unit
        } else {
            result
        };
        frame[f.result.0 as usize] = result.clone();
        for c in &f.ensures {
            if !self.spec_eval(&mut frame, c.cond)?.bool() {
                let msg = format!("ensures of `{}` failed: {}", f.name, c.text);
                return Err(self.trap(c.span, msg));
            }
        }
        self.starts.pop();
        self.depth -= 1;
        self.lent_back = f
            .params
            .iter()
            .zip(&f.modes)
            .enumerate()
            .filter(|(_, (_, m))| **m == ParamMode::Mut)
            .map(|(i, (p, _))| (i, frame[p.0 as usize].clone()))
            .collect();
        Ok(result)
    }

    pub fn eval(&mut self, frame: &mut Frame, id: TExprId) -> R {
        let e = self.prog.expr(id);
        // Calls nest deep, and an unoptimized build gives a function room
        // for all of its arms at once: so each kind has a function of its
        // own, and this one stays small.
        match &e.kind {
            TExprKind::Unsafe { lowered, .. } => self.eval(frame, *lowered),
            TExprKind::Call(f, args) => self.call_expr(frame, *f, args, e.span),
            TExprKind::Block(items) => {
                let v = self.block(frame, items)?;
                Ok(if e.ty == Ty::Unit { Value::Unit } else { v })
            }
            TExprKind::If(..)
            | TExprKind::Match(..)
            | TExprKind::Loop { .. }
            | TExprKind::Quantified { .. } => self.control(frame, id),
            TExprKind::Let(..)
            | TExprKind::Assign(..)
            | TExprKind::Return(..)
            | TExprKind::Break
            | TExprKind::Todo
            | TExprKind::Continue
            | TExprKind::Assert(..) => self.statement(frame, id),
            TExprKind::Neg(..)
            | TExprKind::Not(..)
            | TExprKind::Arith(..)
            | TExprKind::CtEq(..)
            | TExprKind::Compare(..)
            | TExprKind::Chain(..)
            | TExprKind::And(..)
            | TExprKind::Or(..)
            | TExprKind::Implies(..)
            | TExprKind::Near(..)
            | TExprKind::Refine(..)
            | TExprKind::Convert(..)
            | TExprKind::TryInto(..) => self.operation(frame, id),
            _ => self.value(frame, id),
        }
    }

    fn call_expr(&mut self, frame: &mut Frame, f: FnId, args: &[TExprId], span: Span) -> R {
        let mut values = Vec::with_capacity(args.len());
        for a in args {
            values.push(self.eval(frame, *a)?);
        }
        let result = self.call(f, values, span)?;
        // `&mut` arguments: the caller's place gets the final value
        // (no other access is possible during the call).
        for (i, v) in std::mem::take(&mut self.lent_back) {
            self.write_place(frame, args[i], v)?;
        }
        Ok(result)
    }

    fn block(&mut self, frame: &mut Frame, items: &[TExprId]) -> R {
        let mut last = Value::Unit;
        for item in items {
            last = self.eval(frame, *item)?;
        }
        Ok(last)
    }

    /// Check an index against an array length.
    pub fn bounds(&self, i: i64, len: usize, span: Span) -> Result<usize, Flow> {
        if i < 0 || i as u64 >= len as u64 {
            return Err(self.trap(
                span,
                format!("index {i} is out of bounds for an array of length {len}"),
            ));
        }
        Ok(i as usize)
    }
}
