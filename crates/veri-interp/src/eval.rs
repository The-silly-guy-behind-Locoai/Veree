//! Evaluating expressions. Evaluation order is always left to right.

use crate::value::Value;
use crate::{MAX_CALL_DEPTH, trap_message};
use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;
use veri_ast::tast::*;
use veri_diagnostics::{Sources, Span};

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
        let span = e.span;
        Ok(match &e.kind {
            TExprKind::Unsafe { lowered, .. } => return self.eval(frame, *lowered),
            TExprKind::Int(i) => Value::Int(*i),
            TExprKind::Float(f) => Value::Float(*f),
            TExprKind::Bool(b) => Value::Bool(*b),
            TExprKind::Str(s) => Value::Str(s.as_str().into()),
            TExprKind::Unit => Value::Unit,
            TExprKind::Interp(parts) => {
                let mut s = String::new();
                for p in parts {
                    match p {
                        TInterp::Text(t) => s.push_str(t),
                        TInterp::Value(v) => s.push_str(&self.eval(frame, *v)?.display()),
                    }
                }
                Value::Str(s.into())
            }
            TExprKind::Local(l) => frame[l.0 as usize].clone(),
            TExprKind::Call(f, args) => {
                let mut values = Vec::with_capacity(args.len());
                for a in args {
                    values.push(self.eval(frame, *a)?);
                }
                let result = self.call(*f, values, span)?;
                // `&mut` arguments: the caller's place gets the final value
                // (no other access is possible during the call).
                for (i, v) in std::mem::take(&mut self.lent_back) {
                    self.write_place(frame, args[i], v)?;
                }
                result
            }
            TExprKind::Print(v) => {
                let text = self.eval(frame, *v)?.display();
                self.print_line(text, span)?
            }
            TExprKind::Neg(v) => {
                let v = self.eval(frame, *v)?;
                self.negate(v, &e.ty, span)?
            }
            TExprKind::Not(v) => Value::Bool(!self.eval(frame, *v)?.bool()),
            TExprKind::Arith(op, l, r) => {
                let l = self.eval(frame, *l)?;
                let r = self.eval(frame, *r)?;
                self.arith(*op, l, r, &e.ty, span)?
            }
            TExprKind::ReadLine => self.read_line(span)?,
            TExprKind::Random(lo, hi) => {
                let lo = self.eval(frame, *lo)?.int();
                let hi = self.eval(frame, *hi)?.int();
                self.random(lo, hi, span)?
            }
            TExprKind::Now => self.now()?,
            TExprKind::System(op, args) => {
                let mut values = Vec::new();
                for a in args {
                    values.push(self.eval(frame, *a)?);
                }
                self.system(*op, values, span)?
            }
            TExprKind::Byte(s, i) => {
                let s = self.eval(frame, *s)?;
                let i = self.eval(frame, *i)?.int();
                let bytes = s.text();
                let bytes = bytes.as_bytes();
                if i < 0 || i as u64 >= bytes.len() as u64 {
                    let msg = veri_ast::tast::outside::byte_out_of_bounds(i, bytes.len() as i64);
                    return Err(self.trap(span, msg));
                }
                Value::Int(i64::from(bytes[i as usize]))
            }
            TExprKind::Text(op, v) => {
                let s = self.eval(frame, *v)?;
                crate::text::apply(*op, &s.text())
            }
            TExprKind::Steps => Value::Int(self.done - self.starts.last().copied().unwrap_or(0)),
            TExprKind::CtEq(l, r) => {
                let l = self.eval(frame, *l)?;
                let r = self.eval(frame, *r)?;
                Value::Bool(crate::ops::compare(CmpOp::Eq, &l, &r))
            }
            TExprKind::Compare(op, l, r) => {
                let l = self.eval(frame, *l)?;
                let r = self.eval(frame, *r)?;
                Value::Bool(crate::ops::compare(*op, &l, &r))
            }
            TExprKind::Chain(operands, ops) => {
                let mut left = self.eval(frame, operands[0])?;
                for (op, next) in ops.iter().zip(&operands[1..]) {
                    let right = self.eval(frame, *next)?;
                    if !crate::ops::compare(*op, &left, &right) {
                        return Ok(Value::Bool(false));
                    }
                    left = right;
                }
                Value::Bool(true)
            }
            TExprKind::And(l, r) => {
                Value::Bool(self.eval(frame, *l)?.bool() && self.eval(frame, *r)?.bool())
            }
            TExprKind::Or(l, r) => {
                Value::Bool(self.eval(frame, *l)?.bool() || self.eval(frame, *r)?.bool())
            }
            TExprKind::Array(items) => {
                let mut values = Vec::with_capacity(items.len());
                for i in items {
                    values.push(self.eval(frame, *i)?);
                }
                Value::Array(Rc::new(RefCell::new(values)))
            }
            TExprKind::Index(base, index) => {
                let Value::Array(items) = self.eval(frame, *base)? else {
                    unreachable!("checked program: indexing an array")
                };
                let i = self.eval(frame, *index)?.int();
                let items = items.borrow();
                let k = self.bounds(i, items.len(), span)?;
                items[k].clone()
            }
            TExprKind::Len(base) => match self.eval(frame, *base)? {
                Value::Array(items) => Value::Int(items.borrow().len() as i64),
                Value::Str(s) => Value::Int(s.len() as i64),
                other => unreachable!("checked program: .len of {other:?}"),
            },
            TExprKind::Slice(base, lo, hi) => self.slice(frame, *base, *lo, *hi, span)?,
            TExprKind::Push(arr, v) => self.push(frame, *arr, *v)?,
            TExprKind::Pop(arr) => self.pop(frame, *arr)?,
            TExprKind::Join(parts, sep) => self.join(frame, *parts, *sep)?,
            TExprKind::Is(v, tag) => match self.eval(frame, *v)? {
                Value::Variant(t, _) => Value::Bool(t == *tag),
                other => unreachable!("checked program: `is` on {other:?}"),
            },
            TExprKind::Implies(l, r) => {
                Value::Bool(!self.eval(frame, *l)?.bool() || self.eval(frame, *r)?.bool())
            }
            TExprKind::Field(base, i) => match self.eval(frame, *base)? {
                Value::Struct(mut fields) => fields.swap_remove(*i as usize),
                _ => unreachable!("checked program: field of a struct"),
            },
            TExprKind::Struct(fields) => {
                let mut values = Vec::with_capacity(fields.len());
                for f in fields {
                    values.push(self.eval(frame, *f)?);
                }
                Value::Struct(values)
            }
            TExprKind::Variant(tag, fields) => {
                let mut values = Vec::with_capacity(fields.len());
                for f in fields {
                    values.push(self.eval(frame, *f)?);
                }
                Value::Variant(*tag, values)
            }
            TExprKind::Wrap(v) | TExprKind::Unwrap(v) => self.eval(frame, *v)?,
            TExprKind::Clone(v) => self.eval(frame, *v)?.deep_clone(),
            TExprKind::Task(op, args) => self.task_op(frame, *op, args, span)?,
            TExprKind::Scope(body) => self.scope(frame, *body, span)?,
            TExprKind::Spawn(body) => self.spawn(frame, *body, span)?,
            TExprKind::Near(a, b, tol) => {
                let a = self.eval(frame, *a)?.float();
                let b = self.eval(frame, *b)?.float();
                let tol = self.eval(frame, *tol)?.float();
                Value::Bool((a - b).abs() <= tol)
            }
            TExprKind::Refine(v) => {
                let v = self.eval(frame, *v)?;
                self.refined(&e.ty, v, span)?
            }
            TExprKind::Convert(v) => {
                let v = self.eval(frame, *v)?;
                match e.ty {
                    Ty::F64 => Value::Float(v.int() as f64),
                    _ => v,
                }
            }
            TExprKind::TryInto(v) => {
                let i = self.eval(frame, *v)?.int();
                let fits = match &e.ty {
                    Ty::Option(t) if **t == Ty::I32 => i32::try_from(i).is_ok(),
                    _ => true,
                };
                if fits {
                    Value::Variant(1, vec![Value::Int(i)])
                } else {
                    Value::Variant(0, vec![])
                }
            }
            TExprKind::Block(items) => {
                let mut last = Value::Unit;
                for item in items {
                    last = self.eval(frame, *item)?;
                }
                if e.ty == Ty::Unit { Value::Unit } else { last }
            }
            TExprKind::Let(local, v) => {
                frame[local.0 as usize] = self.eval(frame, *v)?;
                Value::Unit
            }
            TExprKind::Assign(target, op, v) => {
                self.assign(frame, *target, *op, *v, span)?;
                Value::Unit
            }
            TExprKind::Return(v) => {
                let v = match v {
                    Some(v) => self.eval(frame, *v)?,
                    None => Value::Unit,
                };
                return Err(Flow::Return(v));
            }
            TExprKind::Break => return Err(Flow::Break),
            TExprKind::Todo => return Err(self.trap(span, TODO_REACHED)),
            TExprKind::Continue => return Err(Flow::Continue),
            TExprKind::Assert(c) => {
                if !self.spec_eval(frame, c.cond)?.bool() {
                    return Err(self.trap(c.span, c.failure()));
                }
                Value::Unit
            }
            TExprKind::If(..)
            | TExprKind::Match(..)
            | TExprKind::Loop { .. }
            | TExprKind::Quantified { .. } => {
                return self.control(frame, id);
            }
            TExprKind::Error => unreachable!("checked programs contain no errors"),
            TExprKind::Closure(_) => unreachable!("the checker lowers function values"),
            TExprKind::Hash(_) => unreachable!("the checker makes hashes calls"),
        })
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
