//! Which Z3 `veree prove` runs: `$VEREE_Z3`, else the one beside `veree`
//! (where `pip install` puts it), else the one on the PATH, and never one
//! because it is in the current folder. Each `z3` here is a script that
//! writes down its name and answers nothing. And what a solver that failed
//! at a command says does not count.
#![cfg(unix)]

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

const PROGRAM: &str = "\
fn half(x: i64) -> i64:
    ensures result * 2 == x
    ensures result < x
    x / 2

fn main(): print(half(8) / 2)
";

/// Folders for one test: `bin` holds `veree`, `links` a link to it, `path`
/// is the PATH and `here` the current folder.
struct Place {
    root: PathBuf,
}

impl Place {
    fn new(name: &str) -> Place {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("solver")
            .join(name);
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["bin", "links", "path", "here"] {
            std::fs::create_dir_all(root.join(dir)).expect("make a folder");
        }
        std::fs::copy(env!("CARGO_BIN_EXE_veree"), root.join("bin/veree")).expect("copy veree");
        symlink(root.join("bin/veree"), root.join("links/veree")).expect("link veree");
        std::fs::write(root.join("here/half.vr"), PROGRAM).expect("write the program");
        Place { root }
    }

    /// Put a `z3` into the folder `dir`; its path.
    fn z3(&self, dir: &str) -> PathBuf {
        let z3 = self.root.join(dir).join("z3");
        let ran = self.root.join("ran");
        let script = format!("#!/bin/sh\necho {dir} >> '{}'\n", ran.display());
        std::fs::write(&z3, script).expect("write z3");
        std::fs::set_permissions(&z3, PermissionsExt::from_mode(0o755)).expect("chmod z3");
        z3
    }

    /// The folder of the `z3` that `veree prove` ran, or its error.
    fn proved_with(&self, chosen: Option<&Path>) -> String {
        let ran = self.root.join("ran");
        let _ = std::fs::remove_file(&ran);
        let mut c = Command::new(self.root.join("links/veree"));
        c.args(["prove", "half.vr"])
            .current_dir(self.root.join("here"))
            .env("PATH", self.root.join("path"))
            .env("VEREE_PROOF_CACHE", "off")
            .env_remove("VEREE_DRIVER")
            .env_remove("VEREE_Z3");
        if let Some(z3) = chosen {
            c.env("VEREE_Z3", z3);
        }
        let out = c.output().expect("veree runs");
        match std::fs::read_to_string(&ran) {
            Ok(names) => names.lines().next().unwrap_or("").to_string(),
            Err(_) => String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }
}

#[test]
fn the_solver_beside_veree_comes_before_the_path() {
    let place = Place::new("beside");
    place.z3("bin");
    place.z3("path");
    place.z3("here");
    assert_eq!(place.proved_with(None), "bin");
    let chosen = place.z3("links");
    assert_eq!(place.proved_with(Some(&chosen)), "links");
}

#[test]
fn the_current_folder_is_not_searched() {
    let place = Place::new("path");
    place.z3("here");
    let error = place.proved_with(None);
    assert!(error.contains("cannot run the Z3 solver `z3`"), "{error}");
    place.z3("path");
    assert_eq!(place.proved_with(None), "path");
}

/// A `z3` that fails at the first `push`, as Z3 does when that runs into
/// a limit, and says `unsat` to everything from then on, since the negated
/// goal stays asserted. With `once`, only the first one started fails.
fn failing(place: &Place, once: bool) -> PathBuf {
    let z3 = place.z3("path");
    let mark = place.root.join("failed");
    let _ = std::fs::remove_file(&mark);
    let script = format!(
        r#"#!/bin/sh
if [ "$1" = --version ]; then echo "Z3 version {once}"; exit; fi
fails=1
if {once} && [ -e '{mark}' ]; then fails=0; fi
while read -r line; do
  case $line in
    "(push 1)") if [ $fails = 1 ]; then echo '(error "line 9 column 7: push canceled")'; : > '{mark}'; fails=0; fi ;;
    "(check-sat)") echo unsat ;;
    "(echo "*) text=${{line#*\"}}; echo "${{text%\"*}}" ;;
    "(exit)") exit ;;
  esac
done
"#,
        mark = mark.display()
    );
    std::fs::write(&z3, script).expect("write z3");
    z3
}

/// The first line `veree prove` prints with this solver, run twice with
/// one proof cache: nothing wrong may come back from there either.
fn summary(place: &Place, z3: &Path) -> String {
    let run = || {
        let out = Command::new(place.root.join("bin/veree"))
            .args(["prove", "half.vr"])
            .current_dir(place.root.join("here"))
            .env("VEREE_Z3", z3)
            .env("VEREE_PROOF_CACHE", place.root.join("cache"))
            .env_remove("VEREE_DRIVER")
            .output()
            .expect("veree runs");
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.lines().next().unwrap_or("").to_string()
    };
    let first = run();
    let _ = std::fs::remove_file(place.root.join("failed"));
    assert_eq!(run(), first);
    first
}

#[test]
fn a_failed_command_proves_nothing() {
    let place = Place::new("failing");
    assert_eq!(
        summary(&place, &failing(&place, false)),
        "proved 0 of 7 checks"
    );
}

#[test]
fn a_new_solver_takes_over_from_a_failed_one() {
    let place = Place::new("once");
    assert_eq!(
        summary(&place, &failing(&place, true)),
        "proved 6 of 7 checks"
    );
}
