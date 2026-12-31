//! Values drawn by type from a fixed random number generator: the
//! arguments of property tests and the inputs of random tests.

use crate::eval::Interp;
use crate::value::Value;
use std::cell::RefCell;
use std::rc::Rc;
use veree_ast::tast::*;

pub(crate) enum Gen {
    Value(Value),
    /// A refinement turned every candidate away.
    Rejected,
    Unsupported,
}

pub(crate) fn generate(x: &mut Interp, rng: &mut Rng, ty: &Ty, depth: usize) -> Gen {
    let prog = x.prog;
    match ty {
        Ty::I64 => Gen::Value(Value::Int(rng.int(i64::MIN, i64::MAX))),
        Ty::I32 => Gen::Value(Value::Int(rng.int(i32::MIN as i64, i32::MAX as i64))),
        Ty::Bool => Gen::Value(Value::Bool(rng.below(2) == 0)),
        Ty::F64 => {
            const FLOATS: [f64; 8] = [0.0, 1.0, -1.0, 0.5, 2.5, -3.25, 100.0, 0.001];
            Gen::Value(Value::Float(
                FLOATS[rng.below(FLOATS.len() as u64) as usize],
            ))
        }
        Ty::Str => {
            const STRS: [&str; 5] = ["", "a", "hello", "a b", "x:y"];
            Gen::Value(Value::Str(
                STRS[rng.below(STRS.len() as u64) as usize].into(),
            ))
        }
        Ty::Unit => Gen::Value(Value::Unit),
        Ty::Array(elem) => {
            let len = if depth > 2 { 0 } else { rng.below(5) };
            let mut items = Vec::new();
            for _ in 0..len {
                match generate(x, rng, elem, depth + 1) {
                    Gen::Value(v) => items.push(v),
                    other => return other,
                }
            }
            Gen::Value(Value::Array(Rc::new(RefCell::new(items))))
        }
        Ty::Option(t) => variant(x, rng, depth, &[vec![], vec![(**t).clone()]]),
        Ty::Result(t, e) => variant(x, rng, depth, &[vec![(**t).clone()], vec![(**e).clone()]]),
        Ty::Struct(id) => {
            let TypeDef::Struct { fields, .. } = prog.type_def(*id) else {
                return Gen::Unsupported;
            };
            if depth > 3 {
                return Gen::Unsupported;
            }
            let mut values = Vec::new();
            for f in fields {
                match generate(x, rng, &f.ty, depth + 1) {
                    Gen::Value(v) => values.push(v),
                    other => return other,
                }
            }
            Gen::Value(Value::Struct(values))
        }
        Ty::Sum(id) => {
            let TypeDef::Sum { variants, .. } = prog.type_def(*id) else {
                return Gen::Unsupported;
            };
            let shapes: Vec<Vec<Ty>> = variants
                .iter()
                .map(|v| v.fields.iter().map(|f| f.ty.clone()).collect())
                .collect();
            variant(x, rng, depth, &shapes)
        }
        Ty::Distinct(id) => {
            let TypeDef::Distinct { base, refine, .. } = prog.type_def(*id) else {
                return Gen::Unsupported;
            };
            let (base, refine) = (base.clone(), refine.clone());
            for _ in 0..20 {
                let v = match generate(x, rng, &base, depth) {
                    Gen::Value(v) => v,
                    other => return other,
                };
                let Some(r) = &refine else {
                    return Gen::Value(v);
                };
                if refined(x, r.pred, &v) {
                    return Gen::Value(v);
                }
            }
            Gen::Rejected
        }
        _ => Gen::Unsupported,
    }
}

/// One of the variants, each the types of its fields. Deep values take a
/// variant without fields where there is one.
fn variant(x: &mut Interp, rng: &mut Rng, depth: usize, shapes: &[Vec<Ty>]) -> Gen {
    let leaf = shapes.iter().position(|fields| fields.is_empty());
    let tag = match leaf {
        Some(i) if depth > 2 => i,
        _ => rng.below(shapes.len() as u64) as usize,
    };
    let mut values = Vec::new();
    for ty in &shapes[tag] {
        match generate(x, rng, ty, depth + 1) {
            Gen::Value(v) => values.push(v),
            other => return other,
        }
    }
    Gen::Value(Value::Variant(tag as u32, values))
}

/// Whether predicate `pred` of a refinement type holds for `v`.
fn refined(x: &mut Interp, pred: FnId, v: &Value) -> bool {
    let span = x.prog.func(pred).span;
    matches!(x.call(pred, vec![v.clone()], span), Ok(Value::Bool(true)))
}

/// Whether every refined part of `v`, of type `ty`, is one its type
/// allows: what a smaller value must still be.
pub(crate) fn allowed(x: &mut Interp, v: &Value, ty: &Ty) -> bool {
    let prog = x.prog;
    match (v, ty) {
        (_, Ty::Distinct(id)) => match prog.type_def(*id) {
            TypeDef::Distinct { base, refine, .. } => {
                let (base, refine) = (base.clone(), refine.clone());
                allowed(x, v, &base) && refine.is_none_or(|r| refined(x, r.pred, v))
            }
            _ => true,
        },
        (Value::Array(items), Ty::Array(elem)) => {
            items.borrow().iter().all(|i| allowed(x, i, elem))
        }
        (Value::Variant(_, f), Ty::Option(t)) => f.iter().all(|v| allowed(x, v, t)),
        (Value::Variant(tag, f), Ty::Result(t, e)) => {
            let side = if *tag == 0 { t } else { e };
            f.iter().all(|v| allowed(x, v, side))
        }
        (Value::Struct(values), Ty::Struct(id)) => match prog.type_def(*id) {
            TypeDef::Struct { fields, .. } => {
                values.iter().zip(fields).all(|(v, f)| allowed(x, v, &f.ty))
            }
            _ => true,
        },
        (Value::Variant(tag, values), Ty::Sum(id)) => match prog.type_def(*id) {
            TypeDef::Sum { variants, .. } => values
                .iter()
                .zip(&variants[*tag as usize].fields)
                .all(|(v, f)| allowed(x, v, &f.ty)),
            _ => true,
        },
        _ => true,
    }
}

/// A small, fixed random number generator (xorshift), seeded by text.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: &str) -> Rng {
        // FNV-1a.
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in seed.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
        Rng(h | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    /// An integer in `lo..=hi`: mostly small, sometimes larger, and now and
    /// then an extreme, where overflows hide.
    fn int(&mut self, lo: i64, hi: i64) -> i64 {
        let pick = match self.below(20) {
            0 => [lo, hi, lo + 1, hi - 1][self.below(4) as usize],
            1..=4 => self.below(2_001) as i64 - 1_000,
            _ => self.below(41) as i64 - 20,
        };
        pick.clamp(lo, hi)
    }
}
