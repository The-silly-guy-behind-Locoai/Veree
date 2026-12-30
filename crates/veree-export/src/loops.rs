//! Loops as Lean helpers: each loop is a recursive function from the
//! variables it reads and changes to the values of those it changes,
//! with its measure (the range, the array's length, or `decreases`),
//! and a lemma that it keeps its invariants, proved by `fun_induction`.

use crate::{Helper, Writer};
use std::collections::BTreeSet;
use veree_ast::tast::*;

impl Writer<'_> {
    /// Write the helper for loop `s`, which changes `m`; the call that
    /// runs it.
    pub(crate) fn helper(&mut self, s: TExprId, m: &[LocalId]) -> String {
        let TExprKind::Loop {
            kind,
            invariants,
            decreases,
            body,
        } = self.prog.expr(s).kind.clone()
        else {
            unreachable!("a loop");
        };
        self.loops += 1;
        let name = crate::terms::ident(&format!("{}_loop{}", self.f.name, self.loops));
        let reads: Vec<LocalId> = self
            .read(s)
            .into_iter()
            .filter(|id| !m.contains(id))
            .collect();
        let range = match kind {
            TLoop::Range { var, lo, hi } => Some((var, lo, hi)),
            _ => None,
        };
        // A loop over an array goes along the list `each₀` from `at₀`.
        let each = match kind {
            TLoop::Each { var, array } => Some((var, array)),
            _ => None,
        };
        // Parameters: what it reads, then the range's end and variable,
        // then what it changes. Lean sees that those before the variable
        // stay the same in every call.
        let mut binders: Vec<String> = Vec::new();
        let mut params: Vec<String> = Vec::new();
        let mut call = vec![name.clone()];
        for &id in &reads {
            let n = self.local(id);
            binders.push(format!(
                "({n} : {})",
                self.ty(&self.f.locals[id.0 as usize].ty)
            ));
            params.push(n.clone());
            call.push(n);
        }
        if let Some((var, lo, hi)) = range {
            binders.push("(hi₀ : Int)".into());
            params.push("hi₀".into());
            call.push(self.val(hi));
            let v = self.local(var);
            binders.push(format!("({v} : Int)"));
            params.push(v);
            call.push(self.val(lo));
        }
        if let Some((_, array)) = each {
            let ty = self.ty(&self.prog.expr(array).ty);
            binders.push(format!("(each₀ : {ty})"));
            binders.push("(at₀ : Int)".into());
            params.extend(["each₀".to_string(), "at₀".to_string()]);
            call.push(self.val(array));
            call.push("0".into());
        }
        for &id in m {
            let n = self.local(id);
            binders.push(format!(
                "({n} : {})",
                self.ty(&self.f.locals[id.0 as usize].ty)
            ));
            params.push(n.clone());
            call.push(n);
        }
        let ret = self.tuple_ty(m);
        let state = self.tuple(m);
        // The loops inside know the variable's range.
        self.ranges.extend(range);
        let (lets, _) = self.lines(body, Some(m));
        if range.is_some() {
            self.ranges.pop();
        }
        let lets = if lets.is_empty() {
            String::new()
        } else {
            format!("{}; ", lets.join("; "))
        };
        let (text, measure) = match (range, each) {
            (_, Some((var, _))) => {
                let mut again = vec![name.clone()];
                for p in &params {
                    again.push(if p == "at₀" {
                        "(at₀ + 1)".into()
                    } else {
                        p.clone()
                    });
                }
                (
                    format!(
                        "if h₀ : at₀ < (each₀.length : Int) then (let {} := (each₀[(Int.toNat at₀)]!); {lets}{}) else {state}",
                        self.local(var),
                        again.join(" ")
                    ),
                    "((each₀.length : Int) - at₀).toNat".to_string(),
                )
            }
            (Some((var, _, _)), _) => {
                let v = self.local(var);
                let mut again = vec![name.clone()];
                for p in &params {
                    again.push(if *p == v {
                        format!("({v} + 1)")
                    } else {
                        p.clone()
                    });
                }
                (
                    format!(
                        "if h₀ : {v} < hi₀ then ({lets}{}) else {state}",
                        again.join(" ")
                    ),
                    format!("(hi₀ - {v}).toNat"),
                )
            }
            (None, None) => {
                let TLoop::While(cond) = kind else {
                    unreachable!("a loop with a condition");
                };
                let d = decreases.clone().expect("a loop with `decreases`").cond;
                let d0 = self.val(d);
                let c = self.prop(cond);
                (
                    format!(
                        "if {c} then (let measure₀ := {d0}; {lets}if h₀ : 0 ≤ measure₀ ∧ {} < measure₀ then {} {} else {state}) else {state}",
                        self.val(d),
                        name,
                        params.join(" ")
                    ),
                    format!("({d0}).toNat"),
                )
            }
        };
        let def = format!(
            "def {name} {} : {ret} :=\n  {text}\ntermination_by {measure}\ndecreasing_by all_goals (try simp_wf); omega",
            binders.join(" ")
        );
        let lemma = if invariants.is_empty() {
            None
        } else {
            let lemma = Lemma {
                looped: s,
                name: &name,
                binders: &binders,
                params: &params,
                reads: &reads,
            };
            Some(self.loop_lemma(&lemma, &invariants, kind, m))
        };
        self.helpers.push(Helper {
            name: name.clone(),
            def,
            lemma,
        });
        format!("({})", call.join(" "))
    }

    /// The statement and proof that the loop keeps its invariants, and,
    /// for a loop with a condition, that the condition is false after it.
    /// Besides the invariants, it assumes what Veree's prover knows in the
    /// loop: the range (`lo ≤ i ≤ hi₀`), the ranges of the loops around it
    /// whose variables it reads, and the function's `requires`
    /// that are about locals the loop only reads.
    fn loop_lemma(
        &mut self,
        lemma: &Lemma,
        invariants: &[TContract],
        kind: TLoop,
        m: &[LocalId],
    ) -> (String, String) {
        let Lemma {
            looped,
            name,
            binders,
            params,
            reads,
        } = *lemma;
        // Whether `e` reads only what the loop reads (a quantifier's own
        // variable apart).
        let only_reads = |w: &Self, e: TExprId| {
            let mut locals = BTreeSet::new();
            let mut bound = BTreeSet::new();
            crate::fragment::walk(w.prog, e, &mut |e| match w.prog.expr(e).kind {
                TExprKind::Local(id) => {
                    locals.insert(id);
                }
                TExprKind::Quantified { var, .. } => {
                    bound.insert(var);
                }
                _ => {}
            });
            locals.difference(&bound).all(|id| reads.contains(id))
        };
        let mut known = String::new();
        // The ranges of the loops around it, if they read only locals that
        // never change: their value is the one the outer lemma knows.
        let fixed = |w: &Self, e: TExprId| {
            let mut all = only_reads(w, e);
            crate::fragment::walk(w.prog, e, &mut |e| {
                if let TExprKind::Local(id) = w.prog.expr(e).kind {
                    all &= !w.f.locals[id.0 as usize].mutable;
                }
            });
            all
        };
        for (var, lo, hi) in self.ranges.clone() {
            if !reads.contains(&var) {
                continue;
            }
            let v = self.local(var);
            if fixed(self, lo) {
                known.push_str(&format!("{} ≤ {v} → ", self.val(lo)));
            }
            if fixed(self, hi) {
                known.push_str(&format!("{v} < {} → ", self.val(hi)));
            }
        }
        for r in &self.f.requires {
            if only_reads(self, r.cond) {
                known.push_str(&format!("{} → ", self.prop(r.cond)));
            }
        }
        let inv = |w: &mut Self| -> String {
            let parts: Vec<String> = invariants.iter().map(|c| w.prop(c.cond)).collect();
            format!("({})", parts.join(" ∧ "))
        };
        let before = inv(self);
        let result = format!("({name} {})", params.join(" "));
        let saved = self.subst.clone();
        for (k, &id) in m.iter().enumerate() {
            self.subst.insert(id, project(&result, k, m.len()));
        }
        let statement = match kind {
            TLoop::Range { var, lo, hi } => {
                let v = self.local(var);
                // The start, if the loop does not change what it reads.
                let start = if only_reads(self, lo) {
                    format!("{} ≤ {v} → ", self.val(lo))
                } else {
                    String::new()
                };
                // The end, likewise: `hi₀` is its value when the loop starts.
                let end = if only_reads(self, hi) {
                    format!("hi₀ = {} → ", self.val(hi))
                } else {
                    String::new()
                };
                self.subst.insert(var, "hi₀".into());
                let after = inv(self);
                format!("{start}{v} ≤ hi₀ → {end}{known}{before} → {after}")
            }
            TLoop::Each { array, .. } => {
                let list = if only_reads(self, array) {
                    format!("each₀ = {} → ", self.val(array))
                } else {
                    String::new()
                };
                let after = inv(self);
                format!("0 ≤ at₀ → at₀ ≤ (each₀.length : Int) → {list}{known}{before} → {after}")
            }
            TLoop::While(cond) => {
                let after = inv(self);
                let c = self.prop(cond);
                format!("{known}{before} → {after} ∧ ¬{c}")
            }
            _ => unreachable!("a loop with a condition or a range"),
        };
        self.subst = saved;
        let head = format!(
            "theorem {name}_spec {} :\n    {statement}",
            binders.join(" ")
        );
        // The lemmas of inner loops, for the calls of their helpers.
        let inner = if self.helpers.iter().any(|h| h.lemma.is_some()) {
            "    try dsimp only\n    veree_specs\n"
        } else {
            ""
        };
        // What the functions the loop calls ensure, as Veree's prover
        // knows a call by its contract; where that is not enough, those
        // without a contract are their bodies.
        let mut facts = String::new();
        let mut unfolds = String::new();
        let mut called: Vec<FnId> = Vec::new();
        crate::fragment::walk(self.prog, looped, &mut |e| {
            if let TExprKind::Call(g, _) = &self.prog.expr(e).kind
                && !called.contains(g)
                && self.prog.func(*g).name != self.f.name
            {
                called.push(*g);
            }
        });
        for g in called {
            let callee = self.prog.func(g);
            if callee.ensures.is_empty() && !crate::fragment::recursive(self.prog, callee) {
                unfolds.push_str(&format!("try unfold {} at *; ", (self.name_of)(g)));
            }
            for k in 1..=callee.ensures.len() {
                let theorem = callee.name.replace('.', "_");
                facts.push_str(&format!("    have := @{theorem}_ensures_{k}\n"));
            }
        }
        let close = if unfolds.is_empty() {
            "veree_close".to_string()
        } else {
            format!("first\n    | veree_close\n    | ({unfolds}veree_close)")
        };
        let proof = format!(
            "by\n  fun_induction {name} {}\n  all_goals\n    intros\n{}{facts}    {close}",
            params.join(" "),
            inner
        );
        (head, proof)
    }
}

/// What names a loop's lemma: the loop, the helper, its binders and
/// parameters, and the locals it only reads.
struct Lemma<'a> {
    looped: TExprId,
    name: &'a str,
    binders: &'a [String],
    params: &'a [String],
    reads: &'a [LocalId],
}

/// Part `k` of a tuple of `n` values.
fn project(tuple: &str, k: usize, n: usize) -> String {
    if n == 1 {
        return tuple.to_string();
    }
    let mut out = tuple.to_string();
    for _ in 0..k {
        out = format!("{out}.2");
    }
    if k + 1 < n { format!("{out}.1") } else { out }
}
