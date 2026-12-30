//! After a loop: the facts that hold at every way out of it.
//!
//! The program evaluates an invariant each time the body is about to run,
//! and never at the end, where `xs[i]` may be out of bounds. So a fact read
//! there does not say that its own checks hold: they are proved with it,
//! or the fact is kept as "if they hold, then so does it".

use crate::exec::Exec;
use crate::loops::{Exit, Header};
use veree_ast::tast::*;

impl Exec<'_> {
    /// Continue after the loop: what it assigns is unknown, except for
    /// the facts that hold at every exit and those `known` tells, given
    /// the final counter.
    pub(crate) fn after_loop(
        &mut self,
        h: &Header,
        invariants: &[TContract],
        repeated: &[TExprId],
        exits: Vec<Exit>,
        known: impl FnOnce(&mut Self, &str),
    ) -> Option<String> {
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_state = self.state.clone();
        let saved_goals = self.goals_on;
        self.goals_on = false;
        // Candidate facts: each invariant, `not cond`, the final counter,
        // and two about `steps`.
        let mut proved = Vec::new();
        for n in 0..invariants.len() + 4 {
            if let Some(safe) = self.kept(h, invariants, n, &exits) {
                proved.push((n, safe));
            }
        }
        self.scopes = saved_scopes;
        self.state = saved_state;
        self.havoc_loop(repeated);
        let counter = self.fresh("Int", "count");
        let st = self.fresh("Int", "steps");
        self.assume(format!("(>= {st} {})", h.s0));
        self.state.steps = st;
        known(self, &counter);
        for (n, safe) in proved {
            let depth = self.scopes.len();
            let Some((f, needs)) = self.fact(h, invariants, n, &counter) else {
                continue;
            };
            if safe || needs.is_empty() {
                self.assume(f);
            } else {
                let facts = self.facts_since(depth);
                self.scopes.truncate(depth);
                self.assume(format!("(=> (and {}) (and {facts} {f}))", needs.join(" ")));
            }
        }
        self.goals_on = saved_goals;
        Some("0".into())
    }

    /// Whether candidate fact `n` holds at every way out: `Some(true)` if
    /// it can also be evaluated there, `Some(false)` if it holds only
    /// where it can be.
    fn kept(
        &mut self,
        h: &Header,
        invariants: &[TContract],
        n: usize,
        exits: &[Exit],
    ) -> Option<bool> {
        let mut safe = true;
        for exit in exits {
            self.scopes = exit.scopes.clone();
            self.state = exit.state.clone();
            let depth = self.scopes.len();
            let (f, needs) = self.fact(h, invariants, n, &exit.counter)?;
            let f = self.wrap_since(depth, &f);
            self.scopes.truncate(depth);
            if safe && !needs.is_empty() {
                safe = self.holds(&format!("(and {} {f})", needs.join(" ")));
                if safe {
                    continue;
                }
            }
            if !self.holds(&f) {
                return None;
            }
        }
        Some(safe)
    }

    /// Candidate fact number `n` about the loop, with counter `k`, and the
    /// checks that evaluating it makes. The program does not evaluate it
    /// here, so nothing says that they hold.
    fn fact(
        &mut self,
        h: &Header,
        invariants: &[TContract],
        n: usize,
        k: &str,
    ) -> Option<(String, Vec<String>)> {
        self.needs = Some((self.scopes.len(), Vec::new()));
        let f = self.fact_term(h, invariants, n, k);
        let needs = self.needs.take().map(|(_, needs)| needs);
        Some((f?, needs.unwrap_or_default()))
    }

    fn fact_term(
        &mut self,
        h: &Header,
        invariants: &[TContract],
        n: usize,
        k: &str,
    ) -> Option<String> {
        if n < invariants.len() {
            self.leave_iteration(h, k);
            return self.spec_exec(invariants[n].cond);
        }
        match (n - invariants.len(), h.kind) {
            // Asking again would say nothing if asking changes something.
            (0, TLoop::While(cond)) if !self.changes(*cond) => {
                Some(format!("(not {})", self.exec(*cond)?))
            }
            (1, TLoop::Range { .. } | TLoop::Each { .. }) => Some(format!(
                "(= {k} (ite (< {} {}) {} {}))",
                h.lo, h.hi, h.hi, h.lo
            )),
            // A `break` leaves one step more than the counter says.
            (2 | 3, TLoop::Range { .. } | TLoop::Each { .. }) if h.simple => {
                let rel = if n - invariants.len() == 2 { "=" } else { "<=" };
                let extra = if rel == "=" { "" } else { " 1" };
                Some(format!(
                    "({rel} {} (+ {}{extra} (- {k} {})))",
                    self.state.steps, h.s0, h.lo
                ))
            }
            _ => None,
        }
    }

    /// Whether running `e` can change a local or an array.
    fn changes(&self, e: TExprId) -> bool {
        let mut fx = crate::walk::Effects::default();
        crate::walk::effects(self.prog, self.keeps_arrays, e, &mut fx);
        !fx.assigned.is_empty() || !fx.touched.is_empty()
    }

    /// Set the loop variable for reading an invariant after the loop. No
    /// element belongs to the final counter: it can be any value.
    fn leave_iteration(&mut self, h: &Header, k: &str) {
        match h.kind {
            TLoop::Range { var, .. } => self.set_local(*var, k.to_string()),
            TLoop::Each { var, .. } => {
                let local = &self.f.locals[var.0 as usize];
                let sort = crate::sorts::sort(self.prog, &local.ty);
                let v = self.fresh(&sort, &local.name);
                self.set_local(*var, v);
            }
            _ => {}
        }
    }
}
