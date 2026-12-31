//! Effects: what a function does besides computing its result.
//!
//! - `io`: it prints (directly or through a call);
//! - `diverge`: it may run forever, through a `for:` or `for cond:` loop
//!   without `decreases` (directly or through a call);
//! - `task`: it reads or changes a shared cell or lock (directly or
//!   through a call);
//! - `ffi`: it calls a C function not written `pure fn`;
//! - `rand`: it draws a random number with `random(lo, hi)`;
//! - `clock`: it reads the time with `now()`.
//!
//! A `pub fn` writes exactly the effects it has after `!`, and one without
//! `!` is pure. A private function's effects are inferred, so it writes
//! none. Contracts may only call pure functions.

use crate::Checker;
use veree_ast::tast::*;
use veree_ast::walk::children;
use veree_diagnostics::codes;

/// The effects there are, in the order they are listed.
pub const EFFECTS: [&str; 9] = [
    "clock", "diverge", "ffi", "fs", "io", "net", "proc", "rand", "task",
];

impl Checker<'_> {
    pub(crate) fn check_effects(&mut self) {
        let n = self.prog.fns.len();
        let mut own = vec![Vec::new(); n];
        let mut calls = vec![Vec::new(); n];
        let mut contract_calls = vec![Vec::new(); n];
        let mut contract_cells = Vec::new();
        for (i, f) in self.prog.fns.iter().enumerate() {
            let mut w = Walk {
                prog: &self.prog,
                own: &mut own[i],
                calls: &mut calls[i],
                contract_calls: &mut contract_calls[i],
                contract_cells: &mut contract_cells,
                in_assert: false,
            };
            w.code(f.body);
            for c in f.requires.iter().chain(&f.ensures) {
                w.contract(c.cond);
            }
            for (_, e) in &f.olds {
                w.contract(*e);
            }
        }
        // Each function has the effects of the functions it calls.
        let mut effects = own;
        loop {
            let mut changed = false;
            for i in 0..n {
                for callee in calls[i].clone() {
                    for e in effects[callee.0 as usize].clone() {
                        if !effects[i].contains(&e) {
                            effects[i].push(e);
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        for e in &mut effects {
            e.sort();
        }
        for (i, f) in self.prog.fns.iter_mut().enumerate() {
            f.effects = effects[i].iter().map(|e| e.to_string()).collect();
        }
        self.check_signatures(&effects);
        let preds: Vec<(String, FnId)> = self
            .prog
            .types
            .iter()
            .filter_map(|t| match t {
                TypeDef::Distinct {
                    name,
                    refine: Some(r),
                    ..
                } => Some((name.clone(), r.pred)),
                _ => None,
            })
            .collect();
        let laws: Vec<(String, FnId)> = self
            .prog
            .laws
            .iter()
            .map(|l| {
                (
                    format!("the law `{}` of `{}`", l.name, l.trait_name),
                    l.func,
                )
            })
            .collect();
        for (what, f) in laws {
            let f = &self.prog.fns[f.0 as usize];
            if let Some(e) = f.effects.first() {
                let msg = format!("{what} must be pure, but it has the effect `{e}`");
                let hint =
                    "a law states a fact that is proved, never run; call only pure functions in it";
                self.error_hint(codes::IMPURE_CONTRACT, f.span, msg, hint);
            }
        }
        for (name, pred) in preds {
            let f = &self.prog.fns[pred.0 as usize];
            if let Some(e) = f.effects.first() {
                let msg =
                    format!("the refinement of `{name}` must be pure, but it has the effect `{e}`");
                let hint = "a refinement states a fact and is checked wherever a value is made; call only pure functions in it";
                self.error_hint(codes::IMPURE_CONTRACT, f.span, msg, hint);
            }
        }
        for (span, what) in contract_cells {
            let (msg, hint) = match what {
                "rand" => (
                    "a contract cannot draw a random number",
                    "a contract must say the same thing every time it is checked; draw the number in the body and state what holds for it",
                ),
                "clock" => (
                    "a contract cannot read the clock",
                    "a contract must say the same thing every time it is checked; read the time in the body and pass it in",
                ),
                "fs" | "net" | "proc" | "io" => (
                    "a contract cannot read files, write them, run programs, use the network, read the command line, print errors or exit",
                    "a contract must say the same thing every time it is checked; do it in the body and pass the result in",
                ),
                _ => (
                    "a contract cannot read or change a shared cell or lock",
                    "another task may change the cell at any time, so a contract about it states nothing; `assert` on it in the body instead",
                ),
            };
            self.error_hint(codes::IMPURE_CONTRACT, span, msg, hint);
        }
        for list in &contract_calls {
            for (callee, span) in list {
                let f = &self.prog.fns[callee.0 as usize];
                if let Some(e) = f.effects.first() {
                    let msg = format!(
                        "a contract can only call pure functions, but `{}` has the effect `{e}`",
                        f.name
                    );
                    let hint = "a contract states a fact and must not change what the program does, and `--proved` builds leave it out; call the function from the body instead";
                    self.error_hint(codes::IMPURE_CONTRACT, *span, msg, hint);
                }
            }
        }
    }

    /// Each function's `!` clause against the effects it has.
    fn check_signatures(&mut self, effects: &[Vec<&'static str>]) {
        let mut done: Vec<veree_diagnostics::Span> = Vec::new();
        for s in self.sources.clone() {
            // A generic function is checked through one of its copies:
            // they all have the same body.
            let fid = s.fixed.or_else(|| {
                let idx = self
                    .sources
                    .iter()
                    .position(|o| o.decl.name.span == s.decl.name.span)?;
                self.fn_instances
                    .iter()
                    .filter(|((src, _), _)| *src == idx)
                    .map(|(_, id)| *id)
                    .min_by_key(|id| id.0)
            });
            if done.contains(&s.decl.name.span) {
                continue;
            }
            done.push(s.decl.name.span);
            let mut declared: Vec<&str> = Vec::new();
            for e in &s.decl.effects {
                if !EFFECTS.contains(&e.text.as_str()) {
                    let msg = format!("`{}` is not an effect", e.text);
                    self.error_hint(
                        codes::UNKNOWN_EFFECT,
                        e.span,
                        msg,
                        "the effects are `clock`, `diverge`, `ffi`, `fs`, `io`, `net`, `proc`, `rand` and `task`",
                    );
                } else if declared.contains(&e.text.as_str()) {
                    self.duplicate(&e.text, e.span);
                } else {
                    declared.push(e.text.as_str());
                }
            }
            if !s.public {
                if let Some(first) = s.decl.effects.first() {
                    let msg = format!(
                        "the effects of the private function `{}` are inferred, so they are not written",
                        s.decl.name.text
                    );
                    let hint = "remove the `!` clause; only a `pub fn` lists its effects";
                    self.error_hint(codes::INFERRED_EFFECT, first.span, msg, hint);
                }
                continue;
            }
            let Some(fid) = fid else { continue };
            let has = &effects[fid.0 as usize];
            let missing: Vec<&str> = has
                .iter()
                .copied()
                .filter(|e| !declared.contains(e))
                .collect();
            if !missing.is_empty() {
                let all = has.join(", ");
                let msg = format!(
                    "`{}` has the effect{} `{}`, but its signature does not say so",
                    s.decl.name.text,
                    if missing.len() == 1 { "" } else { "s" },
                    missing.join("`, `")
                );
                let mut hint =
                    format!("a `pub fn` lists its effects: add `! {all}` before the `:`");
                if missing.contains(&"diverge") {
                    hint = format!(
                        "a loop in it, or in what it calls, may never end: give that loop a `decreases` line, or add `! {all}` before the `:`"
                    );
                }
                self.error_hint(codes::UNDECLARED_EFFECT, s.decl.name.span, msg, hint);
            }
            for e in &s.decl.effects {
                if EFFECTS.contains(&e.text.as_str()) && !has.contains(&e.text.as_str()) {
                    let msg = format!(
                        "`{}` declares the effect `{}` but does not have it",
                        s.decl.name.text, e.text
                    );
                    let hint = match e.text.as_str() {
                        "io" => "nothing in it or in what it calls prints; remove `io`",
                        "ffi" => "nothing in it or in what it calls calls C; remove `ffi`",
                        "fs" => {
                            "nothing in it or in what it calls reads or writes a file; remove `fs`"
                        }
                        "net" => "nothing in it or in what it calls uses the network; remove `net`",
                        "proc" => "nothing in it or in what it calls runs a program; remove `proc`",
                        "task" => {
                            "nothing in it or in what it calls reads or changes a shared cell or lock; remove `task`"
                        }
                        _ => {
                            "every loop in it (and in what it calls) has a `decreases` or a fixed range; remove `diverge`"
                        }
                    };
                    self.error_hint(codes::UNUSED_EFFECT, e.span, msg, hint);
                }
            }
        }
    }
}

/// Collects a body's own effects and the calls it makes.
struct Walk<'a> {
    prog: &'a TProgram,
    own: &'a mut Vec<&'static str>,
    calls: &'a mut Vec<FnId>,
    /// Calls inside contracts, with their spans.
    contract_calls: &'a mut Vec<(FnId, veree_diagnostics::Span)>,
    /// Cell and lock operations inside contracts other than `assert`.
    /// What contracts take from outside: cells (`task`), `rand`, `clock`.
    contract_cells: &'a mut Vec<(veree_diagnostics::Span, &'static str)>,
    in_assert: bool,
}

impl Walk<'_> {
    fn add(&mut self, e: &'static str) {
        if !self.own.contains(&e) {
            self.own.push(e);
        }
    }

    /// Code that runs for what it does.
    fn code(&mut self, id: TExprId) {
        let e = self.prog.expr(id);
        match &e.kind {
            TExprKind::Print(_) | TExprKind::ReadLine => self.add("io"),
            TExprKind::Random(..) => self.add("rand"),
            TExprKind::Now => self.add("clock"),
            TExprKind::System(op, _) => self.add(op.effect()),
            TExprKind::Call(f, _) => self.calls.push(*f),
            TExprKind::Extern(f) if !self.prog.externs[f].pure => self.add("ffi"),
            TExprKind::Task(op, _) if *op != TaskOp::New => self.add("task"),
            TExprKind::Assert(c) => {
                self.in_assert = true;
                self.contract(c.cond);
                self.in_assert = false;
                return;
            }
            TExprKind::Loop {
                kind,
                invariants,
                decreases,
                body,
            } => {
                if matches!(kind, TLoop::Forever | TLoop::While(_)) && decreases.is_none() {
                    self.add("diverge");
                }
                for c in invariants.iter().chain(decreases.iter()) {
                    self.contract(c.cond);
                }
                match kind {
                    TLoop::While(c) => self.code(*c),
                    TLoop::Range { lo, hi, .. } => {
                        self.code(*lo);
                        self.code(*hi);
                    }
                    TLoop::Each { array, .. } => self.code(*array),
                    TLoop::Forever => {}
                }
                self.code(*body);
                return;
            }
            _ => {}
        }
        for c in children(self.prog, id) {
            self.code(c);
        }
    }

    /// A contract: only its calls matter, and they must be pure.
    fn contract(&mut self, id: TExprId) {
        let e = self.prog.expr(id);
        match &e.kind {
            TExprKind::Call(f, _) => self.contract_calls.push((*f, e.span)),
            TExprKind::Task(op, _) if self.in_assert && *op != TaskOp::New => self.add("task"),
            TExprKind::Task(..) => self.contract_cells.push((e.span, "task")),
            TExprKind::Random(..) if self.in_assert => self.add("rand"),
            TExprKind::Now if self.in_assert => self.add("clock"),
            TExprKind::Random(..) => self.contract_cells.push((e.span, "rand")),
            TExprKind::Now => self.contract_cells.push((e.span, "clock")),
            TExprKind::System(op, _) if self.in_assert => self.add(op.effect()),
            TExprKind::System(op, _) => self.contract_cells.push((e.span, op.effect())),
            _ => {}
        }
        for c in children(self.prog, id) {
            self.contract(c);
        }
    }
}
