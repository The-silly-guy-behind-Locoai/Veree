//! Tasks, shared cells and locks. A task runs to completion when it is
//! spawned, as in every backend; under the explorer (sched.rs) each
//! operation others can see is an event, and spawned tasks wait for the
//! explorer to run them.

use crate::eval::{Flow, Frame, Interp, R};
use crate::sched::{Pending, Step, TaskState};
use crate::value::Value;
use std::cell::RefCell;
use std::rc::Rc;
use veree_ast::tast::task::{ACQUIRE_HELD, END_HOLDING, RELEASE_FREE, SPAWN_HOLDING};
use veree_ast::tast::{TExprId, TaskOp};
use veree_diagnostics::Span;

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
        let cell = match values.first() {
            Some(Value::Cell(c)) if op != TaskOp::New => Some(c.clone()),
            _ => None,
        };
        let pending = || Pending::Op {
            op,
            cell: cell.clone(),
            span,
        };
        let step = if op == TaskOp::New {
            self.local_event()
        } else {
            self.event(pending)?
        };
        match step {
            None => self.cell_op(op, values, span),
            // A received value may hold arrays the task changes as it
            // runs again: each replay gets its own copy.
            Some(Step::Replay(v)) if op == TaskOp::Receive => Ok(v.deep_clone()),
            Some(Step::Replay(v)) => {
                match op {
                    TaskOp::Acquire => self.held += 1,
                    TaskOp::Release => self.held -= 1,
                    _ => {}
                }
                Ok(v)
            }
            Some(Step::Perform) => {
                let v = self.cell_op(op, values, span)?;
                if let (Some(world), Some(c), Some(s)) = (self.world(), &cell, &self.sched) {
                    let key = Rc::as_ptr(c) as usize;
                    let mut world = world.borrow_mut();
                    match op {
                        TaskOp::Acquire => _ = world.holders.insert(key, s.task),
                        TaskOp::Release => _ = world.holders.remove(&key),
                        _ => {}
                    }
                }
                self.performed(&v.deep_clone());
                Ok(v)
            }
        }
    }

    fn cell_op(&mut self, op: TaskOp, mut values: Vec<Value>, span: Span) -> R {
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
            TaskOp::Send => {
                let v = values.pop().expect("send has a value");
                let Value::Array(items) = &*cell.borrow() else {
                    unreachable!("a channel holds an array")
                };
                items.borrow_mut().push(v);
                Ok(Value::Unit)
            }
            TaskOp::Receive => {
                let Value::Array(items) = &*cell.borrow() else {
                    unreachable!("a channel holds an array")
                };
                let mut items = items.borrow_mut();
                Ok(if items.is_empty() {
                    Value::Variant(0, vec![])
                } else {
                    Value::Variant(1, vec![items.remove(0)])
                })
            }
            TaskOp::New => unreachable!("handled above"),
        }
    }

    /// Run a task now, to completion; under the explorer, register it.
    pub(crate) fn spawn(&mut self, frame: &mut Frame, body: TExprId, span: Span) -> R {
        if self.held > 0 {
            return Err(self.trap(span, SPAWN_HOLDING));
        }
        let child = match self.event(|| Pending::Spawn(span))? {
            None => {
                self.eval(frame, body)?;
                if self.held > 0 {
                    return Err(self.trap(span, END_HOLDING));
                }
                return Ok(Value::Unit);
            }
            Some(Step::Replay(v)) => v.int() as usize,
            Some(Step::Perform) => {
                let world = self.world().expect("exploring");
                let mut world = world.borrow_mut();
                world.tasks.push(TaskState {
                    start: Some((body, frame.iter().map(Value::deep_clone).collect())),
                    spawned_at: Some(span),
                    log: Vec::new(),
                    pending: None,
                    started: false,
                    finished: false,
                });
                let id = world.tasks.len() - 1;
                drop(world);
                self.performed(&Value::Int(id as i64));
                id
            }
        };
        if let Some(scope) = self.sched.as_mut().and_then(|s| s.scopes.last_mut()) {
            scope.push(child);
        }
        Ok(Value::Unit)
    }

    /// A `scope:` block; under the explorer its end waits for the tasks
    /// spawned in it, and so does a `return`, `break` or `continue` that
    /// leaves it.
    pub(crate) fn scope(&mut self, frame: &mut Frame, body: TExprId, span: Span) -> R {
        if let Some(s) = &mut self.sched {
            s.scopes.push(Vec::new());
        }
        let ended = match self.eval(frame, body) {
            Ok(_) => Ok(Value::Unit),
            Err(jump @ (Flow::Return(_) | Flow::Break | Flow::Continue)) => Err(jump),
            Err(stop) => return Err(stop),
        };
        let children = self.sched.as_mut().and_then(|s| s.scopes.pop());
        if let Some(children) = children.filter(|c| !c.is_empty())
            && let Some(Step::Perform) = self.event(|| Pending::Join(children, span))?
        {
            self.performed(&Value::Unit);
        }
        ended
    }

    pub(crate) fn print_line(&mut self, text: String, span: Span) -> R {
        match self.event(|| Pending::Print(span))? {
            None => _ = writeln!(self.out, "{text}"),
            Some(Step::Replay(_)) => {}
            Some(Step::Perform) => {
                let world = self.world().expect("exploring");
                world.borrow_mut().output += &format!("{text}\n");
                self.performed(&Value::Unit);
            }
        }
        Ok(Value::Unit)
    }

    pub(crate) fn read_line(&mut self, span: Span) -> R {
        match self.event(|| Pending::Read(span))? {
            None => {
                let _ = self.out.flush();
                Ok(crate::text::read_line(self.input))
            }
            Some(Step::Replay(v)) => Ok(v),
            Some(Step::Perform) => {
                let world = self.world().expect("exploring");
                let mut w = world.borrow_mut();
                let mut rest = &w.input[w.input_pos..];
                let before = rest.len();
                let v = crate::text::read_line(&mut rest);
                w.input_pos += before - rest.len();
                drop(w);
                self.performed(&v);
                Ok(v)
            }
        }
    }
}
