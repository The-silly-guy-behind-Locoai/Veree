//! Ownership: every array has one owner.
//!
//! A value is *copied* when its type holds no array (numbers, bool, Str,
//! and structs, sum types, Option and Result of those) and is not a state
//! type (`TProgram.moves`). Any other value
//! is *moved* when it is bound, assigned, passed to a parameter that owns
//! it, returned or stored: the local it came from cannot be used again
//! until it is assigned a new value. Only locals move. A field, an
//! element, a loop variable or a borrowed parameter (`self`, `&x`) is
//! part of something else, so it is cloned instead (`x.clone()`).
//!
//! The pass runs on the typed AST after type checking, once per function
//! (generic functions through their copies), following control flow: a
//! value moved on one path of an `if` is moved after it, and a loop body
//! that moves a local from outside the loop is an error, because the next
//! iteration would use it again.

mod places;

use crate::Checker;
use std::collections::BTreeMap;
use veri_ast::tast::*;
use veri_ast::walk::children;
use veri_diagnostics::{Diagnostic, Span, codes};

/// Where a local's value lives.
#[derive(Clone, Copy, PartialEq)]
enum Origin {
    /// The local owns it.
    Owned,
    /// It is part of local `l` (a binding of `match l:`): moving it moves `l`.
    PartOf(LocalId),
    /// It is part of a place or a borrow: it cannot be moved.
    Borrowed,
}

#[derive(Clone, Default)]
struct State {
    /// Locals moved on some path to here, with where.
    moved: BTreeMap<LocalId, Span>,
    /// No path reaches here (after `return`, `break` or `continue`).
    dead: bool,
}

fn join(a: State, b: State) -> State {
    match (a.dead, b.dead) {
        (true, _) => b,
        (_, true) => a,
        _ => {
            let mut moved = a.moved;
            for (l, s) in b.moved {
                moved.entry(l).or_insert(s);
            }
            State { moved, dead: false }
        }
    }
}

struct Loop {
    /// Locals declared before the loop.
    outer: Vec<LocalId>,
    /// Locals already moved when the loop starts.
    before: Vec<LocalId>,
    exits: Vec<State>,
}

/// A place: its root local and the steps to it (see `Pass::path`).
type Path = (LocalId, Vec<Option<u32>>);

struct Pass<'a> {
    prog: &'a TProgram,
    f: &'a TFn,
    origin: Vec<Origin>,
    /// For a loop variable or a `match` binding: the local it is part of.
    parent: Vec<Option<LocalId>>,
    state: State,
    loops: Vec<Loop>,
    /// Locals declared so far, in order.
    declared: Vec<LocalId>,
    diags: Vec<Diagnostic>,
}

impl Checker<'_> {
    pub(crate) fn check_ownership(&mut self) {
        let mut out: Vec<Diagnostic> = Vec::new();
        for f in &self.prog.fns {
            let mut origin = vec![Origin::Owned; f.locals.len()];
            for (p, mode) in f.params.iter().zip(&f.modes) {
                if *mode != ParamMode::Owned {
                    origin[p.0 as usize] = Origin::Borrowed;
                }
            }
            let mut p = Pass {
                prog: &self.prog,
                f,
                origin,
                parent: vec![None; f.locals.len()],
                state: State::default(),
                loops: Vec::new(),
                declared: f.params.clone(),
                diags: Vec::new(),
            };
            p.visit(f.body, true);
            for d in p.diags {
                // A generic function's copies share its spans: report once.
                if !out
                    .iter()
                    .any(|o| o.span == d.span && o.message == d.message)
                {
                    out.push(d);
                }
            }
        }
        self.diags.extend(out);
    }
}

/// Whether values of `ty` are copied rather than moved.
pub fn is_copy(prog: &TProgram, ty: &Ty) -> bool {
    prog.is_copy(ty)
}

impl Pass<'_> {
    fn name(&self, l: LocalId) -> &str {
        &self.f.locals[l.0 as usize].name
    }

    fn error(&mut self, code: veri_diagnostics::Code, span: Span, msg: String, hint: String) {
        self.diags
            .push(Diagnostic::new(code, span, msg).with_hint(hint));
    }

    /// Visit `id`; `moves` says whether its value is taken (bound,
    /// passed, returned or stored) rather than only read.
    fn visit(&mut self, id: TExprId, moves: bool) {
        let e = self.prog.expr(id);
        let moves = moves && !is_copy(self.prog, &e.ty);
        match &e.kind {
            TExprKind::Local(l) => self.local(*l, e.span, moves),
            TExprKind::Field(base, _) | TExprKind::Index(base, _) => {
                for c in children(self.prog, id) {
                    self.visit(c, false);
                }
                if moves {
                    let what = if matches!(e.kind, TExprKind::Field(..)) {
                        "a field"
                    } else {
                        "an element"
                    };
                    let _ = base;
                    self.error(
                        codes::USE_OF_MOVED,
                        e.span,
                        format!("cannot move {what} out of its owner"),
                        "its value moves, so it has one owner; take a copy with `.clone()`".into(),
                    );
                }
            }
            TExprKind::Let(l, init) => {
                self.visit(*init, true);
                self.state.moved.remove(l);
                self.declared.push(*l);
                // `let r = grid[0]` is rejected above; a binding of a
                // temporary or a local owns its value.
            }
            TExprKind::Assign(target, op, v) => {
                self.visit(*v, true);
                match &self.prog.expr(*target).kind {
                    TExprKind::Local(l) if op.is_none() => {
                        self.state.moved.remove(l);
                    }
                    _ => self.visit(*target, false),
                }
            }
            TExprKind::Call(f, args) => {
                let modes = &self.prog.func(*f).modes;
                for (a, mode) in args.iter().zip(modes) {
                    self.visit(*a, *mode == ParamMode::Owned);
                }
                self.exclusive(args, modes);
            }
            TExprKind::Struct(vs) | TExprKind::Variant(_, vs) | TExprKind::Array(vs) => {
                for v in vs {
                    self.visit(*v, true);
                }
            }
            TExprKind::Push(arr, v) => {
                self.visit(*arr, false);
                self.visit(*v, true);
            }
            TExprKind::Wrap(v) | TExprKind::Unwrap(v) | TExprKind::Refine(v) => {
                self.visit(*v, moves)
            }
            TExprKind::Block(items) => {
                let n = items.len();
                for (i, item) in items.iter().enumerate() {
                    self.visit(*item, moves && i + 1 == n);
                }
            }
            TExprKind::If(branches, els) => {
                let mut out = State {
                    dead: true,
                    ..State::default()
                };
                for (cond, body) in branches {
                    self.visit(*cond, false);
                    let saved = self.state.clone();
                    self.visit(*body, moves);
                    out = join(out, std::mem::replace(&mut self.state, saved));
                }
                if let Some(b) = els {
                    self.visit(*b, moves);
                }
                self.state = join(out, std::mem::take(&mut self.state));
            }
            TExprKind::Match(scrutinee, arms) => self.matching(*scrutinee, arms, moves),
            TExprKind::Loop { kind, body, .. } => self.looping(kind, *body),
            TExprKind::Return(v) => {
                if let Some(v) = v {
                    self.visit(*v, true);
                }
                self.state.dead = true;
            }
            TExprKind::Break => {
                let s = self.state.clone();
                if let Some(l) = self.loops.last_mut() {
                    l.exits.push(s);
                }
                self.state.dead = true;
            }
            TExprKind::Continue => {
                self.end_of_iteration();
                self.state.dead = true;
            }
            // Contracts and quantifiers only read.
            TExprKind::Assert(_) | TExprKind::Quantified { .. } => {}
            _ => {
                for c in children(self.prog, id) {
                    self.visit(c, false);
                }
            }
        }
    }

    fn local(&mut self, l: LocalId, span: Span, moves: bool) {
        if let Some(&at) = self.state.moved.get(&l) {
            let name = self.name(l).to_string();
            let line = format!("`{name}` was moved earlier");
            let _ = at;
            self.error(
                codes::USE_OF_MOVED,
                span,
                format!("`{name}` is used after it was moved"),
                format!("{line}: a value that moves has one owner; take a copy with `{name}.clone()` where it was moved, or pass it borrowed with `&{name}`"),
            );
            return;
        }
        if !moves {
            return;
        }
        match self.origin[l.0 as usize] {
            Origin::Owned => {
                self.state.moved.insert(l, span);
            }
            Origin::PartOf(owner) => {
                self.state.moved.insert(l, span);
                self.state.moved.insert(owner, span);
            }
            Origin::Borrowed => {
                let name = self.name(l).to_string();
                self.error(
                    codes::USE_OF_MOVED,
                    span,
                    format!("cannot move `{name}`: it is borrowed, not owned"),
                    format!("take a copy with `{name}.clone()`"),
                );
            }
        }
    }

    /// `match s:`: a binding is part of `s`, so moving it moves `s`.
    fn matching(&mut self, scrutinee: TExprId, arms: &[TArm], moves: bool) {
        self.visit(scrutinee, false);
        let origin = match &self.prog.expr(scrutinee).kind {
            TExprKind::Local(l) => match self.origin[l.0 as usize] {
                Origin::Borrowed => Origin::Borrowed,
                Origin::PartOf(o) => Origin::PartOf(o),
                Origin::Owned => Origin::PartOf(*l),
            },
            TExprKind::Field(..) | TExprKind::Index(..) => Origin::Borrowed,
            _ => Origin::Owned,
        };
        let mut out = State {
            dead: true,
            ..State::default()
        };
        for arm in arms {
            if let TPattern::Tag { bindings, .. } = &arm.pattern {
                for (_, b) in bindings {
                    self.origin[b.0 as usize] = origin;
                    self.parent[b.0 as usize] = self.root(scrutinee);
                    self.declared.push(*b);
                }
            }
            let saved = self.state.clone();
            self.visit(arm.body, moves);
            out = join(out, std::mem::replace(&mut self.state, saved));
        }
        self.state = out;
    }

    fn looping(&mut self, kind: &TLoop, body: TExprId) {
        match kind {
            TLoop::While(c) => self.visit(*c, false),
            TLoop::Range { lo, hi, var } => {
                self.visit(*lo, false);
                self.visit(*hi, false);
                self.declared.push(*var);
            }
            TLoop::Each { array, var } => {
                self.visit(*array, false);
                self.origin[var.0 as usize] = Origin::Borrowed;
                self.parent[var.0 as usize] = self.root(*array);
                self.declared.push(*var);
            }
            TLoop::Forever => {}
        }
        let entry = self.state.clone();
        self.loops.push(Loop {
            outer: self.declared.clone(),
            before: entry.moved.keys().copied().collect(),
            exits: Vec::new(),
        });
        self.visit(body, false);
        self.end_of_iteration();
        let lp = self.loops.pop().expect("in a loop");
        let mut after = if matches!(kind, TLoop::Forever) {
            State {
                dead: true,
                ..State::default()
            }
        } else {
            join(entry, self.state.clone())
        };
        for s in lp.exits {
            after = join(after, s);
        }
        self.state = after;
    }

    /// At the end of a loop body (or a `continue`): a local from outside
    /// the loop must not stay moved, or the next iteration would use it.
    fn end_of_iteration(&mut self) {
        let Some(lp) = self.loops.last() else {
            return;
        };
        if self.state.dead {
            return;
        }
        let bad: Vec<(LocalId, Span)> = self
            .state
            .moved
            .iter()
            .filter(|(l, _)| lp.outer.contains(l) && !lp.before.contains(l))
            .map(|(l, s)| (*l, *s))
            .collect();
        for (l, span) in bad {
            let name = self.name(l).to_string();
            self.error(
                codes::USE_OF_MOVED,
                span,
                format!("`{name}` is moved inside a loop, so the next time around it is gone"),
                format!("take a copy with `{name}.clone()`, or give `{name}` a new value before the loop body ends"),
            );
            self.state.moved.remove(&l);
        }
    }
}
