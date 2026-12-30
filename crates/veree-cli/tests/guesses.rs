//! Is the prover right when it says that a check cannot fail? Random
//! functions get guessed contracts, most of them false, and property tests
//! look for a call that fails one. The first check that fails must be among
//! those the prover reported; one it called proved is a hole in the prover.
//! Then the line that failed is taken out, for what it hid.
//!
//! The same for pages: random views with guessed `requires` and
//! `invariant` lines are clicked and typed through.
//!
//! `VEREE_GUESSES=FROM..TO cargo test -p veree-cli --test guesses` tries other
//! programs than the usual ones.

mod guesses {
    pub mod page;
    pub mod program;
    pub mod repeats;
}

use guesses::page;
use guesses::program::program;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use veree_diagnostics::SourceFile;

/// How often a line that failed is taken out of one program.
const ROUNDS: usize = 6;

/// How many times a page is started, and the actions tried each time.
const VISITS: usize = 3;
const ACTIONS: usize = 10;

#[test]
fn no_check_called_proved_fails() {
    try_guesses(0..24, guess);
}

#[test]
fn no_page_fails_where_it_was_proved() {
    try_guesses(0..120, guess_page);
}

/// Try the guesses `usual`, or those `VEREE_GUESSES` asks for.
fn try_guesses(usual: std::ops::Range<u64>, guess: impl Fn(u64) -> Result<usize, String> + Sync) {
    let z3 = std::env::var("VEREE_Z3").unwrap_or_else(|_| "z3".into());
    if std::process::Command::new(z3)
        .arg("-version")
        .output()
        .is_err()
    {
        eprintln!("skipping: no z3");
        return;
    }
    let (from, to) = match std::env::var("VEREE_GUESSES") {
        Ok(range) => {
            let (from, to) = range.split_once("..").expect("FROM..TO");
            (from.parse().expect("FROM"), to.parse().expect("TO"))
        }
        Err(_) => (usual.start, usual.end),
    };
    let next = AtomicU64::new(from);
    let work = || {
        let (mut failures, mut wrong) = (0, Vec::new());
        loop {
            let seed = next.fetch_add(1, Ordering::Relaxed);
            if seed >= to {
                return (failures, wrong);
            }
            match guess(seed) {
                Ok(n) => failures += n,
                Err(why) => wrong.push(why),
            }
        }
    };
    let (mut failures, mut wrong) = (0, Vec::new());
    std::thread::scope(|s| {
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let work = &work;
                // The interpreter recurses deeply.
                let worker = std::thread::Builder::new().stack_size(1 << 30);
                worker.spawn_scoped(s, work).expect("starts")
            })
            .collect();
        for w in workers {
            let (n, found) = w.join().expect("no panic");
            failures += n;
            wrong.extend(found);
        }
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
    // Guesses that never fail would test nothing.
    let least = (to - from) as usize / 2;
    assert!(failures >= least, "only {failures} checks failed");
}

/// Try the program made from `seed`: how many checks failed, all of them
/// reported, or what is wrong.
fn guess(seed: u64) -> Result<usize, String> {
    let mut text = program(seed);
    let mut failures = 0;
    for _ in 0..ROUNDS {
        let name = "guess.vr";
        text = veree_cli::fmt(&SourceFile::new(name, text.as_str()))
            .map_err(|o| format!("seed {seed}: {}\n{text}", o.stderr))?;
        let file = SourceFile::new(name, text.as_str());
        let checked = veree_cli::check(&file, false);
        if checked.code != 0 {
            return Err(format!("seed {seed}: {}\n{text}", checked.stderr));
        }
        let mut failed = BTreeSet::new();
        for line in veree_cli::test_found(&file).stdout.lines() {
            // property f: FAILED: `f(1)`: runtime error at guess.vr:9:5: ...
            let Some((_, rest)) = line.split_once(": runtime error at ") else {
                continue;
            };
            let place: Vec<&str> = rest.splitn(4, ':').collect();
            failed.insert((place[..3].join(":"), line.to_string()));
        }
        if failed.is_empty() {
            break;
        }
        let proof = veree_cli::prove(&file, true);
        let goals: serde_json::Value = serde_json::from_str(&proof.stdout)
            .map_err(|e| format!("seed {seed}: {e}: {}{}", proof.stdout, proof.stderr))?;
        let reported: BTreeSet<&str> = goals
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|g| g["at"].as_str())
            .collect();
        for (place, line) in &failed {
            if !reported.contains(place.as_str()) {
                return Err(format!("seed {seed}: called proved, but {line}\n{text}"));
            }
        }
        failures += failed.len();
        let Some(left) = without(&text, &failed) else {
            break;
        };
        text = left;
    }
    Ok(failures)
}

/// Try the page made from `seed`: how often it failed, each time where the
/// prover said it might, or what is wrong.
fn guess_page(seed: u64) -> Result<usize, String> {
    let mut text = page::page(seed);
    let mut failures = 0;
    for round in 0..ROUNDS {
        let name = "page.vr";
        text = veree_cli::fmt(&SourceFile::new(name, text.as_str()))
            .map_err(|o| format!("seed {seed}: {}\n{text}", o.stderr))?;
        let file = SourceFile::new(name, text.as_str());
        let checked = veree_cli::check(&file, false);
        if checked.code != 0 {
            return Err(format!("seed {seed}: {}\n{text}", checked.stderr));
        }
        let mut failed = BTreeSet::new();
        for visit in 0..VISITS {
            let choices = seed * 1000 + (round * VISITS + visit) as u64;
            if let Some(why) = first_failure(&file, choices)? {
                failed.insert(why);
            }
        }
        if failed.is_empty() {
            break;
        }
        let proof = veree_cli::prove(&file, true);
        let goals: serde_json::Value = serde_json::from_str(&proof.stdout)
            .map_err(|e| format!("seed {seed}: {e}: {}{}", proof.stdout, proof.stderr))?;
        for (place, why) in &failed {
            let reported = goals.as_array().into_iter().flatten().any(|g| {
                let said = g["message"].as_str().unwrap_or_default();
                match page::rule(why) {
                    Some(_) => page::is_about(why, said),
                    None => g["at"] == **place,
                }
            });
            if !reported {
                return Err(format!(
                    "seed {seed}: called proved, but {place}: {why}\n{text}"
                ));
            }
        }
        failures += failed.len();
        let Some(left) = without(&text, &failed) else {
            break;
        };
        text = left;
    }
    Ok(failures)
}

/// Click and type through the page until it fails: where, and the message.
fn first_failure(file: &SourceFile, choices: u64) -> Result<Option<(String, String)>, String> {
    let mut chooser = page::Chooser::new(choices);
    let mut actions = String::new();
    for _ in 0..=ACTIONS {
        let shown = veree_cli::drive_views(file, &actions);
        if shown.code != 0 {
            return Err(format!("{}{}", shown.stdout, shown.stderr));
        }
        // pre role="alert" "runtime error at page.vr:9:5: ..."
        if let Some((_, rest)) = shown.stdout.split_once("\"runtime error at ") {
            let line = rest.lines().next().unwrap_or(rest).trim_end_matches('"');
            let place: Vec<&str> = line.splitn(4, ':').collect();
            return Ok(Some((place[..3].join(":"), place[3].trim().to_string())));
        }
        let now = shown.stdout.rsplit("--- ").next().unwrap_or_default();
        let Some(action) = chooser.action(now) else {
            break;
        };
        actions += &action;
        actions.push('\n');
    }
    Ok(None)
}

/// `text` without the contract lines that failed; `None` if none did.
fn without(text: &str, failed: &BTreeSet<(String, String)>) -> Option<String> {
    let lines: BTreeSet<usize> = failed
        .iter()
        .filter_map(|(place, _)| place.split(':').nth(1)?.parse().ok())
        .collect();
    let mut taken = false;
    let mut out = String::new();
    // The parentheses still open in a line taken out: `fmt` breaks a long
    // one in them.
    let mut open = 0;
    let opens = |line: &str| line.matches('(').count() as i64 - line.matches(')').count() as i64;
    for (i, line) in text.lines().enumerate() {
        if open > 0 {
            open += opens(line);
            continue;
        }
        let start = line.trim_start();
        let contract = ["requires ", "ensures ", "invariant ", "assert "]
            .iter()
            .any(|w| start.starts_with(w));
        if contract && lines.contains(&(i + 1)) {
            taken = true;
            open = opens(line);
            // A block needs a statement.
            if start.starts_with("assert ") {
                let indent = &line[..line.len() - start.len()];
                out += &format!("{indent}assert true\n");
            }
            continue;
        }
        out += line;
        out.push('\n');
    }
    taken.then_some(out)
}
