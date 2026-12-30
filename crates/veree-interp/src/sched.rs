//! Hooks for the concurrency explorer (explore.rs). A run of the explorer
//! lets one task at a time take one step: the operation it is waiting at
//! (an event) is performed, then the task runs on to its next event and
//! stops there.
//!
//! The interpreter cannot pause a task in the middle of a call, so a task
//! is run again from its start for every step: the events it already
//! performed are replayed from its log (their results returned, their
//! effects skipped), the next one is performed, and the one after that
//! stops the run with `Flow::Yield`. Between events a task only computes
//! with its own variables, so the replay repeats exactly what it did.
//!
//! Events are what other tasks can see or change: cell and lock
//! operations, `spawn`, the end of a `scope:`, `print` and `read_line()`.
//! Making a cell is a local event: no other task can know the new cell,
//! so it is performed at once, never a step, but replayed like the others
//! so that a task gets the same cell in every run.

use crate::eval::{Flow, Frame, Interp};
use crate::value::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use veree_ast::tast::{TExprId, TaskOp};
use veree_diagnostics::Span;

/// What a task waits at.
#[derive(Clone)]
pub enum Pending {
    Op {
        op: TaskOp,
        /// The cell or lock, except for `Shared.new`.
        cell: Option<Rc<RefCell<Value>>>,
        span: Span,
    },
    Spawn(Span),
    /// The end of a `scope:`, waiting for these tasks.
    Join(Vec<usize>, Span),
    Print(Span),
    Read(Span),
}

impl Pending {
    pub fn span(&self) -> Span {
        match self {
            Pending::Op { span, .. }
            | Pending::Spawn(span)
            | Pending::Join(_, span)
            | Pending::Print(span)
            | Pending::Read(span) => *span,
        }
    }
}

/// One task of a run.
pub struct TaskState {
    /// The block and a copy of the spawner's variables when it was
    /// spawned; `None` for `main`.
    pub start: Option<(TExprId, Frame)>,
    /// The spawn that made it, for its name.
    pub spawned_at: Option<Span>,
    /// Results of the events it performed, in order.
    pub log: Vec<Value>,
    pub pending: Option<Pending>,
    pub started: bool,
    pub finished: bool,
}

/// Everything the tasks of one run share besides cells.
#[derive(Default)]
pub struct World {
    pub tasks: Vec<TaskState>,
    pub output: String,
    pub input: Vec<u8>,
    pub input_pos: usize,
    /// Which task holds each lock, by the address of its cell.
    pub holders: HashMap<usize, usize>,
    /// Random numbers and the clock, shared by the tasks.
    pub outside: crate::Outside,
}

impl World {
    /// Whether task `t` can take its step: a lock it waits for is free
    /// (or its own, which traps), and the tasks it joins have finished.
    pub fn enabled(&self, t: usize) -> bool {
        let task = &self.tasks[t];
        if !task.started || task.finished {
            return false;
        }
        match &task.pending {
            Some(Pending::Op {
                op: TaskOp::Acquire,
                cell: Some(c),
                ..
            }) => self
                .holders
                .get(&(Rc::as_ptr(c) as usize))
                .is_none_or(|h| *h == t),
            Some(Pending::Join(children, _)) => children.iter().all(|c| self.tasks[*c].finished),
            Some(_) => true,
            None => false,
        }
    }
}

/// The explorer's state inside one run of a task.
pub struct Sched {
    pub task: usize,
    pub world: Rc<RefCell<World>>,
    /// Events seen so far in this run.
    pub pos: usize,
    /// Whether this run performs the event after its log.
    pub perform: bool,
    /// The tasks spawned in each enclosing `scope:` of this run.
    pub scopes: Vec<Vec<usize>>,
}

/// What to do at an event.
pub enum Step {
    /// Already performed: here is its result.
    Replay(Value),
    /// Perform it now, then call [`Interp::performed`].
    Perform,
}

impl Interp<'_> {
    /// At an event: `None` outside the explorer (do it as usual), else
    /// replay or perform it, or stop the run here with `Flow::Yield`.
    pub(crate) fn event(
        &mut self,
        pending: impl FnOnce() -> Pending,
    ) -> Result<Option<Step>, Flow> {
        let Some(s) = &mut self.sched else {
            return Ok(None);
        };
        let i = s.pos;
        s.pos += 1;
        let mut world = s.world.borrow_mut();
        let log = &world.tasks[s.task].log;
        if i < log.len() {
            return Ok(Some(Step::Replay(log[i].clone())));
        }
        if s.perform {
            s.perform = false;
            return Ok(Some(Step::Perform));
        }
        world.tasks[s.task].pending = Some(pending());
        Err(Flow::Yield)
    }

    /// At a local event: `None` outside the explorer, else replay it or
    /// perform it now.
    pub(crate) fn local_event(&mut self) -> Option<Step> {
        let s = self.sched.as_mut()?;
        let i = s.pos;
        s.pos += 1;
        let world = s.world.borrow();
        let log = &world.tasks[s.task].log;
        Some(match log.get(i) {
            Some(v) => Step::Replay(v.clone()),
            None => Step::Perform,
        })
    }

    /// Record the result of the event just performed.
    pub(crate) fn performed(&mut self, v: &Value) {
        if let Some(s) = &self.sched {
            s.world.borrow_mut().tasks[s.task].log.push(v.clone());
        }
    }

    /// The world, when exploring.
    pub(crate) fn world(&self) -> Option<Rc<RefCell<World>>> {
        self.sched.as_ref().map(|s| s.world.clone())
    }
}
