//! Property tests generated from contracts, and `test` blocks with
//! parameters. A property calls a function with many generated arguments,
//! keeps the ones its `requires` accepts, and reports the first call that
//! traps. A random test runs once for each seed, with inputs drawn from
//! the seed. Both make a failing input smaller (shrink.rs). Inputs come
//! from fixed seeds, so a run repeats exactly.

use crate::eval::{Flow, Interp};
use crate::generate::{Gen, Rng, allowed, generate};
use crate::show::{show, show_cut};
use crate::shrink::shrink;
use crate::testrun::{Ran, run_case};
use crate::value::Value;
use crate::{Outside, Stop};
use veree_ast::tast::*;
use veree_diagnostics::Sources;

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
    /// The smallest call found that traps, as source text, its trap, and
    /// the first call that failed if it was another.
    Failed {
        call: String,
        message: String,
        first: Option<String>,
    },
    /// Not tested, and why.
    Skipped(String),
}

/// Calls, loop iterations, values tried by a `forall` and parts joined that
/// one generated call may take. One that takes more shows nothing: a count
/// of 2^62 is slow, not wrong.
pub const CALL_STEPS: u64 = 100_000;

/// The types of a function's parameters.
fn param_types(func: &TFn) -> Vec<Ty> {
    func.params
        .iter()
        .map(|p| func.locals[p.0 as usize].ty.clone())
        .collect()
}

/// How a generated call went.
enum Called {
    Done,
    Turned,
    Long,
    Failed(String),
}

/// Call `f` on `args` if they are ones it accepts.
fn call(prog: &TProgram, file: &Sources, f: FnId, args: &[Value], steps: &mut u64) -> Called {
    let func = prog.func(f);
    let mut input: &[u8] = b"";
    let mut sink = std::io::sink();
    let mut outside = Outside::sandbox();
    let mut x = Interp::new(
        prog,
        file,
        &mut input,
        &mut sink,
        &mut outside,
        Some(CALL_STEPS),
    );
    let tys = param_types(func);
    let args: Vec<Value> = args.iter().map(Value::deep_clone).collect();
    let valid = args.iter().zip(&tys).all(|(v, ty)| allowed(&mut x, v, ty));
    if !valid || !x.accepts(func, &args) {
        return Called::Turned;
    }
    let before = x.done;
    let done = x.call(f, args, func.span);
    *steps += (x.done - before) as u64;
    match done {
        Ok(_) => Called::Done,
        Err(Flow::Trap(message)) => Called::Failed(message),
        Err(Flow::OutOfSteps) => Called::Long,
        Err(Flow::Exit(code)) => Called::Failed(format!("ended the program with exit code {code}")),
        Err(_) => unreachable!("break, continue and return never leave a function"),
    }
}

/// Where a trap happened, `runtime error at FILE:LINE:COLUMN`: a smaller
/// input must fail at the same place.
fn place(message: &str) -> &str {
    message.split(": ").next().unwrap_or(message)
}

/// Test `f` with `tries` generated calls.
pub fn property(
    prog: &TProgram,
    file: &Sources,
    f: FnId,
    tries: usize,
    steps: &mut u64,
) -> Property {
    let func = prog.func(f);
    let tys = param_types(func);
    let mut rng = Rng::new(&func.name);
    let (mut rejected, mut long) = (0, 0);
    for _ in 0..tries {
        let mut args = match draw(prog, file, &mut rng, &tys) {
            Drawn::Values(args) => args,
            Drawn::Rejected => {
                rejected += 1;
                continue;
            }
            Drawn::Unsupported(ty) => {
                return Property::Skipped(format!("no values are generated for `{ty}`"));
            }
        };
        match call(prog, file, f, &args, steps) {
            Called::Done => {}
            Called::Turned => rejected += 1,
            Called::Long => long += 1,
            Called::Failed(mut message) => {
                let first = call_text(prog, func, &args);
                let at = place(&message).to_string();
                shrink(prog, &mut args, &tys, &[], |trial| {
                    match call(prog, file, f, trial, steps) {
                        Called::Failed(m) if place(&m) == at => {
                            message = m;
                            true
                        }
                        _ => false,
                    }
                });
                let smallest = call_text(prog, func, &args);
                return Property::Failed {
                    first: (first != smallest).then_some(first),
                    call: smallest,
                    message,
                };
            }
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

enum Drawn {
    Values(Vec<Value>),
    Rejected,
    /// The name of a type without generated values.
    Unsupported(String),
}

/// A value for each type.
fn draw(prog: &TProgram, file: &Sources, rng: &mut Rng, tys: &[Ty]) -> Drawn {
    let mut input: &[u8] = b"";
    let mut sink = std::io::sink();
    let mut outside = Outside::sandbox();
    let mut x = Interp::new(
        prog,
        file,
        &mut input,
        &mut sink,
        &mut outside,
        Some(CALL_STEPS),
    );
    let mut args = Vec::new();
    let mut rejected = false;
    for ty in tys {
        match generate(&mut x, rng, ty, 0) {
            Gen::Value(v) => args.push(v),
            Gen::Rejected => rejected = true,
            Gen::Unsupported => return Drawn::Unsupported(prog.ty_name(ty)),
        }
    }
    if rejected {
        Drawn::Rejected
    } else {
        Drawn::Values(args)
    }
}

/// A call as source text: `f(1, 2)`, or `recv.m(1)` for a method.
fn call_text(prog: &TProgram, f: &TFn, args: &[Value]) -> String {
    let args: Vec<String> = args
        .iter()
        .zip(param_types(f))
        .map(|(v, ty)| show(prog, v, &ty))
        .collect();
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

/// How a test with parameters went over its seeds.
pub enum Random {
    /// Every case passed: how many ran and how many seeds drew an input
    /// its types turned away.
    Passed {
        ran: u64,
        rejected: u64,
    },
    Failed(Box<Failure>),
}

/// The first case of a random test that failed, made smaller.
pub struct Failure {
    /// The smallest run that failed.
    pub ran: Ran,
    pub seed: i64,
    /// The inputs of that run, `name = value, ...`.
    pub inputs: String,
    /// The inputs as first drawn, if they were others.
    pub first: Option<String>,
}

/// `name = value` for each parameter.
fn inputs_text(prog: &TProgram, func: &TFn, args: &[Value]) -> String {
    let parts: Vec<String> = func
        .params
        .iter()
        .zip(args)
        .map(|(p, v)| {
            let local = &func.locals[p.0 as usize];
            format!("{} = {}", local.name, show_cut(prog, v, &local.ty))
        })
        .collect();
    parts.join(", ")
}

/// Which parameter of a test is the run's seed: `seed: i64`.
fn seed_param(func: &TFn) -> Option<usize> {
    func.params.iter().position(|p| {
        let local = &func.locals[p.0 as usize];
        local.name == "seed" && local.ty == Ty::I64
    })
}

/// Run the test `f`, which has parameters, once for each of the `count`
/// seeds from `start` (by default 8 seeds if it takes the seed, else 100),
/// up to the first that fails. Each run may take `limit` steps; `steps`
/// adds up those taken.
pub fn random_test(
    prog: &TProgram,
    file: &Sources,
    f: FnId,
    seeds: Option<(i64, u64)>,
    limit: u64,
    steps: &mut u64,
) -> Random {
    let func = prog.func(f);
    let tys = param_types(func);
    let seeded = seed_param(func);
    let (start, count) = seeds.unwrap_or((0, if seeded.is_some() { 8 } else { 100 }));
    let drawn: Vec<Ty> = (0..tys.len())
        .filter(|&i| Some(i) != seeded)
        .map(|i| tys[i].clone())
        .collect();
    let (mut ran, mut rejected) = (0, 0);
    for k in 0..count {
        let seed = start.wrapping_add(k as i64);
        let mut rng = Rng::new(&format!("seed {seed}"));
        let Drawn::Values(mut args) = draw(prog, file, &mut rng, &drawn) else {
            rejected += 1;
            continue;
        };
        if let Some(i) = seeded {
            args.insert(i, Value::Int(seed));
        }
        let copies = |a: &[Value]| a.iter().map(Value::deep_clone).collect();
        let done = run_case(prog, file, f, copies(&args), limit);
        *steps += done.steps;
        ran += 1;
        let Err(stop) = &done.result else {
            continue;
        };
        let stop = stop.clone();
        let first = inputs_text(prog, func, &args);
        let mut smallest = done;
        if stop != Stop::OutOfSteps {
            let mut fixed = vec![false; tys.len()];
            if let Some(i) = seeded {
                fixed[i] = true;
            }
            shrink(prog, &mut args, &tys, &fixed, |trial| {
                let mut input: &[u8] = b"";
                let mut sink = std::io::sink();
                let mut outside = Outside::sandbox();
                let mut x = Interp::new(
                    prog,
                    file,
                    &mut input,
                    &mut sink,
                    &mut outside,
                    Some(CALL_STEPS),
                );
                if !trial.iter().zip(&tys).all(|(v, t)| allowed(&mut x, v, t)) {
                    return false;
                }
                let done = run_case(prog, file, f, copies(trial), limit);
                *steps += done.steps;
                let same = match (&done.result, &stop) {
                    (Err(Stop::Trap(a)), Stop::Trap(b)) => place(&a.message) == place(&b.message),
                    (Err(a), b) => a == b,
                    _ => false,
                };
                if same {
                    smallest = done;
                }
                same
            });
        }
        let inputs = inputs_text(prog, func, &args);
        return Random::Failed(Box::new(Failure {
            first: (first != inputs).then_some(first),
            ran: smallest,
            seed,
            inputs,
        }));
    }
    Random::Passed { ran, rejected }
}
