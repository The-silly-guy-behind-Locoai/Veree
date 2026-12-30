//! `veree export --lean`: a program's pure functions as Lean 4
//! definitions and their contracts as Lean theorems, each with a proof
//! that Lean checks on its own, so what Veree's prover found (with Z3)
//! is checked again by a second, independent kernel.
//!
//! Integers are Lean's `Int`: the export says what the functions compute
//! when no step overflows, and that no step overflows is the part Veree's
//! prover alone proves. `/` and `%` are `Int.tdiv` and `Int.tmod`, which
//! round toward zero as Veree does. A loop becomes a recursive helper
//! whose measure is the loop's `decreases`; it stops early where the
//! measure would not go down, which Veree's prover shows never happens,
//! so Lean accepts it as terminating without that proof.

mod body;
mod fragment;
mod loops;
mod terms;

use std::collections::BTreeMap;
use veree_ast::tast::*;

/// The Lean file and what is in it.
pub struct Export {
    /// The Lean structures and inductive types of the struct and sum
    /// types the parts use, those a type holds first.
    pub structures: Vec<String>,
    pub parts: Vec<Part>,
    /// Functions left out, with the reason.
    pub skipped: Vec<(FnId, String)>,
    namespace: String,
}

/// One declaration of the file.
pub struct Part {
    pub kind: Kind,
    /// The Veree function it comes from.
    pub function: String,
    /// What it says: a contract's text, or the function's name.
    pub what: String,
    /// The declaration up to `:=`.
    pub head: String,
    /// Its proof or definition, after `:=`.
    pub body: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A function, or the helper of one of its loops.
    Def,
    /// That a loop keeps its invariants.
    Lemma,
    /// That a function meets one `ensures` when its `requires` hold.
    Theorem,
}

/// Helpers made while writing one function: a loop's definition and its
/// lemma (statement and proof).
pub(crate) struct Helper {
    pub name: String,
    pub def: String,
    pub lemma: Option<(String, String)>,
}

pub(crate) struct Writer<'a> {
    pub prog: &'a TProgram,
    pub f: &'a TFn,
    pub name_of: &'a dyn Fn(FnId) -> String,
    /// What stands for a local instead of its name.
    pub subst: BTreeMap<LocalId, String>,
    pub helpers: Vec<Helper>,
    /// Loops written so far in this function.
    pub loops: usize,
    /// The range loops around the statement being written: each one's
    /// variable, start and end.
    pub ranges: Vec<(LocalId, TExprId, TExprId)>,
}

/// The export of every function of `prog` that has a Lean form, in a
/// namespace named `namespace`.
pub fn lean(prog: &TProgram, namespace: &str) -> Export {
    let skip: Vec<usize> = prog.not_compiled();
    let mut reasons: BTreeMap<usize, String> = BTreeMap::new();
    let mut candidates: Vec<usize> = Vec::new();
    // Functions in the order of the source (spans are global), so that
    // the file does not depend on how the checker numbers them; copies of
    // a generic function share its span and go by name.
    let place = |i: usize| (prog.fns[i].span.start, prog.fns[i].name.clone());
    let mut by_place: Vec<usize> = (0..prog.fns.len()).collect();
    by_place.sort_by_key(|&i| place(i));
    for i in by_place {
        let f = &prog.fns[i];
        if skip.contains(&i) || prog.is_test(FnId(i as u32)) {
            continue;
        }
        match fragment::reason(prog, f) {
            Some(r) => {
                reasons.insert(i, r);
            }
            None if f.decreases.is_none() && fragment::recursive(prog, f) => {
                reasons.insert(i, "it calls itself and has no `decreases`".into());
            }
            None => candidates.push(i),
        }
    }
    // A function goes out only if every function it calls does; callees
    // come first.
    let mut order: Vec<usize> = Vec::new();
    loop {
        let before = order.len();
        for &i in &candidates {
            if order.contains(&i) || reasons.contains_key(&i) {
                continue;
            }
            let calls = fragment::callees(prog, &prog.fns[i]);
            if let Some(g) = calls.iter().find(|g| reasons.contains_key(&(g.0 as usize))) {
                let why = format!(
                    "it calls `{}`, which is left out",
                    prog.fns[g.0 as usize].name
                );
                reasons.insert(i, why);
                continue;
            }
            if calls.iter().all(|g| order.contains(&(g.0 as usize))) {
                order.push(i);
            }
        }
        if order.len() == before {
            break;
        }
    }
    for &i in &candidates {
        if !order.contains(&i) && !reasons.contains_key(&i) {
            reasons.insert(i, "it calls functions that call it back".into());
        }
    }
    let name_of = |g: FnId| terms::ident(&prog.fns[g.0 as usize].name);
    let mut parts = Vec::new();
    // The helpers with lemmas of each function, for the proofs of the
    // functions that call it.
    let mut lemmas: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for &i in &order {
        let f = &prog.fns[i];
        let mut w = Writer {
            prog,
            f,
            name_of: &name_of,
            subst: BTreeMap::new(),
            helpers: Vec::new(),
            loops: 0,
            ranges: Vec::new(),
        };
        let def = w.definition();
        for h in &w.helpers {
            parts.push(split(Kind::Def, &f.name, &h.name, &h.def));
            if let Some((head, proof)) = &h.lemma {
                parts.push(Part {
                    kind: Kind::Lemma,
                    function: f.name.clone(),
                    what: "its loop keeps its invariants".into(),
                    head: head.clone(),
                    body: proof.clone(),
                });
            }
        }
        parts.push(split(Kind::Def, &f.name, &f.name, &def));
        let mut used: Vec<String> = w
            .helpers
            .iter()
            .filter(|h| h.lemma.is_some())
            .map(|h| h.name.clone())
            .collect();
        let calls = fragment::callees(prog, f);
        for g in &calls {
            used.extend(lemmas.get(&(g.0 as usize)).cloned().unwrap_or_default());
        }
        lemmas.insert(i, used.clone());
        let unfolds: Vec<String> = calls.iter().map(|g| name_of(*g)).collect();
        for (k, c) in f.ensures.iter().enumerate() {
            let (head, proof) = w.theorem(k + 1, c, &used, &unfolds);
            parts.push(Part {
                kind: Kind::Theorem,
                function: f.name.clone(),
                what: format!("ensures {}", c.text),
                head,
                body: proof,
            });
        }
    }
    let mut types: Vec<TypeId> = Vec::new();
    for &i in &order {
        let f = &prog.fns[i];
        for l in &f.locals {
            fragment::types_in(prog, &l.ty, &mut types);
        }
        fragment::types_in(prog, &f.ret, &mut types);
        let mut seen = |e: TExprId| fragment::types_in(prog, &prog.expr(e).ty, &mut types);
        for c in f.requires.iter().chain(&f.ensures) {
            fragment::walk(prog, c.cond, &mut seen);
        }
        fragment::walk(prog, f.body, &mut seen);
    }
    let structures = fragment::in_order(prog, &types)
        .into_iter()
        .map(|t| terms::declaration(prog, t))
        .collect();
    let mut skipped: Vec<(FnId, String)> = reasons
        .into_iter()
        .map(|(i, r)| (FnId(i as u32), r))
        .collect();
    skipped.sort_by_key(|(id, _)| place(id.0 as usize));
    Export {
        structures,
        parts,
        skipped,
        namespace: terms::ident(namespace),
    }
}

/// A declaration's text cut at its first `:=`.
fn split(kind: Kind, function: &str, what: &str, text: &str) -> Part {
    let at = text.find(" :=").expect("a definition");
    Part {
        kind,
        function: function.to_string(),
        what: what.to_string(),
        head: text[..at].to_string(),
        body: text[at + 3..].to_string(),
    }
}

impl Export {
    /// The file, with `sorry` as the proof of each part in `unproved`;
    /// also the first line of each part.
    pub fn render(&self, file: &str, unproved: &[usize]) -> (String, Vec<usize>) {
        let mut out = format!(
            "import Lean\n\n\
             -- Written by `veree export --lean {file}`: the pure functions of the program\n\
             -- and their contracts. Integers are `Int`: that no step overflows is proved\n\
             -- by Veree's prover, not here.\n\n\
             set_option linter.unusedVariables false\n\n{PRELUDE}\nnamespace {}\n",
            self.namespace
        );
        for s in &self.structures {
            out.push_str(&format!("\n{s}\n"));
        }
        let mut starts = Vec::new();
        for (i, p) in self.parts.iter().enumerate() {
            out.push('\n');
            starts.push(out.lines().count() + 1);
            if unproved.contains(&i) {
                out.push_str(&format!(
                    "-- Lean could not re-check this proof.\n{} := by\n  sorry\n",
                    p.head
                ));
            } else {
                let gap = if p.body.starts_with('\n') { "" } else { " " };
                out.push_str(&format!("{} :={gap}{}\n", p.head, p.body));
            }
        }
        out.push_str(&format!("\nend {}\n", self.namespace));
        (out, starts)
    }
}

/// What every file starts with: the facts about `Int.tmod`, a tactic
/// that adds them for each `tmod` term in a goal, and the tactic every
/// proof ends with: split the `if`s, then linear arithmetic (`omega`),
/// with the hypotheses simplified (lets unfolded) if that is not enough.
pub const PRELUDE: &str = include_str!("prelude.lean");

impl Writer<'_> {
    /// The function as a Lean `def`.
    fn definition(&mut self) -> String {
        let binders = self.binders();
        let ret = self.ty(&self.f.ret);
        let (lets, value) = self.lines(self.f.body, None);
        let mut out = format!("def {} {binders} : {ret} :=\n", terms::ident(&self.f.name));
        for l in lets {
            out.push_str(&format!("  {l}\n"));
        }
        out.push_str(&format!("  {value}"));
        if let Some(d) = &self.f.decreases
            && fragment::recursive(self.prog, self.f)
        {
            let m = self.val(d.cond);
            out.push_str(&format!(
                "\ntermination_by ({m}).toNat\ndecreasing_by all_goals (try simp_wf); omega"
            ));
        }
        out
    }

    fn binders(&self) -> String {
        let parts: Vec<String> = self
            .f
            .params
            .iter()
            .map(|&p| {
                let l = &self.f.locals[p.0 as usize];
                format!("({} : {})", terms::ident(&l.name), self.ty(&l.ty))
            })
            .collect();
        parts.join(" ")
    }

    /// Theorem `k`: the function meets `ensures c` when its `requires`
    /// hold. Its proof unfolds the function and those it calls, and uses
    /// the lemmas of the loops in them.
    fn theorem(
        &mut self,
        k: usize,
        c: &TContract,
        lemmas: &[String],
        unfolds: &[String],
    ) -> (String, String) {
        let name = terms::ident(&self.f.name);
        let mut call = name.clone();
        for &p in &self.f.params {
            call = format!("{call} {}", terms::ident(&self.f.locals[p.0 as usize].name));
        }
        let mut hyps = String::new();
        for (j, r) in self.f.requires.iter().enumerate() {
            hyps.push_str(&format!(" (h{} : {})", j + 1, self.prop(r.cond)));
        }
        self.subst.insert(self.f.result, format!("({call})"));
        for (l, e) in &self.f.olds {
            let v = self.val(*e);
            self.subst.insert(*l, v);
        }
        let goal = self.prop(c.cond);
        self.subst.remove(&self.f.result);
        let head = format!(
            "theorem {}_ensures_{k} {}{hyps} :\n    {goal}",
            self.f.name.replace('.', "_"),
            self.binders()
        );
        let mut proof = String::from("by\n");
        // The lemmas of the loops, for the calls of their helpers that
        // the unfolded body makes (`veree_specs`).
        let specs = |indent: &str| {
            if lemmas.is_empty() {
                String::new()
            } else {
                format!("{indent}try dsimp only\n{indent}veree_specs\n")
            }
        };
        if fragment::recursive(self.prog, self.f) {
            // Induction along the recursion: each recursive call's result
            // meets the `ensures` when its arguments meet the `requires`.
            let hs: Vec<String> = (1..=self.f.requires.len())
                .map(|j| format!("h{j}"))
                .collect();
            if !hs.is_empty() {
                proof.push_str(&format!("  revert {}\n", hs.join(" ")));
            }
            proof.push_str(&format!(
                "  fun_induction {}\n  all_goals\n    intros\n",
                call
            ));
            proof.push_str(&specs("    "));
            for u in unfolds {
                proof.push_str(&format!("    try unfold {u} at *\n"));
            }
            proof.push_str("    veree_close");
            return (head, proof);
        }
        // A struct parameter as its fields, so that equal fields make equal
        // structs and projections of a construction reduce; a sum type's
        // or an Option's as one case per variant, each proved alike.
        let mut split = false;
        for &p in &self.f.params {
            let l = &self.f.locals[p.0 as usize];
            if matches!(l.ty, Ty::Struct(_) | Ty::Sum(_) | Ty::Option(_)) {
                // After a split, every case is split again.
                let each = if split { "all_goals " } else { "" };
                proof.push_str(&format!("  {each}cases {}\n", terms::ident(&l.name)));
                split |= !matches!(l.ty, Ty::Struct(_));
            }
        }
        let indent = if split {
            proof.push_str("  all_goals\n");
            "    "
        } else {
            "  "
        };
        proof.push_str(&format!("{indent}unfold {name}\n"));
        proof.push_str(&specs(indent));
        for u in unfolds {
            proof.push_str(&format!("{indent}try unfold {u} at *\n"));
        }
        proof.push_str(&format!("{indent}veree_close"));
        (head, proof)
    }
}
