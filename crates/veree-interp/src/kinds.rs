//! The kinds of expressions `Interp::eval` sorts out: statements,
//! operations and values.

use crate::eval::{Flow, Frame, Interp, R};
use crate::value::Value;
use std::cell::RefCell;
use std::rc::Rc;
use veree_ast::tast::bits;
use veree_ast::tast::*;

impl Interp<'_> {
    /// A statement.
    pub fn statement(&mut self, frame: &mut Frame, id: TExprId) -> R {
        let e = self.prog.expr(id);
        let span = e.span;
        Ok(match &e.kind {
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
                if !self.asserted(frame, c)? {
                    return Err(self.trap(c.span, c.failure()));
                }
                Value::Unit
            }
            _ => unreachable!("not a statement: {:?}", e.kind),
        })
    }

    /// An operation on values.
    pub fn operation(&mut self, frame: &mut Frame, id: TExprId) -> R {
        let e = self.prog.expr(id);
        let span = e.span;
        Ok(match &e.kind {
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
            TExprKind::Implies(l, r) => {
                Value::Bool(!self.eval(frame, *l)?.bool() || self.eval(frame, *r)?.bool())
            }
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
            _ => unreachable!("not an operation: {:?}", e.kind),
        })
    }

    /// Every other expression.
    pub fn value(&mut self, frame: &mut Frame, id: TExprId) -> R {
        let e = self.prog.expr(id);
        let span = e.span;
        Ok(match &e.kind {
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
            TExprKind::Print(v) => {
                let text = self.eval(frame, *v)?.display();
                self.print_line(text, span)?
            }
            TExprKind::ReadLine => self.read_line(span)?,
            TExprKind::Random(lo, hi) => {
                let lo = self.eval(frame, *lo)?.int();
                let hi = self.eval(frame, *hi)?.int();
                self.random(lo, hi, span)?
            }
            TExprKind::Now => self.now()?,
            TExprKind::TableKey => Value::Int(self.outside.table_key),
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
                    let msg = veree_ast::tast::outside::byte_out_of_bounds(i, bytes.len() as i64);
                    return Err(self.trap(span, msg));
                }
                Value::Int(i64::from(bytes[i as usize]))
            }
            TExprKind::Bits(op, a, b) => {
                let width = if self.prog.expr(*a).ty == Ty::I32 {
                    32
                } else {
                    64
                };
                let x = self.eval(frame, *a)?.int();
                let y = match b {
                    Some(b) => self.eval(frame, *b)?.int(),
                    None => 0,
                };
                if op.is_shift() && !(0..i64::from(width)).contains(&y) {
                    return Err(self.trap(span, bits::shift_out_of_range(y, width)));
                }
                Value::Int(op.apply(x, y, width))
            }
            TExprKind::Text(op, v) => {
                let s = self.eval(frame, *v)?;
                match &s {
                    Value::Array(bytes) => crate::text::from_bytes(&bytes.borrow()),
                    s => crate::text::apply(*op, &s.text()),
                }
            }
            TExprKind::Steps => Value::Int(self.done - self.starts.last().copied().unwrap_or(0)),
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
            TExprKind::Extern(f) => {
                let name = &self.prog.func(*f).name;
                let msg = format!("`{name}` is a C function: build with `veree build --target c`");
                return Err(self.trap(span, msg));
            }
            TExprKind::Error => unreachable!("checked programs contain no errors"),
            TExprKind::Closure(_) => unreachable!("the checker lowers function values"),
            TExprKind::Hash(..) => unreachable!("the checker makes hashes calls"),
            // The other functions evaluate these.
            TExprKind::Let(..)
            | TExprKind::Assign(..)
            | TExprKind::Return(..)
            | TExprKind::Break
            | TExprKind::Todo
            | TExprKind::Continue
            | TExprKind::Assert(..)
            | TExprKind::Neg(..)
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
            | TExprKind::TryInto(..)
            | TExprKind::Unsafe { .. }
            | TExprKind::Call(..)
            | TExprKind::Block(..)
            | TExprKind::If(..)
            | TExprKind::Match(..)
            | TExprKind::Loop { .. }
            | TExprKind::Quantified { .. } => unreachable!("not a value: {:?}", e.kind),
        })
    }
}
