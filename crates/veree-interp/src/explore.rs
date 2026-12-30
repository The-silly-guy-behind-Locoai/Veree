//! The concurrency explorer, behind `veree check --explore`: run a program
//! under many orders of its tasks' steps and report an order whose outcome
//! (output, runtime error, or a deadlock) differs from the default order,
//! the one every backend uses (a task runs to completion when spawned).
//!
//! Each order is run from the start (sched.rs). At each step one task
//! whose event can happen takes it; by default the newest such task, which
//! gives the backends' order. An order is a list of changes from that
//! default: the explorer tries every order with at most [`CHANGES`]
//! changes, among the first `tasks` tasks and the first `steps` steps,
//! fewest changes first, so the order it reports is a simple one.

use crate::eval::{Flow, Interp};
use crate::sched::{Pending, Sched, TaskState, World};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use veree_ast::tast::task::END_HOLDING;
use veree_ast::tast::{TProgram, TaskOp};
use veree_diagnostics::{Sources, Span};

/// Changes from the default order an explored order may make.
pub const CHANGES: usize = 2;
/// Orders tried at most.
const MAX_ORDERS: usize = 10_000;
/// Steps of one order at most; past them the run is cut short.
const MAX_STEPS: usize = 10_000;
/// Calls and loop iterations one run of a task may take.
const RUN_BUDGET: u64 = 1_000_000;

/// Where the explorer may change the order.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Tasks it may switch to, not counting `main`.
    pub tasks: usize,
    /// Steps of an order in which it may switch.
    pub steps: usize,
}

/// How an order ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Ending {
    Finished,
    Trap(String),
    /// Every unfinished task waits: what each waits for.
    Deadlock(Vec<String>),
    /// The order took more than its steps.
    TooLong,
}

/// What an order printed and how it ended.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub output: String,
    pub ending: Ending,
}

/// What the explorer found.
pub struct Exploration {
    pub orders: usize,
    /// The most tasks one order spawned.
    pub tasks: usize,
    pub default: Outcome,
    /// An order with another outcome: its steps and outcome.
    pub found: Option<(Vec<String>, Outcome)>,
    /// True if it stopped at its limit of orders.
    pub stopped: bool,
}

/// Explore the orders of `prog`'s tasks, reading `input`.
pub fn explore(prog: &TProgram, file: &Sources, input: &[u8], limits: Limits) -> Exploration {
    let x = Explorer { prog, file, input };
    let first = x.run(&[]);
    let default = first.outcome.clone();
    let mut tasks = first.tasks;
    let mut queue: VecDeque<(Run, usize, usize)> = VecDeque::from([(first, 0, 0)]);
    let mut orders = 1;
    while let Some((run, from, changes)) = queue.pop_front() {
        if changes == CHANGES {
            continue;
        }
        for step in from..run.choices.len().min(limits.steps) {
            let default_task = run.defaults[step];
            for &t in &run.enabled[step] {
                if t == default_task || t > limits.tasks {
                    continue;
                }
                if orders == MAX_ORDERS {
                    return Exploration {
                        orders,
                        tasks,
                        default,
                        found: None,
                        stopped: true,
                    };
                }
                let mut prefix = run.choices[..step].to_vec();
                prefix.push(t);
                let next = x.run(&prefix);
                orders += 1;
                tasks = tasks.max(next.tasks);
                if next.outcome != default {
                    let found = Some((next.steps, next.outcome));
                    return Exploration {
                        orders,
                        tasks,
                        default,
                        found,
                        stopped: false,
                    };
                }
                queue.push_back((next, step + 1, changes + 1));
            }
        }
    }
    Exploration {
        orders,
        tasks,
        default,
        found: None,
        stopped: false,
    }
}

struct Explorer<'a> {
    prog: &'a TProgram,
    file: &'a Sources,
    input: &'a [u8],
}

/// One order: the task chosen at each step, the tasks that could have
/// gone and the default among them, and the steps written out.
struct Run {
    choices: Vec<usize>,
    enabled: Vec<Vec<usize>>,
    defaults: Vec<usize>,
    steps: Vec<String>,
    tasks: usize,
    outcome: Outcome,
}

impl Explorer<'_> {
    /// Run the order that follows `prefix`, then the default.
    fn run(&self, prefix: &[usize]) -> Run {
        let world = Rc::new(RefCell::new(World {
            input: self.input.to_vec(),
            ..World::default()
        }));
        world.borrow_mut().tasks.push(TaskState {
            start: None,
            spawned_at: None,
            log: Vec::new(),
            pending: None,
            started: false,
            finished: false,
        });
        let mut run = Run {
            choices: Vec::new(),
            enabled: Vec::new(),
            defaults: Vec::new(),
            steps: Vec::new(),
            tasks: 0,
            outcome: Outcome {
                output: String::new(),
                ending: Ending::Finished,
            },
        };
        let mut ending = self.start_new(&world).err().map(Ending::Trap);
        while ending.is_none() {
            let w = world.borrow();
            let enabled: Vec<usize> = (0..w.tasks.len()).filter(|t| w.enabled(*t)).collect();
            let Some(&default) = enabled.last() else {
                let waiting: Vec<String> = (0..w.tasks.len())
                    .filter(|t| !w.tasks[*t].finished)
                    .map(|t| self.waits(&w, t))
                    .collect();
                ending = Some(if waiting.is_empty() {
                    Ending::Finished
                } else {
                    Ending::Deadlock(waiting)
                });
                break;
            };
            if run.choices.len() == MAX_STEPS {
                ending = Some(Ending::TooLong);
                break;
            }
            let t = prefix.get(run.choices.len()).copied().unwrap_or(default);
            run.steps.push(self.describe(&w, t));
            drop(w);
            run.choices.push(t);
            run.enabled.push(enabled);
            run.defaults.push(default);
            ending = self
                .step(&world, t, true)
                .and_then(|()| self.start_new(&world))
                .err()
                .map(Ending::Trap);
        }
        let w = world.borrow();
        run.tasks = w.tasks.len() - 1;
        run.outcome = Outcome {
            output: w.output.clone(),
            ending: ending.unwrap_or(Ending::Finished),
        };
        drop(w);
        run
    }

    /// Run each task not started yet up to its first event.
    fn start_new(&self, world: &Rc<RefCell<World>>) -> Result<(), String> {
        let mut t = 0;
        while t < world.borrow().tasks.len() {
            if !world.borrow().tasks[t].started {
                world.borrow_mut().tasks[t].started = true;
                self.step(world, t, false)?;
            }
            t += 1;
        }
        Ok(())
    }

    /// Run task `t` from its start: replay its log, perform its next
    /// event if `perform`, and stop at the event after. A trap ends the
    /// order with its message.
    fn step(&self, world: &Rc<RefCell<World>>, t: usize, perform: bool) -> Result<(), String> {
        let mut input: &[u8] = b"";
        let mut sink = std::io::sink();
        // Unused: a task draws from the world's generator.
        let mut outside = crate::Outside::test();
        let mut x = Interp::new(
            self.prog,
            self.file,
            &mut input,
            &mut sink,
            &mut outside,
            Some(RUN_BUDGET),
        );
        x.sched = Some(Sched {
            task: t,
            world: world.clone(),
            pos: 0,
            perform,
            scopes: Vec::new(),
        });
        let (start, spawned_at) = {
            let w = world.borrow();
            (w.tasks[t].start.clone(), w.tasks[t].spawned_at)
        };
        let result = match &start {
            None => {
                let main = self.prog.main.expect("a checked program has `main`");
                x.call(main, Vec::new(), self.prog.func(main).span)
            }
            Some((body, frame)) => {
                let mut frame = frame.iter().map(crate::value::Value::deep_clone).collect();
                x.eval(&mut frame, *body)
            }
        };
        match result {
            Err(Flow::Yield) => Ok(()),
            Ok(_) => {
                if let Some(span) = spawned_at.filter(|_| x.held > 0) {
                    return Err(trap_message(x.trap(span, END_HOLDING)));
                }
                let mut w = world.borrow_mut();
                w.tasks[t].finished = true;
                w.tasks[t].pending = None;
                Ok(())
            }
            Err(Flow::Trap(message)) => Err(message),
            Err(Flow::OutOfSteps) => Err("a task did not finish within its step budget".into()),
            Err(Flow::Exit(code)) => Err(format!("the program ended with exit code {code}")),
            Err(_) => unreachable!("break, continue and return never leave a task"),
        }
    }

    fn name(&self, t: usize) -> String {
        if t == 0 {
            "main".into()
        } else {
            format!("task {t}")
        }
    }

    /// Task `t`'s next step, as a line of the reported order.
    fn describe(&self, w: &World, t: usize) -> String {
        let what = match &w.tasks[t].pending {
            Some(Pending::Spawn(span)) => {
                format!("spawn task {} (line {})", w.tasks.len(), self.line(*span))
            }
            Some(Pending::Join(_, span)) => {
                format!(
                    "end of `scope:`, its tasks done (line {})",
                    self.line(*span)
                )
            }
            Some(p) => format!("`{}` (line {})", self.text(p.span()), self.line(p.span())),
            None => "end".into(),
        };
        format!("{}: {what}", self.name(t))
    }

    /// What unfinished task `t` waits for, in a deadlock.
    fn waits(&self, w: &World, t: usize) -> String {
        let name = self.name(t);
        match &w.tasks[t].pending {
            Some(Pending::Op {
                op: TaskOp::Acquire,
                cell: Some(c),
                span,
            }) => {
                let holder = w
                    .holders
                    .get(&(Rc::as_ptr(c) as usize))
                    .copied()
                    .unwrap_or(0);
                format!(
                    "{name} waits at `{}` (line {}) for a lock {} holds",
                    self.text(*span),
                    self.line(*span),
                    self.name(holder)
                )
            }
            Some(Pending::Join(_, span)) => {
                format!(
                    "{name} waits at the end of `scope:` (line {}) for its tasks",
                    self.line(*span)
                )
            }
            _ => format!("{name} waits"),
        }
    }

    fn line(&self, span: Span) -> usize {
        self.file.file_of(span.start).line_of(span.start)
    }

    /// The first line of a span's source text.
    fn text(&self, span: Span) -> String {
        let f = self.file.file_of(span.start);
        let (a, b) = (f.local(span.start) as usize, f.local(span.end) as usize);
        let text = f.text.get(a..b).unwrap_or("");
        text.lines().next().unwrap_or("").to_string()
    }
}

fn trap_message(flow: Flow) -> String {
    match flow {
        Flow::Trap(message) => message,
        _ => unreachable!("a trap"),
    }
}
