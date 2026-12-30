//! Slices, `push`, `pop`, `Str.join`, and structural equality.

use crate::eval::{Flow, Frame, Interp, R};
use crate::value::Value;
use std::cell::RefCell;
use std::rc::Rc;
use veree_ast::tast::*;
use veree_diagnostics::Span;

impl Interp<'_> {
    /// `base[lo..hi]`: a copy of part of an array or a string.
    pub fn slice(
        &mut self,
        frame: &mut Frame,
        base: TExprId,
        lo: Option<TExprId>,
        hi: Option<TExprId>,
        span: Span,
    ) -> R {
        let b = self.eval(frame, base)?;
        let lo = match lo {
            Some(e) => Some(self.eval(frame, e)?.int()),
            None => None,
        };
        let hi = match hi {
            Some(e) => Some(self.eval(frame, e)?.int()),
            None => None,
        };
        match b {
            Value::Array(items) => {
                let items = items.borrow();
                let (l, h) = self.slice_bounds(lo, hi, items.len(), "an array", span)?;
                // Elements that hold arrays are copied: each has one owner.
                let part = items[l..h].iter().map(Value::deep_clone).collect();
                Ok(Value::Array(Rc::new(RefCell::new(part))))
            }
            Value::Str(s) => {
                let (l, h) = self.slice_bounds(lo, hi, s.len(), "a string", span)?;
                if !s.is_char_boundary(l) || !s.is_char_boundary(h) {
                    let msg =
                        format!("slice {l}..{h} of a string does not fall on character boundaries");
                    return Err(self.trap(span, msg));
                }
                Ok(Value::Str(s[l..h].into()))
            }
            other => unreachable!("checked program: slicing {other:?}"),
        }
    }

    /// The bounds of a slice of a value of length `len`: missing bounds are
    /// the start and the end, and `0 <= lo <= hi <= len`.
    fn slice_bounds(
        &self,
        lo: Option<i64>,
        hi: Option<i64>,
        len: usize,
        what: &str,
        span: Span,
    ) -> Result<(usize, usize), Flow> {
        let len_i = len as i64;
        let l = lo.unwrap_or(0);
        let h = hi.unwrap_or(len_i);
        if l < 0 || h < l || h > len_i {
            let msg = format!("slice {l}..{h} is out of bounds for {what} of length {len}");
            return Err(self.trap(span, msg));
        }
        Ok((l as usize, h as usize))
    }

    pub fn push(&mut self, frame: &mut Frame, arr: TExprId, value: TExprId) -> R {
        let Value::Array(items) = self.eval(frame, arr)? else {
            unreachable!("checked program: push to an array")
        };
        let v = self.eval(frame, value)?;
        items.borrow_mut().push(v);
        Ok(Value::Unit)
    }

    pub fn pop(&mut self, frame: &mut Frame, arr: TExprId) -> R {
        let Value::Array(items) = self.eval(frame, arr)? else {
            unreachable!("checked program: pop from an array")
        };
        let last = items.borrow_mut().pop();
        Ok(match last {
            Some(v) => Value::Variant(1, vec![v]),
            None => Value::Variant(0, vec![]),
        })
    }

    pub fn join(&mut self, frame: &mut Frame, parts: TExprId, sep: TExprId) -> R {
        let Value::Array(items) = self.eval(frame, parts)? else {
            unreachable!("checked program: joining an array")
        };
        let Value::Str(sep) = self.eval(frame, sep)? else {
            unreachable!("checked program: a string separator")
        };
        let parts: Vec<String> = items.borrow().iter().map(|v| v.display()).collect();
        for _ in &parts {
            self.step()?;
        }
        Ok(Value::Str(parts.join(&sep).into()))
    }
}

/// Structural equality: numbers by value (so `NaN != NaN`), arrays element
/// by element, structs field by field, variants by tag and then fields.
pub fn equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Float(x), Value::Float(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Unit, Value::Unit) => true,
        (Value::Array(x), Value::Array(y)) => all_equal(&x.borrow(), &y.borrow()),
        (Value::Struct(x), Value::Struct(y)) => all_equal(x, y),
        (Value::Variant(s, x), Value::Variant(t, y)) => s == t && all_equal(x, y),
        _ => unreachable!("checked program: comparing values of different types"),
    }
}

fn all_equal(xs: &[Value], ys: &[Value]) -> bool {
    xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| equal(x, y))
}
