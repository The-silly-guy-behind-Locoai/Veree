//! Code generation state for one function: its locals, its open blocks
//! (for branch depths), and small helpers every expression uses.

use crate::encode::op::*;
use crate::encode::{Code, Val};
use crate::runtime::Fb;
use crate::{Ctx, global, host, layout};
use veree_ast::tast::*;
use veree_diagnostics::Span;

/// What a branch to an open block means.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Label {
    Plain,
    /// Leaves loop `n`.
    Break(u32),
    /// Ends the current iteration of loop `n`.
    Continue(u32),
    /// Starts the next iteration of loop `n`.
    Top(u32),
}

pub(crate) struct FnGen<'a, 'b> {
    pub cx: &'b mut Ctx<'a>,
    pub prog: &'a TProgram,
    pub f: &'a TFn,
    pub fb: Fb,
    /// The WebAssembly local of each Veree local.
    pub slots: Vec<u32>,
    labels: Vec<Label>,
    /// Open loops, innermost last.
    pub loops: Vec<u32>,
    next_loop: u32,
    /// The step count when the function started (when steps are counted).
    pub start: Option<u32>,
    /// While a call's `&mut` arguments are lent: the struct boxes (a local
    /// and field path) already copied for this call, which must not be
    /// copied again (`swap(&mut p.a, &mut p.b)` writes into one box).
    pub owned: Option<Vec<(LocalId, Vec<u32>)>>,
}

impl<'a, 'b> FnGen<'a, 'b> {
    /// A generator for function `id`: its wrapper (which takes the call
    /// site first) or its body.
    pub fn new(cx: &'b mut Ctx<'a>, id: FnId, wrapper: bool) -> FnGen<'a, 'b> {
        let prog = cx.prog;
        let f = prog.func(id);
        let mut params = Vec::new();
        if wrapper {
            params.push(Val::I32);
        }
        for (p, mode) in f.params.iter().zip(&f.modes) {
            let ty = &f.locals[p.0 as usize].ty;
            params.push(if *mode == ParamMode::Mut {
                Val::I32
            } else {
                layout::slot(prog, ty)
            });
        }
        let results: Vec<Val> = layout::val(prog, &f.ret).into_iter().collect();
        let mut fb = Fb::new(&params, &results);
        let first = u32::from(wrapper);
        let mut slots = vec![0; f.locals.len()];
        for (i, p) in f.params.iter().enumerate() {
            slots[p.0 as usize] = first + i as u32;
        }
        for (i, l) in f.locals.iter().enumerate() {
            if !f.params.contains(&LocalId(i as u32)) {
                slots[i] = fb.local(layout::slot(prog, &l.ty));
            }
        }
        let start = cx.steps.then(|| fb.local(Val::I64));
        FnGen {
            cx,
            prog,
            f,
            fb,
            slots,
            labels: Vec::new(),
            loops: Vec::new(),
            next_loop: 0,
            start,
            owned: None,
        }
    }

    /// Remember the step count, for `steps` in this function's contracts.
    pub fn init_start(&mut self) {
        if let Some(s) = self.start {
            self.c().global_get(global::STEPS);
            self.c().local_set(s);
        }
    }

    pub fn c(&mut self) -> &mut Code {
        &mut self.fb.c
    }

    pub fn temp(&mut self, v: Val) -> u32 {
        self.fb.local(v)
    }

    pub fn val(&self, ty: &Ty) -> Option<Val> {
        layout::val(self.prog, ty)
    }

    pub fn slot(&self, ty: &Ty) -> Val {
        layout::slot(self.prog, ty)
    }

    pub fn ty(&self, id: TExprId) -> Ty {
        self.prog.expr(id).ty.clone()
    }

    // ---- Blocks and branches.

    pub fn block(&mut self, label: Label, result: Option<Val>) {
        self.labels.push(label);
        self.c().block(result);
    }

    pub fn loop_(&mut self, label: Label) {
        debug_assert!(matches!(label, Label::Top(_)));
        self.labels.push(label);
        self.c().loop_(None);
    }

    pub fn if_(&mut self, result: Option<Val>) {
        self.labels.push(Label::Plain);
        self.c().if_(result);
    }

    pub fn end(&mut self) {
        self.labels.pop();
        self.c().end();
    }

    /// A new loop number, pushed as the innermost loop.
    pub fn enter_loop(&mut self) -> u32 {
        self.next_loop += 1;
        self.loops.push(self.next_loop);
        self.next_loop
    }

    pub fn leave_loop(&mut self) {
        self.loops.pop();
    }

    /// Branch to the open block labeled `label`.
    pub fn br(&mut self, label: Label) {
        let depth = self
            .labels
            .iter()
            .rev()
            .position(|l| *l == label)
            .expect("the branch target is open");
        self.c().br(depth as u32);
    }

    pub fn br_if(&mut self, label: Label) {
        let depth = self
            .labels
            .iter()
            .rev()
            .position(|l| *l == label)
            .expect("the branch target is open");
        self.c().br_if(depth as u32);
    }

    // ---- Locals.

    /// A `&mut` parameter: its local holds the address of the value.
    pub fn lent(&self, id: LocalId) -> bool {
        self.f
            .params
            .iter()
            .zip(&self.f.modes)
            .any(|(p, m)| *p == id && *m == ParamMode::Mut)
    }

    pub fn local_ty(&self, id: LocalId) -> Ty {
        self.f.locals[id.0 as usize].ty.clone()
    }

    /// Push the value of local `id`.
    pub fn get(&mut self, id: LocalId) {
        let slot = self.slots[id.0 as usize];
        self.c().local_get(slot);
        if self.lent(id) {
            let v = self.slot(&self.local_ty(id));
            self.c().load(v, 0);
        }
    }

    /// Set local `id` to the value in WebAssembly local `from`.
    pub fn set_from(&mut self, id: LocalId, from: u32) {
        let slot = self.slots[id.0 as usize];
        if self.lent(id) {
            let v = self.slot(&self.local_ty(id));
            self.c().local_get(slot);
            self.c().local_get(from);
            self.c().store(v, 0);
        } else {
            self.c().local_get(from);
            self.c().local_set(slot);
        }
    }

    /// Set local `id` to the value on the stack.
    pub fn set(&mut self, id: LocalId) {
        let v = self.slot(&self.local_ty(id));
        let t = self.temp(v);
        self.c().local_set(t);
        self.set_from(id, t);
    }

    /// Store the value on the stack in a new temporary and return it.
    pub fn stash(&mut self, v: Val) -> u32 {
        let t = self.temp(v);
        self.c().local_set(t);
        t
    }

    // ---- Traps and checks.

    /// Trap at `span` with a constant message.
    pub fn trap(&mut self, span: Span, msg: &str) {
        let loc = self.cx.loc(span);
        let msg = self.cx.str(msg);
        self.c().i32_const(loc);
        self.c().i32_const(msg);
        self.c().call(host::TRAP);
        self.c().op(UNREACHABLE);
    }

    /// Trap at `span` unless the i32 on the stack is true.
    pub fn check(&mut self, span: Span, msg: &str) {
        self.c().op(I32_EQZ);
        self.if_(None);
        self.trap(span, msg);
        self.end();
    }

    /// Like [`check`](Self::check), with the location in local `site`.
    pub fn check_at_site(&mut self, site: u32, msg: &str) {
        let msg = self.cx.str(msg);
        self.c().op(I32_EQZ);
        self.if_(None);
        self.c().local_get(site);
        self.c().i32_const(msg);
        self.c().call(host::TRAP);
        self.c().op(UNREACHABLE);
        self.end();
    }

    pub fn keeps(&self, c: Check) -> bool {
        self.cx.keeps(c)
    }

    // ---- Steps.

    /// Around a contract's code: work done there is not counted.
    pub fn spec_begin(&mut self) {
        self.spec_add(1);
    }

    pub fn spec_end(&mut self) {
        self.spec_add(-1);
    }

    fn spec_add(&mut self, d: i32) {
        if self.cx.steps {
            let c = self.c();
            c.global_get(global::SPEC);
            c.i32_const(d);
            c.op(I32_ADD);
            c.global_set(global::SPEC);
        }
    }

    /// A step: a call starts, or a loop iteration does.
    pub fn count_step(&mut self) {
        if self.cx.steps {
            let c = self.c();
            c.global_get(global::SPEC);
            c.op(I32_EQZ);
            c.if_(None);
            c.global_get(global::STEPS);
            c.i64_const(1);
            c.op(I64_ADD);
            c.global_set(global::STEPS);
            c.end();
        }
    }

    // ---- Boxes.

    /// Allocate `bytes` and return the temporary holding the address.
    pub fn alloc(&mut self, bytes: i32) -> u32 {
        let alloc = self.cx.rt.alloc;
        self.c().i32_const(bytes);
        self.c().call(alloc);
        self.stash(Val::I32)
    }

    /// Store the i32 constant `v` at `box + offset`.
    pub fn store_const(&mut self, boxed: u32, offset: u32, v: i32) {
        self.c().local_get(boxed);
        self.c().i32_const(v);
        self.c().store(Val::I32, offset);
    }
}
