//! Giving memory back. The heap only grows at its end, so all a call or an
//! iteration of a loop allocates lies above a mark, the end of the heap
//! when it started. When it is over, few places can still lead there: a
//! call's result and what its `&mut` parameters lend, or the variables
//! from outside the loop that its code changes. If those hold no pointers,
//! the heap ends at the mark again. If they do, and at least half of the
//! memory above the mark is garbage, what they hold is copied to the end
//! of the heap and moved down to the mark ([`collect`](FnGen::collect)).
//!
//! That is only right where nothing else leads above the mark:
//!
//! - Code that puts a value with a pointer into a cell or a channel, or
//!   calls code that does, frees nothing ([`Regions::leaks`]).
//! - A loop over an array reads it until it ends. While its body may
//!   replace, move or lend the array, or what it is part of, nothing at
//!   all is freed: the global `PINNED` is 1. (A `match` needs no such
//!   thing: what is in a variant never changes in place, so its bindings
//!   lead nowhere new.)

use crate::calls::PTR;
use crate::encode::Val;
use crate::encode::op::*;
use crate::func::FnGen;
use crate::{Derived, global, layout};
use std::collections::BTreeSet;
use veree_ast::aliases::{disturbs, root, touched};
use veree_ast::tast::*;
use veree_ast::walk::children;

/// Bytes a region may hold before it is worth looking at what is live.
const SLACK: i64 = 1 << 16;

/// When memory is given back, and what happens to it.
#[derive(Clone, Copy, Debug)]
pub struct Collect {
    /// Move what is live at every chance, however little it frees: for
    /// tests.
    pub always: bool,
    /// Write this byte over memory given back: 0 in a program with
    /// secrets, and another in tests, so that a use of it shows.
    pub fill: Option<u8>,
}

impl Collect {
    pub fn new(prog: &TProgram) -> Collect {
        Collect {
            always: false,
            fill: prog.secrets.then_some(0),
        }
    }
}

/// What the analysis needs of each function, by index.
#[derive(Default)]
pub(crate) struct Regions {
    /// Its code may allocate.
    allocates: Vec<bool>,
    /// It may store a value with a pointer in a cell.
    leaks: Vec<bool>,
}

/// Whether a value of `ty` is no pointer.
pub(crate) fn flat(prog: &TProgram, ty: &Ty) -> bool {
    matches!(
        prog.base(ty),
        Ty::I32 | Ty::I64 | Ty::F64 | Ty::Bool | Ty::Unit | Ty::Never
    )
}

/// The types a value of `ty` holds directly.
fn parts(prog: &TProgram, ty: &Ty) -> Vec<Ty> {
    let base = prog.base(ty);
    match &base {
        Ty::Array(t) | Ty::Shared(t) => vec![(**t).clone()],
        Ty::Struct(_) => {
            let fields = layout::struct_fields(prog, &base);
            fields.iter().map(|f| f.ty.clone()).collect()
        }
        Ty::Option(_) | Ty::Result(..) | Ty::Sum(_) => (0..layout::variant_count(prog, &base))
            .flat_map(|t| layout::variant_fields(prog, &base, t))
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether values of `ty` can be moved: no cell is in them, which others
/// may hold too.
fn movable(prog: &TProgram, ty: &Ty) -> bool {
    let mut seen = Vec::new();
    let mut left = vec![ty.clone()];
    while let Some(t) = left.pop() {
        if matches!(prog.base(&t), Ty::Shared(_)) {
            return false;
        }
        if !seen.contains(&t) {
            left.extend(parts(prog, &t));
            seen.push(t);
        }
    }
    true
}

fn any(prog: &TProgram, e: TExprId, test: &dyn Fn(TExprId) -> bool) -> bool {
    test(e) || children(prog, e).into_iter().any(|c| any(prog, c, test))
}

impl Regions {
    pub fn new(prog: &TProgram) -> Regions {
        let n = prog.fns.len();
        let mut out = Regions {
            allocates: vec![false; n],
            leaks: vec![false; n],
        };
        loop {
            let mut changed = false;
            for (i, f) in prog.fns.iter().enumerate() {
                let mut code = vec![f.body];
                code.extend(f.requires.iter().chain(&f.ensures).map(|c| c.cond));
                code.extend(f.olds.iter().map(|(_, e)| *e));
                let allocates = out.allocates[i] || out.allocate(prog, &code);
                let leaks = out.leaks[i] || out.leak(prog, &code);
                changed |= allocates != out.allocates[i] || leaks != out.leaks[i];
                (out.allocates[i], out.leaks[i]) = (allocates, leaks);
            }
            if !changed {
                return out;
            }
        }
    }

    fn allocate(&self, prog: &TProgram, code: &[TExprId]) -> bool {
        code.iter().any(|c| {
            any(prog, *c, &|e| match &prog.expr(e).kind {
                TExprKind::Interp(_)
                | TExprKind::Array(_)
                | TExprKind::Slice(..)
                | TExprKind::Push(..)
                | TExprKind::Pop(_)
                | TExprKind::Join(..)
                | TExprKind::Struct(_)
                | TExprKind::Variant(..)
                | TExprKind::Clone(_)
                | TExprKind::Print(_)
                | TExprKind::ReadLine
                | TExprKind::Text(..)
                | TExprKind::System(..)
                | TExprKind::Task(..)
                | TExprKind::TryInto(_) => true,
                TExprKind::Assign(target, _, _) => {
                    !matches!(prog.expr(*target).kind, TExprKind::Local(_))
                }
                TExprKind::Call(f, _) => {
                    let callee = prog.func(*f);
                    self.allocates[f.0 as usize] || callee.modes.contains(&ParamMode::Mut)
                }
                _ => false,
            })
        })
    }

    fn leak(&self, prog: &TProgram, code: &[TExprId]) -> bool {
        code.iter().any(|c| {
            any(prog, *c, &|e| match &prog.expr(e).kind {
                TExprKind::Task(TaskOp::Send, _) => true,
                TExprKind::Task(TaskOp::Set, args) => !flat(prog, &prog.expr(args[1]).ty),
                TExprKind::Call(f, _) => self.leaks[f.0 as usize],
                _ => false,
            })
        })
    }
}

/// The locals declared in `e`, and those its code may give a new value or
/// change something in.
fn locals_of(prog: &TProgram, e: TExprId, own: &mut BTreeSet<u32>, changed: &mut BTreeSet<u32>) {
    match &prog.expr(e).kind {
        TExprKind::Let(l, _) | TExprKind::Unsafe { result: l, .. } => {
            own.insert(l.0);
        }
        TExprKind::Match(_, arms) => {
            for arm in arms {
                if let TPattern::Tag { bindings, .. } = &arm.pattern {
                    own.extend(bindings.iter().map(|(_, l)| l.0));
                }
            }
        }
        TExprKind::Loop {
            kind: TLoop::Range { var, .. } | TLoop::Each { var, .. },
            ..
        } => {
            own.insert(var.0);
        }
        TExprKind::Quantified { var, .. } => {
            own.insert(var.0);
        }
        TExprKind::Push(array, _) => changed.extend(root(prog, *array).map(|l| l.0)),
        _ => {}
    }
    changed.extend(touched(prog, e).iter().map(|l| l.0));
    for c in children(prog, e) {
        locals_of(prog, c, own, changed);
    }
}

/// A region being written: where the heap ended when it started, the
/// places that lead into it when it is over, and for a loop how large the
/// heap may be before the next look at them.
pub(crate) struct Region {
    mark: u32,
    roots: Vec<LocalId>,
    limit: Option<u32>,
}

impl FnGen<'_, '_> {
    /// The region of a call of the function being written (its wrapper),
    /// if its memory can be given back.
    pub(crate) fn call_region(&mut self, id: FnId) -> Option<Region> {
        let (prog, f, i) = (self.prog, self.f, id.0 as usize);
        if prog.main == Some(id) || !self.cx.regions.allocates[i] || self.cx.regions.leaks[i] {
            return None;
        }
        let lent = f.params.iter().zip(&f.modes);
        let mut roots: Vec<LocalId> = lent
            .filter(|(_, m)| **m == ParamMode::Mut)
            .map(|(p, _)| *p)
            .collect();
        roots.push(f.result);
        self.region(roots, false)
    }

    /// The region of each iteration of a loop that runs `code`.
    pub(crate) fn loop_region(&mut self, code: &[TExprId]) -> Option<Region> {
        let prog = self.prog;
        if !self.cx.regions.allocate(prog, code) || self.cx.regions.leak(prog, code) {
            return None;
        }
        let (mut own, mut changed) = (BTreeSet::new(), BTreeSet::new());
        for c in code {
            locals_of(prog, *c, &mut own, &mut changed);
        }
        let roots = changed.difference(&own).map(|l| LocalId(*l)).collect();
        self.region(roots, true)
    }

    fn region(&mut self, mut roots: Vec<LocalId>, again: bool) -> Option<Region> {
        roots.retain(|l| !flat(self.prog, &self.local_ty(*l)));
        if !roots.iter().all(|l| movable(self.prog, &self.local_ty(*l))) {
            return None;
        }
        self.c().global_get(global::HEAP);
        let mark = self.stash(PTR);
        let limit = (again && !roots.is_empty()).then(|| {
            self.c().i64_const(0);
            self.stash(Val::I64)
        });
        Some(Region { mark, roots, limit })
    }

    /// The end of a region: give back what nothing leads to.
    pub(crate) fn collect(&mut self, r: &Region) {
        self.c().global_get(global::PINNED);
        self.c().op(I32_EQZ);
        self.if_(None);
        if r.roots.is_empty() {
            self.wipe(r.mark);
            self.c().local_get(r.mark);
            self.c().global_set(global::HEAP);
        } else {
            self.heap_above(r.mark);
            match r.limit {
                Some(limit) => self.c().local_get(limit),
                None => self.c().i64_const(0),
            }
            let slack = if self.cx.collect.always { 0 } else { SLACK };
            self.c().i64_const(slack);
            self.c().op(I64_ADD);
            self.c().op(I64_GT_S);
            self.if_(None);
            self.move_down(r);
            self.end();
        }
        self.end();
    }

    /// Push how many bytes of the heap lie above `mark`, as an i64.
    fn heap_above(&mut self, mark: u32) {
        self.c().global_get(global::HEAP);
        self.c().local_get(mark);
        self.c().op(I32_SUB);
        self.c().op(I64_EXTEND_I32_U);
    }

    /// Copy what the roots hold above the mark to the end of the heap,
    /// then down to the mark, unless it is more than half of the memory
    /// there. Looking at it stops at that many bytes too, so the work is
    /// at most in proportion to what was allocated.
    fn move_down(&mut self, r: &Region) {
        let (types, mark): (Vec<Ty>, u32) =
            (r.roots.iter().map(|l| self.local_ty(*l)).collect(), r.mark);
        self.heap_above(mark);
        if self.cx.collect.always {
            self.c().i64_const(1 << 40);
            self.c().op(I64_ADD);
        } else {
            self.c().i64_const(2);
            self.c().op(I64_DIV_U);
        }
        for (l, ty) in r.roots.iter().zip(&types) {
            // The budget is on the stack, under the value.
            let budget = self.stash(Val::I64);
            self.get(*l);
            self.c().local_get(mark);
            self.c().local_get(budget);
            let size = self.cx.derived(Derived::Size, ty);
            self.c().call(size);
        }
        let left = self.stash(Val::I64);
        self.c().local_get(left);
        self.c().i64_const(0);
        self.c().op(I64_GE_S);
        self.if_(None);
        self.c().global_get(global::HEAP);
        let top = self.stash(PTR);
        for (l, ty) in r.roots.iter().zip(&types) {
            self.get(*l);
            self.c().local_get(mark);
            self.c().local_get(top);
            let moved = self.cx.derived(Derived::Move, ty);
            self.c().call(moved);
            self.set(*l);
        }
        let c = self.c();
        c.local_get(mark);
        c.local_get(top);
        for _ in 0..2 {
            c.global_get(global::HEAP);
            c.local_get(top);
            c.op(I32_SUB);
        }
        let live = self.stash(Val::I32);
        let c = self.c();
        c.memory_copy();
        c.local_get(mark);
        c.local_get(live);
        c.op(I32_ADD);
        let end = self.stash(PTR);
        self.wipe(end);
        self.c().local_get(end);
        self.c().global_set(global::HEAP);
        self.end();
        if let (Some(limit), false) = (r.limit, self.cx.collect.always) {
            // Look again when the loop holds twice what it does now.
            self.heap_above(mark);
            self.c().i64_const(2);
            self.c().op(I64_MUL);
            self.c().local_set(limit);
        }
    }

    /// Overwrite the heap from `from` to its end, if this program does.
    fn wipe(&mut self, from: u32) {
        if self.cx.collect.fill.is_some() {
            let f = self.cx.derived(Derived::Wipe, &Ty::Unit);
            self.c().local_get(from);
            self.c().call(f);
        }
    }

    // ---- Loops over a value that changes.

    /// Whether the loop over `array` still reads it while `body`, which
    /// may replace, move or lend it, runs.
    pub(crate) fn pins(&self, array: TExprId, body: TExprId) -> bool {
        root(self.prog, array).is_some_and(|l| disturbs(self.prog, body, l))
    }

    /// Remember whether memory is pinned, in the local given back.
    pub(crate) fn save_pin(&mut self) -> u32 {
        self.c().global_get(global::PINNED);
        self.stash(Val::I32)
    }

    pub(crate) fn pin(&mut self) {
        self.c().i32_const(1);
        self.c().global_set(global::PINNED);
    }

    pub(crate) fn restore_pin(&mut self, saved: u32) {
        self.c().local_get(saved);
        self.c().global_set(global::PINNED);
    }

    /// Whether `code` has a loop that pins memory: a `return` out of it
    /// skips its end.
    pub(crate) fn has_pin(&self, code: TExprId) -> bool {
        any(self.prog, code, &|e| match &self.prog.expr(e).kind {
            TExprKind::Loop {
                kind: TLoop::Each { array, .. },
                body,
                ..
            } => self.pins(*array, *body),
            _ => false,
        })
    }
}
