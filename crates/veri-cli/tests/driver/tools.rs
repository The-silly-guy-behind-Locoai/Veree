//! The driver's tools beside the compiler stages: `ast`, `expand`,
//! `trust`, `explain`, `context`, `grammar`, `check --explore`, the
//! JSON trees of `ast --json` and `fmt --from-json`, and `check --json`.

use super::{driver, load, programs, repo_root, run_all, work};

/// `veri ast` and `veri ast --spans` print Rust's trees for every file
/// that parses.
#[test]
fn driver_prints_trees_like_rust() {
    let exe = driver();
    let mut compared = 0;
    let mut wrong = Vec::new();
    for path in programs() {
        let text = load(&path).text;
        let Ok(ast) = veri_parser::parse(&text) else {
            continue;
        };
        compared += 1;
        let at = path.to_str().unwrap();
        for (args, theirs) in [
            (vec!["ast", at], veri_ast::dump_ast(&ast)),
            (vec!["ast", "--spans", at], veri_ast::dump_ast_spans(&ast)),
        ] {
            let (out, err, _) = run_all(exe, &args);
            if out != theirs {
                wrong.push(format!("{}: {args:?}: {err}", path.display()));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared >= 400, "only {compared} files compared");
}

/// `veri ast --json` prints Rust's JSON for every canonical file, and
/// `veri fmt --from-json` reads Rust's JSON back into the file; the trees
/// of tests/golden/json give Rust's results (diagnostics on one line).
#[test]
fn driver_writes_json_trees_like_rust() {
    let exe = driver();
    let dir = work("json");
    let tree = dir.join("tree.json");
    let printed = dir.join("tree.vr");
    let mut compared = 0;
    let mut wrong = Vec::new();
    for path in programs() {
        let file = load(&path);
        if veri_fmt::format_source(&file.text).ok().as_ref() != Some(&file.text) {
            continue;
        }
        compared += 1;
        let theirs = veri_cli::ast_json(&file).stdout;
        let (out, err, _) = run_all(exe, &["ast", "--json", path.to_str().unwrap()]);
        if out != theirs {
            wrong.push(format!("{}: ast --json: {err}", path.display()));
        }
        std::fs::write(&tree, &theirs).unwrap();
        let _ = std::fs::remove_file(&printed);
        let (_, err, code) = run_all(exe, &["fmt", "--from-json", tree.to_str().unwrap()]);
        if code != 0 || std::fs::read_to_string(&printed).ok().as_ref() != Some(&file.text) {
            wrong.push(format!("{}: fmt --from-json: {err}", path.display()));
        }
    }
    let golden = repo_root().join("tests/golden/json");
    for name in ["hello", "err_bad_name", "err_not_tree"] {
        let given = golden.join(format!("{name}.json"));
        std::fs::copy(&given, &tree).unwrap();
        let file = load(&tree);
        let (out, err, code) = run_all(exe, &["fmt", "--from-json", tree.to_str().unwrap()]);
        let same = match veri_cli::from_json(&file) {
            Ok(text) => code == 0 && std::fs::read_to_string(&printed).unwrap() == text,
            Err(o) if o.stderr.starts_with("error:") => {
                code == 1
                    && err
                        == o.stderr
                            .replace("error: tree.json", &format!("error: {}", tree.display()))
            }
            Err(o) => code == 1 && o.stderr.contains("[V0010]") && err.contains(": V0010"),
        };
        if !same {
            wrong.push(format!("{name}.json: {out}{err}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared >= 500, "only {compared} files compared");
}

/// `veri expand` on every program with a macro prints what Rust prints,
/// or fails as Rust does.
#[test]
fn driver_expands_like_rust() {
    let exe = driver();
    let mut compared = 0;
    let mut wrong = Vec::new();
    for path in programs() {
        let file = load(&path);
        if !file.text.contains("macro") {
            continue;
        }
        let (out, err, code) = run_all(exe, &["expand", path.to_str().unwrap()]);
        if err.starts_with("error: outside") || err.starts_with("error: syntax") {
            continue;
        }
        compared += 1;
        let theirs = veri_cli::expand(&file);
        let same = if theirs.code == 0 {
            code == 0 && out == theirs.stdout
        } else {
            code == theirs.code
        };
        if !same {
            wrong.push(format!(
                "{}: code {code}, {out:?}, {err:?}; Rust: code {}, {:?}",
                path.display(),
                theirs.code,
                theirs.stdout
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared >= 15, "only {compared} files compared");
}

/// `veri trust [--json]` on every program that mentions `unsafe` prints
/// Rust's report, or fails as Rust does.
#[test]
fn driver_trusts_like_rust() {
    let exe = driver();
    let mut compared = 0;
    let mut wrong = Vec::new();
    for path in programs() {
        let file = load(&path);
        let named = file.text.contains("unsafe") || path.to_string_lossy().contains("trust");
        // Files Rust cannot parse are the parser tests' business.
        if !named || veri_cli::program_bundle(&file).is_none() {
            continue;
        }
        let (out, err, code) = run_all(exe, &["trust", path.to_str().unwrap()]);
        if err.starts_with("error: outside") || err.starts_with("error: syntax") {
            continue;
        }
        compared += 1;
        let theirs = veri_cli::trust(&file, false);
        let same = if theirs.code == 0 {
            let (json, _, _) = run_all(exe, &["trust", "--json", path.to_str().unwrap()]);
            code == 0 && out == theirs.stdout && json == veri_cli::trust(&file, true).stdout
        } else {
            code == theirs.code
        };
        if !same {
            wrong.push(format!(
                "{}: code {code}, {out:?}; Rust: code {}, {:?}",
                path.display(),
                theirs.code,
                theirs.stdout
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared >= 8, "only {compared} files compared");
}

/// `selfhost/veri explain` says what `veri explain` says, on every file
/// with a contract, a law or a refinement type that Rust can check.
#[test]
fn driver_explains_like_rust() {
    let exe = driver();
    let mut compared = 0;
    let mut wrong = Vec::new();
    let words = [
        "requires",
        "ensures",
        "invariant",
        "assert",
        "law ",
        " where ",
        "examples:",
    ];
    for path in programs() {
        let file = load(&path);
        if !words.iter().any(|w| file.text.contains(w)) || veri_cli::program_bundle(&file).is_none()
        {
            continue;
        }
        let (out, err, code) = run_all(exe, &["explain", path.to_str().unwrap()]);
        if err.starts_with("error: outside") || err.starts_with("error: syntax") {
            continue;
        }
        compared += 1;
        let theirs = veri_cli::explain(&file);
        let same = if theirs.code == 0 {
            code == 0 && out == theirs.stdout
        } else {
            code == theirs.code
        };
        if !same {
            wrong.push(format!(
                "{}: code {code}, {out:?}; Rust: code {}, {:?}",
                path.display(),
                theirs.code,
                theirs.stdout
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared >= 40, "only {compared} files compared");
}

/// `selfhost/veri context` gives what `veri context` gives: for each
/// program Rust can load, the whole file, the symbols its `# context:`
/// lines name, its first few top-level names, a method, and a name that
/// is not there.
#[test]
fn driver_gives_context_like_rust() {
    let exe = driver();
    let mut compared = 0;
    let mut wrong = Vec::new();
    for path in programs() {
        let file = load(&path);
        if veri_cli::program_bundle(&file).is_none() {
            continue;
        }
        let mut symbols: Vec<Option<String>> = vec![None, Some("nowhere_at_all".into())];
        let mut owner = None;
        for line in file.text.lines() {
            if let Some(s) = line.strip_prefix("# context: ") {
                symbols.push(Some(s.trim().to_string()));
            }
            let words: Vec<&str> = line.split([' ', '(', ':', '[']).collect();
            let name = match words.as_slice() {
                ["fn" | "type" | "trait", n, ..] | ["pub", "fn" | "type", n, ..] => Some(*n),
                _ => None,
            };
            if let Some(n) = name.filter(|n| !n.is_empty())
                && symbols.len() < 6
            {
                symbols.push(Some(n.to_string()));
            }
            if let ["impl", t, ""] = words.as_slice() {
                owner = Some(t.to_string());
            } else if let (Some(t), ["", "", "", "", "fn", m, ..]) = (&owner, words.as_slice()) {
                symbols.push(Some(format!("{t}.{m}")));
                owner = None;
            }
        }
        for symbol in symbols {
            let mut args = vec!["context", path.to_str().unwrap()];
            if let Some(s) = &symbol {
                args.push(s);
            }
            let (out, _, code) = run_all(exe, &args);
            compared += 1;
            let theirs = veri_cli::context(&file, symbol.as_deref());
            if code != theirs.code || out != theirs.stdout {
                wrong.push(format!(
                    "{} {symbol:?}: code {code}, {out:?}; Rust: code {}, {:?}",
                    path.display(),
                    theirs.code,
                    theirs.stdout
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared >= 1000, "only {compared} cases compared");
}

/// `selfhost/veri grammar` prints the GBNF and the JSON Schema `veri
/// grammar` prints, and
/// `grammar --check` says what Rust's recognizer says on every program.
#[test]
fn driver_grammar_like_rust() {
    let exe = driver();
    let (out, _, code) = run_all(exe, &["grammar"]);
    assert_eq!((code, out), (0, veri_grammar::gbnf()));
    let (out, _, code) = run_all(exe, &["grammar", "--json-schema"]);
    assert_eq!((code, out), (0, veri_grammar::json_schema()));
    let mut wrong = Vec::new();
    let mut compared = 0;
    for path in programs() {
        let file = load(&path);
        let (out, err, code) = run_all(exe, &["grammar", "--check", path.to_str().unwrap()]);
        let theirs = veri_cli::grammar_check(&file);
        compared += 1;
        if (out.as_str(), err.as_str(), code)
            != (theirs.stdout.as_str(), theirs.stderr.as_str(), theirs.code)
        {
            wrong.push(format!(
                "{}: {code} {out:?} {err:?}; Rust: {} {:?} {:?}",
                path.display(),
                theirs.code,
                theirs.stdout,
                theirs.stderr
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared >= 400, "only {compared} files compared");
}

/// `veri check --explore` reports what Rust's reports on every program
/// that spawns tasks, with the default limits and with smaller ones.
#[test]
fn driver_explores_like_rust() {
    let exe = driver();
    let mut compared = 0;
    let mut wrong = Vec::new();
    for path in programs() {
        let file = load(&path);
        if !file.text.contains("spawn:") {
            continue;
        }
        let limits = [
            (veri_cli::DEFAULT_LIMITS, vec![]),
            (
                veri_interp::Limits { tasks: 1, steps: 4 },
                vec!["--tasks", "1", "--steps", "4"],
            ),
        ];
        for (limit, flags) in limits {
            let mut args = vec!["check", "--explore"];
            args.extend(flags);
            args.push(path.to_str().unwrap());
            let (out, err, code) = run_all(exe, &args);
            if err.contains("does not run") {
                continue;
            }
            let theirs = veri_cli::explore(&file, limit);
            compared += 1;
            if (out.as_str(), code) != (theirs.stdout.as_str(), theirs.code) {
                wrong.push(format!(
                    "{}: {out}{err}\nRust: {}",
                    path.display(),
                    theirs.stdout
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared >= 20, "only {compared} runs compared");
}

/// `veri check --json` prints Rust's diagnostics, words and places
/// included, and exits as Rust does. Rust's parser goes on after a
/// syntax error and may report more; the driver's stops at the first, so
/// there only the first is compared.
#[test]
fn driver_checks_json_like_rust() {
    let exe = driver();
    let mut compared = 0;
    let mut wrong = Vec::new();
    for path in programs() {
        let theirs = veri_cli::check(&load(&path), true);
        let (out, err, code) = run_all(exe, &["check", "--json", path.to_str().unwrap()]);
        let first = |text: &str| match serde_json::from_str::<serde_json::Value>(text) {
            Ok(serde_json::Value::Array(list)) => list.first().cloned(),
            _ => None,
        };
        let same = if out == theirs.stdout {
            true
        } else {
            let syntax = first(&theirs.stdout)
                .and_then(|d| d["code"].as_str().map(|c| c < "V0100"))
                .unwrap_or(false);
            syntax && first(&out).is_some() && first(&out) == first(&theirs.stdout)
        };
        if !same || code != theirs.code {
            wrong.push(format!("{}: exit {code}: {err}", path.display()));
        }
        compared += 1;
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared >= 400, "only {compared} files compared");
}
