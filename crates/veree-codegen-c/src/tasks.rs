//! Tasks, shared cells and locks. A task runs to completion where it is
//! spawned, as in the interpreter; `veree_held` counts the locks the
//! running task holds.

use crate::counts::How;
use crate::{FnGen, c_string};
use veree_ast::tast::task::{ACQUIRE_HELD, END_HOLDING, RELEASE_FREE, SPAWN_HOLDING};
use veree_ast::tast::*;
use veree_diagnostics::Span;

impl FnGen<'_> {
    pub(crate) fn task_op(&mut self, op: TaskOp, args: &[TExprId], ty: &Ty, span: Span) -> String {
        let values: Vec<String> = args.iter().map(|a| self.expr(*a)).collect();
        let loc = self.loc(span);
        match op {
            TaskOp::New => {
                let header = crate::types::struct_name(self.prog, ty);
                let cell = self.bind(
                    ty,
                    &format!("veree_alloc((int64_t)sizeof(struct {header}))"),
                );
                self.line(&format!("{cell}->value = {};", values[0]));
                let held = self.prog.expr(args[0]).ty.clone();
                self.count(&held, &format!("{cell}->value"), How::Keep);
                let end = crate::types::mangle(self.prog, ty);
                self.line(&format!("{cell}->head = (veree_cell){{0, vend_{end}}};"));
                self.count(ty, &cell, How::Hold);
                cell
            }
            // Any task may change the cell, so the pool holds its strings;
            // the cell itself may end with this statement.
            TaskOp::Get => {
                self.guard(true);
                let v = self.bind(ty, &format!("{}->value", values[0]));
                self.count(ty, &v, How::Hold);
                self.guard(false);
                v
            }
            TaskOp::Send => {
                let a = format!("{}->value", values[0]);
                let Ty::Shared(items) = &self.prog.expr(args[0]).ty else {
                    unreachable!("a channel")
                };
                let Ty::Array(elem) = &**items else {
                    unreachable!("a channel holds an array")
                };
                let ecty = self.cty(elem);
                self.guard(true);
                self.line(&format!("if ({a}->len == {a}->cap) {{"));
                self.line(&format!("    {a}->cap = {a}->cap * 2 + 4;"));
                self.line(&format!(
                    "    {a}->ptr = veree_realloc({a}->ptr, {a}->cap * (int64_t)sizeof({ecty}));"
                ));
                self.line("}");
                self.line(&format!("{a}->ptr[{a}->len] = {};", values[1]));
                self.line(&format!("{a}->len++;"));
                self.count(elem, &format!("{a}->ptr[{a}->len - 1]"), How::Keep);
                self.guard(false);
                "0".into()
            }
            TaskOp::Receive => {
                let a = format!("{}->value", values[0]);
                let t = self.temp();
                let oty = self.cty(ty);
                self.line(&format!("{oty} {t} = {{0}};"));
                self.guard(true);
                self.line(&format!("if ({a}->len > 0) {{"));
                self.line(&format!("    {t}.tag = 1;"));
                self.line(&format!("    {t}.value = {a}->ptr[0];"));
                self.line(&format!("    {a}->len--;"));
                self.line(&format!(
                    "    memmove({a}->ptr, {a}->ptr + 1, (size_t){a}->len * sizeof({a}->ptr[0]));"
                ));
                self.line("}");
                self.guard(false);
                self.count(ty, &t, How::Give);
                t
            }
            TaskOp::Set => {
                let held = self.prog.expr(args[1]).ty.clone();
                let v = self.bind(&held, &values[1]);
                self.count(&held, &v, How::Keep);
                self.guard(true);
                let old = self.counts(&held).then(|| {
                    let old = format!("{}->value", values[0]);
                    self.bind(&held, &old)
                });
                self.line(&format!("{}->value = {v};", values[0]));
                self.guard(false);
                if let Some(old) = old {
                    self.drop_value(&held, &old);
                }
                "0".into()
            }
            TaskOp::Acquire | TaskOp::Release if self.threads.is_some() => {
                let (f, msg) = if op == TaskOp::Acquire {
                    ("veree_acquire", ACQUIRE_HELD)
                } else {
                    ("veree_release", RELEASE_FREE)
                };
                self.line(&format!(
                    "{f}(&{}->value, {loc}, {});",
                    values[0],
                    c_string(msg)
                ));
                "0".into()
            }
            TaskOp::Acquire | TaskOp::Release => {
                let c = &self.bind(&Ty::Shared(Box::new(Ty::Bool)), &values[0]);
                let (held, msg, now, step) = if op == TaskOp::Acquire {
                    (format!("!{c}->value"), ACQUIRE_HELD, "true", "+= 1")
                } else {
                    (format!("{c}->value"), RELEASE_FREE, "false", "-= 1")
                };
                self.line(&format!("veree_check({held}, {loc}, {});", c_string(msg)));
                self.line(&format!("{c}->value = {now};"));
                self.line(&format!("*veree_held_count() {step};"));
                "0".into()
            }
        }
    }

    pub(crate) fn spawn(&mut self, body: TExprId, span: Span) {
        let loc = self.loc(span);
        let check = |msg: &str| {
            format!(
                "veree_check(*veree_held_count() == 0, {loc}, {});",
                c_string(msg)
            )
        };
        self.line(&check(SPAWN_HOLDING));
        self.emit_into(body, None);
        self.line(&check(END_HOLDING));
    }
}
