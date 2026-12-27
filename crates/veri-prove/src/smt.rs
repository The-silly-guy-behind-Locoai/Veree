//! A Z3 session: SMT-LIB text over the pipes of a `z3 -in` process.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use crate::cache::{self, Cache, Digest};

/// The work Z3 may do on one check before answering `unknown`, in its
/// own deterministic units (`rlimit`): the same goals are decided on
/// every machine, however fast or busy. About 3 seconds on a laptop of
/// 2025; the hardest goal the tests decide takes half of it.
pub const RLIMIT: u64 = 15_000_000;

/// Milliseconds Z3 may spend on one check, as a backstop only: the
/// resource limit above ends every check well before this.
pub const TIMEOUT_MS: u32 = 60_000;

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

/// The running solver: a `z3 -in` process and its pipes.
struct Solver {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Solver {
    fn stop(mut self) {
        let _ = writeln!(self.input, "(exit)");
        drop(self.input);
        let _ = self.child.wait();
    }
}

/// A conversation with Z3, in parts: each part starts as if Z3 had just
/// started. Commands are held until a question is not in the proof cache;
/// then Z3 is told every held command first, so it is in the state the
/// conversation describes. A run whose questions are all in the cache
/// starts no solver at all.
pub struct Session {
    z3: String,
    solver: Option<Solver>,
    /// Commands of this part not yet sent, each with whether it has an
    /// answer to read (and drop: it came from the cache).
    held: Vec<(String, bool)>,
    /// Whether Z3 has been told everything said in this part.
    synced: bool,
    /// The version of Z3, part of every key.
    version: String,
    digest: Digest,
    /// The declarations and assertions of this part, for questions that
    /// are asked apart (floats.rs).
    facts: Vec<String>,
    cache: Option<Cache>,
    /// Every command sent, for `VERI_SMT_LOG` and debugging.
    pub log: String,
}

impl Session {
    /// A session with `z3` (or `$VERI_Z3`), keeping answers in the proof
    /// cache unless `VERI_PROOF_CACHE` is `off`. The error says how to
    /// install Z3.
    pub fn start() -> Result<Session, String> {
        let z3 = std::env::var("VERI_Z3").unwrap_or_else(|_| "z3".into());
        let version = Command::new(&z3)
            .arg("--version")
            .output()
            .map_err(|e| {
                format!("cannot run the Z3 solver `{z3}`: {e}; install it with `brew install z3` (macOS) or your package manager")
            })?;
        let mut s = Session {
            z3,
            solver: None,
            held: Vec::new(),
            synced: false,
            version: String::from_utf8_lossy(&version.stdout).trim().to_string(),
            digest: Digest::new(),
            facts: Vec::new(),
            cache: cache::folder().map(Cache::new),
            log: String::new(),
        };
        s.restart();
        Ok(s)
    }

    /// Start a new part of the conversation: Z3 forgets everything said.
    pub fn restart(&mut self) {
        self.held.clear();
        self.synced = false;
        self.facts.clear();
        self.digest = self.new_digest();
        self.send("(reset)");
        self.send("(set-option :produce-models true)");
        self.send(&format!("(set-option :rlimit {RLIMIT})"));
    }

    fn new_digest(&self) -> Digest {
        let mut d = Digest::new();
        d.add(&format!(
            "veri proof cache 1\n{}\n{RLIMIT}\n{TIMEOUT_MS}",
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
        self.log.push_str(cmd);
        self.log.push('\n');
        self.digest.add(cmd);
        if self.synced {
            self.write(cmd);
        } else {
            self.held.push((cmd.to_string(), false));
        }
    }

    /// Send a command and read its answer: one balanced s-expression or
    /// one word.
    fn ask(&mut self, cmd: &str) -> String {
        self.log.push_str(cmd);
        self.log.push('\n');
        self.digest.add(cmd);
        let key = self.digest.hex();
        if !self.synced
            && let Some(answer) = self.cache.as_ref().and_then(|c| c.get(&key))
        {
            self.held.push((cmd.to_string(), true));
            return answer;
        }
        self.sync();
        self.write(cmd);
        let answer = self.read();
        // An answer from a solver that is not running is not kept.
        if self.solver.is_some()
            && !answer.is_empty()
            && let Some(c) = &mut self.cache
        {
            c.put(&key, &answer);
        }
        answer
    }

    /// Tell Z3 every held command, reading the answers of the questions
    /// among them.
    fn sync(&mut self) {
        if self.synced {
            return;
        }
        if self.solver.is_none() {
            self.solver = spawn(&self.z3);
        }
        for (cmd, answered) in std::mem::take(&mut self.held) {
            self.write(&cmd);
            if answered {
                self.read();
            }
        }
        self.synced = true;
    }

    fn write(&mut self, cmd: &str) {
        // A dead solver shows up as `unknown` answers.
        if let Some(s) = &mut self.solver {
            let _ = writeln!(s.input, "{cmd}");
        }
    }

    fn read(&mut self) -> String {
        let Some(s) = &mut self.solver else {
            return String::new();
        };
        let _ = s.input.flush();
        let mut answer = String::new();
        let mut depth = 0i32;
        loop {
            let mut line = String::new();
            match s.output.read_line(&mut line) {
                Ok(0) | Err(_) => return answer,
                Ok(_) => {}
            }
            for c in line.chars() {
                match c {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
            }
            answer.push_str(&line);
            if depth <= 0 && !answer.trim().is_empty() {
                return answer.trim().to_string();
            }
        }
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
        let running = std::mem::replace(&mut self.solver, spawn(&self.z3));
        self.write(script);
        let answer = self.read();
        if let Some(s) = std::mem::replace(&mut self.solver, running) {
            s.stop();
        }
        if !answer.is_empty()
            && let Some(c) = &mut self.cache
        {
            c.put(&key, &answer);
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

/// Start `z3 -in`; None if it cannot run (its questions then answer
/// `unknown`).
fn spawn(z3: &str) -> Option<Solver> {
    let mut child = Command::new(z3)
        .args(["-in", "-smt2", &format!("-t:{TIMEOUT_MS}")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let input = child.stdin.take()?;
    let output = BufReader::new(child.stdout.take()?);
    Some(Solver {
        child,
        input,
        output,
    })
}

impl Drop for Session {
    fn drop(&mut self) {
        // `VERI_SMT_LOG=file` keeps the whole conversation, for debugging.
        if let Ok(path) = std::env::var("VERI_SMT_LOG") {
            let _ = std::fs::write(path, &self.log);
        }
        if let Some(s) = self.solver.take() {
            s.stop();
        }
    }
}
