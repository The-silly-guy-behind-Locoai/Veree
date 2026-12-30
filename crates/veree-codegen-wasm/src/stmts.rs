//! Statements and control flow: blocks, `if`, `match`, loops, `let`,
//! assignment, `return`, `break`, `continue`, `assert` and quantifiers.
//! Each leaves its value: `()` is the i32 0.

use crate::calls::PTR;
use crate::encode::Val;
use crate::encode::op::*;
use crate::func::{FnGen, Label};
use crate::layout;
use veree_ast::tast::*;

impl FnGen<'_, '_> {
    pub fn stmt(&mut self, id: TExprId) {
        let e = self.prog.expr(id);
        let ty = e.ty.clone();
        let span = e.span;
        match &e.kind {
            TExprKind::Block(items) => {
                let Some((last, rest)) = items.split_last() else {
                    self.c().i32_const(0);
                    return;
                };
                for item in rest {
                    self.expr(*item);
                    if self.val(&self.ty(*item)).is_some() {
                        self.c().op(DROP);
                    }
                }
                self.expr_as(*last, &ty);
            }
            TExprKind::Unsafe { lowered, .. } => self.expr(*lowered),
            TExprKind::If(branches, else_block) => {
                self.if_chain(branches, *else_block, &ty);
                if else_block.is_none() {
                    self.c().i32_const(0);
                }
            }
            TExprKind::Match(scrutinee, arms) => {
                self.expr(*scrutinee);
                let s = self.stash(PTR);
                let sty = self.ty(*scrutinee);
                self.arms(s, &sty, arms, &ty);
            }
            TExprKind::Loop {
                kind,
                invariants,
                decreases,
                body,
            } => {
                self.loop_stmt(kind, invariants, decreases.as_ref(), *body);
                if ty != Ty::Never {
                    self.c().i32_const(0);
                }
            }
            TExprKind::Let(local, v) => {
                self.expr(*v);
                self.set(*local);
                self.c().i32_const(0);
            }
            TExprKind::Assign(target, op, v) => self.assign(id, *target, *op, *v),
            TExprKind::Return(v) => {
                match v {
                    Some(v) => {
                        let ret = self.f.ret.clone();
                        self.expr_as(*v, &ret);
                    }
                    None => self.c().i32_const(0),
                }
                self.c().op(RETURN);
            }
            TExprKind::Todo => {
                self.trap(span, TODO_REACHED);
                self.c().op(UNREACHABLE);
            }
            TExprKind::Break => {
                let n = *self.loops.last().expect("break inside a loop");
                self.br(Label::Break(n));
            }
            TExprKind::Continue => {
                let n = *self.loops.last().expect("continue inside a loop");
                self.br(Label::Continue(n));
            }
            TExprKind::Assert(c) => {
                if self.keeps(Check::Contract(c.cond)) {
                    self.spec_begin();
                    self.expr(c.cond);
                    self.check(span, &c.failure());
                    self.spec_end();
                }
                self.c().i32_const(0);
            }
            TExprKind::Quantified {
                forall,
                var,
                lo,
                hi,
                body,
            } => self.quantified(*forall, *var, *lo, *hi, *body),
            _ => unreachable!("a statement: {:?}", e.kind),
        }
    }

    /// `if`/`elif`/`else`. Without `else` the branches' values are dropped
    /// (the caller pushes the `()`).
    fn if_chain(&mut self, branches: &[(TExprId, TExprId)], else_block: Option<TExprId>, ty: &Ty) {
        let Some(((cond, block), rest)) = branches.split_first() else {
            if let Some(b) = else_block {
                self.expr_as(b, ty);
            }
            return;
        };
        let result = if else_block.is_some() {
            self.val(ty)
        } else {
            None
        };
        self.expr(*cond);
        self.if_(result);
        self.branch(*block, else_block.is_some(), ty);
        if !rest.is_empty() || else_block.is_some() {
            self.c().else_();
            if rest.is_empty() {
                let b = else_block.expect("an else block");
                self.branch(b, true, ty);
            } else {
                self.if_chain(rest, else_block, ty);
            }
        }
        self.end();
    }

    /// A branch: its value as `ty`, or dropped when the `if` has no value.
    fn branch(&mut self, block: TExprId, keep: bool, ty: &Ty) {
        if keep {
            self.expr_as(block, ty);
        } else {
            self.expr(block);
            if self.val(&self.ty(block)).is_some() {
                self.c().op(DROP);
            }
        }
    }

    /// The arms of a `match` on the box in temporary `s`, from the first:
    /// each tests its tag, the last (or a `_`) takes the rest.
    fn arms(&mut self, s: u32, sty: &Ty, arms: &[TArm], ty: &Ty) {
        let Some((arm, rest)) = arms.split_first() else {
            return;
        };
        let test = match &arm.pattern {
            TPattern::Tag { tag, .. } if !rest.is_empty() => Some(*tag),
            _ => None,
        };
        if let Some(tag) = test {
            self.c().local_get(s);
            self.c().load(Val::I32, 0);
            self.c().i32_const(tag as i32);
            self.c().op(I32_EQ);
            let result = self.val(ty);
            self.if_(result);
        }
        if let TPattern::Tag { tag, bindings } = &arm.pattern {
            let types = layout::variant_fields(self.prog, sty, *tag);
            for (field, local) in bindings {
                let v = self.slot(&types[*field as usize]);
                self.c().local_get(s);
                self.c().load(v, 8 + 8 * field);
                self.set(*local);
            }
        }
        self.expr_as(arm.body, ty);
        if test.is_some() {
            self.c().else_();
            self.arms(s, sty, rest, ty);
            self.end();
        }
    }

    fn loop_stmt(
        &mut self,
        kind: &TLoop,
        invariants: &[TContract],
        decreases: Option<&TContract>,
        body: TExprId,
    ) {
        let decreases = decreases.filter(|c| self.keeps(Check::Contract(c.cond)));
        let measure = decreases.map(|_| {
            let (has, prev) = (self.temp(Val::I32), self.temp(Val::I64));
            self.c().i32_const(0);
            self.c().local_set(has);
            (has, prev)
        });
        let mut code = vec![body];
        code.extend(invariants.iter().chain(decreases).map(|c| c.cond));
        if let TLoop::While(cond) = kind {
            code.push(*cond);
        }
        let pins = matches!(kind, TLoop::Each { array, .. } if self.pins(*array, body));
        let pinned = pins.then(|| self.save_pin());
        let n = self.enter_loop();
        self.block(Label::Break(n), None);
        let iter = self.iter_start(kind);
        if pins {
            self.pin();
        }
        let region = if pins { None } else { self.loop_region(&code) };
        self.loop_(Label::Top(n));
        self.iter_test(kind, &iter, n);
        self.block(Label::Continue(n), None);
        if let TLoop::While(cond) = kind {
            self.expr(*cond);
            self.c().op(I32_EQZ);
            self.br_if(Label::Break(n));
        }
        self.spec_begin();
        for c in invariants {
            if self.keeps(Check::Contract(c.cond)) {
                self.expr(c.cond);
                self.check(c.span, &format!("invariant failed: {}", c.text));
            }
        }
        if let (Some(c), Some((has, prev))) = (decreases, measure) {
            let (loc, text, f) = (
                self.cx.loc(c.span),
                self.cx.str(&c.text),
                self.cx.rt.decreases,
            );
            self.expr(c.cond);
            let now = self.stash(Val::I64);
            self.c().local_get(now);
            self.c().local_get(has);
            self.c().local_get(prev);
            self.c().i32_const(loc);
            self.c().i32_const(text);
            self.c().call(f);
            self.c().i32_const(1);
            self.c().local_set(has);
            self.c().local_get(now);
            self.c().local_set(prev);
        }
        self.spec_end();
        self.count_step();
        self.expr(body);
        if self.val(&self.ty(body)).is_some() {
            self.c().op(DROP);
        }
        self.end();
        if let Some(r) = &region {
            self.collect(r);
        }
        self.iter_next(kind, &iter);
        self.br(Label::Top(n));
        self.end();
        self.end();
        self.leave_loop();
        if let Some(saved) = pinned {
            self.restore_pin(saved);
        }
    }

    /// Before a loop: a range's bounds, or an array, its length and an index.
    fn iter_start(&mut self, kind: &TLoop) -> Iter {
        match kind {
            TLoop::Range { var, lo, hi } => {
                let v = self.slot(&self.ty(*lo));
                self.expr(*lo);
                let l = self.stash(v);
                self.expr(*hi);
                let hi = self.stash(v);
                self.set_from(*var, l);
                Iter::Range { hi, v }
            }
            TLoop::Each { array, .. } => {
                self.expr(*array);
                let a = self.stash(PTR);
                self.c().local_get(a);
                self.c().load(PTR, 0);
                self.c().op(I64_EXTEND_I32_U);
                let len = self.stash(Val::I64);
                let k = self.temp(Val::I64);
                self.c().i64_const(0);
                self.c().local_set(k);
                Iter::Each { a, len, k }
            }
            TLoop::Forever | TLoop::While(_) => Iter::Plain,
        }
    }

    /// At the top of each iteration: leave when done; bind an element.
    fn iter_test(&mut self, kind: &TLoop, iter: &Iter, n: u32) {
        match (kind, iter) {
            (TLoop::Range { var, .. }, Iter::Range { hi, v }) => {
                self.get(*var);
                self.c().local_get(*hi);
                self.c()
                    .op(if *v == Val::I32 { I32_GE_S } else { I64_GE_S });
                self.br_if(Label::Break(n));
            }
            (TLoop::Each { var, array }, Iter::Each { a, len, k }) => {
                self.c().local_get(*k);
                self.c().local_get(*len);
                self.c().op(I64_GE_S);
                self.br_if(Label::Break(n));
                // The length is read once; each element is bounds-checked
                // when its turn comes.
                if self.keeps(Check::Element(*array)) {
                    let span = self.prog.expr(*array).span;
                    self.bounds(*k, *a, span);
                }
                let elem = self.local_ty(*var);
                self.c().local_get(*a);
                self.element(*k, &elem);
                self.set(*var);
            }
            _ => {}
        }
    }

    /// After each iteration: advance a range's variable or an array's index.
    fn iter_next(&mut self, kind: &TLoop, iter: &Iter) {
        match (kind, iter) {
            (TLoop::Range { var, .. }, Iter::Range { v, .. }) => {
                self.get(*var);
                self.increment(*v);
                self.set(*var);
            }
            (_, Iter::Each { k, .. }) => {
                self.c().local_get(*k);
                self.increment(Val::I64);
                self.c().local_set(*k);
            }
            _ => {}
        }
    }

    /// Add 1 to the number on the stack.
    fn increment(&mut self, v: Val) {
        if v == Val::I32 {
            self.c().i32_const(1);
            self.c().op(I32_ADD);
        } else {
            self.c().i64_const(1);
            self.c().op(I64_ADD);
        }
    }

    /// `forall`/`exists` over a range: stops at the first counterexample
    /// (or witness).
    fn quantified(&mut self, forall: bool, var: LocalId, lo: TExprId, hi: TExprId, body: TExprId) {
        let result = self.temp(Val::I32);
        self.c().i32_const(i32::from(forall));
        self.c().local_set(result);
        let v = self.slot(&self.ty(lo));
        self.expr(lo);
        let l = self.stash(v);
        self.expr(hi);
        let h = self.stash(v);
        self.set_from(var, l);
        let n = self.enter_loop();
        self.block(Label::Break(n), None);
        self.loop_(Label::Top(n));
        self.get(var);
        self.c().local_get(h);
        self.c().op(if v == Val::I32 { I32_GE_S } else { I64_GE_S });
        self.br_if(Label::Break(n));
        self.expr(body);
        if forall {
            self.c().op(I32_EQZ);
        }
        self.if_(None);
        self.c().i32_const(i32::from(!forall));
        self.c().local_set(result);
        self.br(Label::Break(n));
        self.end();
        self.get(var);
        self.increment(v);
        self.set(var);
        self.br(Label::Top(n));
        self.end();
        self.end();
        self.leave_loop();
        self.c().local_get(result);
    }
}

/// The state of a loop over a range or an array.
enum Iter {
    Plain,
    /// The upper bound and the variable's value type.
    Range {
        hi: u32,
        v: Val,
    },
    /// The array, its length when the loop started, and the index.
    Each {
        a: u32,
        len: u32,
        k: u32,
    },
}
