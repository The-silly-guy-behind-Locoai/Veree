//! Calls are proved modularly. At a call the callee's `requires` is a
//! goal; afterwards its `ensures` is assumed about a fresh result, and if
//! an argument can reach an array, the heap is forgotten (the callee may
//! push through an alias). The callee's body is proved on its own.

use crate::exec::Exec;
use veree_ast::tast::*;
use veree_diagnostics::Span;

/// How deeply callee contracts that call other functions are expanded.
const MAX_CONTRACT_DEPTH: usize = 4;

impl Exec<'_> {
    pub fn call(&mut self, fid: FnId, args: &[TExprId], span: Span) -> Option<String> {
        let mut values = Vec::new();
        for a in args {
            values.push(self.exec(*a)?);
        }
        let callee = self.prog.func(fid);
        // The callee can change the arrays its arguments reach, except
        // those it is only shown (`&T`), and no others (there are no
        // global variables).
        let mut roots = Some(Vec::new());
        let changes = !self.keeps_arrays[fid.0 as usize];
        for ((a, v), mode) in args.iter().zip(&values).zip(&callee.modes) {
            if !changes || *mode == ParamMode::Shared {
                continue;
            }
            roots = match (roots, self.roots_of(v, self.ty(*a))) {
                (Some(mut all), Some(more)) => {
                    all.extend(more);
                    Some(all)
                }
                _ => None,
            };
        }
        // Arrays the callee may leave in a `&mut` parameter: its own, and
        // those moved into the call; any other is new.
        let mut kept: Vec<Vec<String>> = Vec::new();
        let mut moved: Vec<String> = Vec::new();
        for ((a, v), mode) in args.iter().zip(&values).zip(&callee.modes) {
            let refs = self.direct_refs(v, self.ty(*a));
            if *mode == ParamMode::Owned {
                moved.extend(refs.iter().cloned());
            }
            kept.push(refs);
        }
        let alloc_before = self.state.alloc.clone();
        // The call is a step, and so is all the callee does; inside a
        // contract nothing is counted.
        let steps_before = self.state.steps.clone();
        let start = if self.spec == 0 {
            format!("(+ {steps_before} 1)")
        } else {
            steps_before.clone()
        };
        let saved_base = std::mem::replace(&mut self.steps_base, start.clone());
        self.state.steps = start.clone();
        let saved_f = self.f;
        let saved_locals =
            std::mem::replace(&mut self.state.locals, vec![None; callee.locals.len()]);
        self.f = callee;
        for (p, v) in callee.params.iter().zip(&values) {
            self.set_local(*p, v.clone());
        }
        for c in &callee.requires {
            if let Some(v) = self.spec_exec(c.cond) {
                let msg = format!("`requires` of `{}` holds: {}", callee.name, c.text);
                self.goal(Check::Contract(c.cond), &v, span, msg);
                self.assume(v);
            }
        }
        let saved_goals = self.goals_on;
        self.goals_on = false;
        for (local, e) in &callee.olds {
            if let Some(v) = self.spec_exec(*e) {
                self.set_local(*local, v);
            }
        }
        // `&mut` parameters that are not arrays: their final values go back
        // to the caller's places (arrays change through the heap).
        let lent: Vec<(usize, LocalId)> = callee
            .params
            .iter()
            .zip(&callee.modes)
            .enumerate()
            .filter(|(_, (p, m))| {
                **m == ParamMode::Mut && !matches!(callee.locals[p.0 as usize].ty, Ty::Array(_))
            })
            .map(|(i, (p, _))| (i, *p))
            .collect();
        let mut finals: Vec<(usize, String)> = Vec::new();
        let result = if self.inlinable[fid.0 as usize] && self.depth < MAX_CONTRACT_DEPTH {
            // Run the body in place: its own checks are proved with it.
            self.depth += 1;
            let v = self.exec(callee.body);
            self.depth -= 1;
            for (i, p) in &lent {
                let v = self.local(*p);
                finals.push((*i, v));
            }
            match v {
                Some(_) if callee.ret == Ty::Unit => "0".to_string(),
                Some(v) => v,
                None => self.fresh_ty(&callee.ret, &callee.name),
            }
        } else {
            // C changes elements, never how many there are.
            let none: [String; 0] = [];
            let resized = match self.prog.externs.contains_key(&fid) {
                true => Some(&none[..]),
                false => roots.as_deref(),
            };
            let before = self.state.clone();
            self.havoc_arrays(roots.as_deref(), resized);
            if roots.is_none() {
                // Nothing in the same call can change what it is lent (V0136).
                for (refs, mode) in kept.iter().zip(&callee.modes) {
                    if *mode == ParamMode::Shared {
                        self.unchanged(&before, refs);
                    }
                }
            }
            let s = self.fresh("Int", &format!("{}_steps", callee.name));
            self.assume(format!("(>= {s} 0)"));
            self.state.steps = format!("(+ {start} {s})");
            let result = self.fresh_ty(&callee.ret, &format!("{}_result", callee.name));
            self.set_local(callee.result, result.clone());
            self.repeated(fid, &values, &result);
            // The arrays it gives are new, or came with what it was given
            // to keep or to change.
            let given: Vec<_> = args.iter().zip(&values).zip(&callee.modes).collect();
            let listed = given.iter().all(|((a, v), mode)| {
                **mode == ParamMode::Shared || self.roots_of(v, self.ty(**a)).is_some()
            });
            if listed {
                let lent = given.iter().zip(&kept);
                let own: Vec<String> = lent
                    .filter(|((_, mode), _)| **mode != ParamMode::Shared)
                    .flat_map(|(_, refs)| refs.clone())
                    .collect();
                for r in self.direct_refs(&result, &callee.ret) {
                    let same: String = own.iter().map(|o| format!(" (= {r} {o})")).collect();
                    self.assume(format!("(or (not (select {alloc_before} {r})){same})"));
                }
            }
            for (i, p) in &lent {
                let ty = &callee.locals[p.0 as usize].ty;
                let v = self.fresh_ty(ty, &callee.locals[p.0 as usize].name);
                let fresh = self.direct_refs(&v, ty);
                for (k, r) in fresh.iter().enumerate() {
                    let same = kept[*i]
                        .iter()
                        .chain(&moved)
                        .map(|o| format!(" (= {r} {o})"));
                    let same: String = same.collect();
                    self.assume(format!("(or (not (select {alloc_before} {r})){same})"));
                    for o in &fresh[..k] {
                        self.assume(format!("(not (= {r} {o}))"));
                    }
                }
                self.set_local(*p, v.clone());
                finals.push((*i, v));
            }
            if self.depth < MAX_CONTRACT_DEPTH {
                self.depth += 1;
                for c in &callee.ensures {
                    if let Some(v) = self.spec_exec(c.cond) {
                        self.assume(v);
                    }
                }
                self.depth -= 1;
            }
            result
        };
        self.goals_on = saved_goals;
        self.f = saved_f;
        self.state.locals = saved_locals;
        self.steps_base = saved_base;
        if self.spec > 0 {
            self.state.steps = steps_before;
        }
        for (i, v) in finals {
            let arg = match self.prog.expr(args[i]).kind {
                TExprKind::Unwrap(inner) => inner,
                _ => args[i],
            };
            let place = self.place(arg)?;
            self.write(&place, v);
        }
        Some(result)
    }

    /// What the predicate of refinement type `ty` says about `value`, run
    /// in place (its own checks are proved with the predicate itself), or
    /// `None` if `ty` is not a refinement type.
    pub fn refinement_fact(&mut self, ty: &Ty, value: &str) -> Option<String> {
        let r = self.prog.refinement(ty)?;
        if self.depth > MAX_CONTRACT_DEPTH + 2 {
            return None;
        }
        let callee = self.prog.func(r.pred);
        let saved_f = self.f;
        let saved_locals =
            std::mem::replace(&mut self.state.locals, vec![None; callee.locals.len()]);
        let saved_goals = self.goals_on;
        self.f = callee;
        self.goals_on = false;
        self.set_local(callee.params[0], value.to_string());
        self.depth += 1;
        let fact = self.exec(callee.body);
        self.depth -= 1;
        self.goals_on = saved_goals;
        self.f = saved_f;
        self.state.locals = saved_locals;
        fact
    }

    /// Goal: `value`, about to be stored as refinement type `ty`, meets its
    /// predicate.
    pub fn refine_goal(&mut self, check: Check, ty: &Ty, value: &str, span: Span) {
        if let Some(fact) = self.refinement_fact(ty, value) {
            let text = self
                .prog
                .refinement(ty)
                .map(|r| r.text.clone())
                .unwrap_or_default();
            let msg = format!(
                "the refinement of `{}` holds: {text}",
                self.prog.ty_name(ty)
            );
            self.goal(check, &fact, span, msg);
        }
    }

    /// Goals: every `ensures` of the function being proved holds when it
    /// returns `value`; for a click handler, that its view's invariants
    /// hold again.
    pub fn check_ensures(&mut self, value: &str) {
        self.kept_by_click();
        let top = self.top;
        self.set_local(top.result, value.to_string());
        for c in &top.ensures {
            if let Some(v) = self.spec_exec(c.cond) {
                let msg = format!("`ensures` holds: {}", c.text);
                self.clause(Check::Contract(c.cond), &v, c.span, msg);
            }
        }
    }
}
