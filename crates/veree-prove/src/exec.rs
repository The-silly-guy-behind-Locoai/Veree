//! The symbolic executor: walks a function's typed AST, keeping each
//! local's value as an SMT term, and turns every runtime check into a
//! proof goal that Z3 answers on the spot.
//!
//! Facts known on the current path live in a stack of scopes: assumptions
//! (branch conditions, `requires`, callee `ensures`) and binders (the
//! variable of a `forall`). A goal is proved under all of them.

use crate::Goal;
use crate::digits;
use crate::joins;
use crate::repeats;
use crate::smt::{Answer, Session};
use crate::sorts;
use crate::text;
use std::collections::BTreeMap;
use veree_ast::tast::view::TView;
use veree_ast::tast::*;
use veree_diagnostics::{Sources, Span, one_line};

/// The values on one path: locals of the current function, and the heap.
#[derive(Clone, Debug)]
pub struct State {
    pub locals: Vec<Option<String>>,
    /// Array contents by element type: `(Array Int (Array Int E))`.
    pub heap: BTreeMap<String, String>,
    /// Array lengths: `(Array Int Int)`.
    pub lens: String,
    /// Which references are in use: `(Array Int Bool)`.
    pub alloc: String,
    /// Loop iterations started and calls made since the function being
    /// proved was entered (`Int`).
    pub steps: String,
}

#[derive(Clone, Debug)]
pub enum Scope {
    Assume(String),
    /// A quantified variable with its range `lo <= var < hi`.
    Bind {
        var: String,
        lo: String,
        hi: String,
    },
}

/// What `break` and `continue` leave behind in the loop they belong to.
pub struct LoopCtx {
    /// End states of iterations: normal ends and `continue`s.
    pub next: Vec<(String, State)>,
    /// States at `break`, with the path condition reaching them.
    pub breaks: Vec<(String, State)>,
    /// The scope depth where the body began.
    pub depth: usize,
}

pub struct Exec<'a> {
    pub prog: &'a TProgram,
    pub sources: &'a Sources,
    pub smt: &'a mut Session,
    pub goals: &'a mut Vec<Goal>,
    /// The function being proved.
    pub top: &'a TFn,
    /// The function whose locals `state.locals` holds: `top`, or a callee
    /// whose contract is being read.
    pub f: &'a TFn,
    pub state: State,
    pub scopes: Vec<Scope>,
    pub loops: Vec<LoopCtx>,
    /// Off while reading facts that are assumed, not checked.
    pub goals_on: bool,
    /// While a fact is read where the program does not evaluate it (after
    /// a loop): the checks that must hold for it to mean anything, each
    /// under the assumptions made since the scope depth given.
    pub needs: Option<(usize, Vec<String>)>,
    /// How deeply callee contracts are being expanded.
    pub depth: usize,
    /// The parameters of `top` as (name, initial value, type), for
    /// counterexamples, and the initial heap.
    pub params: Vec<(String, String, Ty)>,
    pub initial: Option<State>,
    /// Inside the inductive step of loops: the locals the loops assign,
    /// with their values at the start of the iteration.
    pub iteration: Vec<(String, String)>,
    /// Whether the counterexample being shown is exact Veree source.
    pub exact: bool,
    pub counter: &'a mut usize,
    /// String literals declared so far: text to constant.
    pub strings: &'a mut BTreeMap<String, String>,
    /// For each function: whether it leaves existing arrays alone.
    pub keeps_arrays: &'a [bool],
    /// For each function: whether a call can run its body in place.
    pub inlinable: &'a [bool],
    /// Each heap's element sort.
    pub heap_sorts: &'a BTreeMap<String, String>,
    /// `steps` when the function whose contracts are being read started:
    /// `steps` in a contract is `state.steps` minus this.
    pub steps_base: String,
    /// Above zero while contracts are read: work done there is not
    /// counted, as at runtime.
    pub spec: u32,
    /// Prove that every `i64` stays within ±(2^53 - 1), where JavaScript's
    /// numbers hold integers exactly (`fits_numbers`).
    pub narrow: bool,
    /// The long terms that have a name (names.rs).
    pub names: BTreeMap<String, String>,
    /// The remainders written so far: `a % b` to `(a, b)` (remainder.rs).
    pub rems: BTreeMap<String, (String, String)>,
    /// The functions without effects called so far (repeats.rs).
    pub made: BTreeMap<u32, repeats::Made>,
    /// The joined texts so far (joins.rs), and whether `str_join` is
    /// declared.
    pub joins: Vec<joins::Joined>,
    pub join_declared: bool,
    /// The numbers written as text and read from it so far (digits.rs).
    pub digits: digits::Digits,
    /// The functions for bit operations declared so far (bits.rs).
    pub bit_functions: std::collections::BTreeSet<String>,
    /// The program looks into text (text.rs).
    pub reads_text: bool,
    /// What its proof does with text.
    pub text_uses: text::Uses,
    /// The view whose click handler is being proved.
    pub clicked: Option<&'a TView>,
}

/// The largest integer a JavaScript number holds exactly with every
/// smaller one: 2^53 - 1.
pub const NUMBER_MAX: i64 = (1 << 53) - 1;

impl<'a> Exec<'a> {
    /// The range values of integer type `ty` stay in: `sorts::int_range`,
    /// or for `i64` in a narrow proof the range of exact numbers.
    pub fn int_range(&self, ty: &Ty) -> (i64, i64) {
        match ty {
            Ty::I64 if self.narrow => (-NUMBER_MAX, NUMBER_MAX),
            _ => sorts::int_range(ty),
        }
    }

    /// A new constant of `sort`. Inside a `forall` it is a function of the
    /// bound variables, since it may differ for each of them.
    pub fn fresh(&mut self, sort: &str, hint: &str) -> String {
        *self.counter += 1;
        let clean: String = hint
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        let name = format!("{clean}_{}", self.counter);
        let bound: Vec<&str> = self
            .scopes
            .iter()
            .filter_map(|s| match s {
                Scope::Bind { var, .. } => Some(var.as_str()),
                Scope::Assume(_) => None,
            })
            .collect();
        if bound.is_empty() {
            self.smt.tell(&format!("(declare-const {name} {sort})"));
            name
        } else {
            let args = vec!["Int"; bound.len()].join(" ");
            self.smt
                .tell(&format!("(declare-fun {name} ({args}) {sort})"));
            format!("({name} {})", bound.join(" "))
        }
    }

    /// A new value of type `ty`, within the type's range.
    pub fn fresh_ty(&mut self, ty: &Ty, hint: &str) -> String {
        let sort = sorts::sort(self.prog, ty);
        let v = self.fresh(&sort, hint);
        self.typed(&v, ty);
        v
    }

    /// Assume what the type of a value read from somewhere unknown (a
    /// parameter, the heap, a field) guarantees: an integer is in range.
    /// An array read out of a value exists already.
    pub fn typed(&mut self, v: &str, ty: &Ty) {
        // A value of a refinement type meets its predicate.
        if let Some(fact) = self.refinement_fact(ty, v) {
            self.assume(fact);
        }
        let ty = sorts::resolve_distinct(self.prog, ty);
        if matches!(ty, Ty::Array(_)) && !self.state.alloc.is_empty() {
            self.assume(format!("(select {} {v})", self.state.alloc));
        }
        if ty == Ty::Str {
            self.whole(v);
        }
        if matches!(ty, Ty::I32 | Ty::I64) {
            let (lo, hi) = self.int_range(&ty);
            self.assume(format!(
                "(and (<= {} {v}) (<= {v} {}))",
                sorts::int_literal(lo),
                sorts::int_literal(hi)
            ));
        }
    }

    pub fn assume(&mut self, fact: String) {
        if fact != "true" {
            self.scopes.push(Scope::Assume(fact));
        }
    }

    /// Whether nothing around names a variable of a `forall`: a value made
    /// here can then be named by facts stated later.
    pub fn free(&self) -> bool {
        !self.scopes.iter().any(|s| matches!(s, Scope::Bind { .. }))
    }

    /// `term` under every scope: assumptions as implications, binders as
    /// `forall`.
    pub fn wrap(&self, term: &str) -> String {
        self.wrap_since(0, term)
    }

    /// `term` under the scopes since `depth`.
    pub fn wrap_since(&self, depth: usize, term: &str) -> String {
        let mut out = term.to_string();
        for s in self.scopes[depth..].iter().rev() {
            out = match s {
                Scope::Assume(a) => format!("(=> {a} {out})"),
                Scope::Bind { var, lo, hi } => format!(
                    "(forall (({var} Int)) (=> (and (<= {lo} {var}) (< {var} {hi})) {out}))"
                ),
            };
        }
        out
    }

    /// Does `term` hold on the current path? Used for facts that are only
    /// assumed when they are proved; nothing is reported.
    pub fn holds(&mut self, term: &str) -> bool {
        let wrapped = self.wrap(term);
        match self.smt.check(&format!("(not {wrapped})")) {
            Answer::Unsat => true,
            Answer::Sat => {
                self.smt.pop();
                false
            }
            Answer::Unknown => false,
        }
    }

    /// The conjunction of the assumptions made since scope `depth`.
    pub fn facts_since(&self, depth: usize) -> String {
        let facts: Vec<&str> = self.scopes[depth.min(self.scopes.len())..]
            .iter()
            .filter_map(|s| match s {
                Scope::Assume(a) => Some(a.as_str()),
                Scope::Bind { .. } => None,
            })
            .collect();
        match facts.as_slice() {
            [] => "true".into(),
            [f] => f.to_string(),
            _ => format!("(and {})", facts.join(" ")),
        }
    }

    /// Record a goal: `term` must hold whenever the program gets here.
    /// Afterwards it is assumed: past this point the program would have
    /// stopped with a trap if it did not hold.
    pub fn goal(&mut self, check: Check, term: &str, span: Span, message: String) {
        self.goal_then(check, term, span, message, true);
    }

    /// A goal that is not assumed afterwards: one of several contract
    /// clauses checked side by side, each reported on its own.
    pub fn clause(&mut self, check: Check, term: &str, span: Span, message: String) {
        self.goal_then(check, term, span, message, false);
    }

    fn goal_then(
        &mut self,
        check: Check,
        term: &str,
        span: Span,
        message: String,
        then_assume: bool,
    ) {
        if !self.goals_on {
            self.unchecked(term);
            return;
        }
        let wrapped = self.wrap(term);
        let status = match self.smt.check(&format!("(not {wrapped})")) {
            Answer::Unsat => crate::Status::Proved,
            Answer::Sat => {
                let example = self.counterexample();
                self.smt.pop();
                crate::Status::Failed(example)
            }
            Answer::Unknown => crate::Status::Unknown(None),
        };
        self.goals.push(Goal {
            function: self.top.name.clone(),
            shown: self.prog.shown_name(self.top_id()),
            message,
            span,
            status,
            check,
            also: Vec::new(),
        });
        if then_assume {
            self.assume(term.to_string());
        }
    }

    /// A goal about something the prover models only in part: where it
    /// finds no proof, that says nothing against the program, so the goal
    /// is undecided, for the reason `why`.
    pub fn goal_or_unknown(
        &mut self,
        check: Check,
        term: &str,
        span: Span,
        message: String,
        why: &str,
    ) {
        if self.goals_on {
            let wrapped = self.wrap(term);
            let status = match self.smt.check(&format!("(not {wrapped})")) {
                Answer::Unsat => crate::Status::Proved,
                other => {
                    if matches!(other, Answer::Sat) {
                        self.smt.pop();
                    }
                    crate::Status::Unknown(Some(why.to_string()))
                }
            };
            self.goals.push(Goal {
                function: self.top.name.clone(),
                shown: self.prog.shown_name(self.top_id()),
                message,
                span,
                status,
                check,
                also: Vec::new(),
            });
            self.assume(term.to_string());
        } else {
            self.unchecked(term);
        }
    }

    /// A check that is not a goal here: assumed, and noted in `needs`.
    fn unchecked(&mut self, term: &str) {
        if let Some((depth, _)) = self.needs {
            let need = self.wrap_since(depth, term);
            if let Some((_, needs)) = &mut self.needs {
                needs.push(need);
            }
        }
        self.assume(term.to_string());
    }

    /// A goal that cannot be checked, because the prover does not model
    /// what it is about.
    pub fn unsupported(&mut self, check: Check, span: Span, message: String, why: &str) {
        if self.goals_on {
            self.goals.push(Goal {
                function: self.top.name.clone(),
                shown: self.prog.shown_name(self.top_id()),
                message,
                span,
                status: crate::Status::Unknown(Some(why.to_string())),
                check,
                also: Vec::new(),
            });
        }
    }

    /// The inputs and, inside a loop, the values at the start of the
    /// iteration in the current model.
    fn counterexample(&mut self) -> crate::Counterexample {
        self.exact = true;
        let inputs = self.inputs();
        let call = self.call_text(&inputs);
        let pairs = self.iteration.clone();
        let terms: Vec<String> = pairs.iter().map(|(_, t)| t.clone()).collect();
        let values = if terms.is_empty() {
            Vec::new()
        } else {
            self.smt.values(&terms)
        };
        // A local assigned by nested loops is shown once, innermost.
        let mut iteration: Vec<(String, String)> = Vec::new();
        for ((name, _), value) in pairs.into_iter().zip(values) {
            iteration.retain(|(n, _)| *n != name);
            iteration.push((name, value));
        }
        crate::Counterexample {
            inputs,
            iteration,
            call,
        }
    }

    /// The parameters' values in the current model, as `name = value`.
    fn inputs(&mut self) -> Vec<(String, String)> {
        let params = self.params.clone();
        params
            .iter()
            .map(|(name, term, ty)| (name.clone(), self.show_value(term, ty, 0)))
            .collect()
    }

    /// The function being proved.
    pub fn top_id(&self) -> FnId {
        let mut fns = self.prog.fns.iter();
        let at = fns.position(|f| std::ptr::eq(f, self.top));
        FnId(at.expect("a function of the program") as u32)
    }

    /// Source text of a span, whitespace collapsed.
    pub fn text(&self, span: Span) -> String {
        let file = self.sources.file_of(span.start);
        let (a, b) = (
            file.local(span.start) as usize,
            file.local(span.end) as usize,
        );
        let raw = file.text.get(a..b).unwrap_or("");
        one_line(raw)
    }

    pub fn ty(&self, id: TExprId) -> &'a Ty {
        &self.prog.expr(id).ty
    }

    pub fn span(&self, id: TExprId) -> Span {
        self.prog.expr(id).span
    }

    pub fn local(&self, id: LocalId) -> String {
        self.state.locals[id.0 as usize]
            .clone()
            .unwrap_or_else(|| "0".into())
    }

    pub fn set_local(&mut self, id: LocalId, value: String) {
        self.state.locals[id.0 as usize] = Some(value);
    }
}

/// The state where `cond` picks `a` and otherwise `b`.
pub fn merge(cond: &str, a: &State, b: &State) -> State {
    let pick = |x: &String, y: &String| {
        if x == y {
            x.clone()
        } else {
            format!("(ite {cond} {x} {y})")
        }
    };
    let locals = a
        .locals
        .iter()
        .zip(&b.locals)
        .map(|(x, y)| match (x, y) {
            (Some(x), Some(y)) => Some(pick(x, y)),
            (x, None) => x.clone(),
            (None, y) => y.clone(),
        })
        .collect();
    let heap = a
        .heap
        .iter()
        .map(|(k, x)| (k.clone(), pick(x, &b.heap[k])))
        .collect();
    State {
        locals,
        heap,
        lens: pick(&a.lens, &b.lens),
        alloc: pick(&a.alloc, &b.alloc),
        steps: pick(&a.steps, &b.steps),
    }
}

/// Merge the live paths `(condition, state)`; `None` if there is none.
pub fn merge_all(paths: &[(String, State)]) -> Option<State> {
    let (last, rest) = paths.split_last()?;
    let mut state = last.1.clone();
    for (cond, s) in rest.iter().rev() {
        state = merge(cond, s, &state);
    }
    Some(state)
}

/// `(or c1 c2 ...)` of path conditions.
pub fn any(conds: &[String]) -> String {
    match conds {
        [] => "false".into(),
        [c] => c.clone(),
        _ => format!("(or {})", conds.join(" ")),
    }
}
