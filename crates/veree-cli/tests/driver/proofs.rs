//! `veree prove` in the driver: the prover in Veree (selfhost/prove) gives
//! Rust's summary and leaves the same goals unproved (skipped without
//! `z3`). On tests/golden/prove `--json` must match exactly, messages,
//! counterexamples and replayed calls included; elsewhere a
//! goal the solver finds hard may be V0300 in one and V0301 in the
//! other, since Rust asks one Z3 session and the driver starts Z3 for
//! each question.

use super::{driver, load, repo_root, run_all, work};
use std::path::Path;
use std::path::PathBuf;

/// The unproved goals of `veree prove`, as `FILE:LINE:COLUMN: CODE` with
/// the file's name only.
fn rust_goals(path: &std::path::Path) -> (String, Vec<String>, String) {
    let file = load(path);
    let summary = veree_cli::prove(&file, false).stdout;
    let json = veree_cli::prove(&file, true).stdout;
    let mut goals = Vec::new();
    if let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(&json) {
        for d in items {
            let at = d["at"].as_str().unwrap_or("");
            let name = at.rsplit('/').next().unwrap_or(at);
            goals.push(format!("{name}: {}", d["code"].as_str().unwrap_or("")));
        }
    }
    (summary, goals, json)
}

/// The goals of the driver's drawn reports, as `FILE:LINE:COLUMN: CODE`
/// with the file's name only: the code from each header, the place from
/// the line under it.
fn our_goals(err: &str) -> Vec<String> {
    let mut goals = Vec::new();
    let mut code = "";
    for line in err.lines() {
        if let Some(rest) = line.strip_prefix('[') {
            code = rest.split(']').next().unwrap_or("");
        } else if let Some((_, at)) = line.split_once("╭─[ ") {
            let at = at.trim_end_matches(" ]");
            let name = at.rsplit('/').next().unwrap_or(at);
            goals.push(format!("{name}: {code}"));
        }
    }
    goals
}

fn any_code(goals: &[String]) -> Vec<String> {
    let mut out: Vec<String> = goals
        .iter()
        .map(|g| g.replace("V0300", "V030x").replace("V0301", "V030x"))
        .collect();
    out.sort();
    out
}

#[test]
fn driver_proves_like_rust() {
    if std::process::Command::new("z3")
        .arg("-version")
        .output()
        .is_err()
    {
        return;
    }
    let exe = driver();
    let mut wrong = Vec::new();
    let mut compared = 0;
    for folder in ["tests/golden/prove", "tests/golden/run", "examples"] {
        let mut paths: Vec<PathBuf> = std::fs::read_dir(repo_root().join(folder))
            .expect("folder is readable")
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "vr"))
            .collect();
        paths.sort();
        for path in paths {
            let (summary, theirs, json) = rust_goals(&path);
            if summary.is_empty() {
                continue;
            }
            compared += 1;
            let (out, err, _) = run_all(exe, &["prove", path.to_str().unwrap()]);
            let ours = our_goals(&err);
            let same = if folder == "tests/golden/prove" {
                let p = path.to_str().unwrap();
                let (ours_json, _, _) = run_all(exe, &["prove", "--json", p]);
                let text = veree_cli::prove(&load(&path), false).stderr;
                ours == theirs && ours_json == json && err == text
            } else {
                any_code(&ours) == any_code(&theirs)
            };
            if out != summary || !same {
                wrong.push(format!(
                    "{}: {out:?} {ours:?}; Rust: {summary:?} {theirs:?}",
                    path.display()
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared >= 150, "only {compared} programs compared");
}

/// `veree prove --save FILE` in the driver writes the same files to
/// tests/found/NAME/ as Rust, and saves nothing on a second run.
#[test]
fn driver_saves_found_calls_like_rust() {
    if std::process::Command::new("z3")
        .arg("-version")
        .output()
        .is_err()
    {
        return;
    }
    let exe = driver();
    for name in [
        "fail_bounds",
        "fail_borrow",
        "fail_invariant",
        "fail_secret",
    ] {
        let source = repo_root().join(format!("tests/golden/prove/{name}.vr"));
        let mut results = Vec::new();
        for who in ["rust", "ours"] {
            let dir = work("found").join(who).join(name);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("can make the folder");
            let path = dir.join(format!("{name}.vr"));
            std::fs::copy(&source, &path).expect("can copy");
            let mut outs = Vec::new();
            for _ in 0..2 {
                let out = if who == "rust" {
                    veree_cli::prove_saving(&load(&path), false, true).stdout
                } else {
                    run_all(exe, &["prove", "--save", path.to_str().unwrap()]).0
                };
                outs.push(out.replace(dir.to_str().unwrap(), "DIR"));
            }
            results.push((outs, files(&dir)));
        }
        assert!(
            results[0].0[0].contains("saved"),
            "{name}: {:?}",
            results[0]
        );
        assert_eq!(results[0], results[1], "{name}");
    }
}

/// `veree diff OLD NEW` in the driver (selfhost/diff with the prover in
/// Veree) gives Rust's report, counterexamples included, on every pair in
/// tests/golden/diff.
#[test]
fn driver_diffs_like_rust() {
    if std::process::Command::new("z3")
        .arg("-version")
        .output()
        .is_err()
    {
        return;
    }
    let exe = driver();
    let folder = repo_root().join("tests/golden/diff");
    let mut news: Vec<PathBuf> = std::fs::read_dir(&folder)
        .expect("folder is readable")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.to_string_lossy().ends_with(".new.vr"))
        .collect();
    news.sort();
    assert!(!news.is_empty());
    for new in news {
        let old = PathBuf::from(new.to_string_lossy().replace(".new.vr", ".old.vr"));
        let theirs = veree_cli::diff(&load(&old), &load(&new));
        let (out, _, code) = run_all(exe, &["diff", old.to_str().unwrap(), new.to_str().unwrap()]);
        assert_eq!(
            (out.as_str(), code),
            (theirs.stdout.as_str(), theirs.code),
            "{}",
            new.display()
        );
    }
}

/// `veree publish FOLDER` in the driver gives Rust's output and exit code
/// on each package in tests/golden/publish, and leaves the same files:
/// the manifest and the recorded release.
#[test]
fn driver_publishes_like_rust() {
    if std::process::Command::new("z3")
        .arg("-version")
        .output()
        .is_err()
    {
        return;
    }
    let exe = driver();
    let cases = repo_root().join("tests/golden/publish");
    let mut names: Vec<String> = std::fs::read_dir(&cases)
        .expect("folder is readable")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert!(names.len() >= 5);
    for name in names {
        let mut results = Vec::new();
        for who in ["rust", "ours"] {
            let dir = work("publish").join(who).join(&name);
            let _ = std::fs::remove_dir_all(&dir);
            copy(&cases.join(&name).join("now"), &dir);
            let release = cases.join(&name).join("release");
            if release.exists() {
                copy(&release, &dir.join(".veree/release"));
            }
            let (out, code) = if who == "rust" {
                let o = veree_cli::publish(&dir);
                (o.stdout, o.code)
            } else {
                let (out, _, code) = run_all(exe, &["publish", dir.to_str().unwrap()]);
                (out, code)
            };
            results.push((out, code, files(&dir)));
        }
        assert_eq!(results[0], results[1], "{name}");
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("can make the folder");
    for e in std::fs::read_dir(from).expect("readable").flatten() {
        let target = to.join(e.file_name());
        if e.path().is_dir() {
            copy(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), target).expect("can copy");
        }
    }
}

/// Every file below `dir`, relative, with its text.
fn files(dir: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).expect("readable").flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let rel = p.strip_prefix(dir).unwrap().to_string_lossy().into_owned();
                out.push((rel, std::fs::read_to_string(&p).unwrap_or_default()));
            }
        }
    }
    out.sort();
    out
}

/// `veree check --strength FILE` in the driver (prove/strength.vr) tries
/// the same changes as Rust, finds the same survivors and gives the same
/// summary, on tests/golden/strength and every example with an `ensures`.
#[test]
fn driver_checks_strength_like_rust() {
    if std::process::Command::new("z3")
        .arg("-version")
        .output()
        .is_err()
    {
        return;
    }
    let exe = driver();
    let mut paths = Vec::new();
    for folder in ["tests/golden/strength", "examples"] {
        for e in std::fs::read_dir(repo_root().join(folder))
            .expect("readable")
            .flatten()
        {
            let p = e.path();
            let text = std::fs::read_to_string(&p).unwrap_or_default();
            if p.extension().is_some_and(|x| x == "vr") && text.contains("ensures") {
                paths.push(p);
            }
        }
    }
    paths.sort();
    assert!(paths.len() >= 15, "only {} files", paths.len());
    let mut wrong = Vec::new();
    for path in paths {
        let file = load(&path);
        let rust = veree_cli::strength(&file, false);
        let json = veree_cli::strength(&file, true).stdout;
        let mut theirs = Vec::new();
        if let Ok(serde_json::Value::Array(items)) =
            serde_json::from_str::<serde_json::Value>(&json)
        {
            for d in items {
                let at = d["at"].as_str().unwrap_or("");
                let name = at.rsplit('/').next().unwrap_or(at);
                theirs.push(format!("{name}: {}", d["code"].as_str().unwrap_or("")));
            }
        }
        let (out, err, code) = run_all(exe, &["check", "--strength", path.to_str().unwrap()]);
        let ours = our_goals(&err);
        if out != rust.stdout || code != rust.code || ours != theirs || err != rust.stderr {
            wrong.push(format!(
                "{}: {out:?} {ours:?} {code}; Rust: {:?} {theirs:?} {}",
                path.display(),
                rust.stdout,
                rust.code
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// `veree build --proved` in the driver leaves out as many checks as Rust
/// says it does (`built NAME (left out N of M runtime checks, proved)`),
/// on every target, and the program still runs like the interpreter;
/// code at `@level proved` with a check not proved does not build. C
/// takes every example, the other targets a few. Programs with macros
/// are left out: their copies share spans, so the driver counts them as
/// one check where Rust counts each copy.
#[test]
fn driver_builds_proved_like_rust() {
    if std::process::Command::new("z3")
        .arg("-version")
        .output()
        .is_err()
    {
        return;
    }
    let node = std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_ok();
    let native =
        cfg!(target_arch = "aarch64") && cfg!(any(target_os = "macos", target_os = "linux"));
    let few = ["isqrt.vr", "max_of.vr", "clamp.vr", "fib.vr", "user_id.vr"];
    let mut wrong = Vec::new();
    let mut built = 0;
    for (target, runner) in [
        ("c", ""),
        ("js", "mjs"),
        ("wasm", "wasm.mjs"),
        ("native", ""),
    ] {
        if (runner.ends_with("mjs") && !node) || (target == "native" && !native) {
            continue;
        }
        for folder in ["examples", "tests/golden/build"] {
            let all = target == "c" || folder == "tests/golden/build";
            built += proved_builds(
                target,
                runner,
                folder,
                &|n| all || few.contains(&n),
                &mut wrong,
            );
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(built >= 40, "only {built} programs built");
}

/// Build the programs of `folder` that `pick` names with `--proved` for
/// `target`, in Rust and in the driver; compare what each says and run
/// the driver's. How many were built.
fn proved_builds(
    target: &str,
    runner: &str,
    folder: &str,
    pick: &dyn Fn(&str) -> bool,
    wrong: &mut Vec<String>,
) -> usize {
    let exe = driver();
    let mut copies = Vec::new();
    for who in ["rust", "ours"] {
        let dir = work("proved").join(target).join(who).join(folder);
        let _ = std::fs::remove_dir_all(&dir);
        super::copy_tree(&repo_root().join(folder), &dir);
        copies.push(dir);
    }
    let mut names: Vec<String> = std::fs::read_dir(&copies[0])
        .expect("folder is readable")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".vr") && pick(n))
        .collect();
    names.sort();
    let mut built = 0;
    for name in names {
        let theirs_path = copies[0].join(&name);
        let file = load(&theirs_path);
        if file.text.contains("macro ") {
            continue;
        }
        let ours_path = copies[1].join(&name);
        let at = theirs_path.to_str().unwrap();
        let theirs = match target {
            "js" => veree_cli::build_js(at, &file, true),
            "wasm" => veree_cli::build_wasm(at, &file, true),
            "native" => {
                veree_cli::build_native(at, &file, true, veree_codegen_native::Arch::host())
            }
            _ => veree_cli::build_c(at, &file, true, None, false, veree_cli::Foreign::default()),
        };
        let args = [
            "build",
            "--target",
            target,
            "--proved",
            ours_path.to_str().unwrap(),
        ];
        let (out, err, code) = run_all(exe, &args);
        let theirs_out = theirs.stdout.replace(copies[0].to_str().unwrap(), "DIR");
        let ours_out = out.replace(copies[1].to_str().unwrap(), "DIR");
        if code != theirs.code || ours_out != theirs_out || (code != 0 && err != theirs.stderr) {
            wrong.push(format!(
                "{target} {name}: {ours_out:?} (code {code}); Rust: {theirs_out:?}"
            ));
            continue;
        }
        if code != 0 {
            continue;
        }
        built += 1;
        let input = std::fs::read(ours_path.with_extension("in")).unwrap_or_default();
        let module = ours_path.with_extension(runner);
        let ours = if runner.is_empty() {
            super::run_built(&module, &input)
        } else {
            super::run_with(Path::new("node"), &[module.to_str().unwrap()], &input)
        };
        // The interpreter cannot call C: such a program runs like Rust's.
        let expected = if file.text.contains("\nextern \"") {
            super::run_built(&theirs_path.with_extension(""), &input)
        } else {
            let run = veree_cli::run_input(&file, &input);
            (run.stdout, run.stderr, run.code)
        };
        if ours != expected {
            wrong.push(format!("{target} {name}: runs differently: {ours:?}"));
        }
    }
    built
}
