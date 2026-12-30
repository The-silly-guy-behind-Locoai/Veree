//! Lock levels: a task takes locks of type `Lock[n]` in increasing order
//! of `n`, so two tasks can never each wait for a lock the other holds.
//!
//! Each function body is walked in evaluation order, following the levels
//! of the locks held. Taking a level-`n` lock while one of level `n` or
//! higher may be held is V0157. Branches start from the same levels and
//! join with their union; loop bodies are walked twice, so a lock kept
//! from one iteration is seen at the next. Each function has a summary,
//! found by repeating the walk until nothing changes: the levels it may
//! take (directly or through calls) and the levels it may still hold
//! when it returns. A call checks the first against the levels held and
//! adds the second. A task starts holding nothing. Locks without a level
//! (`Lock`) are not followed.

use crate::Checker;
use crate::modules::Module;
use crate::tasks::lock_level;
use std::collections::{BTreeMap, BTreeSet};
use veree_ast::tast::*;
use veree_ast::walk::children;
use veree_diagnostics::{Diagnostic, Span, codes};

/// The levels held, each with where it was taken.
type Held = BTreeMap<u64, Span>;

#[derive(Clone, Default, PartialEq)]
struct Summary {
    takes: BTreeSet<u64>,
    leaves: BTreeSet<u64>,
}

impl Checker<'_> {
    pub(crate) fn check_lock_order(&mut self) {
        let n = self.prog.fns.len();
        let mut sums = vec![Summary::default(); n];
        loop {
            let mut next = Vec::with_capacity(n);
            for f in &self.prog.fns {
                let mut w = Walk::new(&self.prog, &sums, self.modules);
                let end = w.code(f.body, Held::new());
                next.push(Summary {
                    takes: w.takes,
                    leaves: end.keys().copied().collect(),
                });
            }
            if next == sums {
                break;
            }
            sums = next;
        }
        let mut found = Vec::new();
        for f in &self.prog.fns {
            let mut w = Walk::new(&self.prog, &sums, self.modules);
            w.report = true;
            w.code(f.body, Held::new());
            found.extend(w.errors);
        }
        found.sort_by_key(|(span, _)| (span.start, span.end));
        found.dedup_by_key(|(span, _)| *span);
        self.diags.extend(found.into_iter().map(|(_, d)| d));
    }
}

struct Walk<'p> {
    prog: &'p TProgram,
    sums: &'p [Summary],
    modules: &'p [Module<'p>],
    takes: BTreeSet<u64>,
    report: bool,
    errors: Vec<(Span, Diagnostic)>,
}

impl<'p> Walk<'p> {
    fn new(prog: &'p TProgram, sums: &'p [Summary], modules: &'p [Module<'p>]) -> Self {
        Walk {
            prog,
            sums,
            modules,
            takes: BTreeSet::new(),
            report: false,
            errors: Vec::new(),
        }
    }

    /// Walk `id` from the levels `held`; return the levels held after it.
    fn code(&mut self, id: TExprId, held: Held) -> Held {
        let e = self.prog.expr(id);
        match &e.kind {
            TExprKind::Task(op @ (TaskOp::Acquire | TaskOp::Release), args) => {
                let mut held = self.code(args[0], held);
                if let Some(level) = self.level(args[0]) {
                    if *op == TaskOp::Acquire {
                        self.take(level, &held, e.span, None);
                        held.insert(level, e.span);
                    } else {
                        held.remove(&level);
                    }
                }
                held
            }
            TExprKind::Call(f, args) => {
                let mut held = held;
                for a in args {
                    held = self.code(*a, held);
                }
                let sum = &self.sums[f.0 as usize];
                let name = self.prog.fns[f.0 as usize].name.clone();
                for level in sum.takes.clone() {
                    self.take(level, &held, e.span, Some(&name));
                }
                for level in &sum.leaves {
                    held.entry(*level).or_insert(e.span);
                }
                held
            }
            TExprKind::If(branches, els) => {
                let mut held = held;
                let mut out = Held::new();
                for (cond, body) in branches {
                    held = self.code(*cond, held);
                    let end = self.code(*body, held.clone());
                    join(&mut out, end);
                }
                match els {
                    Some(b) => join(&mut out, self.code(*b, held)),
                    None => join(&mut out, held),
                }
                out
            }
            TExprKind::Match(scrutinee, arms) => {
                let held = self.code(*scrutinee, held);
                let mut out = Held::new();
                for arm in arms {
                    let end = self.code(arm.body, held.clone());
                    join(&mut out, end);
                }
                out
            }
            TExprKind::Loop { .. } => {
                let mut out = held.clone();
                let mut start = held;
                for _ in 0..2 {
                    let mut now = start.clone();
                    for c in children(self.prog, id) {
                        now = self.code(c, now);
                    }
                    join(&mut out, now.clone());
                    join(&mut start, now);
                }
                out
            }
            TExprKind::Spawn(body) => {
                self.code(*body, Held::new());
                held
            }
            _ => {
                let mut held = held;
                for c in children(self.prog, id) {
                    held = self.code(c, held);
                }
                held
            }
        }
    }

    /// The level of the lock `cell` (the lock unwrapped to its cell).
    fn level(&self, cell: TExprId) -> Option<u64> {
        let lock = match &self.prog.expr(cell).kind {
            TExprKind::Unwrap(l) => *l,
            _ => cell,
        };
        lock_level(self.prog, &self.prog.expr(lock).ty).flatten()
    }

    /// Taking a lock of `level` at `span`, directly or (`via`) in a call.
    fn take(&mut self, level: u64, held: &Held, span: Span, via: Option<&str>) {
        self.takes.insert(level);
        if !self.report {
            return;
        }
        let Some((&high, &at)) = held.range(level..).next_back() else {
            return;
        };
        let what = match via {
            None => format!("this takes a level-{level} lock"),
            Some(f) => format!("`{f}` may take a level-{level} lock"),
        };
        let msg = match self.text(at) {
            Some(t) => format!("{what} while a level-{high} lock is held, taken by `{t}`"),
            None => format!("{what} while a level-{high} lock is held"),
        };
        let d = Diagnostic::new(codes::LOCK_ORDER, span, msg).with_hint(
            "take locks in increasing order of level, or release the higher one first; \
                 the order rules out two tasks each waiting for the other's lock",
        );
        self.errors.push((span, d));
    }
}

impl Walk<'_> {
    /// The source text of `span`, if it is on one line.
    fn text(&self, span: Span) -> Option<&str> {
        let m = self
            .modules
            .iter()
            .filter(|m| m.base <= span.start)
            .max_by_key(|m| m.base)?;
        let t = m
            .src
            .get((span.start - m.base) as usize..(span.end - m.base) as usize)?;
        (!t.contains('\n')).then_some(t)
    }
}

/// Add the levels of `other` to `out`.
fn join(out: &mut Held, other: Held) {
    for (level, at) in other {
        out.entry(level).or_insert(at);
    }
}
