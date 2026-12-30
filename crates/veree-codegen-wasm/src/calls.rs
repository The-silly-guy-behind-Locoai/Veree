//! Functions and calls: each Veree function's body and wrapper, the entry
//! point, and call expressions (with `&mut` arguments).

use crate::encode::op::*;
use crate::encode::{Func, Val};
use crate::func::FnGen;
use crate::runtime::Fb;
use crate::{Ctx, global};
use veree_ast::tast::*;

/// The body of function `id`: its parameters, its value.
pub fn body_fn(cx: &mut Ctx, id: FnId) -> Func {
    let mut g = FnGen::new(cx, id, false);
    g.init_start();
    let (body, ret) = (g.f.body, g.f.ret.clone());
    g.expr_as(body, &ret);
    g.fb.done()
}

/// The wrapper of function `id`: count the call, check `requires`, save
/// `old(...)` values, run the body, check `ensures`.
pub fn wrapper_fn(cx: &mut Ctx, id: FnId) -> Func {
    let mut g = FnGen::new(cx, id, true);
    let f = g.f;
    let region = g.call_region(id);
    // A `return` out of a loop that pins memory ends here.
    let pinned = g.has_pin(f.body).then(|| g.save_pin());
    let (enter, body) = (g.cx.rt.enter, g.cx.user[id.0 as usize].expect("defined").1);
    g.c().local_get(0);
    g.c().call(enter);
    g.count_step();
    g.init_start();
    g.spec_begin();
    for c in &f.requires {
        if g.keeps(Check::Contract(c.cond)) {
            g.expr(c.cond);
            g.check_at_site(0, &format!("requires of `{}` failed: {}", f.name, c.text));
        }
    }
    for (local, e) in &f.olds {
        g.expr(*e);
        g.set(*local);
    }
    g.spec_end();
    for p in &f.params {
        let slot = g.slots[p.0 as usize];
        g.c().local_get(slot);
    }
    g.c().call(body);
    if g.val(&f.ret).is_none() {
        g.c().op(UNREACHABLE);
        return g.fb.done();
    }
    let result = g.slots[f.result.0 as usize];
    g.c().local_set(result);
    g.spec_begin();
    for c in &f.ensures {
        if g.keeps(Check::Contract(c.cond)) {
            g.expr(c.cond);
            g.check(
                c.span,
                &format!("ensures of `{}` failed: {}", f.name, c.text),
            );
        }
    }
    g.spec_end();
    if let Some(saved) = pinned {
        g.restore_pin(saved);
    }
    if let Some(r) = &region {
        g.collect(r);
    }
    let c = g.c();
    c.global_get(global::DEPTH);
    c.i32_const(1);
    c.op(I32_SUB);
    c.global_set(global::DEPTH);
    c.local_get(result);
    g.fb.done()
}

/// The exported `main`: calls Veree's `main` with its own location.
pub fn entry_fn(cx: &mut Ctx, main: FnId, before: Option<u32>) -> Func {
    let f = cx.prog.func(main);
    let site = cx.loc(f.span);
    let wrapper = cx.user[main.0 as usize].expect("main is defined").0;
    let mut fb = Fb::new(&[], &[]);
    if let Some(f) = before {
        fb.c.call(f);
    }
    fb.c.i32_const(site);
    fb.c.call(wrapper);
    if crate::layout::val(cx.prog, &f.ret).is_some() {
        fb.c.op(DROP);
    }
    fb.done()
}

impl FnGen<'_, '_> {
    /// A call: the site, the arguments left to right, then the wrapper.
    /// A `&mut` local is lent through a cell and read back afterwards.
    pub fn call(&mut self, id: TExprId, func: FnId, args: &[TExprId]) {
        let loc = self.cx.loc(self.prog.expr(id).span);
        let callee = self.prog.func(func);
        self.c().i32_const(loc);
        let mut lent_back: Vec<(LocalId, u32)> = Vec::new();
        let outer = self.owned.take();
        for (a, mode) in args.iter().zip(&callee.modes) {
            if *mode == ParamMode::Mut {
                self.owned.get_or_insert_with(Vec::new);
                self.lend(*a, &mut lent_back);
            } else {
                let lending = self.owned.take();
                self.expr(*a);
                self.owned = lending;
            }
        }
        self.owned = outer;
        let wrapper = self.cx.user[func.0 as usize]
            .expect("calls go to functions")
            .0;
        self.c().call(wrapper);
        let Some(v) = self.val(&callee.ret) else {
            self.c().op(UNREACHABLE);
            return;
        };
        if lent_back.is_empty() {
            return;
        }
        let result = self.stash(v);
        for (local, cell) in lent_back {
            let sv = self.slot(&self.local_ty(local));
            self.c().local_get(cell);
            self.c().load(sv, 0);
            self.set(local);
        }
        self.c().local_get(result);
    }

    /// Push the address of the place a `&mut` argument names: a local or
    /// a field of one.
    fn lend(&mut self, arg: TExprId, lent_back: &mut Vec<(LocalId, u32)>) {
        let place = match self.prog.expr(arg).kind {
            TExprKind::Unwrap(inner) => inner,
            _ => arg,
        };
        let (root, steps) = self.place_path(place);
        match self.addr_of(root, &steps) {
            Some(offset) => {
                if offset != 0 {
                    self.c().i32_const(offset as i32);
                    self.c().op(I32_ADD);
                }
            }
            None => {
                // A plain local: copy it into a cell, and back after the call.
                let cell = self.alloc(8);
                let v = self.slot(&self.local_ty(root));
                self.c().local_get(cell);
                self.get(root);
                self.c().store(v, 0);
                lent_back.push((root, cell));
                self.c().local_get(cell);
            }
        }
    }
}

/// The i32 value type, for readability where a pointer is meant.
pub const PTR: Val = Val::I32;
