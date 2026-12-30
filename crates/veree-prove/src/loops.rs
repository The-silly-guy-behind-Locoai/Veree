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
//!    proved to hold at every way out of the loop (after.rs).

use crate::exec::{Exec, LoopCtx, Scope, State};
use veree_ast::tast::*;

/// The loop being run, as the steps below need it.
pub(crate) struct Header<'k> {
    pub(crate) kind: &'k TLoop,
    pub(crate) lo: String,
    pub(crate) hi: String,
    /// The array of a for-each loop and its length when the loop started.
    pub(crate) array: Option<(String, Ty, TExprId)>,
    /// `steps` when the loop started.
    pub(crate) s0: String,
    /// Each iteration is exactly one step: the body has no loops or calls.
    pub(crate) simple: bool,
}

/// A way out of the loop: path facts, state and iteration counter.
pub(crate) struct Exit {
    pub(crate) scopes: Vec<Scope>,
    pub(crate) state: State,
    pub(crate) counter: String,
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
        let mut repeated = vec![body];
        if let TLoop::While(cond) = kind {
            repeated.push(*cond);
        }
        let counters = self.counters(&repeated, body);
        let start = self.state.clone();
        let depth = self.scopes.len();
        let mut exits: Vec<Exit> = Vec::new();

        // 1. The first time round.
        let lo = h.lo.clone();
        let g = self.guard(&h, &lo)?;
        // The condition itself can change things (`for next(&mut n) < 5:`).
        let asked = (self.scopes.len(), self.state.clone());
        self.assume(g.clone());
        self.enter_iteration(&h, &lo);
        for c in invariants {
            let msg = format!("invariant holds when the loop starts: {}", c.text);
            self.check(c, msg);
        }
        let mut first = None;
        if let Some(d) = decreases {
            let m = self.spec_exec(d.cond)?;
            first = Some(m.clone());
            let msg = format!("`decreases` is not negative: {}", d.text);
            self.clause(Check::Contract(d.cond), &format!("(>= {m} 0)"), d.span, msg);
        }
        self.scopes.truncate(asked.0);
        self.state = asked.1;
        exits.push(self.exit(&format!("(not {g})"), &lo));
        self.scopes.truncate(depth);
        self.state = start.clone();

        // 2. Any later time round.
        let shown = self.iteration.len();
        let before = self.state.clone();
        let changed = self.havoc_loop(&repeated);
        self.own_array(&h, &before);
        self.iteration.extend(changed);
        let k = self.fresh("Int", "iter");
        self.loop_steps(&h, &k);
        if let TLoop::Range { var, .. } = kind {
            let name = self.f.locals[var.0 as usize].name.clone();
            self.iteration.push((name, k.clone()));
        }
        self.assume_directions(&counters);
        match kind {
            TLoop::Range { .. } | TLoop::Each { .. } => {
                self.assume(format!("(and (<= {} {k}) (< {k} {}))", h.lo, h.hi));
                self.assume_counters(&counters, &format!("(- {k} {})", h.lo));
            }
            TLoop::While(_) => {
                // The condition ran before the loop, or after the body:
                // its checks are proved there, where more is known.
                let saved = std::mem::replace(&mut self.goals_on, false);
                let g = self.guard(&h, &k);
                self.goals_on = saved;
                self.assume(g?);
            }
            TLoop::Forever => {}
        }
        self.enter_iteration(&h, &k);
        let measure = self.assume_facts(invariants, decreases);
        if let (TLoop::While(_) | TLoop::Forever, Some(m0), Some(m)) = (kind, &first, &measure) {
            self.assume_counters(&counters, &format!("(- {m0} {m})"));
        }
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
            exits.push(self.exit(&format!("(not {g})"), &k1));
        }
        for (cond, state) in ctx.breaks {
            self.scopes.truncate(inner);
            self.state = state;
            exits.push(self.exit(&cond, &k));
        }

        // 3. After the loop.
        self.iteration.truncate(shown);
        self.scopes.truncate(depth);
        self.state = start;
        if exits.is_empty() {
            return None;
        }
        self.after_loop(&h, invariants, &repeated, exits, |x, counter| {
            x.counters_after(&h, &counters, body, counter, first.as_deref());
        })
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

    /// Forget what `code` (a loop's body and condition) can change: the
    /// locals it assigns, and the heap if it can touch arrays. Returns the new values of the
    /// integer and boolean locals, for counterexamples.
    pub(crate) fn havoc_loop(&mut self, code: &[TExprId]) -> Vec<(String, String)> {
        let mut fx = crate::walk::Effects::default();
        for part in code {
            crate::walk::effects(self.prog, self.keeps_arrays, *part, &mut fx);
        }
        let alloc = self.state.alloc.clone();
        let roots = self.loop_roots(&fx, &fx.touched);
        let resized = self.loop_roots(&fx, &fx.resized);
        // The heap first: a local's new value may be an array made by an
        // earlier iteration, which exists only in the new heap.
        if fx.allocates || !fx.touched.is_empty() {
            self.havoc_arrays(roots.as_deref(), resized.as_deref());
        }
        let mut shown = Vec::new();
        for l in fx.assigned.clone() {
            let ty = self.f.locals[l.0 as usize].ty.clone();
            let name = self.f.locals[l.0 as usize].name.clone();
            let before = self.local(l);
            let v = self.fresh_ty(&ty, &name);
            if fx.keeps_own(l) {
                self.same_arrays(&ty, &before, &v, fx.lent.contains(&l).then_some(&*alloc));
            }
            let plain = crate::sorts::resolve_distinct(self.prog, &ty);
            if matches!(plain, Ty::I32 | Ty::I64 | Ty::Bool) {
                shown.push((name, v.clone()));
            }
            self.set_local(l, v);
        }
        shown
    }

    /// The arrays `now` holds are those that `before`, of the same type,
    /// holds, or, given what was in use then, new ones.
    fn same_arrays(&mut self, ty: &Ty, before: &str, now: &str, alloc: Option<&str>) {
        let own = self.direct_refs(before, ty);
        for (k, r) in self.direct_refs(now, ty).iter().enumerate() {
            match alloc {
                None => self.assume(format!("(= {r} {})", own[k])),
                Some(alloc) => {
                    let same: String = own.iter().map(|o| format!(" (= {r} {o})")).collect();
                    self.assume(format!("(or (not (select {alloc} {r})){same})"));
                }
            }
        }
    }

    /// The arrays that `touched`, some of what a loop body can change,
    /// stands for, if they can be listed: each expression must be a
    /// local, or a field of one, whose arrays the loop does not replace,
    /// so it names the same arrays every time, or new ones.
    fn loop_roots(
        &mut self,
        fx: &crate::walk::Effects,
        touched: &[TExprId],
    ) -> Option<Vec<String>> {
        let saved = self.goals_on;
        self.goals_on = false;
        let mut roots = Some(Vec::new());
        for e in touched {
            let mut place = *e;
            let root = loop {
                match &self.prog.expr(place).kind {
                    TExprKind::Field(base, _) => place = *base,
                    TExprKind::Local(l) => break Some(*l),
                    _ => break None,
                }
            };
            let stable = root.is_some_and(|l| fx.keeps_own(l));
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

    /// A way out of the loop where `cond` holds.
    fn exit(&mut self, cond: &str, counter: &str) -> Exit {
        self.assume(cond.to_string());
        Exit {
            scopes: self.scopes.clone(),
            state: self.state.clone(),
            counter: counter.to_string(),
        }
    }

    /// `steps` at the start of any iteration with counter `k`: unknown
    /// but at least as when the loop started, and exact for a simple body.
    fn loop_steps(&mut self, h: &Header, k: &str) {
        let st = self.fresh("Int", "steps");
        self.assume(format!("(>= {st} {})", h.s0));
        if h.simple && matches!(h.kind, TLoop::Range { .. } | TLoop::Each { .. }) {
            self.assume(format!("(= {st} (+ {} (- {k} {})))", h.s0, h.lo));
        }
        self.state.steps = st;
    }
}

/// Whether running `id` can count steps besides the iteration itself: it
/// has a loop or a call.
fn counts_steps(prog: &TProgram, id: TExprId) -> bool {
    match &prog.expr(id).kind {
        TExprKind::Loop { .. } | TExprKind::Call(..) => true,
        // Contracts are not counted.
        TExprKind::Assert(_) | TExprKind::Quantified { .. } => false,
        _ => veree_ast::walk::children(prog, id)
            .into_iter()
            .any(|c| counts_steps(prog, c)),
    }
}
