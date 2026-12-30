//! Function values before the checker lowers them.
//!
//! `fn(x: i64) -> i64: x * k` is a function lifted out of the code around
//! it, with the names it uses from there (`k`) as its first parameters;
//! the value holds their copies. The checker then turns each function type
//! into a sum type: one variant per lambda or named function used as a
//! value, its fields the copies, and a call of a value into a call of a
//! function that matches on the variant and calls the one it names.

use super::{FnId, TExprId};

#[derive(Clone, Debug)]
pub enum Closure {
    /// A lambda: the lifted function and the values it copies, in the
    /// order of the function's first parameters.
    Lambda { func: FnId, captures: Vec<TExprId> },
    /// A named function used as a value.
    Named(FnId),
    /// `f(a, b)` where `f` is a function value.
    Call(TExprId, Vec<TExprId>),
}
