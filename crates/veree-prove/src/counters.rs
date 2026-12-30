//! What a loop's own shape says, without an invariant.
//!
//! - A local that each pass changes only by adding or taking away written
//!   numbers (`n += 1`) is a counter: after `p` passes it is at most `p`
//!   times the most one pass adds away from where it started. A loop over
//!   a range or an array counts its passes, and `decreases` limits them.
//! - The array a loop goes over, if it was made for the loop, stays as it
//!   was.
//! - Code that only replaces elements leaves every array as long as it
//!   was (heap.rs `havoc_arrays`).

use crate::exec::{Exec, State};
use crate::loops::Header;
use veree_ast::tast::*;
use veree_ast::walk::children;

/// A local that a loop only counts with: the most one pass takes away
/// from it and adds to it (`None`: no limit), and its value before.
pub(crate) struct Counter {
    local: LocalId,
    down: Option<i64>,
    up: Option<i64>,
    start: String,
}

impl Exec<'_> {
    /// The counters of a loop with `body`, about to start. Its condition,
    /// if it has one, runs once more than the body: it must not count.
    pub(crate) fn counters(&self, code: &[TExprId], body: TExprId) -> Vec<Counter> {
        let mut fx = crate::walk::Effects::default();
        crate::walk::effects(self.prog, self.keeps_arrays, body, &mut fx);
        let mut out = Vec::new();
        for local in fx.assigned {
            let elsewhere = code.iter().filter(|part| **part != body);
            let still = Some((Some(0), Some(0)));
            if elsewhere
                .into_iter()
                .any(|c| change(self.prog, *c, local) != still)
            {
                continue;
            }
            if let Some((down, up)) = change(self.prog, body, local)
                && (down.is_some() || up.is_some())
            {
                let start = self.local(local);
                out.push(Counter {
                    local,
                    down,
                    up,
                    start,
                });
            }
        }
        out
    }

    /// Counters that only go one way are on that side of their start.
    pub(crate) fn assume_directions(&mut self, counters: &[Counter]) {
        for c in counters {
            let now = self.local(c.local);
            if c.up == Some(0) {
                self.assume(format!("(<= {now} {})", c.start));
            }
            if c.down == Some(0) {
                self.assume(format!("(>= {now} {})", c.start));
            }
        }
    }

    /// Where the counters can be after `passes` passes.
    pub(crate) fn assume_counters(&mut self, counters: &[Counter], passes: &str) {
        for c in counters {
            let now = self.local(c.local);
            if let Some(up) = c.up.filter(|n| *n > 0) {
                self.assume(format!("(<= {now} (+ {} (* {up} {passes})))", c.start));
            }
            if let Some(down) = c.down.filter(|n| *n > 0) {
                self.assume(format!("(>= {now} (- {} (* {down} {passes})))", c.start));
            }
        }
    }

    /// Where the counters are after the loop, which stopped at `counter`
    /// and whose measure was `first` when it started. A `break` leaves a
    /// pass half done, which may have counted: no more passes start than
    /// there are.
    pub(crate) fn counters_after(
        &mut self,
        h: &Header,
        counters: &[Counter],
        body: TExprId,
        counter: &str,
        first: Option<&str>,
    ) {
        if counters.is_empty() {
            return;
        }
        self.assume_directions(counters);
        if matches!(h.kind, TLoop::Range { .. } | TLoop::Each { .. }) {
            let (lo, hi) = (&h.lo, &h.hi);
            self.assume(format!(
                "(and (<= {lo} {counter}) (<= {counter} (ite (< {lo} {hi}) {hi} {lo})))"
            ));
            let passes = if breaks(self.prog, body) {
                format!("(ite (< {lo} {hi}) (- {hi} {lo}) 0)")
            } else {
                format!("(- {counter} {lo})")
            };
            self.assume_counters(counters, &passes);
        } else if let Some(m) = first {
            self.assume_counters(counters, &format!("(ite (>= {m} 0) (+ {m} 1) 0)"));
        }
    }
}

impl Exec<'_> {
    /// A loop over an array made for it (`for word in split(s):`) is all
    /// that knows the array, so the body, which could change things since
    /// `before`, leaves it as it was.
    pub(crate) fn own_array(&mut self, h: &Header, before: &State) {
        let Some((r, _, array)) = &h.array else {
            return;
        };
        let new = matches!(
            self.prog.expr(*array).kind,
            TExprKind::Array(_) | TExprKind::Slice(..) | TExprKind::Clone(_) | TExprKind::Call(..)
        );
        if !new || before.lens == self.state.lens {
            return;
        }
        // Told as a value: its length is then plain to see.
        self.state.lens = format!("(store {} {r} {})", self.state.lens, h.hi);
        for (name, now) in self.state.heap.clone() {
            let then = &before.heap[&name];
            self.assume(format!("(= (select {then} {r}) (select {now} {r}))"));
        }
    }
}

/// Whether `e` has a `break` out of the loop it is the body of.
fn breaks(prog: &TProgram, e: TExprId) -> bool {
    match prog.expr(e).kind {
        TExprKind::Break => true,
        TExprKind::Loop { .. } => false,
        _ => children(prog, e).into_iter().any(|c| breaks(prog, c)),
    }
}

/// Changes of one kind or another, one after the other. A `continue` can
/// leave some out, so what is taken away and what is added never cancel.
type Change = (Option<i64>, Option<i64>);

fn both(a: Change, b: Change) -> Change {
    let add = |x: Option<i64>, y: Option<i64>| x?.checked_add(y?);
    (add(a.0, b.0), add(a.1, b.1))
}

/// Either of two changes.
fn either(a: Change, b: Change) -> Change {
    let most = |x: Option<i64>, y: Option<i64>| Some(x?.max(y?));
    (most(a.0, b.0), most(a.1, b.1))
}

/// The most that running `e` once takes away from `l` and adds to it, or
/// `None` if it does anything else to it.
fn change(prog: &TProgram, e: TExprId, l: LocalId) -> Option<Change> {
    let all = |parts: Vec<TExprId>| {
        parts.into_iter().try_fold((Some(0), Some(0)), |sum, part| {
            Some(both(sum, change(prog, part, l)?))
        })
    };
    match &prog.expr(e).kind {
        TExprKind::Let(m, _) if *m == l => None,
        TExprKind::Assign(place, op, by) if matches!(prog.expr(*place).kind, TExprKind::Local(m) if m == l) =>
        {
            let TExprKind::Int(n) = prog.expr(*by).kind else {
                return None;
            };
            match op {
                Some(ArithOp::Add) if n >= 0 => Some((Some(0), Some(n))),
                Some(ArithOp::Sub) if n >= 0 => Some((Some(n), Some(0))),
                _ => None,
            }
        }
        // Lent to be changed, or a part of it assigned.
        TExprKind::Assign(..) | TExprKind::Call(..) if assigns(prog, e, l) => None,
        TExprKind::If(branches, other) => {
            let mut asked = (Some(0), Some(0));
            let mut picked = (Some(0), Some(0));
            for (cond, then) in branches {
                asked = both(asked, change(prog, *cond, l)?);
                picked = either(picked, change(prog, *then, l)?);
            }
            if let Some(o) = other {
                picked = either(picked, change(prog, *o, l)?);
            }
            Some(both(asked, picked))
        }
        TExprKind::Match(value, arms) => {
            let mut picked = (Some(0), Some(0));
            for arm in arms {
                picked = either(picked, change(prog, arm.body, l)?);
            }
            Some(both(change(prog, *value, l)?, picked))
        }
        TExprKind::Loop { .. } => {
            let (down, up) = all(children(prog, e))?;
            // Any number of times.
            let many = |n: Option<i64>| n.filter(|n| *n == 0);
            Some((many(down), many(up)))
        }
        _ => all(children(prog, e)),
    }
}

/// Whether the assignment or call `e` itself changes `l`.
fn assigns(prog: &TProgram, e: TExprId, l: LocalId) -> bool {
    let mut fx = crate::walk::Effects::default();
    crate::walk::own_effects(prog, &[], e, &mut fx);
    fx.assigned.contains(&l)
}
