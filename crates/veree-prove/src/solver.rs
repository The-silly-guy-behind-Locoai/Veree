//! The Z3 program `veree prove` runs, and a running one.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use crate::smt::TIMEOUT_MS;

/// `$VEREE_Z3`, else the `z3` in the folder of this program, else the
/// `z3` on the PATH. Packages that bring their own Z3 put it beside
/// `veree` (`pip install` does): it is the version they were tested with,
/// and it is there whether or not their folder is on the PATH.
pub fn program() -> String {
    if let Ok(z3) = std::env::var("VEREE_Z3") {
        return z3;
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| beside(&exe))
        .unwrap_or_else(|| "z3".into())
}

/// The `z3` in the folder that holds the program `exe`, whose path may be
/// a link to it. The folder comes from the program's own file, never from
/// the folder the command runs in.
fn beside(exe: &Path) -> Option<String> {
    let name = format!("z3{}", std::env::consts::EXE_SUFFIX);
    let z3 = exe.canonicalize().ok()?.with_file_name(name);
    if z3.is_file() {
        z3.to_str().map(String::from)
    } else {
        None
    }
}

/// A `z3 -in` process and its pipes.
pub struct Solver {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    /// How many questions it was asked.
    asked: u64,
}

impl Solver {
    /// Start `z3 -in`; None if it cannot run.
    pub fn spawn(z3: &str) -> Option<Solver> {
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
            asked: 0,
        })
    }

    /// Give it a command that prints nothing. What goes wrong is seen by
    /// the next question.
    pub fn write(&mut self, cmd: &str) {
        let _ = writeln!(self.input, "{cmd}");
    }

    /// Give it commands and take what it prints for them. None if it
    /// ended, or if one of the commands it was given since the last
    /// question failed: then what it knows is not what it was told.
    pub fn ask(&mut self, cmd: &str) -> Option<String> {
        self.asked += 1;
        // Printed after the answer, so no answer is taken for another's.
        let end = format!("veree-answered-{}", self.asked);
        writeln!(self.input, "{cmd}\n(echo \"{end}\")").ok()?;
        self.input.flush().ok()?;
        let mut answer = String::new();
        loop {
            let mut line = String::new();
            if self.output.read_line(&mut line).ok()? == 0 {
                return None;
            }
            if line.trim_end() == end {
                break;
            }
            answer.push_str(&line);
        }
        let failed = answer.lines().any(|l| l.starts_with("(error"));
        (!failed).then(|| answer.trim().to_string())
    }

    /// Let it end.
    pub fn stop(mut self) {
        let _ = writeln!(self.input, "(exit)");
        drop(self.input);
        let _ = self.child.wait();
    }

    /// End it now: what it knows cannot be trusted.
    pub fn kill(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
