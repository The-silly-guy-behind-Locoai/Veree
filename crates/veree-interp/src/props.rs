//! Property tests generated from contracts: call a function with many
//! generated arguments, keep the ones its `requires` accepts, and report
//! the first call that traps (a broken `ensures`, an overflow, an index out
//! of bounds). Arguments come from a fixed seed, so a run repeats exactly.

use crate::eval::{Flow, Interp};
use crate::value::Value;
use std::cell::RefCell;
use std::rc::Rc;
use veree_ast::tast::*;
use veree_diagnostics::{Sources, str_literal};

/// What property testing found for one function.
#[derive(Debug, Clone, PartialEq)]
pub enum Property {
    /// Every accepted call that finished kept its contract: how many were
    /// tried, how many the `requires` turned away and how many took more
    /// than [`CALL_STEPS`].
    Passed {
        tried: usize,
        rejected: usize,
        long: usize,
    },
    /// A call that traps, as source text, and the trap.
    Failed { call: String, message: String },
    /// Not tested, and why.
    Skipped(String),
}

/// Calls, loop iterations, values tried by a `forall` and parts joined that
/// one generated call may take. One that takes more shows nothing: a count
/// of 2^62 is slow, not wrong.
pub const CALL_STEPS: u64 = 100_000;

/// Test `f` with `tries` generated calls.
pub fn property(
    prog: &TProgram,
    file: &Sources,
    f: FnId,
    tries: usize,
    steps: &mut u64,
) -> Property {
    let func = prog.func(f);
    let mut rng = Rng::new(&func.name);
    let mut input: &[u8] = b"";
    let mut sink = std::io::sink();
    let (mut rejected, mut long) = (0, 0);
    for _ in 0..tries {
        let mut outside = crate::Outside::test();
        let mut x = Interp::new(
            prog,
            file,
            &mut input,
            &mut sink,
            &mut outside,
            Some(CALL_STEPS),
        );
        let mut args = Vec::new();
        let mut texts = Vec::new();
        let mut ok = true;
        for p in &func.params {
            let ty = &func.locals[p.0 as usize].ty;
            match generate(&mut x, &mut rng, ty, 0) {
                Gen::Value(v, t) => {
                    args.push(v);
                    texts.push(t);
                }
                Gen::Rejected => ok = false,
                Gen::Unsupported => {
                    let ty = prog.ty_name(ty);
                    return Property::Skipped(format!("no values are generated for `{ty}`"));
                }
            }
        }
        let call = call_text(func, &texts);
        if !ok || !x.accepts(func, &args) {
            rejected += 1;
            continue;
        }
        let before = x.done;
        let done = x.call(f, args, func.span);
        *steps += (x.done - before) as u64;
        match done {
            Ok(_) => {}
            Err(Flow::Trap(message)) => return Property::Failed { call, message },
            Err(Flow::OutOfSteps) => long += 1,
            Err(Flow::Exit(code)) => {
                let message = format!("ended the program with exit code {code}");
                return Property::Failed { call, message };
            }
            Err(_) => unreachable!("break, continue and return never leave a function"),
        }
    }
    if rejected == tries {
        return Property::Skipped("no generated input met its `requires`".into());
    }
    if rejected + long == tries {
        return Property::Skipped(format!("no call finished in {CALL_STEPS} steps"));
    }
    Property::Passed {
        tried: tries,
        rejected,
        long,
    }
}

/// A call as source text: `f(1, 2)`, or `recv.m(1)` for a method.
fn call_text(f: &TFn, args: &[String]) -> String {
    let is_method = f
        .params
        .first()
        .is_some_and(|p| f.locals[p.0 as usize].name == "self");
    match f.name.rsplit_once('.') {
        Some((_, method)) if is_method && !args.is_empty() => {
            format!("{}.{method}({})", args[0], args[1..].join(", "))
        }
        _ => format!("{}({})", f.name, args.join(", ")),
    }
}

impl Interp<'_> {
    /// Whether `args` meet `f`'s `requires`. A `requires` that traps
    /// turns the input away too.
    fn accepts(&mut self, f: &TFn, args: &[Value]) -> bool {
        let mut frame = vec![Value::Unit; f.locals.len()];
        for (slot, v) in f.params.iter().zip(args) {
            frame[slot.0 as usize] = v.clone();
        }
        f.requires
            .iter()
            .all(|c| matches!(self.spec_eval(&mut frame, c.cond), Ok(Value::Bool(true))))
    }
}

enum Gen {
    Value(Value, String),
    /// A refinement turned every candidate away.
    Rejected,
    Unsupported,
}

fn generate(x: &mut Interp, rng: &mut Rng, ty: &Ty, depth: usize) -> Gen {
    let prog = x.prog;
    match ty {
        Ty::I64 => {
            let n = rng.int(i64::MIN, i64::MAX);
            Gen::Value(Value::Int(n), n.to_string())
        }
        Ty::I32 => {
            let n = rng.int(i32::MIN as i64, i32::MAX as i64);
            Gen::Value(Value::Int(n), n.to_string())
        }
        Ty::Bool => {
            let b = rng.below(2) == 0;
            Gen::Value(Value::Bool(b), b.to_string())
        }
        Ty::F64 => {
            const FLOATS: [f64; 8] = [0.0, 1.0, -1.0, 0.5, 2.5, -3.25, 100.0, 0.001];
            let v = FLOATS[rng.below(FLOATS.len() as u64) as usize];
            Gen::Value(Value::Float(v), format!("{v:?}"))
        }
        Ty::Str => {
            const STRS: [&str; 5] = ["", "a", "hello", "a b", "x:y"];
            let s = STRS[rng.below(STRS.len() as u64) as usize];
            Gen::Value(Value::Str(s.into()), str_literal(s))
        }
        Ty::Unit => Gen::Value(Value::Unit, "()".into()),
        Ty::Array(elem) => {
            let len = if depth > 2 { 0 } else { rng.below(5) };
            let mut items = Vec::new();
            let mut texts = Vec::new();
            for _ in 0..len {
                match generate(x, rng, elem, depth + 1) {
                    Gen::Value(v, t) => {
                        items.push(v);
                        texts.push(t);
                    }
                    other => return other,
                }
            }
            let v = Value::Array(Rc::new(RefCell::new(items)));
            Gen::Value(v, format!("[{}]", texts.join(", ")))
        }
        Ty::Option(t) => variant(
            x,
            rng,
            depth,
            &[("None", vec![]), ("Some", vec![("", (**t).clone())])],
        ),
        Ty::Result(t, e) => variant(
            x,
            rng,
            depth,
            &[
                ("Ok", vec![("", (**t).clone())]),
                ("Err", vec![("", (**e).clone())]),
            ],
        ),
        Ty::Struct(id) => {
            let TypeDef::Struct { name, fields } = prog.type_def(*id) else {
                return Gen::Unsupported;
            };
            if depth > 3 {
                return Gen::Unsupported;
            }
            let mut values = Vec::new();
            let mut texts = Vec::new();
            for f in fields {
                match generate(x, rng, &f.ty, depth + 1) {
                    Gen::Value(v, t) => {
                        values.push(v);
                        texts.push(format!("{}: {t}", f.name));
                    }
                    other => return other,
                }
            }
            Gen::Value(
                Value::Struct(values),
                format!("{name}({})", texts.join(", ")),
            )
        }
        Ty::Sum(id) => {
            let TypeDef::Sum { variants, .. } = prog.type_def(*id) else {
                return Gen::Unsupported;
            };
            let shapes: Vec<(&str, Vec<(&str, Ty)>)> = variants
                .iter()
                .map(|v| {
                    (
                        v.name.as_str(),
                        v.fields
                            .iter()
                            .map(|f| (f.name.as_str(), f.ty.clone()))
                            .collect(),
                    )
                })
                .collect();
            variant(x, rng, depth, &shapes)
        }
        Ty::Distinct(id) => {
            let TypeDef::Distinct { name, base, refine } = prog.type_def(*id) else {
                return Gen::Unsupported;
            };
            let (name, base, refine) = (name.clone(), base.clone(), refine.clone());
            for _ in 0..20 {
                let (v, t) = match generate(x, rng, &base, depth) {
                    Gen::Value(v, t) => (v, t),
                    other => return other,
                };
                let Some(r) = &refine else {
                    return Gen::Value(v, format!("{name}({t})"));
                };
                let span = prog.func(r.pred).span;
                if matches!(x.call(r.pred, vec![v.clone()], span), Ok(Value::Bool(true))) {
                    return Gen::Value(v, t);
                }
            }
            Gen::Rejected
        }
        _ => Gen::Unsupported,
    }
}

/// One of the variants, each a name and named fields (unnamed for
/// `Some`, `Ok` and `Err`). Deep values take a variant without fields
/// where there is one.
fn variant(x: &mut Interp, rng: &mut Rng, depth: usize, shapes: &[(&str, Vec<(&str, Ty)>)]) -> Gen {
    let leaf = shapes.iter().position(|(_, fields)| fields.is_empty());
    let tag = match leaf {
        Some(i) if depth > 2 => i,
        _ => rng.below(shapes.len() as u64) as usize,
    };
    let (name, fields) = &shapes[tag];
    let mut values = Vec::new();
    let mut texts = Vec::new();
    for (field, ty) in fields {
        match generate(x, rng, ty, depth + 1) {
            Gen::Value(v, t) if field.is_empty() => {
                values.push(v);
                texts.push(t);
            }
            Gen::Value(v, t) => {
                values.push(v);
                texts.push(format!("{field}: {t}"));
            }
            other => return other,
        }
    }
    let text = if texts.is_empty() {
        name.to_string()
    } else {
        format!("{name}({})", texts.join(", "))
    };
    Gen::Value(Value::Variant(tag as u32, values), text)
}

/// A small, fixed random number generator (xorshift), seeded by name.
struct Rng(u64);

impl Rng {
    fn new(seed: &str) -> Rng {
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
