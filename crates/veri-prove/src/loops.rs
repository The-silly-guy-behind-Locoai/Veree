//! Loops, cut at their invariants.
//!
//! At runtime the invariants and `decreases` are checked each time the
//! body is about to run. So the prover shows:
//!
//! 1. on entry: if the body runs at all, the invariants hold the first
//!    time (and the measure is not negative);
//! 2. preserved: from any state where they hold and the body runs once
//!    more (every local the loop assigns, and the heap, unknown), they
//!    hold again the next time (and the measure went down);
//! 3. after the loop, the locals it assigns are unknown, except for the
//!    facts (each invariant, `not cond`, the final counter) that are
//!    proved to hold at every way out of the loop.

use crate::exec::{Exec, LoopCtx, Scope, State};
use veri_ast::tast::*;

/// The loop being run, as the steps below need it.
struct Header<'k> {
    kind: &'k TLoop,
    lo: String,
    hi: String,
    /// The array of a for-each loop and its length when the loop started.
    array: Option<(String, Ty, TExprId)>,
    /// `steps` when the loop started.
    s0: String,
    /// Each iteration is exactly one step: the body has no loops or calls.
    simple: bool,
}

/// A way out of the loop: path facts, state and iteration counter.
struct Exit {
    scopes: Vec<Scope>,
    state: State,
    counter: String,
}

impl Exec<'_> {
    pub fn exec_loop(
        &mut self,
        kind: &TLoop,
        invariants: &[TContract],
        decreases: Option<&TContract>,
        body: TExprId,
    ) -> Option<String> {
        let mut h = Header {
            kind,
            lo: "0".into(),
            hi: "0".into(),
            array: None,
            s0: self.state.steps.clone(),
            simple: !counts_steps(self.prog, body),
        };
        match kind {
            TLoop::Range { lo, hi, .. } => {
                h.lo = self.exec(*lo)?;
                h.hi = self.exec(*hi)?;
            }
            TLoop::Each { array, .. } => {
                let r = self.exec(*array)?;
                h.hi = self.array_len(&r);
                h.array = Some((r, self.ty(*array).clone(), *array));
            }
            _ => {}
        }
        let start = self.state.clone();
        let depth = self.scopes.len();
        let mut exits: Vec<Exit> = Vec::new();

        // 1. The first time round.
        let lo = h.lo.clone();
        let g = self.guard(&h, &lo)?;
        self.assume(g.clone());
        self.enter_iteration(&h, &lo);
        for c in invariants {
            let msg = format!("invariant holds when the loop starts: {}", c.text);
            self.check(c, msg);
        }
        if let Some(d) = decreases {
            let m = self.spec_exec(d.cond)?;
            let msg = format!("`decreases` is not negative: {}", d.text);
            self.clause(Check::Contract(d.cond), &format!("(>= {m} 0)"), d.span, msg);
        }
        self.scopes.truncate(depth);
        self.state = start.clone();
        exits.push(self.exit(depth, &format!("(not {g})"), &lo));
        self.scopes.truncate(depth);

        // 2. Any later time round.
        let shown = self.iteration.len();
        let changed = self.havoc_loop(body);
        self.iteration.extend(changed);
        let k = self.fresh("Int", "iter");
        let steps = self.loop_steps(&h, &k);
        if let TLoop::Range { var, .. } = kind {
            let name = self.f.locals[var.0 as usize].name.clone();
            self.iteration.push((name, k.clone()));
        }
        match kind {
            TLoop::Range { .. } | TLoop::Each { .. } => {
                self.assume(format!("(and (<= {} {k}) (< {k} {}))", h.lo, h.hi));
            }
            TLoop::While(_) => {
                let g = self.guard(&h, &k)?;
                self.assume(g);
            }
            TLoop::Forever => {}
        }
        self.enter_iteration(&h, &k);
        let measure = self.assume_facts(invariants, decreases);
        let _ = steps;
        // The iteration starts: one step.
        self.state.steps = format!("(+ {} 1)", self.state.steps);
        let inner = self.scopes.len();
        self.loops.push(LoopCtx {
            next: Vec::new(),
            breaks: Vec::new(),
            depth: inner,
        });
        let done = self.exec(body);
        let ctx = self.loops.pop().expect("loop context");
        let mut ends = ctx.next;
        if done.is_some() {
            ends.push((self.facts_since(inner), self.state.clone()));
        }
        let k1 = format!("(+ {k} 1)");
        for (cond, state) in ends {
            self.scopes.truncate(inner);
            self.state = state;
            self.assume(cond);
            let Some(g) = self.guard(&h, &k1) else {
                continue;
            };
            let at_end = self.scopes.len();
            self.assume(g.clone());
            self.enter_iteration(&h, &k1);
            for c in invariants {
                let msg = format!("invariant is preserved by each iteration: {}", c.text);
                self.check(c, msg);
            }
            if let (Some(d), Some(m)) = (decreases, &measure)
                && let Some(m1) = self.spec_exec(d.cond)
            {
                let msg = format!("`decreases` goes down and stays non-negative: {}", d.text);
                let goal = format!("(and (>= {m1} 0) (< {m1} {m}))");
                self.clause(Check::Contract(d.cond), &goal, d.span, msg);
            }
            self.scopes.truncate(at_end);
            exits.push(self.exit(at_end, &format!("(not {g})"), &k1));
        }
        for (cond, state) in ctx.breaks {
            self.scopes.truncate(inner);
            self.state = state;
            exits.push(self.exit(inner, &cond, &k));
        }

        // 3. After the loop.
        self.iteration.truncate(shown);
        self.scopes.truncate(depth);
        self.state = start;
        if exits.is_empty() {
            return None;
        }
        self.after_loop(&h, invariants, body, exits)
    }

    /// Whether the body runs with counter `k`.
    fn guard(&mut self, h: &Header, k: &str) -> Option<String> {
        Some(match h.kind {
            TLoop::Forever => "true".into(),
            TLoop::While(cond) => self.exec(*cond)?,
            TLoop::Range { .. } | TLoop::Each { .. } => format!("(< {k} {})", h.hi),
        })
    }

    /// Set the loop variable for counter `k`.
    fn enter_iteration(&mut self, h: &Header, k: &str) {
        match h.kind {
            TLoop::Range { var, .. } => self.set_local(*var, k.to_string()),
            TLoop::Each { var, .. } => {
                let (r, ty, array) = h.array.clone().expect("array of a for-each loop");
                let v = self.element(array, &r, &ty, k);
                self.set_local(*var, v);
            }
            _ => {}
        }
    }

    fn check(&mut self, c: &TContract, msg: String) {
        if let Some(v) = self.spec_exec(c.cond) {
            self.clause(Check::Contract(c.cond), &v, c.span, msg);
        }
    }

    /// Assume the invariants (and a non-negative measure) without
    /// checking them; returns the measure.
    fn assume_facts(
        &mut self,
        invariants: &[TContract],
        decreases: Option<&TContract>,
    ) -> Option<String> {
        let saved = self.goals_on;
        self.goals_on = false;
        for c in invariants {
            if let Some(v) = self.spec_exec(c.cond) {
                self.assume(v);
            }
        }
        let measure = decreases.and_then(|d| self.spec_exec(d.cond));
        if let Some(m) = &measure {
            self.assume(format!("(>= {m} 0)"));
        }
        self.goals_on = saved;
        measure
    }

    /// Forget what the loop body can change: the locals it assigns, and
    /// the heap if it can touch arrays. Returns the new values of the
    /// integer and boolean locals, for counterexamples.
    pub(crate) fn havoc_loop(&mut self, body: TExprId) -> Vec<(String, String)> {
        let mut fx = crate::walk::Effects::default();
        crate::walk::effects(self.prog, self.keeps_arrays, body, &mut fx);
        let roots = self.loop_roots(&fx);
        // The heap first: a local's new value may be an array made by an
        // earlier iteration, which exists only in the new heap.
        if fx.allocates || !fx.touched.is_empty() {
            self.havoc_arrays(roots.as_deref());
        }
        let mut shown = Vec::new();
        for l in fx.assigned {
            let ty = self.f.locals[l.0 as usize].ty.clone();
            let name = self.f.locals[l.0 as usize].name.clone();
            let v = self.fresh_ty(&ty, &name);
            let plain = crate::sorts::resolve_distinct(self.prog, &ty);
            if matches!(plain, Ty::I32 | Ty::I64 | Ty::Bool) {
                shown.push((name, v.clone()));
            }
            self.set_local(l, v);
        }
        shown
    }

    /// The arrays a loop body can change, if they can be listed: each
    /// touched expression must be a local, or a field of one, that the
    /// loop does not assign, so it names the same arrays every time.
    fn loop_roots(&mut self, fx: &crate::walk::Effects) -> Option<Vec<String>> {
        let saved = self.goals_on;
        self.goals_on = false;
        let mut roots = Some(Vec::new());
        for e in &fx.touched {
            let mut place = *e;
            let root = loop {
                match &self.prog.expr(place).kind {
                    TExprKind::Field(base, _) => place = *base,
                    TExprKind::Local(l) => break Some(*l),
                    _ => break None,
                }
            };
            let stable = root.is_some_and(|l| !fx.assigned.contains(&l));
            let more = if stable {
                self.exec(*e).and_then(|v| self.roots_of(&v, self.ty(*e)))
            } else {
                None
            };
            roots = match (roots, more) {
                (Some(mut all), Some(more)) => {
                    all.extend(more);
                    Some(all)
                }
                _ => None,
            };
        }
        self.goals_on = saved;
        roots
    }

    /// A way out of the loop where `cond` holds, with the scopes from
    /// `depth` on.
    fn exit(&mut self, depth: usize, cond: &str, counter: &str) -> Exit {
        let _ = depth;
        self.assume(cond.to_string());
        Exit {
            scopes: self.scopes.clone(),
            state: self.state.clone(),
            counter: counter.to_string(),
        }
    }

    /// Continue after the loop: what it assigns is unknown, except for
    /// the facts that hold at every exit.
    fn after_loop(
        &mut self,
        h: &Header,
        invariants: &[TContract],
        body: TExprId,
        exits: Vec<Exit>,
    ) -> Option<String> {
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_state = self.state.clone();
        let saved_goals = self.goals_on;
        self.goals_on = false;
        // Candidate facts: each invariant, `not cond`, the final counter,
        // and two about `steps`.
        let mut proved = Vec::new();
        let candidates = invariants.len() + 4;
        for fact in 0..candidates {
            let mut all = true;
            for exit in &exits {
                self.scopes = exit.scopes.clone();
                self.state = exit.state.clone();
                let ok = match self.fact(h, invariants, fact, &exit.counter) {
                    Some(f) => self.holds(&f),
                    None => false,
                };
                if !ok {
                    all = false;
                    break;
                }
            }
            if all {
                proved.push(fact);
            }
        }
        self.scopes = saved_scopes;
        self.state = saved_state;
        self.havoc_loop(body);
        let counter = self.fresh("Int", "count");
        let st = self.fresh("Int", "steps");
        self.assume(format!("(>= {st} {})", h.s0));
        self.state.steps = st;
        for fact in proved {
            if let Some(f) = self.fact(h, invariants, fact, &counter) {
                self.assume(f);
            }
        }
        self.goals_on = saved_goals;
        Some("0".into())
    }

    /// Candidate fact number `n` about the loop, with counter `k`.
    fn fact(&mut self, h: &Header, invariants: &[TContract], n: usize, k: &str) -> Option<String> {
        if n < invariants.len() {
            self.enter_iteration_quiet(h, k);
            return self.spec_exec(invariants[n].cond);
        }
        match (n - invariants.len(), h.kind) {
            (0, TLoop::While(cond)) => Some(format!("(not {})", self.exec(*cond)?)),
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

    /// `steps` at the start of any iteration with counter `k`: unknown
    /// but at least as when the loop started, and exact for a simple body.
    fn loop_steps(&mut self, h: &Header, k: &str) -> String {
        let st = self.fresh("Int", "steps");
        self.assume(format!("(>= {st} {})", h.s0));
        if h.simple && matches!(h.kind, TLoop::Range { .. } | TLoop::Each { .. }) {
            self.assume(format!("(= {st} (+ {} (- {k} {})))", h.s0, h.lo));
        }
        self.state.steps = st.clone();
        st
    }

    /// Set the loop variable without checking the element read.
    fn enter_iteration_quiet(&mut self, h: &Header, k: &str) {
        let saved = self.goals_on;
        self.goals_on = false;
        self.enter_iteration(h, k);
        self.goals_on = saved;
    }
}

/// Whether running `id` can count steps besides the iteration itself: it
/// has a loop or a call.
fn counts_steps(prog: &TProgram, id: TExprId) -> bool {
    match &prog.expr(id).kind {
        TExprKind::Loop { .. } | TExprKind::Call(..) => true,
        // Contracts are not counted.
        TExprKind::Assert(_) | TExprKind::Quantified { .. } => false,
        _ => veri_ast::walk::children(prog, id)
            .into_iter()
            .any(|c| counts_steps(prog, c)),
    }
}
