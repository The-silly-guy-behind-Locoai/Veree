//! The standard library (crates/veri-std) keeps its own rules: every
//! module is formatted, matches the grammar, checks without a warning,
//! passes its examples and property tests, and proves: completely at
//! `@level proved`, and otherwise with no check that can fail (only
//! undecided ones, such as character boundaries).

use veri_diagnostics::SourceFile;

fn modules() -> Vec<(&'static str, SourceFile)> {
    veri_std::MODULES
        .iter()
        .map(|(path, text)| {
            let file = SourceFile::new(veri_std::file_name(path), text.to_string());
            (*text, file)
        })
        .collect()
}

/// The modules, and the host of WASI modules, which programs cannot use.
fn every_module() -> Vec<(&'static str, SourceFile)> {
    let host = SourceFile::new("std/wasi_host.vr", veri_std::WASI_HOST);
    let mut all = modules();
    all.push((veri_std::WASI_HOST, host));
    all
}

#[test]
fn formatted_and_in_the_grammar() {
    for (text, file) in every_module() {
        let formatted = veri_fmt::format_source(text).expect("parses");
        assert_eq!(formatted, text, "{} is not formatted", file.name);
        assert!(
            veri_grammar::check(text).is_ok(),
            "{} leaves the grammar",
            file.name
        );
    }
}

#[test]
fn checks_and_passes_its_tests() {
    for (_, file) in every_module() {
        let checked = veri_cli::check(&file, false);
        assert_eq!(checked.code, 0, "{}: {}", file.name, checked.stderr);
        assert!(
            checked.stderr.is_empty(),
            "{}: {}",
            file.name,
            checked.stderr
        );
        let tested = veri_cli::test_found(&file);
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
        let proved = veri_cli::prove(&file, false);
        if text.starts_with("@level proved") {
            assert_eq!(proved.code, 0, "{}: {}", file.name, proved.stderr);
        } else {
            assert!(
                !proved.stderr.contains("[V0300]"),
                "{}: {}",
                file.name,
                proved.stderr
            );
        }
    }
}
