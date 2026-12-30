//! Golden tests: every `.vr` file under tests/golden/ has a snapshot of the
//! output of the command its folder names. Review changes with
//! `cargo insta review`.

use veree_cli::Outcome;
use veree_diagnostics::SourceFile;

fn load(path: &std::path::Path) -> SourceFile {
    let text = std::fs::read_to_string(path).expect("golden file is readable");
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    SourceFile::new(name, text).at(path)
}

fn show(o: &Outcome) -> String {
    let mut s = String::new();
    if !o.stdout.is_empty() {
        s.push_str(&o.stdout);
    }
    if !o.stderr.is_empty() {
        s.push_str("--- stderr ---\n");
        s.push_str(&o.stderr);
    }
    if o.code != 0 {
        s.push_str(&format!("--- exit code {} ---\n", o.code));
    }
    s
}

#[test]
fn tokens() {
    insta::glob!("../../../tests/golden", "tokens/*.vr", |path| {
        insta::assert_snapshot!(show(&veree_cli::tokens(&load(path))));
    });
}

/// Syntax tests: the AST (or the syntax error) and the formatted output.
#[test]
fn syntax() {
    insta::glob!("../../../tests/golden", "syntax/*.vr", |path| {
        let file = load(path);
        let mut out = show(&veree_cli::ast(&file));
        if let Ok(formatted) = veree_cli::fmt(&file) {
            out.push_str("--- fmt ---\n");
            out.push_str(&formatted);
        }
        insta::assert_snapshot!(out);
    });
}

/// Every `.vr` file under `dir`, recursively, in a stable order.
fn vr_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(vr_files(&path));
        } else if path.extension().is_some_and(|e| e == "vr") {
            out.push(path);
        }
    }
    out.sort();
    out
}

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Formatting any file twice gives the same result as formatting it once.
#[test]
fn fmt_is_idempotent() {
    let root = repo_root();
    let mut files = vr_files(&root.join("tests/golden"));
    files.extend(vr_files(&root.join("examples")));
    for path in files {
        let file = load(&path);
        let Ok(once) = veree_cli::fmt(&file) else {
            continue;
        };
        let twice =
            veree_cli::fmt(&SourceFile::new("again.vr", once.clone())).unwrap_or_else(|o| {
                panic!(
                    "{}: formatted output does not parse:\n{}",
                    path.display(),
                    o.stderr
                )
            });
        assert_eq!(once, twice, "{}: formatting twice differs", path.display());
    }
}

/// Every example is already in canonical form.
#[test]
fn examples_are_formatted() {
    for path in vr_files(&repo_root().join("examples")) {
        let file = load(&path);
        let formatted =
            veree_cli::fmt(&file).unwrap_or_else(|o| panic!("{}:\n{}", path.display(), o.stderr));
        assert_eq!(
            formatted,
            file.text,
            "{} is not formatted; run `veree fmt`",
            path.display()
        );
    }
}

/// Checker tests: the diagnostics of `veree check` (empty when the file is
/// correct).
#[test]
fn check() {
    insta::glob!("../../../tests/golden", "check/*.vr", |path| {
        insta::assert_snapshot!(show(&veree_cli::check(&load(path), false)));
    });
}

/// The same diagnostics as JSON, for one file with several errors.
#[test]
fn check_json() {
    let path = repo_root().join("tests/golden/check/err_struct_fields.vr");
    insta::assert_snapshot!(show(&veree_cli::check(&load(&path), true)));
}

/// Warnings as JSON: they carry `"severity": "warning"`, and the check
/// succeeds.
#[test]
fn check_json_warning() {
    let path = repo_root().join("tests/golden/check/slop_sketch.vr");
    insta::assert_snapshot!(show(&veree_cli::check(&load(&path), true)));
}

/// Run tests: the output and exit code of `veree run`, including runtime
/// traps.
#[test]
fn run() {
    insta::glob!("../../../tests/golden", "run/*.vr", |path| {
        insta::assert_snapshot!(show(&veree_cli::run_input(&load(path), &input_of(path))));
    });
}

/// The input of a program: `NAME.in` next to it, if there is one.
fn input_of(path: &std::path::Path) -> Vec<u8> {
    std::fs::read(path.with_extension("in")).unwrap_or_default()
}

/// The output of every example under `veree run`.
#[test]
fn examples() {
    insta::glob!("../../../examples", "*.vr", |path| {
        insta::assert_snapshot!(show(&veree_cli::run_input(&load(path), &input_of(path))));
    });
}

/// Whether the Z3 solver can be run; the proof tests are skipped (with a
/// message) when it cannot.
fn have_z3() -> bool {
    let z3 = std::env::var("VEREE_Z3").unwrap_or_else(|_| "z3".into());
    let ok = std::process::Command::new(z3)
        .arg("-version")
        .output()
        .is_ok();
    if !ok {
        eprintln!("skipping proof tests: z3 is not installed (brew install z3)");
    }
    ok
}

/// Proof tests: what `veree prove` proves, and the counterexamples of what
/// it cannot. Each failing program has exactly one counterexample.
#[test]
fn prove() {
    if !have_z3() {
        return;
    }
    insta::glob!("../../../tests/golden", "prove/*.vr", |path| {
        insta::assert_snapshot!(show(&veree_cli::prove(&load(path), false)));
    });
}

/// The same report as JSON.
#[test]
fn prove_json() {
    if !have_z3() {
        return;
    }
    let path = repo_root().join("tests/golden/prove/fail_bounds.vr");
    insta::assert_snapshot!(show(&veree_cli::prove(&load(&path), true)));
}

/// The exit code of a failed runtime check.
const TRAP: i32 = 101;

/// Soundness: a program whose every check is proved never traps, and every
/// program that traps has a check that is not proved. (Except in an
/// `unsafe:` block, whose code is trusted: `veree trust` lists it.)
#[test]
fn proved_programs_do_not_trap() {
    if !have_z3() {
        return;
    }
    let root = repo_root();
    // Programs only: the files in subfolders are modules they use.
    let top = |dir: std::path::PathBuf| {
        vr_files(&dir)
            .into_iter()
            .filter(move |p| p.parent() == Some(dir.as_path()))
            .collect::<Vec<_>>()
    };
    let mut files = top(root.join("tests/golden/run"));
    files.extend(top(root.join("examples")));
    for path in files {
        let file = load(&path);
        if file.text.contains("unsafe:") {
            continue;
        }
        let proved = veree_cli::prove(&file, false).code == 0;
        // Not `exit(3)`, which a program may do on purpose.
        let traps = veree_cli::run_input(&file, &input_of(&path)).code == TRAP;
        assert!(
            !(proved && traps),
            "{} is proved but traps at runtime",
            path.display()
        );
    }
}

/// `veree build` on programs at `@level proved`: it proves them, fails if a
/// check there is not proved, and says how many checks it left out.
#[test]
fn build() {
    if !have_z3() {
        return;
    }
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("build");
    std::fs::create_dir_all(&work).expect("make a work directory");
    insta::glob!("../../../tests/golden", "build/*.vr", |path| {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("prog");
        let c = work.join(format!("{stem}.c"));
        let exe = work.join(stem);
        let program = load(path);
        // A program with views is a page.
        if program.text.contains("\nview App") {
            let built = veree_cli::compile_web(&program, &work.join(format!("{stem}.html")));
            insta::assert_snapshot!(
                built.map_or_else(|o| show(&o), |()| "built the page\n".into())
            );
            return;
        }
        let shown = match veree_cli::compile_c(&program, &c, &exe, false) {
            Ok(Some((left_out, total))) => {
                format!("built, left out {left_out} of {total} runtime checks\n")
            }
            Ok(None) => "built, nothing proved\n".to_string(),
            Err(o) => show(&o),
        };
        insta::assert_snapshot!(shown);
    });
}

/// `veree build --target c --depth 20000`: calls may nest 20000 deep, and
/// the trap comes after that many.
#[test]
fn depth() {
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("depth");
    std::fs::create_dir_all(&work).expect("make a work directory");
    insta::glob!("../../../tests/golden", "depth/*.vr", |path| {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("prog");
        let c = work.join(format!("{stem}.c"));
        let exe = work.join(stem);
        if let Err(o) = veree_cli::compile_c_deep(&load(path), &c, &exe, false, Some(20000)) {
            panic!("{} does not build:\n{}", path.display(), o.stderr);
        }
        let out = std::process::Command::new(&exe)
            .output()
            .expect("the program runs");
        insta::assert_snapshot!(format!(
            "exit code {}\n--- stdout\n{}--- stderr\n{}",
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    });
}

/// `veree build --target wasm`, then the module under Node.js (skipped
/// when `node` is not installed).
/// `veree prove --save` keeps a confirmed failing call in tests/found/, and
/// `veree test` fails on it until the program is fixed.
#[test]
fn found_tests_round_trip() {
    if !have_z3() {
        return;
    }
    let work = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("found");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let path = work.join("next.vr");
    let buggy = "fn next(x: i32) -> i32:\n    requires x >= 2147483640\n    x + 1\n\nfn main(): print(next(2147483640))\n";
    std::fs::write(&path, buggy).unwrap();
    let file = load(&path);
    let proved = veree_cli::prove_saving(&file, false, true);
    assert!(proved.stdout.contains("saved "), "{}", proved.stdout);
    let saved = std::fs::read_to_string(work.join("tests/found/next/next-1.found")).unwrap();
    assert!(saved.ends_with("next(2147483647)\n"), "{saved}");
    // Saving again adds nothing.
    let again = veree_cli::prove_saving(&file, false, true);
    assert!(!again.stdout.contains("saved "), "{}", again.stdout);
    let failing = veree_cli::test_found(&file);
    assert_eq!(failing.code, 1, "{}", failing.stdout);
    assert!(
        failing.stdout.contains("FAILED: integer overflow"),
        "{}",
        failing.stdout
    );
    // After the fix, the saved call passes.
    let fixed = "fn next(x: i32) -> i32:\n    if x == 2147483647: x\n    else: x + 1\n\nfn main(): print(next(2147483640))\n";
    std::fs::write(&path, fixed).unwrap();
    let passing = veree_cli::test_found(&load(&path));
    assert_eq!(passing.code, 0, "{}", passing.stdout);
    assert_eq!(
        passing.stdout,
        "next-1.found: `next(2147483647)` ok\n1 passed, 0 failed\n"
    );
}

/// `veree explain`: every contract in plain English.
#[test]
fn explain() {
    insta::glob!("../../../tests/golden", "explain/*.vr", |path| {
        insta::assert_snapshot!(show(&veree_cli::explain(&load(path))));
    });
}

/// `veree trust`: each `unsafe:` block and what it is trusted to give.
#[test]
fn trust() {
    insta::glob!("../../../tests/golden", "trust/*.vr", |path| {
        insta::assert_snapshot!(show(&veree_cli::trust(&load(path), false)));
    });
}

/// `veree context`: the whole file, then each symbol named on a
/// `# context: SYMBOL` line.
#[test]
fn context() {
    insta::glob!("../../../tests/golden", "context/*.vr", |path| {
        let file = load(path);
        let mut out = show(&veree_cli::context(&file, None));
        for line in file.text.lines() {
            if let Some(symbol) = line.strip_prefix("# context: ") {
                out.push_str(&format!("=== context {symbol} ===\n"));
                out.push_str(&show(&veree_cli::context(&file, Some(symbol))));
            }
        }
        insta::assert_snapshot!(out);
    });
}

/// `veree names`: each place named on a `# names: LINE:COLUMN` line.
#[test]
fn names() {
    insta::glob!("../../../tests/golden", "names/*.vr", |path| {
        let file = load(path);
        let mut out = String::new();
        for line in file.text.lines() {
            if let Some(place) = line.strip_prefix("# names: ") {
                out.push_str(&format!("=== names {place} ===\n"));
                out.push_str(&show(&veree_cli::names(&file, Some(place), false)));
            }
        }
        out.push_str("=== json ===\n");
        let first = file.text.lines().find_map(|l| l.strip_prefix("# names: "));
        out.push_str(&show(&veree_cli::names(&file, first, true)));
        insta::assert_snapshot!(out);
    });
}

/// `veree diff`: each `NAME.new.vr` against its `NAME.old.vr` (needs Z3).
#[test]
fn diff() {
    if !have_z3() {
        return;
    }
    insta::glob!("../../../tests/golden", "diff/*.new.vr", |path| {
        let old = path.to_string_lossy().replace(".new.vr", ".old.vr");
        let out = veree_cli::diff(&load(std::path::Path::new(&old)), &load(path));
        insta::assert_snapshot!(show(&out));
    });
}

/// `veree grammar`: the GBNF and the JSON schema themselves (so every
/// change to them is reviewed), and `veree grammar --check` on each file
/// in tests/golden/grammar.
#[test]
fn grammar() {
    insta::assert_snapshot!("gbnf", veree_grammar::gbnf());
    insta::assert_snapshot!("json_schema", veree_grammar::json_schema());
    insta::glob!("../../../tests/golden", "grammar/*.vr", |path| {
        insta::assert_snapshot!(show(&veree_cli::grammar_check(&load(path))));
    });
}

/// `veree check --strength`: changes to proved code that every proof still
/// accepts, minus those listed in the file's `.strength` review file.
#[test]
fn strength() {
    if !have_z3() {
        return;
    }
    insta::glob!("../../../tests/golden", "strength/*.vr", |path| {
        insta::assert_snapshot!(show(&veree_cli::strength(&load(path), false)));
    });
}
