//! Calls are proved modularly. At a call the callee's `requires` is a
//! goal; afterwards its `ensures` is assumed about a fresh result, and if
//! an argument can reach an array, the heap is forgotten (the callee may
//! push through an alias). The callee's body is proved on its own.

use crate::exec::Exec;
use veri_ast::tast::*;
use veri_diagnostics::Span;

/// How deeply callee contracts that call other functions are expanded.
const MAX_CONTRACT_DEPTH: usize = 2;

impl Exec<'_> {
    pub fn call(&mut self, fid: FnId, args: &[TExprId], span: Span) -> Option<String> {
        let mut values = Vec::new();
        for a in args {
            values.push(self.exec(*a)?);
        }
        // The callee can change the arrays its arguments reach, and no
        // others (there are no global variables).
        let mut roots = Some(Vec::new());
        let changes = !self.keeps_arrays[fid.0 as usize];
        for (a, v) in args.iter().zip(&values).filter(|_| changes) {
            roots = match (roots, self.roots_of(v, self.ty(*a))) {
                (Some(mut all), Some(more)) => {
                    all.extend(more);
                    Some(all)
                }
                _ => None,
            };
        }
        let callee = self.prog.func(fid);
        let saved_f = self.f;
        let saved_locals =
            std::mem::replace(&mut self.state.locals, vec![None; callee.locals.len()]);
        self.f = callee;
        for (p, v) in callee.params.iter().zip(values) {
            self.set_local(*p, v);
        }
        for c in &callee.requires {
            if let Some(v) = self.exec(c.cond) {
                let msg = format!("`requires` of `{}` holds: {}", callee.name, c.text);
                self.goal(Check::Contract(c.cond), &v, span, msg);
                self.assume(v);
            }
        }
        let saved_goals = self.goals_on;
        self.goals_on = false;
        for (local, e) in &callee.olds {
            if let Some(v) = self.exec(*e) {
                self.set_local(*local, v);
            }
        }
        let result = if self.inlinable[fid.0 as usize] && self.depth < MAX_CONTRACT_DEPTH {
            // Run the body in place: its own checks are proved with it.
            self.depth += 1;
            let v = self.exec(callee.body);
            self.depth -= 1;
            match v {
                Some(_) if callee.ret == Ty::Unit => "0".to_string(),
                Some(v) => v,
                None => self.fresh_ty(&callee.ret, &callee.name),
            }
        } else {
            self.havoc_arrays(roots.as_deref());
            let result = self.fresh_ty(&callee.ret, &format!("{}_result", callee.name));
            self.set_local(callee.result, result.clone());
            if self.depth < MAX_CONTRACT_DEPTH {
                self.depth += 1;
                for c in &callee.ensures {
                    if let Some(v) = self.exec(c.cond) {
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
    /// returns `value`.
    pub fn check_ensures(&mut self, value: &str) {
        let top = self.top;
        self.set_local(top.result, value.to_string());
        for c in &top.ensures {
            if let Some(v) = self.exec(c.cond) {
                let msg = format!("`ensures` holds: {}", c.text);
                self.clause(Check::Contract(c.cond), &v, c.span, msg);
            }
        }
    }
}
