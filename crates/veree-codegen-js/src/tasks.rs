//! Tasks, shared cells and locks, as in the C backend: a task runs to
//! completion where it is spawned, and `veree_held` counts the locks the
//! running task holds.

use crate::{FnGen, js_string};
use veree_ast::tast::task::{ACQUIRE_HELD, END_HOLDING, RELEASE_FREE, SPAWN_HOLDING};
use veree_ast::tast::*;
use veree_diagnostics::Span;

impl FnGen<'_, '_> {
    pub(crate) fn task_op(&mut self, op: TaskOp, args: &[TExprId], span: Span) -> String {
        let values = self.exprs(args);
        match op {
            TaskOp::New => self.bind(&format!("{{ v: {} }}", values[0])),
            TaskOp::Get => self.bind(&format!("{}.v", values[0])),
            // A channel's cell holds the array of waiting values.
            TaskOp::Send => {
                self.line(&format!("{}.v.push({});", values[0], values[1]));
                "0".into()
            }
            TaskOp::Receive => {
                let c = &values[0];
                self.bind(&format!("{c}.v.length > 0 ? [1, {c}.v.shift()] : [0]"))
            }
            TaskOp::Set => {
                self.line(&format!("{}.v = {};", values[0], values[1]));
                "0".into()
            }
            TaskOp::Acquire | TaskOp::Release => {
                let c = self.bind(&values[0]);
                let loc = self.loc(span);
                let (held, msg, now, step) = if op == TaskOp::Acquire {
                    (format!("!{c}.v"), ACQUIRE_HELD, "true", "+= 1")
                } else {
                    (format!("{c}.v"), RELEASE_FREE, "false", "-= 1")
                };
                self.line(&format!("veree_check({held}, {loc}, {});", js_string(msg)));
                self.line(&format!("{c}.v = {now};"));
                self.line(&format!("veree_held {step};"));
                "0".into()
            }
        }
    }

    pub(crate) fn spawn(&mut self, body: TExprId, span: Span) {
        let loc = self.loc(span);
        let check =
            |msg: &str| format!("veree_check(veree_held === 0, {loc}, {});", js_string(msg));
        self.line(&check(SPAWN_HOLDING));
        self.emit_into(body, None);
        self.line(&check(END_HOLDING));
    }
}
