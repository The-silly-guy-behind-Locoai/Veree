//! Tasks, shared cells and locks. A task runs to completion where it is
//! spawned, as in the interpreter; `veri_held` counts the locks the
//! running task holds.

use crate::{FnGen, c_string};
use veri_ast::tast::task::{ACQUIRE_HELD, END_HOLDING, RELEASE_FREE, SPAWN_HOLDING};
use veri_ast::tast::*;
use veri_diagnostics::Span;

impl FnGen<'_> {
    pub(crate) fn task_op(&mut self, op: TaskOp, args: &[TExprId], ty: &Ty, span: Span) -> String {
        let values: Vec<String> = args.iter().map(|a| self.expr(*a)).collect();
        let loc = self.loc(span);
        match op {
            TaskOp::New => {
                let header = crate::types::struct_name(self.prog, ty);
                let cell = self.bind(ty, &format!("veri_alloc((int64_t)sizeof(struct {header}))"));
                self.line(&format!("{cell}->value = {};", values[0]));
                cell
            }
            TaskOp::Get => format!("{}->value", values[0]),
            TaskOp::Send => {
                let a = format!("{}->value", values[0]);
                let Ty::Shared(items) = &self.prog.expr(args[0]).ty else {
                    unreachable!("a channel")
                };
                let Ty::Array(elem) = &**items else {
                    unreachable!("a channel holds an array")
                };
                let ecty = self.cty(elem);
                self.line(&format!("if ({a}->len == {a}->cap) {{"));
                self.line(&format!("    {a}->cap = {a}->cap * 2 + 4;"));
                self.line(&format!(
                    "    {a}->ptr = veri_realloc({a}->ptr, {a}->cap * (int64_t)sizeof({ecty}));"
                ));
                self.line("}");
                self.line(&format!("{a}->ptr[{a}->len++] = {};", values[1]));
                "0".into()
            }
            TaskOp::Receive => {
                let a = format!("{}->value", values[0]);
                let t = self.temp();
                let oty = self.cty(ty);
                self.line(&format!("{oty} {t} = {{0}};"));
                self.line(&format!("if ({a}->len > 0) {{"));
                self.line(&format!("    {t}.tag = 1;"));
                self.line(&format!("    {t}.value = {a}->ptr[0];"));
                self.line(&format!("    {a}->len--;"));
                self.line(&format!(
                    "    memmove({a}->ptr, {a}->ptr + 1, (size_t){a}->len * sizeof({a}->ptr[0]));"
                ));
                self.line("}");
                t
            }
            TaskOp::Set => {
                self.line(&format!("{}->value = {};", values[0], values[1]));
                "0".into()
            }
            TaskOp::Acquire | TaskOp::Release => {
                let c = &self.bind(&Ty::Shared(Box::new(Ty::Bool)), &values[0]);
                let (held, msg, now, step) = if op == TaskOp::Acquire {
                    (format!("!{c}->value"), ACQUIRE_HELD, "true", "+= 1")
                } else {
                    (format!("{c}->value"), RELEASE_FREE, "false", "-= 1")
                };
                self.line(&format!("veri_check({held}, {loc}, {});", c_string(msg)));
                self.line(&format!("{c}->value = {now};"));
                self.line(&format!("*veri_held_count() {step};"));
                "0".into()
            }
        }
    }

    pub(crate) fn spawn(&mut self, body: TExprId, span: Span) {
        let loc = self.loc(span);
        let check = |msg: &str| {
            format!(
                "veri_check(*veri_held_count() == 0, {loc}, {});",
                c_string(msg)
            )
        };
        self.line(&check(SPAWN_HOLDING));
        self.emit_into(body, None);
        self.line(&check(END_HOLDING));
    }
}
