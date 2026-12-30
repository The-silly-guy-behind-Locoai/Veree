//! Places: assignment (`target op= value`) and the addresses `&mut`
//! arguments lend.
//!
//! A place is a local followed by field and index steps. Struct boxes are
//! values, so before a field is changed, the box holding it is copied and
//! the copy put back where the box was (copy on write); every enclosing
//! struct on the path gets the same treatment. Arrays are changed in place.

use crate::calls::PTR;
use crate::encode::Val;
use crate::encode::op::*;
use crate::func::FnGen;
use crate::layout;
use veree_ast::tast::*;
use veree_diagnostics::Span;

/// One step from a local to a place.
#[derive(Clone)]
pub enum Step {
    /// Field `i` of a struct of type `ty`.
    Field(u32, Ty),
    /// An element of an array of type `ty`; the index is in an i64
    /// temporary, checked at `Some(span)` (unless proved).
    Index(u32, Option<Span>, Ty),
}

impl FnGen<'_, '_> {
    /// The local and steps of place `id`, evaluating index expressions
    /// in order into temporaries.
    pub fn place_path(&mut self, id: TExprId) -> (LocalId, Vec<Step>) {
        let e = self.prog.expr(id);
        let span = e.span;
        match &e.kind {
            TExprKind::Local(l) => (*l, Vec::new()),
            TExprKind::Field(base, i) => {
                let (root, mut steps) = self.place_path(*base);
                steps.push(Step::Field(*i, self.ty(*base)));
                (root, steps)
            }
            TExprKind::Index(base, index) => {
                let (root, mut steps) = self.place_path(*base);
                self.index_value(*index);
                let t = self.stash(Val::I64);
                let check = self.keeps(Check::Op(id)).then_some(span);
                steps.push(Step::Index(t, check, self.ty(*base)));
                (root, steps)
            }
            _ => unreachable!("checked program: a place"),
        }
    }

    /// The type of the value at the end of `steps` from `root`.
    fn place_ty(&self, root: LocalId, steps: &[Step]) -> Ty {
        match steps.last() {
            None => self.local_ty(root),
            Some(Step::Field(i, ty)) => {
                layout::struct_fields(self.prog, ty)[*i as usize].ty.clone()
            }
            Some(Step::Index(_, _, ty)) => layout::elem(self.prog, ty),
        }
    }

    /// Push the value of a place (its index checks already done).
    fn place_value(&mut self, root: LocalId, steps: &[Step]) {
        self.get(root);
        for (k, step) in steps.iter().enumerate() {
            let ty = self.place_ty(root, &steps[..=k]);
            let v = self.slot(&ty);
            match step {
                Step::Field(i, _) => self.c().load(v, 8 * i),
                Step::Index(t, _, _) => {
                    self.element_addr(*t);
                    self.c().load(v, 0);
                }
            }
        }
    }

    /// With an array on the stack, push the address of element `t`.
    fn element_addr(&mut self, t: u32) {
        let c = self.c();
        c.load(PTR, 8);
        c.local_get(t);
        c.op(I32_WRAP_I64);
        c.i32_const(3);
        c.op(I32_SHL);
        c.op(I32_ADD);
    }

    /// Push the address of a place and return the offset to add, or
    /// return `None` for a plain local (which has no address). Struct
    /// boxes on the way are made the place's own.
    pub fn addr_of(&mut self, root: LocalId, steps: &[Step]) -> Option<u32> {
        let Some((last, prefix)) = steps.split_last() else {
            if self.lent(root) {
                let slot = self.slots[root.0 as usize];
                self.c().local_get(slot);
                return Some(0);
            }
            return None;
        };
        match last {
            Step::Field(i, ty) => {
                self.own_box(root, prefix, ty);
                Some(8 * i)
            }
            Step::Index(t, _, _) => {
                self.place_value(root, prefix);
                self.element_addr(*t);
                Some(0)
            }
        }
    }

    /// Replace the struct box at a place with a copy and push the copy.
    fn own_box(&mut self, root: LocalId, steps: &[Step], ty: &Ty) {
        let (copy, size) = (self.cx.rt.copy, layout::struct_size(self.prog, ty));
        // Lending fields of one struct to one call: copy its box once.
        let key: Option<Vec<u32>> = steps
            .iter()
            .map(|s| match s {
                Step::Field(i, _) => Some(*i),
                Step::Index(..) => None,
            })
            .collect();
        if let (Some(owned), Some(key)) = (&mut self.owned, key) {
            if owned.contains(&(root, key.clone())) {
                self.place_value(root, steps);
                return;
            }
            owned.push((root, key));
        }
        match self.addr_of(root, steps) {
            None => {
                let slot = self.slots[root.0 as usize];
                self.c().local_get(slot);
                self.c().i32_const(size);
                self.c().call(copy);
                self.c().local_tee(slot);
            }
            Some(offset) => {
                let at = self.stash(PTR);
                self.c().local_get(at);
                self.c().load(PTR, offset);
                self.c().i32_const(size);
                self.c().call(copy);
                let new = self.stash(PTR);
                self.c().local_get(at);
                self.c().local_get(new);
                self.c().store(PTR, offset);
                self.c().local_get(new);
            }
        }
    }

    /// Store the value in temporary `v` at a place.
    fn place_store(&mut self, root: LocalId, steps: &[Step], v: u32) {
        let ty = self.place_ty(root, steps);
        match self.addr_of(root, steps) {
            None => self.set_from(root, v),
            Some(offset) => {
                let sv = self.slot(&ty);
                self.c().local_get(v);
                self.c().store(sv, offset);
            }
        }
    }

    /// `target op= value`: the target's indices, then the value, then the
    /// bounds checks, then the store (and a refinement's check).
    pub fn assign(&mut self, id: TExprId, target: TExprId, op: Option<ArithOp>, value: TExprId) {
        let (root, steps) = self.place_path(target);
        let full = self.ty(target);
        self.expr(value);
        let Some(v) = self.val(&full) else {
            return;
        };
        let mut new = self.stash(v);
        let index = self.cx.rt.index;
        for (k, step) in steps.iter().enumerate() {
            if let Step::Index(t, Some(span), _) = step {
                let loc = self.cx.loc(*span);
                self.c().local_get(*t);
                self.place_value(root, &steps[..k]);
                self.c().load(PTR, 0);
                self.c().op(I64_EXTEND_I32_U);
                self.c().i32_const(loc);
                self.c().call(index);
                self.c().op(DROP);
            }
        }
        if let Some(op) = op {
            let ty = self.prog.base(&full);
            let span = self.prog.expr(target).span;
            self.place_value(root, &steps);
            self.c().local_get(new);
            self.arith_op(op, &ty, self.keeps(Check::Op(id)), span);
            new = self.stash(v);
        }
        self.place_store(root, &steps, new);
        if op.is_some() && self.keeps(Check::Refine(id)) {
            let at = self.prog.expr(id).span;
            self.place_value(root, &steps);
            let t = self.stash(v);
            self.refine_check(&full, t, at);
        }
        self.c().i32_const(0);
    }
}
