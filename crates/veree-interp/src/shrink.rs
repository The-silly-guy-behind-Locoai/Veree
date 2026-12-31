//! Making a failing input smaller: each value is replaced by simpler ones,
//! in a fixed order, while the run still fails, within a fixed number of
//! runs. The same input always shrinks the same way.

use crate::value::Value;
use std::cell::RefCell;
use std::rc::Rc;
use veree_ast::tast::{TProgram, Ty, TypeDef};

/// The most runs one shrinking may take.
pub(crate) const SHRINK_RUNS: usize = 1000;

/// Make `args`, of types `tys`, smaller while `fails` says they still
/// fail. The arguments marked in `fixed` stay (a test's seed).
pub(crate) fn shrink(
    prog: &TProgram,
    args: &mut Vec<Value>,
    tys: &[Ty],
    fixed: &[bool],
    mut fails: impl FnMut(&[Value]) -> bool,
) {
    let mut runs = 0;
    'smaller: loop {
        for i in 0..args.len() {
            if fixed.get(i) == Some(&true) {
                continue;
            }
            for candidate in candidates(prog, &args[i], &tys[i]) {
                if runs == SHRINK_RUNS {
                    return;
                }
                runs += 1;
                let mut trial = args.clone();
                trial[i] = candidate;
                if fails(&trial) {
                    *args = trial;
                    continue 'smaller;
                }
            }
        }
        return;
    }
}

fn array(items: Vec<Value>) -> Value {
    Value::Array(Rc::new(RefCell::new(items)))
}

fn text(chars: &[char]) -> Value {
    Value::Str(chars.iter().collect::<String>().into())
}

/// Simpler values than `v`, the simplest first. Each is nearer to 0,
/// shorter, or a simpler variant, so shrinking ends.
fn candidates(prog: &TProgram, v: &Value, ty: &Ty) -> Vec<Value> {
    match (v, ty) {
        (_, Ty::Distinct(id)) => match prog.type_def(*id) {
            TypeDef::Distinct { base, .. } => candidates(prog, v, base),
            _ => Vec::new(),
        },
        (Value::Int(n), _) => {
            let mut out = Vec::new();
            if *n != 0 {
                out.push(Value::Int(0));
                let mut d = n / 2;
                while d != 0 {
                    out.push(Value::Int(n - d));
                    d /= 2;
                }
            }
            out
        }
        (Value::Bool(true), _) => vec![Value::Bool(false)],
        // 0, then 1 and -1 when they are nearer to 0.
        (Value::Float(x), _) => [0.0f64, 1.0, -1.0]
            .into_iter()
            .filter(|c| c.abs() < x.abs())
            .map(Value::Float)
            .collect(),
        (Value::Str(s), _) => {
            let chars: Vec<char> = s.chars().collect();
            let n = chars.len();
            let mut out = Vec::new();
            if n > 0 {
                out.push(text(&[]));
            }
            if n > 1 {
                out.push(text(&chars[..n / 2]));
                out.push(text(&chars[n / 2..]));
                for i in 0..n {
                    let mut rest = chars.clone();
                    rest.remove(i);
                    out.push(text(&rest));
                }
            }
            out
        }
        (Value::Array(items), Ty::Array(elem)) => {
            let items = items.borrow();
            let n = items.len();
            let mut out = Vec::new();
            if n > 0 {
                out.push(array(Vec::new()));
            }
            if n > 1 {
                out.push(array(items[..n / 2].to_vec()));
                out.push(array(items[n / 2..].to_vec()));
                for i in 0..n {
                    let mut rest = items.clone();
                    rest.remove(i);
                    out.push(array(rest));
                }
            }
            for i in 0..n {
                for c in candidates(prog, &items[i], elem) {
                    let mut changed = items.clone();
                    changed[i] = c;
                    out.push(array(changed));
                }
            }
            out
        }
        (Value::Variant(1, fields), Ty::Option(t)) => {
            let mut out = vec![Value::Variant(0, vec![])];
            if let Some(x) = fields.first() {
                for c in candidates(prog, x, t) {
                    out.push(Value::Variant(1, vec![c]));
                }
            }
            out
        }
        (Value::Variant(tag, fields), Ty::Result(t, e)) => {
            let side = if *tag == 0 { t } else { e };
            match fields.first() {
                Some(x) => candidates(prog, x, side)
                    .into_iter()
                    .map(|c| Value::Variant(*tag, vec![c]))
                    .collect(),
                None => Vec::new(),
            }
        }
        (Value::Struct(values), Ty::Struct(id)) => match prog.type_def(*id) {
            TypeDef::Struct { fields, .. } => {
                let tys: Vec<&Ty> = fields.iter().map(|f| &f.ty).collect();
                in_fields(prog, values, &tys, Value::Struct)
            }
            _ => Vec::new(),
        },
        (Value::Variant(tag, values), Ty::Sum(id)) => {
            let TypeDef::Sum { variants, .. } = prog.type_def(*id) else {
                return Vec::new();
            };
            let held = &variants[*tag as usize].fields;
            // Variants without fields: any of them for a variant with
            // fields, an earlier one for one without.
            let last = if held.is_empty() {
                *tag as usize
            } else {
                variants.len()
            };
            let mut out: Vec<Value> = (0..last)
                .filter(|&i| variants[i].fields.is_empty())
                .map(|i| Value::Variant(i as u32, vec![]))
                .collect();
            // A part of a tree in place of the tree.
            for (f, x) in held.iter().zip(values) {
                if f.ty == *ty {
                    out.push(x.clone());
                }
            }
            let tys: Vec<&Ty> = held.iter().map(|f| &f.ty).collect();
            let tag = *tag;
            out.extend(in_fields(prog, values, &tys, |v| Value::Variant(tag, v)));
            out
        }
        _ => Vec::new(),
    }
}

/// `values` with one of them made simpler, put together by `whole`.
fn in_fields(
    prog: &TProgram,
    values: &[Value],
    tys: &[&Ty],
    whole: impl Fn(Vec<Value>) -> Value,
) -> Vec<Value> {
    let mut out = Vec::new();
    for (i, ty) in tys.iter().enumerate() {
        for c in candidates(prog, &values[i], ty) {
            let mut changed = values.to_vec();
            changed[i] = c;
            out.push(whole(changed));
        }
    }
    out
}
