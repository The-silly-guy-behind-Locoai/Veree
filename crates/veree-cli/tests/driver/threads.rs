//! `veree build --target c --threads` in the driver: programs with tasks
//! print what the Rust compiler's threaded build of them prints, on one
//! thread and on many. Where `veree check --explore` finds that the result
//! depends on the order of the tasks, only the order of the lines may
//! differ.

use super::{copy_tree, driver, load, repo_root, run, work};
use std::path::{Path, PathBuf};

#[test]
fn driver_runs_tasks_on_threads() {
    let dir = work("threads");
    let mut paths: Vec<PathBuf> = Vec::new();
    for folder in ["tests/golden/run", "tests/golden/threads", "examples"] {
        let copy = dir.join(folder);
        copy_tree(&repo_root().join(folder), &copy);
        paths.extend(
            std::fs::read_dir(&copy)
                .expect("folder is readable")
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "vr"))
                .filter(|p| std::fs::read_to_string(p).is_ok_and(|s| s.contains("spawn:"))),
        );
    }
    driver();
    let wrong: Vec<String> = std::thread::scope(|s| {
        let checks: Vec<_> = paths
            .chunks(paths.len().div_ceil(4))
            .map(|some| s.spawn(|| some.iter().filter_map(|p| differs(p)).collect::<Vec<_>>()))
            .collect();
        checks
            .into_iter()
            .flat_map(|c| c.join().expect("a worker finishes"))
            .collect()
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(
        paths.len() >= 12,
        "only {} programs have tasks",
        paths.len()
    );
}

/// How the driver's threaded build of `path` runs unlike Rust's, if it
/// does.
fn differs(path: &Path) -> Option<String> {
    let args = [
        "build",
        "--target",
        "c",
        "--threads",
        path.to_str().unwrap(),
    ];
    let said = run(driver(), &args);
    if !said.starts_with("built ") {
        return Some(format!("{}: {said}", path.display()));
    }
    let ours = path.with_extension("");
    let theirs = path.with_extension("rust");
    let c = path.with_extension("rust.c");
    if veree_cli::compile_c_with(&load(path), &c, &theirs, false, None, true).is_err() {
        return Some(format!("{}: Rust does not build it", path.display()));
    }
    // The programs of tests/golden/threads print the same on every run.
    let golden = path.parent().is_some_and(|d| d.ends_with("golden/threads"));
    let any_order = !golden && veree_cli::explore(&load(path), veree_cli::DEFAULT_LIMITS).code != 0;
    ["1", "4", "64"].into_iter().find_map(|max| {
        let (mut a, mut b) = (ran(&ours, max), ran(&theirs, max));
        if any_order {
            a.1 = sorted(&a.1);
            b.1 = sorted(&b.1);
        }
        (a != b).then(|| format!("{} with {max} threads: {a:?}, not {b:?}", path.display()))
    })
}

fn ran(exe: &Path, max: &str) -> (Option<i32>, String, String) {
    let out = std::process::Command::new(exe)
        .env("VEREE_THREADS_MAX", max)
        .env("VEREE_SEED", "1")
        .env("VEREE_CLOCK", "5")
        .output()
        .expect("the program runs");
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (out.status.code(), text(&out.stdout), text(&out.stderr))
}

fn sorted(text: &str) -> String {
    let mut lines: Vec<&str> = text.lines().collect();
    lines.sort_unstable();
    lines.join("\n")
}

/// `veree run` in Veree, without `VEREE_SEED`: another secret for tables in
/// each run (tests/table_key.rs has the programs that are built).
#[test]
fn driver_draws_a_secret() {
    let path = work("secret").join("key_probe.vr");
    let source = "module std.key_probe\n\nfn main(): print(table_key())\n";
    std::fs::write(&path, source).expect("written");
    let key = |seed: Option<&str>| {
        let mut cmd = std::process::Command::new(driver());
        cmd.arg("run").arg(&path).env_remove("VEREE_SEED");
        if let Some(seed) = seed {
            cmd.env("VEREE_SEED", seed);
        }
        let out = cmd.output().expect("the driver runs");
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        text.parse::<i64>().expect("a number")
    };
    let (a, b) = (key(None), key(None));
    assert_ne!(a, b);
    assert!((0..1 << 62).contains(&a) && (0..1 << 62).contains(&b));
    assert_eq!(key(Some("5")), 1_234_567_890_123_456_789);
}
