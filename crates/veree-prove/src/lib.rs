//! `veree prove`: show with the Z3 solver that a checked program's runtime
//! checks can never fail.
//!
//! Every check the interpreter and the C code make at runtime becomes a
//! proof goal: `requires` at each call, `ensures`, loop invariants and
//! `decreases`, `assert`, integer overflow, division by zero and bounds.
//! Each function is proved on its own, assuming its `requires` and the
//! contracts of the functions it calls. A goal is proved, refuted with a
//! counterexample (the parameters' values), or left unknown.

mod after;
mod bits;
mod cache;
mod calls;
mod control;
mod counters;
mod digits;
mod exec;
mod exprs;
pub mod floats;
mod heap;
mod joins;
mod loops;
pub mod model;
mod names;
mod possible;
mod remainder;
mod repeats;
mod smt;
mod solver;
mod sorts;
pub mod strength;
mod tasks;
mod text;
mod values;
mod views;
mod walk;

use exec::{Exec, State};
pub use solver::program as z3_program;
use std::collections::{BTreeMap, BTreeSet};
use veree_ast::tast::*;
use veree_diagnostics::{Sources, Span};

/// One proof goal and what became of it.
#[derive(Debug, Clone)]
pub struct Goal {
    /// The function being proved.
    pub function: String,
    /// Its name in messages: for the code of a view, the view's.
    pub shown: String,
    /// What must hold, as a sentence: "`a + b` stays within i64".
    pub message: String,
    pub span: Span,
    pub status: Status,
    /// The runtime check this goal is about.
    pub check: Check,
    /// Other checks with the same place and message (copies of one piece
    /// of source, such as a macro's body or a recursive call's measure),
    /// reported as this goal: they are proved when it is.
    pub also: Vec<Check>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Proved,
    /// Refuted, with values that break the goal.
    Failed(Counterexample),
    /// Not decided: the solver gave up (`None`), or the goal is about
    /// something the prover does not model (why, as a sentence).
    Unknown(Option<String>),
    /// Nothing can be proved about a function that can never run.
    Impossible,
}

/// Values that make a goal fail, as `(name, value)` pairs.
#[derive(Debug, Clone, PartialEq)]
pub struct Counterexample {
    /// The function's parameters.
    pub inputs: Vec<(String, String)>,
    /// For a goal inside a loop body: the values at the start of an
    /// iteration (that satisfy the invariants) from which it fails.
    pub iteration: Vec<(String, String)>,
    /// The failing call as Veree source (`next(2147483647)`), when the
    /// function can be called from `main` and every input written down.
    pub call: Option<String>,
}

/// Prove every function of `prog`. Goals come in source order, one per
/// check (a check reached on several paths keeps its worst result).
pub fn prove(prog: &TProgram, sources: &Sources) -> Result<Vec<Goal>, String> {
    prove_only(prog, sources, |_| true)
}

/// Prove the functions `which` selects (each proof uses only the
/// contracts of the functions it calls, so the others can be left out).
pub fn prove_only(
    prog: &TProgram,
    sources: &Sources,
    which: impl Fn(FnId) -> bool,
) -> Result<Vec<Goal>, String> {
    prove_with(prog, sources, which, false)
}

/// Of the functions `candidates`, those whose every goal in the body is
/// proved with every `i64` value kept within ±(2^53 - 1), arguments
/// included: given such arguments, their bodies compute exactly with
/// JavaScript numbers, and none of their checks can fail. (An `ensures`
/// is checked by the wrapper, on the same result, so it need not be.)
pub fn fits_numbers(
    prog: &TProgram,
    sources: &Sources,
    candidates: &[FnId],
) -> Result<Vec<FnId>, String> {
    let mut out = Vec::new();
    for &f in candidates {
        let goals = prove_with(prog, sources, |id| id == f, true)?;
        let ensures = |c: &Check| {
            prog.func(f)
                .ensures
                .iter()
                .any(|e| *c == Check::Contract(e.cond))
        };
        let in_body = |g: &&Goal| !ensures(&g.check) || g.also.iter().any(|c| !ensures(c));
        if goals
            .iter()
            .filter(in_body)
            .all(|g| g.status == Status::Proved)
        {
            out.push(f);
        }
    }
    Ok(out)
}

fn prove_with(
    prog: &TProgram,
    sources: &Sources,
    which: impl Fn(FnId) -> bool,
    narrow: bool,
) -> Result<Vec<Goal>, String> {
    let mut smt = smt::Session::start()?;
    let types = used_types(prog);
    // What every function's part of the conversation starts with.
    let mut prelude = sorts::declarations(prog, &types);
    prelude.push(format!(
        "(assert (forall ((s Str)) (and (>= (str_len s) 0) (<= (str_len s) {}))))",
        sorts::MAX_LEN
    ));
    prelude.push(
        "(assert (forall ((s Str) (i Int)) (and (<= 0 (str_byte s i)) (<= (str_byte s i) 255))))"
            .to_string(),
    );
    let mut heap_sorts = BTreeMap::new();
    for ty in &types {
        if let Ty::Array(elem) = ty {
            heap_sorts.insert(sorts::heap_name(prog, elem), sorts::sort(prog, elem));
        }
    }
    let mut goals = Vec::new();
    let keeps_arrays = walk::keeps_arrays(prog);
    let inlinable = walk::inlinable(prog);
    let reads_text = text::reads_text(prog);
    let places = views::places(prog);
    for (i, f) in prog.fns.iter().enumerate() {
        // Examples and tests run; they are not proved.
        if !which(FnId(i as u32)) || prog.is_test(FnId(i as u32)) {
            continue;
        }
        // Each function is proved in a conversation of its own, so its
        // questions, and their keys in the proof cache, do not depend on
        // the functions before it.
        smt.restart();
        for line in &prelude {
            smt.tell(line);
        }
        let mut counter = 0;
        let mut strings = BTreeMap::new();
        let place = places.get(&FnId(i as u32));
        let around = place.map_or(Vec::new(), |p| p.bodies(prog));
        let text_uses = text::uses(prog, f, &inlinable, around);
        let mut x = Exec {
            prog,
            sources,
            smt: &mut smt,
            goals: &mut goals,
            top: f,
            f,
            state: State {
                locals: vec![None; f.locals.len()],
                heap: BTreeMap::new(),
                lens: String::new(),
                alloc: String::new(),
                steps: "0".into(),
            },
            scopes: Vec::new(),
            loops: Vec::new(),
            goals_on: true,
            needs: None,
            depth: 0,
            params: Vec::new(),
            initial: None,
            iteration: Vec::new(),
            exact: true,
            counter: &mut counter,
            strings: &mut strings,
            heap_sorts: &heap_sorts,
            keeps_arrays: &keeps_arrays,
            inlinable: &inlinable,
            steps_base: "0".into(),
            spec: 0,
            narrow,
            names: BTreeMap::new(),
            rems: BTreeMap::new(),
            made: BTreeMap::new(),
            joins: Vec::new(),
            join_declared: false,
            digits: digits::Digits::default(),
            bit_functions: Default::default(),
            reads_text: reads_text || text_uses.compares,
            text_uses,
            clicked: place.and_then(|p| p.clicked()),
        };
        x.prove_fn(place);
    }
    Ok(dedupe(goals))
}

impl Exec<'_> {
    fn prove_fn(&mut self, place: Option<&views::Place>) {
        let f = self.top;
        for h in self.heap_sorts.keys().cloned().collect::<Vec<_>>() {
            let sort = self.heap_sort(&h);
            let v = self.fresh(&sort, &h);
            self.state.heap.insert(h, v);
        }
        self.state.lens = self.fresh("(Array Int Int)", "lens");
        self.length_facts();
        self.state.alloc = self.fresh("(Array Int Bool)", "alloc");
        // The arrays each parameter holds directly, and whether it is lent
        // read-only.
        let mut held: Vec<(Vec<String>, bool)> = Vec::new();
        for (p, mode) in f.params.iter().zip(&f.modes) {
            let local = &f.locals[p.0 as usize];
            let v = self.fresh_ty(&local.ty, &local.name);
            // The arrays a parameter reaches exist already.
            let refs = self.direct_refs(&v, &local.ty);
            for r in &refs {
                self.assume(format!("(select {} {r})", self.state.alloc));
            }
            // Each array has one owner, so two places never hold the same
            // array, except two read-only borrows of one value.
            for (other, shared) in &held {
                if *shared && *mode == ParamMode::Shared {
                    continue;
                }
                for a in &refs {
                    for b in other {
                        self.assume(format!("(not (= {a} {b}))"));
                    }
                }
            }
            for (i, a) in refs.iter().enumerate() {
                for b in &refs[..i] {
                    self.assume(format!("(not (= {a} {b}))"));
                }
            }
            held.push((refs, *mode == ParamMode::Shared));
            // Shown as written: `Secret(5)` for a secret.
            let i = self.params.len();
            let shown = match self.prog.written_params.get(&f.name) {
                Some(tys) => tys[i].clone(),
                None => local.ty.clone(),
            };
            self.params.push((local.name.clone(), v.clone(), shown));
            self.set_local(*p, v);
        }
        self.initial = Some(self.state.clone());
        // A function used as a value is called where no one sees which
        // function it is, so its `requires` must hold of any arguments.
        let valued = self.prog.valued.get(&self.top_id()).copied();
        for c in &f.requires {
            self.goals_on = valued.is_some();
            if let Some(v) = self.spec_exec(c.cond) {
                if let Some(at) = valued {
                    let msg = format!(
                        "`requires` holds for all arguments, as its use as a value needs: {}",
                        c.text
                    );
                    self.goal(Check::Contract(c.cond), &v, at, msg);
                }
                self.assume(v);
            }
        }
        self.goals_on = true;
        if let Some(place) = place {
            return self.prove_view_fn(place);
        }
        let promise = self.promise();
        self.prove_body();
        if let Some(p) = promise {
            self.can_be_kept(p);
        }
    }

    /// Goals of the body and the `ensures`, or of a law.
    fn prove_body(&mut self) {
        let f = self.top;
        for (local, e) in &f.olds {
            if let Some(v) = self.spec_exec(*e) {
                self.set_local(*local, v);
            }
        }
        let fid = self.prog.fns.iter().position(|g| std::ptr::eq(g, f));
        let law = self
            .prog
            .laws
            .iter()
            .find(|l| Some(l.func.0 as usize) == fid);
        if let Some(law) = law {
            // A law must hold whenever evaluating it does not trap: the
            // checks inside it belong to the functions it calls.
            self.goals_on = false;
            let v = self.exec(f.body);
            self.goals_on = true;
            if let Some(v) = v {
                let msg = format!("law `{}` holds: {}", law.name, law.text);
                self.goal(Check::Contract(f.body), &v, f.span, msg);
            }
            return;
        }
        // The `ensures` of an extern function are its `trusted` lines:
        // taken on trust, and checked when the program runs.
        if matches!(self.prog.expr(f.body).kind, TExprKind::Extern(_)) {
            return;
        }
        if let Some(v) = self.exec(f.body) {
            let v = if f.ret == Ty::Unit {
                "0".to_string()
            } else {
                v
            };
            self.check_ensures(&v);
        }
    }
}

/// Every type the functions use, with the types inside them.
fn used_types(prog: &TProgram) -> Vec<Ty> {
    let mut out: Vec<Ty> = Vec::new();
    fn add(prog: &TProgram, ty: &Ty, out: &mut Vec<Ty>) {
        if out.contains(ty) {
            return;
        }
        out.push(ty.clone());
        match ty {
            Ty::Array(t) | Ty::Option(t) => add(prog, t, out),
            Ty::Result(t, e) => {
                add(prog, t, out);
                add(prog, e, out);
            }
            Ty::Struct(_) | Ty::Sum(_) => {
                for tag in 0..sorts::tags(prog, ty) {
                    for t in sorts::field_types(prog, ty, tag) {
                        add(prog, &t, out);
                    }
                }
            }
            Ty::Distinct(_) => add(prog, &sorts::resolve_distinct(prog, ty), out),
            _ => {}
        }
    }
    for f in &prog.fns {
        for l in &f.locals {
            add(prog, &l.ty, &mut out);
        }
        add(prog, &f.ret, &mut out);
        let mut stack = vec![f.body];
        stack.extend(f.requires.iter().chain(&f.ensures).map(|c| c.cond));
        stack.extend(f.olds.iter().map(|(_, e)| *e));
        while let Some(e) = stack.pop() {
            add(prog, &prog.expr(e).ty, &mut out);
            stack.extend(veree_ast::walk::children(prog, e));
        }
    }
    out
}

/// The checks whose every goal is proved: they can never fail at runtime.
/// Not the `requires` of a function an `unsafe:` block calls: the prover
/// does not look inside one, so no goal says anything about that call.
pub fn proved_checks(prog: &TProgram, goals: &[Goal]) -> BTreeSet<Check> {
    let checks = |g: &Goal| std::iter::once(g.check).chain(g.also.clone());
    let failed = goals
        .iter()
        .filter(|g| g.status != Status::Proved)
        .flat_map(checks);
    let kept: BTreeSet<Check> = failed.chain(called_unsafely(prog)).collect();
    goals
        .iter()
        .flat_map(checks)
        .filter(|c| !kept.contains(c))
        .collect()
}

/// The `requires` lines of the functions that `unsafe:` blocks call.
fn called_unsafely(prog: &TProgram) -> Vec<Check> {
    let mut out = Vec::new();
    for e in &prog.exprs {
        let TExprKind::Unsafe { body, .. } = &e.kind else {
            continue;
        };
        let mut rest = vec![*body];
        while let Some(id) = rest.pop() {
            rest.extend(veree_ast::walk::children(prog, id));
            if let TExprKind::Call(f, _) = &prog.expr(id).kind {
                let lines = prog.func(*f).requires.iter();
                out.extend(lines.map(|c| Check::Contract(c.cond)));
            }
        }
    }
    out
}

/// One goal per (place, message): a check reached on several paths is
/// proved only if it is proved on all of them.
fn dedupe(goals: Vec<Goal>) -> Vec<Goal> {
    let mut out: Vec<Goal> = Vec::new();
    for g in goals {
        match out
            .iter_mut()
            .find(|o| o.span == g.span && o.message == g.message && o.shown == g.shown)
        {
            Some(o) => {
                let rank = |s: &Status| match s {
                    Status::Proved => 0,
                    Status::Unknown(_) => 1,
                    Status::Failed(_) | Status::Impossible => 2,
                };
                if rank(&g.status) > rank(&o.status) {
                    o.status = g.status;
                }
                for c in std::iter::once(g.check).chain(g.also) {
                    if c != o.check && !o.also.contains(&c) {
                        o.also.push(c);
                    }
                }
            }
            None => out.push(g),
        }
    }
    out.sort_by_key(|g| (g.span.start, g.span.end));
    out
}
