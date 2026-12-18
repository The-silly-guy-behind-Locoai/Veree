//! Tasks, shared cells and locks. A task runs to completion when it is
//! spawned, as in every backend; `veri check --explore` tries the other
//! orders.

use crate::eval::{Frame, Interp, R};
use crate::value::Value;
use std::cell::RefCell;
use std::rc::Rc;
use veri_ast::tast::task::{ACQUIRE_HELD, END_HOLDING, RELEASE_FREE, SPAWN_HOLDING};
use veri_ast::tast::{TExprId, TaskOp};
use veri_diagnostics::Span;

impl Interp<'_> {
    pub(crate) fn task_op(
        &mut self,
        frame: &mut Frame,
        op: TaskOp,
        args: &[TExprId],
        span: Span,
    ) -> R {
        let mut values = Vec::with_capacity(args.len());
        for a in args {
            values.push(self.eval(frame, *a)?);
        }
        if op == TaskOp::New {
            let v = values.pop().expect("Shared.new has a value");
            return Ok(Value::Cell(Rc::new(RefCell::new(v))));
        }
        let Value::Cell(cell) = &values[0] else {
            unreachable!("the checker gives task operations a cell")
        };
        let cell = cell.clone();
        match op {
            TaskOp::Get => Ok(cell.borrow().clone()),
            TaskOp::Set => {
                *cell.borrow_mut() = values.pop().expect("set has a value");
                Ok(Value::Unit)
            }
            TaskOp::Acquire => {
                if cell.borrow().bool() {
                    return Err(self.trap(span, ACQUIRE_HELD));
                }
                *cell.borrow_mut() = Value::Bool(true);
                self.held += 1;
                Ok(Value::Unit)
            }
            TaskOp::Release => {
                if !cell.borrow().bool() {
                    return Err(self.trap(span, RELEASE_FREE));
                }
                *cell.borrow_mut() = Value::Bool(false);
                self.held -= 1;
                Ok(Value::Unit)
            }
            TaskOp::New => unreachable!("handled above"),
        }
    }

    /// Run a task now, to completion.
    pub(crate) fn spawn(&mut self, frame: &mut Frame, body: TExprId, span: Span) -> R {
        if self.held > 0 {
            return Err(self.trap(span, SPAWN_HOLDING));
        }
        self.eval(frame, body)?;
        if self.held > 0 {
            return Err(self.trap(span, END_HOLDING));
        }
        Ok(Value::Unit)
    }
}
