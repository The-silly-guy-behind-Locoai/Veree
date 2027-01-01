//! `veree run --record trace` and `veree replay trace`. A program's only
//! effects are the lines it reads and what it prints, so a trace holds
//! exactly those: the input the run read, its output, its trap message and
//! its exit code. Replay runs the program as it is now on the recorded
//! input and reports the first place where the run differs.

use crate::{EXIT_ERRORS, Outcome, interpret, program};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use veree_ast::tast::outside::{TEST_CLOCK, TEST_TABLE_KEY};
use veree_diagnostics::SourceFile;

/// A trace file, as JSON.
#[derive(Serialize, Deserialize)]
struct Trace {
    /// The format version.
    veree_trace: u32,
    /// The program, relative to the trace's folder when it can be.
    program: String,
    /// Every byte of input the run read.
    input: String,
    /// Whether the run asked for a line after the input ended.
    input_ended: bool,
    stdout: String,
    stderr: String,
    exit_code: i32,
    /// The seed of the run's random numbers.
    #[serde(default)]
    seed: u64,
    /// Every clock reading the run took, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    clock: Vec<i64>,
    /// The words after the program on the command line.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    args: Vec<String>,
}

/// Input that remembers what was read from it.
struct Taped<'a> {
    inner: &'a mut (dyn BufRead + Send),
    read: Vec<u8>,
    ended: bool,
}

impl Read for Taped<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.ended |= n == 0 && !buf.is_empty();
        self.read.extend_from_slice(&buf[..n]);
        Ok(n)
    }
}

impl BufRead for Taped<'_> {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        let buf = self.inner.fill_buf()?;
        self.ended |= buf.is_empty();
        Ok(buf)
    }

    fn consume(&mut self, n: usize) {
        if let Ok(buf) = self.inner.fill_buf() {
            let n = n.min(buf.len());
            self.read.extend_from_slice(&buf[..n]);
        }
        self.inner.consume(n);
    }
}

/// Output that is also kept.
struct Tee<'a> {
    inner: &'a mut (dyn Write + Send),
    kept: Vec<u8>,
}

impl Write for Tee<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.kept.extend_from_slice(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// The result of one run, with what it read and printed.
struct Run {
    outcome: Outcome,
    read: Vec<u8>,
    ended: bool,
    printed: Vec<u8>,
    outside: veree_interp::Outside,
}

/// Check `file`, then run it on `input`, printing to `out`. `Err` when the
/// program does not check.
fn taped_run(
    file: &SourceFile,
    input: &mut (dyn BufRead + Send),
    out: &mut (dyn Write + Send),
    mut outside: veree_interp::Outside,
) -> Result<Run, Outcome> {
    let (prog, sources) = program(file)?;
    // A replay counts the same steps only with the same key for tables.
    outside.table_key = TEST_TABLE_KEY;
    let mut taped = Taped {
        inner: input,
        read: Vec::new(),
        ended: false,
    };
    let mut tee = Tee {
        inner: out,
        kept: Vec::new(),
    };
    let outcome = interpret(&prog, &sources, &mut taped, &mut tee, &mut outside);
    Ok(Run {
        outcome,
        read: taped.read,
        ended: taped.ended,
        printed: tee.kept,
        outside,
    })
}

/// `veree run --record trace file.vr`: run as `veree run` does, with
/// random numbers and the clock from `outside`, and save the trace.
pub fn run_recording(
    file: &SourceFile,
    trace: &Path,
    input: &mut (dyn BufRead + Send),
    out: &mut (dyn Write + Send),
    outside: veree_interp::Outside,
) -> Outcome {
    let run = match taped_run(file, input, out, outside) {
        Ok(run) => run,
        Err(outcome) => return outcome,
    };
    let saved = Trace {
        veree_trace: 1,
        program: match &file.path {
            Some(p) => relative(p, trace),
            None => file.name.clone(),
        },
        input: String::from_utf8_lossy(&run.read).into_owned(),
        input_ended: run.ended,
        stdout: String::from_utf8_lossy(&run.printed).into_owned(),
        stderr: if run.outside.echo_errors {
            format!(
                "{}{}",
                String::from_utf8_lossy(&run.outside.errors),
                run.outcome.stderr
            )
        } else {
            run.outcome.stderr.clone()
        },
        exit_code: run.outcome.code,
        seed: run.outside.seed,
        clock: run.outside.read.clone(),
        args: run.outside.args.clone(),
    };
    let json = serde_json::to_string_pretty(&saved).expect("a trace serializes") + "\n";
    if let Err(e) = std::fs::write(trace, json) {
        return failure(format!("cannot write {}: {e}", trace.display()));
    }
    run.outcome
}

/// `veree replay trace`: rerun the recorded program on the recorded input.
pub fn replay_trace(trace_path: &Path) -> Outcome {
    let text = match std::fs::read_to_string(trace_path) {
        Ok(t) => t,
        Err(e) => return failure(format!("cannot read {}: {e}", trace_path.display())),
    };
    let trace: Trace = match serde_json::from_str(&text) {
        Ok(t) => t,
        Err(e) => return failure(format!("{} is not a trace: {e}", trace_path.display())),
    };
    let dir = trace_path.parent().unwrap_or(Path::new(""));
    let path = dir.join(&trace.program);
    let file = match std::fs::read_to_string(&path) {
        Ok(src) => {
            let name = Path::new(&trace.program).file_name().unwrap_or_default();
            SourceFile::new(name.to_string_lossy(), src).at(&path)
        }
        Err(e) => return failure(format!("cannot read {}: {e}", path.display())),
    };
    let mut input = trace.input.as_bytes();
    // The same seed, and the recorded clock readings; a fake clock after
    // them.
    let after = trace.clock.last().map_or(TEST_CLOCK, |t| t.wrapping_add(1));
    let mut outside = veree_interp::Outside::new(trace.seed, Some(after));
    outside.tls = Some(crate::tls::TLS);
    outside.taped = trace.clock.iter().copied().collect();
    outside.args = trace.args.clone();
    let run = match taped_run(&file, &mut input, &mut std::io::sink(), outside) {
        Ok(run) => run,
        Err(outcome) => return outcome,
    };
    match difference(&trace, &run) {
        Some(diff) => failure(format!(
            "the replay of {} differs from the recording: {diff}",
            trace.program
        )),
        None => Outcome::ok(format!(
            "the replay of {} matches the recording ({} input lines, {} output lines)\n",
            trace.program,
            trace.input.lines().count(),
            trace.stdout.lines().count(),
        )),
    }
}

/// The first difference between the recording and the replay, in the
/// order a reader meets them: output, trap message, exit code, input.
fn difference(trace: &Trace, run: &Run) -> Option<String> {
    let printed = String::from_utf8_lossy(&run.printed);
    if let Some(d) = first_line_difference("output", &trace.stdout, &printed) {
        return Some(d);
    }
    if let Some(d) = first_line_difference("error output", &trace.stderr, &run.outcome.stderr) {
        return Some(d);
    }
    if trace.exit_code != run.outcome.code {
        return Some(format!(
            "it exited with code {}, not {}",
            run.outcome.code, trace.exit_code
        ));
    }
    if run.read.len() < trace.input.len() {
        let read = String::from_utf8_lossy(&run.read).lines().count();
        return Some(format!(
            "it read {read} of the {} recorded input lines",
            trace.input.lines().count()
        ));
    }
    if run.ended && !trace.input_ended {
        return Some("it asked for more input than was recorded".into());
    }
    None
}

fn first_line_difference(what: &str, recorded: &str, now: &str) -> Option<String> {
    if recorded == now {
        return None;
    }
    let (mut a, mut b) = (recorded.split_inclusive('\n'), now.split_inclusive('\n'));
    for line in 1.. {
        let (x, y) = (a.next(), b.next());
        if x != y {
            let show = |l: Option<&str>| match l {
                Some(l) => format!("`{}`", l.trim_end_matches('\n')),
                None => "nothing".to_string(),
            };
            return Some(format!(
                "{what} line {line} was {}, and is now {}",
                show(x),
                show(y)
            ));
        }
    }
    unreachable!("two different texts differ on some line")
}

/// `program` as a path from the trace's folder, or as it is when the two
/// share no folder.
fn relative(program: &Path, trace: &Path) -> String {
    let abs = |p: &Path| -> PathBuf {
        let parent = p.parent().filter(|d| !d.as_os_str().is_empty());
        let dir = parent.map_or_else(|| Path::new(".").to_path_buf(), Path::to_path_buf);
        let dir = dir.canonicalize().unwrap_or(dir);
        dir.join(p.file_name().unwrap_or_default())
    };
    let (prog, trace_dir) = (abs(program), abs(trace));
    let trace_dir = trace_dir.parent().unwrap_or(Path::new("/"));
    let (p, t): (Vec<_>, Vec<_>) = (
        prog.components().collect(),
        trace_dir.components().collect(),
    );
    let common = p.iter().zip(&t).take_while(|(x, y)| x == y).count();
    if common <= 1 {
        return prog.to_string_lossy().into_owned();
    }
    let mut out = PathBuf::new();
    for _ in common..t.len() {
        out.push("..");
    }
    for c in &p[common..] {
        out.push(c);
    }
    out.to_string_lossy().into_owned()
}

fn failure(message: String) -> Outcome {
    Outcome {
        stderr: format!("error: {message}\n"),
        code: EXIT_ERRORS,
        ..Outcome::default()
    }
}
