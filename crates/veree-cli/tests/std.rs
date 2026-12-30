//! The standard library (crates/veree-std) keeps its own rules: every
//! module is formatted, matches the grammar, checks without a warning,
//! passes its examples and property tests, and proves: completely at
//! `@level proved`, and otherwise with no check that can fail (only
//! undecided ones, such as character boundaries).

use veree_diagnostics::SourceFile;

fn modules() -> Vec<(&'static str, SourceFile)> {
    veree_std::MODULES
        .iter()
        .map(|(path, text)| {
            let file = SourceFile::new(veree_std::file_name(path), text.to_string());
            (*text, file)
        })
        .collect()
}

/// The modules, and the host of WASI modules, which programs cannot use.
fn every_module() -> Vec<(&'static str, SourceFile)> {
    let host = SourceFile::new("std/wasi_host.vr", veree_std::WASI_HOST);
    let mut all = modules();
    all.push((veree_std::WASI_HOST, host));
    all
}

#[test]
fn formatted_and_in_the_grammar() {
    for (text, file) in every_module() {
        let formatted = veree_fmt::format_source(text).expect("parses");
        assert_eq!(formatted, text, "{} is not formatted", file.name);
        assert!(
            veree_grammar::check(text).is_ok(),
            "{} leaves the grammar",
            file.name
        );
    }
}

#[test]
fn checks_and_passes_its_tests() {
    for (_, file) in every_module() {
        let checked = veree_cli::check(&file, false);
        assert_eq!(checked.code, 0, "{}: {}", file.name, checked.stderr);
        assert!(
            checked.stderr.is_empty(),
            "{}: {}",
            file.name,
            checked.stderr
        );
        let tested = veree_cli::test_found(&file);
        assert_eq!(tested.code, 0, "{}: {}", file.name, tested.stdout);
    }
}

#[test]
fn proves() {
    if std::process::Command::new("z3")
        .arg("-version")
        .output()
        .is_err()
    {
        eprintln!("skipping: z3 is not installed");
        return;
    }
    for (text, file) in modules() {
        assert!(text.starts_with("@level proved"), "{}", file.name);
        let proved = veree_cli::prove(&file, false);
        assert_eq!(proved.code, 0, "{}: {}", file.name, proved.stderr);
    }
}

/// The prover sees a generic function only where it is used, and nothing
/// in `std.collections` uses all of it, so a program here does.
const COLLECTIONS: &str = r#"use std.collections

fn main():
    var m: collections.Map[i64, i64] = collections.Map.new()
    m.set(1, 2)
    m.remove(1)
    print(
        "{m.len()} {m.has(1)} {m.get(1) is Some} {m.get_or(1, 0)} {m.keys().len}",
    )
    var s: collections.Set[Str] = collections.Set.new()
    s.add("a")
    s.remove("a")
    print("{s.len()} {s.has("a")} {s.items().len}")
    print(collections.filled("x", 2).len)
"#;

/// What is not proved: that a search finds a key just added, and none just
/// removed. Programs check these when they run (decision 367). A promise
/// that is proved one day leaves this list.
const CHECKED_ONLY: [&str; 4] = ["Map.set[", "Map.remove[", "Set.add[", "Set.remove["];

#[test]
fn proves_what_programs_use_of_collections() {
    if std::process::Command::new("z3")
        .arg("-version")
        .output()
        .is_err()
    {
        eprintln!("skipping: z3 is not installed");
        return;
    }
    let file = SourceFile::new("uses.vr", COLLECTIONS);
    let proved = veree_cli::prove(&file, false);
    let open: Vec<&str> = proved
        .stderr
        .lines()
        .filter(|l| l.starts_with("[V03"))
        .collect();
    assert_eq!(open.len(), CHECKED_ONLY.len(), "{}", proved.stderr);
    for name in CHECKED_ONLY {
        assert!(
            open.iter()
                .any(|l| l.contains(&format!("std.collections.{name}")) && l.contains("`ensures`")),
            "{name}: {}",
            proved.stderr
        );
    }
}
