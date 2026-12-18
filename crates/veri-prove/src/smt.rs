//! A Z3 session: SMT-LIB text over the pipes of a `z3 -in` process.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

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

pub struct Session {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    /// Every command sent, for `veri prove --smt` and debugging.
    pub log: String,
}

impl Session {
    /// Start `z3` (or `$VERI_Z3`). The error says how to install it.
    pub fn start() -> Result<Session, String> {
        let z3 = std::env::var("VERI_Z3").unwrap_or_else(|_| "z3".into());
        let mut child = Command::new(&z3)
            .args(["-in", "-smt2", &format!("-t:{TIMEOUT_MS}")])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                format!("cannot run the Z3 solver `{z3}`: {e}; install it with `brew install z3` (macOS) or your package manager")
            })?;
        let input = child.stdin.take().expect("piped stdin");
        let output = BufReader::new(child.stdout.take().expect("piped stdout"));
        let mut s = Session {
            child,
            input,
            output,
            log: String::new(),
        };
        s.send("(set-option :produce-models true)");
        s.send(&format!("(set-option :rlimit {RLIMIT})"));
        Ok(s)
    }

    /// Send a command that prints nothing.
    pub fn send(&mut self, cmd: &str) {
        self.log.push_str(cmd);
        self.log.push('\n');
        // A dead solver shows up as `unknown` answers below.
        let _ = writeln!(self.input, "{cmd}");
    }

    /// Send a command and read its answer: one balanced s-expression or
    /// one word.
    fn ask(&mut self, cmd: &str) -> String {
        self.send(cmd);
        let _ = self.input.flush();
        let mut answer = String::new();
        let mut depth = 0i32;
        loop {
            let mut line = String::new();
            match self.output.read_line(&mut line) {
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
    /// The assertion is undone afterwards unless `keep_model` asks to
    /// read values first (then call [`Session::values`] and
    /// [`Session::pop`]).
    pub fn check(&mut self, formula: &str) -> Answer {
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
        // `VERI_SMT_LOG=file` keeps the whole conversation, for debugging.
        if let Ok(path) = std::env::var("VERI_SMT_LOG") {
            let _ = std::fs::write(path, &self.log);
        }
        let _ = writeln!(self.input, "(exit)");
        let _ = self.child.wait();
    }
}
