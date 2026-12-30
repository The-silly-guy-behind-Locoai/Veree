//! The code of views (`view` declarations): each expression and click
//! handler is a function of the names in scope there, proved like any
//! other, from what must be true for it to run at all:
//!
//! - the view's `requires` hold of its parameters, and its `invariant`s
//!   of its states;
//! - a node is drawn, and its button can be clicked, only while the
//!   conditions of the `if`s around it hold (and those before them in the
//!   same `if` do not), and the variable of a `for` around it is one of
//!   the loop's elements or numbers. The page is drawn again after every
//!   change, so what held when a button was drawn holds when it is
//!   clicked.
//!
//! In turn each of these is a goal: the invariants where the view starts,
//! after each click and after typing in a field; the `requires` wherever
//! another view shows this one.

use crate::exec::Exec;
use crate::sorts;
use std::collections::HashMap;
use veree_ast::tast::view::{TNode, TRule, TView};
use veree_ast::tast::*;
use veree_diagnostics::Span;

/// What is known where a piece of view code runs. Each function named
/// takes the first names in scope there, as many as it has parameters.
#[derive(Clone, Copy, Debug)]
enum Fact {
    /// The condition gave this answer.
    Is(FnId, bool),
    /// The name after the parameters of `lo` is in `lo..hi`.
    Range { lo: FnId, hi: FnId },
    /// The name after its parameters is an element of the array it gives.
    Element(FnId),
}

/// What a function of a view is, for what must hold after it.
#[derive(Clone, Debug)]
enum Role {
    /// It gives a value the page shows, or a state its first one.
    Value,
    /// A click handler: the invariants hold again after it.
    Click,
    /// The label of a field for this state: the invariants hold again
    /// after any text is typed there.
    Field(usize, Span),
    /// The last argument of a view shown here: its `requires` hold.
    LastArg(usize, Vec<FnId>, Span),
    /// The rule with this number of the view's `requires`.
    Requires(usize),
    /// The rule with this number of the view's `invariant`s.
    Invariant(usize),
}

/// Where a function of a view runs.
#[derive(Clone, Debug)]
pub struct Place<'p> {
    view: &'p TView,
    facts: Vec<Fact>,
    /// Whether the states are among the names in scope.
    states: bool,
    role: Role,
}

/// Where each function of a view runs.
pub fn places(prog: &TProgram) -> HashMap<FnId, Place<'_>> {
    let mut out = HashMap::new();
    for view in &prog.views {
        let mut at = Walk {
            view,
            facts: Vec::new(),
            out: &mut out,
        };
        for (k, r) in view.requires.iter().enumerate() {
            at.put(r.func, false, Role::Requires(k));
        }
        for (_, f) in &view.states {
            at.put(*f, false, Role::Value);
        }
        for (k, r) in view.invariants.iter().enumerate() {
            at.put(r.func, true, Role::Invariant(k));
        }
        at.nodes(&view.body);
    }
    out
}

struct Walk<'p, 'o> {
    view: &'p TView,
    facts: Vec<Fact>,
    out: &'o mut HashMap<FnId, Place<'p>>,
}

impl Walk<'_, '_> {
    fn put(&mut self, f: FnId, states: bool, role: Role) {
        let place = Place {
            view: self.view,
            facts: self.facts.clone(),
            states,
            role,
        };
        self.out.insert(f, place);
    }

    fn value(&mut self, f: FnId) {
        self.put(f, true, Role::Value);
    }

    fn nodes(&mut self, list: &[TNode]) {
        for n in list {
            self.node(n);
        }
    }

    fn node(&mut self, n: &TNode) {
        match n {
            TNode::Text { value: f, .. } | TNode::Link { label: f, .. } => self.value(*f),
            TNode::Input { label, state, span } => {
                self.put(*label, true, Role::Field(*state, *span));
            }
            TNode::Button {
                label, on_click, ..
            } => {
                self.value(*label);
                self.put(*on_click, true, Role::Click);
            }
            TNode::Image { src, alt } => {
                self.value(*src);
                self.value(*alt);
            }
            TNode::Stack { children, .. } => self.nodes(children),
            TNode::If {
                branches,
                otherwise,
            } => {
                let depth = self.facts.len();
                for (cond, body) in branches {
                    self.value(*cond);
                    self.facts.push(Fact::Is(*cond, true));
                    self.nodes(body);
                    self.facts.pop();
                    self.facts.push(Fact::Is(*cond, false));
                }
                self.nodes(otherwise);
                self.facts.truncate(depth);
            }
            TNode::For { items, hi, body } => {
                self.value(*items);
                let lo = *items;
                let fact = match *hi {
                    Some(hi) => {
                        self.value(hi);
                        Fact::Range { lo, hi }
                    }
                    None => Fact::Element(lo),
                };
                self.facts.push(fact);
                self.nodes(body);
                self.facts.pop();
            }
            TNode::Use { view, args, span } => {
                let Some((last, first)) = args.split_last() else {
                    return;
                };
                for a in first {
                    self.value(*a);
                }
                self.put(*last, true, Role::LastArg(*view, first.to_vec(), *span));
            }
        }
    }
}

impl<'p> Place<'p> {
    /// The view, if this is where a click handler runs.
    pub fn clicked(&self) -> Option<&'p TView> {
        matches!(self.role, Role::Click).then_some(self.view)
    }

    /// The bodies run in place to prove a function that runs here.
    pub fn bodies(&self, prog: &TProgram) -> Vec<TExprId> {
        let rules = |list: &[TRule]| list.iter().map(|r| r.func).collect::<Vec<_>>();
        let mut fns = rules(&self.view.requires);
        fns.extend(rules(&self.view.invariants));
        for f in &self.facts {
            match f {
                Fact::Is(f, _) | Fact::Element(f) => fns.push(*f),
                Fact::Range { lo, hi } => fns.extend([*lo, *hi]),
            }
        }
        match &self.role {
            Role::Invariant(_) => fns.extend(self.view.states.iter().map(|(_, f)| *f)),
            Role::LastArg(view, first, _) => {
                fns.extend(first);
                fns.extend(rules(&prog.views[*view].requires));
            }
            _ => {}
        }
        fns.iter().map(|f| prog.func(*f).body).collect()
    }
}

impl Exec<'_> {
    /// Prove the function of a view that runs at `at`, its parameters set
    /// to unknown values.
    pub(crate) fn prove_view_fn(&mut self, at: &Place) {
        let view = at.view;
        let mut scope: Vec<String> = self.params.iter().map(|(_, v, _)| v.clone()).collect();
        if let Role::Invariant(k) = at.role {
            return self.invariant_at_start(view, k);
        }
        let count = match at.role {
            Role::Requires(k) => k,
            _ => view.requires.len(),
        };
        for r in &view.requires[..count] {
            self.assume_rule(r, &scope);
        }
        if at.states {
            let states = &scope[view.params.len()..];
            for r in &view.invariants {
                self.assume_rule(r, states);
            }
        }
        for fact in &at.facts {
            self.assume_fact(*fact, &scope);
        }
        self.initial = Some(self.state.clone());
        let Some(value) = self.exec(self.top.body) else {
            return;
        };
        match &at.role {
            Role::Requires(k) if k + 1 == view.requires.len() => {
                self.assume(value);
                self.can_be_kept(self.view_promise());
            }
            Role::Click => self.kept_by_click(),
            Role::Field(state, span) => {
                let typed = self.fresh_ty(&Ty::Str, "typed");
                self.params
                    .push(("the text typed".into(), typed.clone(), Ty::Str));
                scope[view.params.len() + state] = typed;
                self.keeps(view, &scope, *span, "typing here");
            }
            Role::LastArg(shown, first, span) => {
                let mut args = Vec::new();
                for f in first {
                    match self.in_place(*f, &scope) {
                        Some(v) => args.push(v),
                        None => return,
                    }
                }
                args.push(value);
                let shown = &self.prog.views[*shown];
                for r in &shown.requires {
                    let msg = format!("`requires` of `{}` holds: {}", shown.name, r.text);
                    self.rule_goal(r, &args, *span, msg);
                }
            }
            _ => {}
        }
    }

    /// Goal: the view's invariant number `k` holds of the first values of
    /// its states, whatever the parameters are.
    fn invariant_at_start(&mut self, view: &TView, k: usize) {
        self.params.clear();
        let mut args = Vec::new();
        // Functions of the parameters, for their types.
        let states = view.states.iter().map(|(_, f)| *f);
        let of_params = states.chain(view.requires.iter().map(|r| r.func)).next();
        for name in &view.params {
            let Some(f) = of_params else {
                break;
            };
            let f = self.prog.func(f);
            let ty = f.locals[f.params[args.len()].0 as usize].ty.clone();
            let v = self.fresh_ty(&ty, name);
            self.params.push((name.clone(), v.clone(), ty));
            args.push(v);
        }
        for r in &view.requires {
            self.assume_rule(r, &args);
        }
        self.initial = Some(self.state.clone());
        let mut states = Vec::new();
        for (_, f) in &view.states {
            match self.in_place(*f, &args) {
                Some(v) => states.push(v),
                None => return,
            }
        }
        for r in &view.invariants[..k] {
            self.assume_rule(r, &states);
        }
        let r = &view.invariants[k];
        let msg = format!("the invariant holds when the view starts: {}", r.text);
        self.rule_goal(r, &states, self.top.span, msg);
    }

    /// Goals: after the click handler being proved, the view's invariants
    /// hold of its states again.
    pub(crate) fn kept_by_click(&mut self) {
        let Some(view) = self.clicked else {
            return;
        };
        let scope: Vec<String> = self.top.params.iter().map(|p| self.local(*p)).collect();
        self.keeps(view, &scope, self.top.span, "this click");
    }

    fn keeps(&mut self, view: &TView, scope: &[String], span: Span, by: &str) {
        let first = view.params.len();
        let states = scope[first..first + view.states.len()].to_vec();
        for r in &view.invariants {
            let msg = format!("{by} keeps the invariant: {}", r.text);
            self.rule_goal(r, &states, span, msg);
        }
    }

    fn rule_goal(&mut self, r: &TRule, args: &[String], span: Span, message: String) {
        self.spec += 1;
        let v = self.run_here(r.func, args);
        self.spec -= 1;
        if let Some(v) = v {
            let check = Check::Contract(self.prog.func(r.func).body);
            self.goal(check, &v, span, message);
        }
    }

    fn assume_rule(&mut self, r: &TRule, args: &[String]) {
        self.spec += 1;
        let v = self.in_place(r.func, args);
        self.spec -= 1;
        if let Some(v) = v {
            self.assume(v);
        }
    }

    /// Assume `fact`, which the page evaluated to get here, so that the
    /// checks inside it held.
    fn assume_fact(&mut self, fact: Fact, scope: &[String]) {
        match fact {
            Fact::Is(cond, holds) => {
                if let Some(v) = self.in_place(cond, scope) {
                    self.assume(if holds { v } else { format!("(not {v})") });
                }
            }
            Fact::Range { lo, hi } => {
                let var = &scope[self.prog.func(lo).params.len()];
                if let Some(lo) = self.in_place(lo, scope) {
                    self.assume(format!("(<= {lo} {var})"));
                }
                if let Some(hi) = self.in_place(hi, scope) {
                    self.assume(format!("(< {var} {hi})"));
                }
            }
            Fact::Element(items) => {
                let callee = self.prog.func(items);
                let var = &scope[callee.params.len()];
                let Ty::Array(elem) = &callee.ret else {
                    return;
                };
                let Some(xs) = self.in_place(items, scope) else {
                    return;
                };
                let k = self.fresh("Int", "at");
                let (contents, len) = self.contents(elem, &xs);
                self.assume(format!("(and (<= 0 {k}) (< {k} {len}))"));
                // The page draws from copies. A copied array is another
                // array, so only an element that holds none is the same
                // value.
                if !sorts::reaches_array(self.prog, elem) {
                    self.assume(format!("(= {var} (select {contents} {k}))"));
                }
            }
        }
    }

    /// The value the body of function `f` gives for the first of `args`,
    /// with its own checks taken to hold.
    fn in_place(&mut self, f: FnId, args: &[String]) -> Option<String> {
        let saved = std::mem::replace(&mut self.goals_on, false);
        let v = self.run_here(f, args);
        self.goals_on = saved;
        v
    }

    /// The value the body of function `f` gives for the first of `args`.
    fn run_here(&mut self, f: FnId, args: &[String]) -> Option<String> {
        let callee = self.prog.func(f);
        let saved_f = std::mem::replace(&mut self.f, callee);
        let saved_locals =
            std::mem::replace(&mut self.state.locals, vec![None; callee.locals.len()]);
        for (p, v) in callee.params.iter().zip(args) {
            self.set_local(*p, v.clone());
        }
        let v = self.exec(callee.body);
        self.f = saved_f;
        self.state.locals = saved_locals;
        v
    }
}
