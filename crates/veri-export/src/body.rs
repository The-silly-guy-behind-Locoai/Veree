//! Bodies as Lean terms. Lean has no mutable variables, so each
//! assignment is a new `let` of the same name; an `if` statement gives
//! the variables it changes as a tuple; a loop becomes a recursive
//! helper function from the variables it reads and changes to the values
//! of those it changes, with the loop's `decreases` as its measure.

use crate::{Helper, Writer};
use std::collections::BTreeSet;
use veri_ast::tast::*;

impl Writer<'_> {
    /// `e` as one term. With `tail`, `e` runs for what it changes and the
    /// term's value is the tuple of those locals.
    pub(crate) fn block(&mut self, e: TExprId, tail: Option<&[LocalId]>) -> String {
        let (lets, value) = self.lines(e, tail);
        if lets.is_empty() {
            return value;
        }
        format!("({}; {value})", lets.join("; "))
    }

    /// The `let`s of `e` and its value (see [`Writer::block`]).
    pub(crate) fn lines(&mut self, e: TExprId, tail: Option<&[LocalId]>) -> (Vec<String>, String) {
        let x = self.prog.expr(e);
        let stmts: Vec<TExprId> = match &x.kind {
            TExprKind::Block(s) => s.clone(),
            _ if tail.is_some() => vec![e],
            TExprKind::If(arms, other) => return (vec![], self.if_value(arms, *other)),
            _ => return (vec![], self.val(e)),
        };
        let valued = tail.is_none() && !matches!(x.ty, Ty::Unit | Ty::Never) && !stmts.is_empty();
        let body = if valued {
            &stmts[..stmts.len() - 1]
        } else {
            &stmts[..]
        };
        let mut lets = Vec::new();
        for &s in body {
            if let Some(line) = self.statement(s) {
                lets.push(line);
            }
        }
        let value = match tail {
            Some(m) => self.tuple(m),
            None if valued => {
                let last = stmts[stmts.len() - 1];
                match &self.prog.expr(last).kind {
                    TExprKind::If(arms, other) => self.if_value(arms, *other),
                    _ => self.val(last),
                }
            }
            None => "()".into(),
        };
        // A recursive call (veri-check src/measures.rs): it happens only
        // where its measure goes down, which Veri's prover shows is
        // always, so Lean sees that the recursion ends.
        let guard = body.iter().find_map(|&s| match &self.prog.expr(s).kind {
            TExprKind::Assert(c) if c.recursion.is_some() => Some(c.cond),
            _ => None,
        });
        if let Some(cond) = guard {
            let p = self.prop(cond);
            return (lets, format!("(if h₀ : {p} then {value} else default)"));
        }
        (lets, value)
    }

    fn if_value(&mut self, arms: &[(TExprId, TExprId)], other: Option<TExprId>) -> String {
        let mut out = match other {
            Some(b) => self.block(b, None),
            None => "()".into(),
        };
        for &(c, b) in arms.iter().rev() {
            out = format!(
                "(if {} then {} else {out})",
                self.prop(c),
                self.block(b, None)
            );
        }
        out
    }

    /// One statement as a `let`, or nothing if it changes no variable.
    fn statement(&mut self, s: TExprId) -> Option<String> {
        match &self.prog.expr(s).kind.clone() {
            TExprKind::Let(id, v) => Some(format!("let {} := {}", self.local(*id), self.val(*v))),
            TExprKind::Assign(place, op, v) => {
                // A field changes as a copy of its struct with it replaced.
                let id = crate::fragment::root(self.prog, *place)?;
                let now = self.val(*place);
                let v = self.val(*v);
                let mut value = match op {
                    None => v,
                    Some(ArithOp::Add) => format!("({now} + {v})"),
                    Some(ArithOp::Sub) => format!("({now} - {v})"),
                    Some(ArithOp::Mul) => format!("({now} * {v})"),
                    Some(ArithOp::Div) => format!("(Int.tdiv {now} {v})"),
                    Some(ArithOp::Rem) => format!("(Int.tmod {now} {v})"),
                };
                let mut at = *place;
                while let TExprKind::Field(base, k) = self.prog.expr(at).kind {
                    let field = self.field_name(&self.prog.expr(base).ty, k);
                    value = format!("({{ {} with {field} := {value} }})", self.val(base));
                    at = base;
                }
                Some(format!("let {} := {value}", self.local(id)))
            }
            TExprKind::If(arms, other) => {
                let m = self.changed(s);
                if m.is_empty() {
                    return None;
                }
                let mut out = match other {
                    Some(b) => self.block(*b, Some(&m)),
                    None => self.tuple(&m),
                };
                for &(c, b) in arms.iter().rev() {
                    let then = self.block(b, Some(&m));
                    out = format!("(if {} then {then} else {out})", self.prop(c));
                }
                Some(format!("let {} := {out}", self.tuple(&m)))
            }
            TExprKind::Match(..) => {
                let m = self.changed(s);
                if m.is_empty() {
                    return None;
                }
                let out = self.match_term(s, Some(&m));
                Some(format!("let {} := {out}", self.tuple(&m)))
            }
            TExprKind::Block(_) => {
                let m = self.changed(s);
                if m.is_empty() {
                    return None;
                }
                Some(format!(
                    "let {} := {}",
                    self.tuple(&m),
                    self.block(s, Some(&m))
                ))
            }
            TExprKind::Loop { .. } => {
                let m = self.changed(s);
                if m.is_empty() {
                    return None;
                }
                let call = self.helper(s, &m);
                Some(format!("let {} := {call}", self.tuple(&m)))
            }
            _ => None,
        }
    }

    /// `x`, or `(x, y, ...)` for several locals.
    pub(crate) fn tuple(&self, m: &[LocalId]) -> String {
        let names: Vec<String> = m.iter().map(|&id| self.local(id)).collect();
        if names.len() == 1 {
            names[0].clone()
        } else {
            format!("({})", names.join(", "))
        }
    }

    pub(crate) fn tuple_ty(&self, m: &[LocalId]) -> String {
        let tys: Vec<String> = m
            .iter()
            .map(|&id| self.ty(&self.f.locals[id.0 as usize].ty))
            .collect();
        tys.join(" × ")
    }

    /// The locals `s` assigns that are declared before it, in order.
    pub(crate) fn changed(&self, s: TExprId) -> Vec<LocalId> {
        let (assigned, declared) = self.scan(s);
        assigned.difference(&declared).copied().collect()
    }

    /// The locals `s` assigns, and those it declares.
    fn scan(&self, s: TExprId) -> (BTreeSet<LocalId>, BTreeSet<LocalId>) {
        let mut assigned = BTreeSet::new();
        let mut declared = BTreeSet::new();
        crate::fragment::walk(self.prog, s, &mut |e| match &self.prog.expr(e).kind {
            TExprKind::Assign(place, _, _) => {
                if let Some(id) = crate::fragment::root(self.prog, *place) {
                    assigned.insert(id);
                }
            }
            TExprKind::Let(id, _) => {
                declared.insert(*id);
            }
            TExprKind::Match(_, arms) => {
                for arm in arms {
                    if let TPattern::Tag { bindings, .. } = &arm.pattern {
                        declared.extend(bindings.iter().map(|(_, id)| *id));
                    }
                }
            }
            TExprKind::Loop {
                kind: TLoop::Range { var, .. },
                ..
            }
            | TExprKind::Quantified { var, .. } => {
                declared.insert(*var);
            }
            _ => {}
        });
        (assigned, declared)
    }

    /// The locals `s` reads that are declared before it.
    fn read(&self, s: TExprId) -> BTreeSet<LocalId> {
        let (_, declared) = self.scan(s);
        let mut out = BTreeSet::new();
        crate::fragment::walk(self.prog, s, &mut |e| {
            if let TExprKind::Local(id) = self.prog.expr(e).kind
                && !declared.contains(&id)
            {
                out.insert(id);
            }
        });
        out
    }

    /// Write the helper for loop `s`, which changes `m`; the call that
    /// runs it.
    fn helper(&mut self, s: TExprId, m: &[LocalId]) -> String {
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
        let (lets, _) = self.lines(body, Some(m));
        let lets = if lets.is_empty() {
            String::new()
        } else {
            format!("{}; ", lets.join("; "))
        };
        let (text, measure) = match range {
            Some((var, _, _)) => {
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
            None => {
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
    /// Besides the invariants, it assumes what Veri's prover knows in the
    /// loop: the range (`lo ≤ i ≤ hi₀`) and the function's `requires`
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
        let only_reads = |w: &Self, e: TExprId| {
            let mut locals = BTreeSet::new();
            crate::fragment::walk(w.prog, e, &mut |e| {
                if let TExprKind::Local(id) = w.prog.expr(e).kind {
                    locals.insert(id);
                }
            });
            locals.iter().all(|id| reads.contains(id))
        };
        let mut known = String::new();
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
            TLoop::Range { var, lo, .. } => {
                let v = self.local(var);
                // The start, if the loop does not change what it reads.
                let start = if only_reads(self, lo) {
                    format!("{} ≤ {v} → ", self.val(lo))
                } else {
                    String::new()
                };
                self.subst.insert(var, "hi₀".into());
                let after = inv(self);
                format!("{start}{v} ≤ hi₀ → {known}{before} → {after}")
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
        let inner: Vec<String> = self
            .helpers
            .iter()
            .filter(|h| h.lemma.is_some())
            .map(|h| format!("      have := @{}_spec\n", h.name))
            .collect();
        // What the functions the loop calls ensure, as Veri's prover
        // knows a call by its contract.
        let mut facts = String::new();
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
            for k in 1..=callee.ensures.len() {
                let theorem = callee.name.replace('.', "_");
                facts.push_str(&format!("    have := @{theorem}_ensures_{k}\n"));
            }
        }
        let proof = format!(
            "by\n  fun_induction {name} {}\n  all_goals\n    intros\n{}{facts}    veri_close",
            params.join(" "),
            inner.concat().replace("      ", "    ")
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
