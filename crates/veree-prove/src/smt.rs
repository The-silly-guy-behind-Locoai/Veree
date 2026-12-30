//! A Z3 session: SMT-LIB text over the pipes of a `z3 -in` process.

use std::process::Command;
use std::time::{Duration, Instant};

use crate::cache::{self, Cache, Digest};
use crate::solver::Solver;

/// The work Z3 may do on one check before answering `unknown`, in its
/// own deterministic units (`rlimit`): the same goals are decided on
/// every machine, however fast or busy. About 3 seconds on a laptop of
/// 2025; the hardest goal the tests decide takes half of it.
pub const RLIMIT: u64 = 15_000_000;

/// Milliseconds Z3 may spend on one check, as a backstop only: the
/// resource limit above ends every check well before this.
pub const TIMEOUT_MS: u32 = 60_000;

/// How many solvers may fail in one part before its questions count as
/// undecided: each new one is told everything again.
const MAX_FAILURES: u32 = 3;

/// The answer to one check.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// The negated goal has no model: the goal always holds.
    Unsat,
    /// The negated goal has a model: a counterexample.
    Sat,
    /// Z3 could not decide (timeout, or a theory it cannot finish).
    Unknown,
}

/// A conversation with Z3, in parts: each part starts as if Z3 had just
/// started. Commands are held until a question is not in the proof cache;
/// then Z3 is told every held command first, so it is in the state the
/// conversation describes. A run whose questions are all in the cache
/// starts no solver at all.
///
/// Z3 may fail at any command when it runs into a limit, and goes on with
/// the next one: after a `push` that failed, what was asserted for one
/// question stays for all later ones, and `unsat` means nothing. So after
/// anything unexpected the question counts as undecided, no answer is
/// kept, and the next one goes to a new solver that is told everything
/// again.
pub struct Session {
    z3: String,
    solver: Option<Solver>,
    /// The commands of this part, each with whether it has an answer.
    said: Vec<(String, bool)>,
    /// Whether Z3 has been told everything said in this part.
    synced: bool,
    /// How often a solver failed in this part.
    failures: u32,
    /// The version of Z3, part of every key.
    version: String,
    digest: Digest,
    /// The declarations and assertions of this part, for questions that
    /// are asked apart (floats.rs).
    facts: Vec<String>,
    cache: Option<Cache>,
    /// `VEREE_SMT_LOG=file` keeps the whole conversation, for debugging:
    /// the file and every command sent.
    log: Option<(String, String)>,
}

impl Session {
    /// A session with Z3 (solver.rs says which), keeping answers in the
    /// proof cache unless `VEREE_PROOF_CACHE` is `off`. The error says how to
    /// install Z3.
    pub fn start() -> Result<Session, String> {
        let z3 = crate::solver::program();
        let version = Command::new(&z3)
            .arg("--version")
            .output()
            .map_err(|e| {
                format!("cannot run the Z3 solver `{z3}`: {e}; install it with `brew install z3` (macOS) or your package manager")
            })?;
        let mut s = Session {
            z3,
            solver: None,
            said: Vec::new(),
            synced: false,
            failures: 0,
            version: String::from_utf8_lossy(&version.stdout).trim().to_string(),
            digest: Digest::new(),
            facts: Vec::new(),
            cache: cache::folder().map(Cache::new),
            log: std::env::var("VEREE_SMT_LOG")
                .ok()
                .map(|path| (path, String::new())),
        };
        s.restart();
        Ok(s)
    }

    /// Start a new part of the conversation: Z3 forgets everything said.
    pub fn restart(&mut self) {
        self.said.clear();
        self.synced = false;
        self.failures = 0;
        self.facts.clear();
        self.digest = self.new_digest();
        self.send("(reset)");
        self.send("(set-option :produce-models true)");
        self.send(&format!("(set-option :rlimit {RLIMIT})"));
    }

    fn new_digest(&self) -> Digest {
        let mut d = Digest::new();
        d.add(&format!(
            "veree proof cache 2\n{}\n{RLIMIT}\n{TIMEOUT_MS}",
            self.version
        ));
        d
    }

    /// Declare or assert something for the rest of this part.
    pub fn tell(&mut self, cmd: &str) {
        self.facts.push(cmd.to_string());
        self.send(cmd);
    }

    /// Send a command that prints nothing.
    fn send(&mut self, cmd: &str) {
        self.note(cmd);
        if self.synced
            && let Some(s) = &mut self.solver
        {
            s.write(cmd);
        }
        self.said.push((cmd.to_string(), false));
    }

    fn note(&mut self, cmd: &str) {
        if let Some((_, log)) = &mut self.log {
            log.push_str(cmd);
            log.push('\n');
        }
        self.digest.add(cmd);
    }

    /// Send a command and read its answer; empty if there is none to
    /// trust.
    fn ask(&mut self, cmd: &str) -> String {
        self.note(cmd);
        let key = self.digest.hex();
        if !self.synced
            && let Some(answer) = self.cache.as_ref().and_then(|c| c.get(&key))
        {
            self.said.push((cmd.to_string(), true));
            return answer;
        }
        let started = Instant::now();
        let told = self.sync();
        self.said.push((cmd.to_string(), true));
        let answer = match &mut self.solver {
            Some(s) if told => s.ask(cmd),
            _ => None,
        };
        let Some(answer) = answer else {
            if let Some(s) = self.solver.take() {
                s.kill();
            }
            self.synced = false;
            self.failures += 1;
            return String::new();
        };
        self.keep(&key, &answer, started);
        answer
    }

    /// Keep an answer in the cache, unless Z3 may have given up because
    /// of the time: another run could decide it.
    fn keep(&mut self, key: &str, answer: &str, started: Instant) {
        let slow = started.elapsed() > Duration::from_millis(u64::from(TIMEOUT_MS) / 2);
        if let Some(c) = &mut self.cache
            && !(slow && answer == "unknown")
        {
            c.put(key, answer);
        }
    }

    /// Tell Z3 every command of this part, if it was not told yet; false
    /// if it failed at one.
    fn sync(&mut self) -> bool {
        if self.synced {
            return true;
        }
        if self.failures >= MAX_FAILURES {
            return false;
        }
        // What the last part left unread must not count for this one.
        if let Some(mut s) = self.solver.take() {
            if s.ask("(reset)").as_deref() == Some("") {
                self.solver = Some(s);
            } else {
                s.kill();
            }
        }
        if self.solver.is_none() {
            self.solver = Solver::spawn(&self.z3);
        }
        let Some(s) = &mut self.solver else {
            return false;
        };
        for (cmd, answered) in &self.said {
            if !answered {
                s.write(cmd);
            } else if s.ask(cmd).is_none() {
                return false;
            }
        }
        self.synced = true;
        true
    }

    /// Is `formula` satisfiable together with everything asserted so far?
    /// The assertion is undone afterwards unless the answer is `Sat`:
    /// then read values with [`Session::values`] and call
    /// [`Session::pop`].
    pub fn check(&mut self, formula: &str) -> Answer {
        if let Some(script) = crate::floats::script(&self.facts, formula)
            && self.apart(&script) == "unsat"
        {
            return Answer::Unsat;
        }
        self.send("(push 1)");
        self.send(&format!("(assert {formula})"));
        let answer = match self.ask("(check-sat)").as_str() {
            "unsat" => Answer::Unsat,
            "sat" => Answer::Sat,
            _ => Answer::Unknown,
        };
        if answer != Answer::Sat {
            self.pop();
        }
        answer
    }

    /// The answer to a question asked of a solver of its own.
    fn apart(&mut self, script: &str) -> String {
        let mut digest = self.new_digest();
        digest.add(script);
        let key = digest.hex();
        if let Some(answer) = self.cache.as_ref().and_then(|c| c.get(&key)) {
            return answer;
        }
        let started = Instant::now();
        let answer = Solver::spawn(&self.z3).and_then(|mut s| {
            let answer = s.ask(script);
            s.stop();
            answer
        });
        let answer = answer.unwrap_or_default();
        if !answer.is_empty() {
            self.keep(&key, &answer, started);
        }
        answer
    }

    /// The values of `terms` in the model of the last satisfiable check.
    pub fn values(&mut self, terms: &[String]) -> Vec<String> {
        if terms.is_empty() {
            return Vec::new();
        }
        let answer = self.ask(&format!("(get-value ({}))", terms.join(" ")));
        crate::model::parse_values(&answer, terms.len())
    }

    pub fn pop(&mut self) {
        self.send("(pop 1)");
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some((path, log)) = &self.log {
            let _ = std::fs::write(path, log);
        }
        if let Some(s) = self.solver.take() {
            s.stop();
        }
    }
}
