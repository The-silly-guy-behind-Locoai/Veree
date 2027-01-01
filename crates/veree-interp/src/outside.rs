//! Random numbers and the time (veree-ast tast/outside.rs). Under the
//! explorer they are local events, drawn from the world's generator, so a
//! task run again from its start gets the same numbers back.

use crate::eval::{Interp, R};
use crate::sched::Step;
use crate::value::Value;
use std::collections::{HashMap, VecDeque};
use veree_ast::tast::outside::{RANDOM_EMPTY, TEST_CLOCK, TEST_SEED, TEST_TABLE_KEY, draw};
use veree_ast::tast::system::Reason;
use veree_diagnostics::Span;

/// Where a run's random numbers and clock readings come from.
#[derive(Clone, Debug)]
pub struct Outside {
    /// The seed the run started from.
    pub seed: u64,
    /// The generator's state.
    pub state: u64,
    /// The next reading of a fake clock; `None` for the real clock.
    pub clock: Option<i64>,
    /// What `table_key()` gives: fixed, unless the run sets a secret one.
    pub table_key: i64,
    /// Readings to give first, oldest first (a replay).
    pub taped: VecDeque<i64>,
    /// Every reading the run took (for a recording).
    pub read: Vec<i64>,
    /// The words after the program on the command line (`program_args`).
    pub args: Vec<String>,
    /// What the program printed on its error output (`eprint`).
    pub errors: Vec<u8>,
    /// Also write the error output to the process's own as it is printed
    /// (`veree run`).
    pub echo_errors: bool,
    /// `exchange_tls` and `open_port_tls`. The interpreter has no TLS of
    /// its own.
    pub tls: Option<Tls>,
    /// Set for a test: its files, by path. It reads and writes no real
    /// file, runs no program and reaches no network.
    pub sandbox: Option<HashMap<String, Vec<u8>>>,
}

/// TLS, done by another program.
#[derive(Clone, Copy, Debug)]
pub struct Tls {
    /// An exchange with an address: the reply, or the failure's message.
    pub exchange: fn(&str, &[u8]) -> Result<String, String>,
    /// Listen on an address with a certificate and its key, both PEM.
    pub listen: fn(&str, &[u8], &[u8]) -> Listening,
}

/// A port opened over TLS, or why it was not.
pub type Listening = Result<Box<dyn SecurePort>, Reason>;

/// A port that clients reach over TLS.
pub trait SecurePort {
    /// Wait for a whole request: a number for its connection, and its text.
    fn next(&mut self) -> Result<(i64, Vec<u8>), Reason>;
    /// Answer the request on a connection, and close it.
    fn reply(&mut self, conn: i64, text: &[u8]) -> Result<(), Reason>;
}

impl Outside {
    /// A run from `seed`, with a fake clock from `clock` or the real one.
    pub fn new(seed: u64, clock: Option<i64>) -> Outside {
        Outside {
            seed,
            state: seed,
            clock,
            table_key: TEST_TABLE_KEY,
            taped: VecDeque::new(),
            read: Vec::new(),
            args: Vec::new(),
            errors: Vec::new(),
            echo_errors: false,
            tls: None,
            sandbox: None,
        }
    }

    /// The fixed seed and fake clock of tests.
    pub fn test() -> Outside {
        Outside::new(TEST_SEED, Some(TEST_CLOCK))
    }

    /// What tests run with: `test()`, and no files yet.
    pub fn sandbox() -> Outside {
        Outside {
            sandbox: Some(HashMap::new()),
            ..Outside::test()
        }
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
