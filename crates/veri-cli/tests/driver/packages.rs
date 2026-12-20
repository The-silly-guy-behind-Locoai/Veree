//! `veri new` and `veri approve` in the driver: the files they write are
//! the files Rust's write, and they say the same.

use super::{driver, repo_root};
use std::path::Path;
use std::process::Command;

/// Run the driver in folder `dir`: standard output, error output and
/// exit code.
fn run_in(dir: &Path, args: &[&str]) -> (String, String, i32) {
    let out = Command::new(driver())
        .args(args)
        .current_dir(dir)
        .output()
        .expect("the driver runs");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

#[test]
fn driver_manages_packages_like_rust() {
    let root = std::env::temp_dir().join(format!("veri-driver-packages-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let golden = repo_root().join("tests/golden/package");
    copy(&golden.join("libs"), &root.join("libs"));
    for side in ["ours", "theirs"] {
        copy(&golden.join("strict"), &root.join(side));
    }
    let ours = root.join("ours");
    // `new`: a package like Rust's, then refusals.
    assert_eq!(
        run_in(&root, &["new", "my_tool"]),
        (
            "created package `my_tool` in my_tool\n".into(),
            String::new(),
            0
        )
    );
    let made = veri_cli::new_package(&root.join("rust_tool"));
    assert_eq!(made.code, 0);
    let main = |dir: &str| std::fs::read_to_string(root.join(dir).join("main.vr")).unwrap();
    assert_eq!(main("my_tool"), main("rust_tool"));
    let toml = std::fs::read_to_string(root.join("my_tool/veri.toml")).unwrap();
    assert_eq!(toml, "[package]\nname = \"my_tool\"\nversion = \"0.1.0\"\n");
    assert_eq!(run_in(&root, &["new", "my_tool"]).2, 1);
    assert_eq!(run_in(&root, &["new", "Bad"]).2, 1);
    // `approve`: the same manifest after each, and the same refusals.
    let theirs = root.join("theirs/veri.toml");
    for (dep, effect) in [
        ("log", "io"),
        ("log", "diverge"),
        ("log", "io"),
        ("nope", "io"),
        ("log", "nope"),
    ] {
        let (out, err, code) = run_in(&ours, &["approve", dep, effect]);
        let rust = veri_cli::approve(&theirs, dep, effect);
        assert_eq!(code, rust.code, "approve {dep} {effect}: {err}");
        if rust.code == 0 {
            assert_eq!(out, format!("veri.toml: `{dep}` may now use `{effect}`\n"));
        } else {
            assert_eq!(err, rust.stderr);
        }
        let read = |p: &Path| std::fs::read_to_string(p).unwrap();
        assert_eq!(read(&ours.join("veri.toml")), read(&theirs));
    }
    // The approved package now checks.
    assert_eq!(run_in(&ours, &["check", "main.vr"]).2, 0);
    let _ = std::fs::remove_dir_all(&root);
}
