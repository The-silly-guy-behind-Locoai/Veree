//! Random numbers and the time (veri-ast tast/outside.rs). Under the
//! explorer they are local events, drawn from the world's generator, so a
//! task run again from its start gets the same numbers back.

use crate::eval::{Interp, R};
use crate::sched::Step;
use crate::value::Value;
use std::collections::VecDeque;
use veri_ast::tast::outside::{RANDOM_EMPTY, TEST_CLOCK, TEST_SEED, draw};
use veri_diagnostics::Span;

/// Where a run's random numbers and clock readings come from.
#[derive(Clone, Debug)]
pub struct Outside {
    /// The seed the run started from.
    pub seed: u64,
    /// The generator's state.
    pub state: u64,
    /// The next reading of a fake clock; `None` for the real clock.
    pub clock: Option<i64>,
    /// Readings to give first, oldest first (a replay).
    pub taped: VecDeque<i64>,
    /// Every reading the run took (for a recording).
    pub read: Vec<i64>,
    /// The words after the program on the command line (`program_args`).
    pub args: Vec<String>,
    /// What the program printed on its error output (`eprint`).
    pub errors: Vec<u8>,
    /// Also write the error output to the process's own as it is printed
    /// (`veri run`).
    pub echo_errors: bool,
    /// `exchange_tls`: the reply, or the message of the failure. The
    /// interpreter has no TLS of its own.
    pub tls: Option<Tls>,
}

/// An exchange with an address over TLS.
pub type Tls = fn(&str, &[u8]) -> Result<String, String>;

impl Outside {
    /// A run from `seed`, with a fake clock from `clock` or the real one.
    pub fn new(seed: u64, clock: Option<i64>) -> Outside {
        Outside {
            seed,
            state: seed,
            clock,
            taped: VecDeque::new(),
            read: Vec::new(),
            args: Vec::new(),
            errors: Vec::new(),
            echo_errors: false,
            tls: None,
        }
    }

    /// The fixed seed and fake clock of tests.
    pub fn test() -> Outside {
        Outside::new(TEST_SEED, Some(TEST_CLOCK))
    }

    fn draw(&mut self, lo: i64, hi: i64) -> i64 {
        draw(&mut self.state, lo, hi)
    }

    fn now(&mut self) -> i64 {
        let t = match (self.taped.pop_front(), self.clock) {
            (Some(t), _) => t,
            (None, Some(t)) => {
                self.clock = Some(t.wrapping_add(1));
                t
            }
            (None, None) => std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as i64),
        };
        self.read.push(t);
        t
    }
}

impl Default for Outside {
    fn default() -> Outside {
        Outside::test()
    }
}

impl Interp<'_> {
    pub(crate) fn random(&mut self, lo: i64, hi: i64, span: Span) -> R {
        if lo >= hi {
            return Err(self.trap(span, RANDOM_EMPTY));
        }
        self.outside_event(|o| o.draw(lo, hi))
    }

    pub(crate) fn now(&mut self) -> R {
        self.outside_event(Outside::now)
    }

    fn outside_event(&mut self, take: impl FnOnce(&mut Outside) -> i64) -> R {
        match self.local_event() {
            None => Ok(Value::Int(take(self.outside))),
            Some(Step::Replay(v)) => Ok(v),
            Some(Step::Perform) => {
                let world = self.world().expect("exploring");
                let v = Value::Int(take(&mut world.borrow_mut().outside));
                self.performed(&v);
                Ok(v)
            }
        }
    }
}
