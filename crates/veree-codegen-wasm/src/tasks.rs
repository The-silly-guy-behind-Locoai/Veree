//! Tasks, shared cells and locks, as in the C backend: a task runs to
//! completion where it is spawned, and the global `HELD` counts the locks
//! the running task holds.

use crate::encode::Val;
use crate::encode::op::*;
use crate::func::FnGen;
use crate::global;
use veree_ast::tast::task::{ACQUIRE_HELD, END_HOLDING, RELEASE_FREE, SPAWN_HOLDING};
use veree_ast::tast::*;
use veree_diagnostics::Span;

impl FnGen<'_, '_> {
    pub(crate) fn task_op(&mut self, op: TaskOp, args: &[TExprId], ty: &Ty, span: Span) {
        match op {
            TaskOp::New => {
                let v = self.slot(&self.ty(args[0]));
                let p = self.alloc(8);
                self.c().local_get(p);
                self.expr(args[0]);
                self.c().store(v, 0);
                self.c().local_get(p);
            }
            TaskOp::Get => {
                self.expr(args[0]);
                let v = self.slot(ty);
                self.c().load(v, 0);
            }
            TaskOp::Send => {
                // The channel's cell holds the array of waiting values.
                let sv = self.slot(&self.ty(args[1]));
                self.expr(args[0]);
                self.c().load(Val::I32, 0);
                let a = self.stash(Val::I32);
                self.expr(args[1]);
                let x = self.stash(sv);
                let push = self.cx.rt.push_slot;
                self.c().local_get(a);
                self.c().call(push);
                self.c().local_get(x);
                self.c().store(sv, 0);
                self.c().i32_const(0);
            }
            TaskOp::Receive => {
                let Ty::Option(elem) = ty else {
                    unreachable!("receive gives an Option")
                };
                let sv = self.slot(elem);
                self.expr(args[0]);
                self.c().load(Val::I32, 0);
                let shift = self.cx.rt.shift_slot;
                self.c().call(shift);
                let at = self.stash(Val::I32);
                let p = self.alloc(16);
                self.c().local_get(p);
                self.c().local_get(at);
                self.c().i32_const(0);
                self.c().op(I32_NE);
                self.c().store(Val::I32, 0);
                self.c().local_get(at);
                self.if_(None);
                self.c().local_get(p);
                self.c().local_get(at);
                self.c().load(sv, 0);
                self.c().store(sv, 8);
                self.end();
                self.c().local_get(p);
            }
            TaskOp::Set => {
                let v = self.slot(&self.ty(args[1]));
                self.expr(args[0]);
                self.expr(args[1]);
                self.c().store(v, 0);
                self.c().i32_const(0);
            }
            TaskOp::Acquire | TaskOp::Release => {
                let acquire = op == TaskOp::Acquire;
                self.expr(args[0]);
                let cell = self.stash(Val::I32);
                self.c().local_get(cell);
                self.c().load(Val::I32, 0);
                if acquire {
                    self.c().op(I32_EQZ);
                }
                self.check(span, if acquire { ACQUIRE_HELD } else { RELEASE_FREE });
                self.c().local_get(cell);
                self.c().i32_const(i32::from(acquire));
                self.c().store(Val::I32, 0);
                self.c().global_get(global::HELD);
                self.c().i32_const(1);
                self.c().op(if acquire { I32_ADD } else { I32_SUB });
                self.c().global_set(global::HELD);
                self.c().i32_const(0);
            }
        }
    }

    pub(crate) fn spawn(&mut self, body: TExprId, span: Span) {
        self.no_locks_held(span, SPAWN_HOLDING);
        self.expr(body);
        self.no_locks_held(span, END_HOLDING);
    }

    fn no_locks_held(&mut self, span: Span, msg: &str) {
        self.c().global_get(global::HELD);
        self.c().op(I32_EQZ);
        self.check(span, msg);
    }
}
