//! Running the C compiler on generated C. A large program is compiled in
//! parts at once: every part holds the runtime, the types and the
//! prototypes, and a share of the functions; one part (`VEREE_PART_MAIN`)
//! holds the runtime's state and `main`. The C file written for the user
//! stays one file; the parts live in a temporary folder.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Function lines at which a program is worth compiling in parts.
const SPLIT_LINES: usize = 20_000;

/// What generated C is linked with: the runtime finds the system's TLS
/// library with `dlopen`, which older Linux systems keep in `libdl`.
pub(crate) const LIBRARIES: &[&str] = if cfg!(target_os = "linux") {
    &["-lm", "-ldl"]
} else {
    &["-lm"]
};

/// What a program's C libraries add to the C compiler's arguments.
#[derive(Debug, Default)]
pub struct Foreign {
    /// `--include-dir` and `--link-dir`.
    pub include_dirs: Vec<PathBuf>,
    pub link_dirs: Vec<PathBuf>,
    /// The libraries of the `extern` blocks, checked by the checker.
    pub libraries: Vec<String>,
}

impl Foreign {
    /// `-I` and `-L` with each folder as an argument of its own.
    fn folders(&self, command: &mut Command) {
        for dir in &self.include_dirs {
            command.arg("-I").arg(dir);
        }
        for dir in &self.link_dirs {
            command.arg("-L").arg(dir);
        }
    }

    /// The libraries, which follow the files that use them.
    fn libraries(&self, command: &mut Command) {
        for lib in &self.libraries {
            command.arg(format!("-l{lib}"));
        }
    }
}

/// The marker the C backend puts before the prototypes.
const FUNCTIONS: &str = "/* ---- Functions ---- */\n\n";

/// Why the C compiler gave no program.
pub enum Failure {
    /// It could not be started.
    Start(std::io::Error),
    /// It refused the C; its error output.
    Refused(String),
}

/// Compile `code` (already written to `c_path`) into `exe`: `cc -std=c11
/// -O2 -o EXE C_PATH -lm`, in parts when it is large. A refusal is the
/// whole file's, so its messages point into `c_path`.
pub fn compile(
    cc: &str,
    code: &str,
    c_path: &Path,
    exe: &Path,
    foreign: &Foreign,
) -> Result<(), Failure> {
    if let Some(parts) = split(code, workers())
        && let Ok(true) = compile_parts(cc, &parts, exe, foreign)
    {
        return Ok(());
    }
    let mut command = Command::new(cc);
    command.args(["-std=c11", "-O2", "-o"]).arg(exe);
    foreign.folders(&mut command);
    command.arg(c_path);
    foreign.libraries(&mut command);
    let out: Output = command.args(LIBRARIES).output().map_err(Failure::Start)?;
    if out.status.success() {
        Ok(())
    } else {
        Err(Failure::Refused(
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ))
    }
}

/// Write generated C (with the runtime) to `c_path` and compile it into
/// `exe` with `$CC` or `cc`, in parts when it is large; the error output
/// on failure.
pub fn compile_generated(code: &str, c_path: &Path, exe: &Path) -> Result<(), String> {
    std::fs::write(c_path, code).map_err(|e| format!("cannot write {}: {e}", c_path.display()))?;
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    match compile(&cc, code, c_path, exe, &Foreign::default()) {
        Ok(()) => Ok(()),
        Err(Failure::Refused(err)) => Err(err),
        Err(Failure::Start(e)) => Err(format!("cannot run the C compiler `{cc}`: {e}")),
    }
}

fn workers() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().min(16))
}

/// The parts of `code`, each a whole C file, or `None` when it is small
/// or not laid out as the C backend lays it out.
pub fn split(code: &str, workers: usize) -> Option<Vec<String>> {
    let at = code.find(FUNCTIONS)? + FUNCTIONS.len();
    let (head, rest) = code.split_at(at);
    let protos_end = rest.find("\n\n")? + 2;
    let (protos, defs) = rest.split_at(protos_end);
    let units = units(defs)?;
    let lines: usize = units.iter().map(|u| u.lines().count()).sum();
    if lines < SPLIT_LINES || workers < 2 {
        return None;
    }
    let shared: String = protos
        .lines()
        .map(|l| format!("{}\n", l.strip_prefix("static ").unwrap_or(l)))
        .collect();
    let count = workers.min(lines / (SPLIT_LINES / 4)).max(2);
    let share = lines.div_ceil(count);
    let mut parts: Vec<String> = Vec::new();
    let mut body = String::new();
    let mut taken = 0;
    for unit in &units {
        if taken >= share && parts.len() + 1 < count {
            parts.push(std::mem::take(&mut body));
            taken = 0;
        }
        body.push_str(unit);
        taken += unit.lines().count();
    }
    parts.push(body);
    let last = parts.len() - 1;
    Some(
        parts
            .into_iter()
            .enumerate()
            .map(|(i, body)| {
                let main = if i == last {
                    "#define VEREE_PART_MAIN 1\n"
                } else {
                    ""
                };
                format!("#define VEREE_SPLIT 1\n{main}{head}{shared}\n{body}")
            })
            .collect(),
    )
}

/// The definitions of `defs` as units that may go to different parts:
/// each function with linkage made external, and `veree_main` with `main`
/// as one unit (the last). `None` if a line is not where a definition
/// starts or ends.
fn units(defs: &str) -> Option<Vec<String>> {
    let mut units = Vec::new();
    let mut current = String::new();
    let mut in_main = false;
    for line in defs.lines() {
        if current.is_empty() && !in_main {
            if line.is_empty() {
                continue;
            }
            if line.starts_with("static void veree_main(void)") {
                in_main = true;
            } else if let Some(def) = line.strip_prefix("static ") {
                current.push_str(def);
                current.push('\n');
                continue;
            } else {
                return None;
            }
        }
        current.push_str(line);
        current.push('\n');
        if line == "}" && !in_main {
            units.push(std::mem::take(&mut current));
        }
    }
    if in_main {
        units.push(current);
    } else if !current.is_empty() {
        return None;
    }
    Some(units)
}

/// Compile each part to an object at once, then link them; `Ok(false)`
/// when the C compiler refused any.
fn compile_parts(
    cc: &str,
    parts: &[String],
    exe: &Path,
    foreign: &Foreign,
) -> std::io::Result<bool> {
    let dir = temp_dir();
    std::fs::create_dir_all(&dir)?;
    let result = (|| {
        let mut objects: Vec<PathBuf> = Vec::new();
        let mut children = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            let c = dir.join(format!("part{i}.c"));
            let o = dir.join(format!("part{i}.o"));
            std::fs::write(&c, part)?;
            let mut command = Command::new(cc);
            command.args(["-std=c11", "-O2", "-c", "-o"]).arg(&o);
            foreign.folders(&mut command);
            children.push(
                command
                    .arg(&c)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()?,
            );
            objects.push(o);
        }
        let mut all = true;
        for mut child in children {
            all &= child.wait()?.success();
        }
        if !all {
            return Ok(false);
        }
        let mut command = Command::new(cc);
        command.arg("-o").arg(exe).args(&objects);
        foreign.folders(&mut command);
        foreign.libraries(&mut command);
        let linked = command.args(LIBRARIES).output()?;
        Ok(linked.status.success())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn temp_dir() -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("veree-cc-{}-{n}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(functions: usize) -> String {
        let mut c = String::from("/* runtime */\n");
        c.push_str(FUNCTIONS);
        for i in 0..functions {
            c.push_str(&format!("static int f{i}(void);\n"));
        }
        c.push('\n');
        for i in 0..functions {
            c.push_str(&format!("static int f{i}(void) {{\n"));
            for _ in 0..10 {
                c.push_str("    ;\n");
            }
            c.push_str("    return 0;\n}\n\n");
        }
        c.push_str("static void veree_main(void) {\n    f0();\n}\n\nint main(int argc, char **argv) {\n    return 0;\n}\n");
        c
    }

    #[test]
    fn small_programs_stay_whole() {
        assert!(split(&program(10), 8).is_none());
    }

    #[test]
    fn large_programs_split_with_main_last() {
        let parts = split(&program(3000), 4).expect("split");
        assert_eq!(parts.len(), 4);
        for (i, p) in parts.iter().enumerate() {
            assert!(p.starts_with("#define VEREE_SPLIT 1\n"));
            assert!(p.contains("\nint f0(void);\n"), "prototypes are shared");
            assert_eq!(p.contains("VEREE_PART_MAIN"), i == 3);
            assert_eq!(p.contains("int main("), i == 3);
        }
        let defined: usize = parts.iter().map(|p| p.matches(") {\n").count()).sum();
        assert_eq!(defined, 3000 + 2);
    }

    #[test]
    fn unknown_layouts_stay_whole() {
        let odd = program(3000).replace("static int f5(void) {", "int x;\nstatic int f5(void) {");
        assert!(split(&odd, 4).is_none());
    }
}
