//! Bodies as Lean terms. Lean has no mutable variables, so each
//! assignment is a new `let` of the same name; an `if` statement gives
//! the variables it changes as a tuple; a loop becomes a recursive
//! helper (loops.rs).

use crate::Writer;
use std::collections::BTreeSet;
use veree_ast::tast::*;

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
        // A recursive call (veree-check src/measures.rs): it happens only
        // where its measure goes down, which Veree's prover shows is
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
                let now = self.val(*place);
                let v = self.val(*v);
                let value = match op {
                    None => v,
                    Some(ArithOp::Add) => format!("({now} + {v})"),
                    Some(ArithOp::Sub) => format!("({now} - {v})"),
                    Some(ArithOp::Mul) => format!("({now} * {v})"),
                    Some(ArithOp::Div) => format!("(Int.tdiv {now} {v})"),
                    Some(ArithOp::Rem) => format!("(Int.tmod {now} {v})"),
                };
                self.replaced(*place, value)
            }
            TExprKind::Push(place, v) => {
                let value = format!("({} ++ [{}])", self.val(*place), self.val(*v));
                self.replaced(*place, value)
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

    /// The `let` that gives `place` the new `value`: a field changes as a
    /// copy of its struct with it replaced, an element as a copy of its
    /// list with it set.
    fn replaced(&mut self, place: TExprId, mut value: String) -> Option<String> {
        let id = crate::fragment::root(self.prog, place)?;
        let mut at = place;
        loop {
            match self.prog.expr(at).kind {
                TExprKind::Field(base, k) => {
                    let field = self.field_name(&self.prog.expr(base).ty, k);
                    value = format!("({{ {} with {field} := {value} }})", self.val(base));
                    at = base;
                }
                TExprKind::Index(base, i) => {
                    let (list, i) = (self.val(base), self.val(i));
                    value = format!("(List.set {list} (Int.toNat {i}) {value})");
                    at = base;
                }
                _ => break,
            }
        }
        Some(format!("let {} := {value}", self.local(id)))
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
            TExprKind::Assign(place, _, _) | TExprKind::Push(place, _) => {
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
                kind: TLoop::Range { var, .. } | TLoop::Each { var, .. },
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
    pub(crate) fn read(&self, s: TExprId) -> BTreeSet<LocalId> {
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
}
