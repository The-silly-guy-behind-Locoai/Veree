//! Syntax errors in the driver: after an error the parser in Veri goes
//! on at the next line in column 1, as veri-parser does, and the lexer
//! keeps every error, so a file with several mistakes gets Rust's
//! reports, all of them, in Rust's order. The files are the golden run
//! programs and examples with a few mistakes put in at lines picked by a
//! fixed generator.

use super::{driver, load, repo_root, run_all, work};
use std::path::PathBuf;

/// Things a program written in a hurry might hold: lexer errors,
/// statements outside a function, habits from other languages.
const MISTAKES: [&str; 16] = [
    ";",
    " while",
    " ++",
    " \"\\q\"",
    " \"{\"",
    " )",
    " $",
    " @@",
    "\n  x",
    " fn",
    " \"{}\"",
    " \"a}b\"",
    " 99999999999999999999",
    " =>",
    "\t",
    " é",
];

/// xorshift64, so the files are the same on every run.
fn next(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

fn spoiled(text: &str, seed: u64) -> String {
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let count = 2 + next(&mut state) % 12;
    for _ in 0..count {
        let i = (next(&mut state) % lines.len() as u64) as usize;
        let mistake = MISTAKES[(next(&mut state) % MISTAKES.len() as u64) as usize];
        if next(&mut state).is_multiple_of(3) {
            lines[i] = format!("{} {}", mistake.trim(), lines[i]);
        } else {
            lines[i].push_str(mistake);
        }
    }
    lines.join("\n")
}

#[test]
fn driver_recovers_like_rust() {
    let exe = driver();
    let dir = work("recovery");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder for the files");
    let mut paths: Vec<PathBuf> = Vec::new();
    for folder in ["tests/golden/run", "examples"] {
        for e in std::fs::read_dir(repo_root().join(folder))
            .expect("readable")
            .flatten()
        {
            if e.path().extension().is_some_and(|x| x == "vr") {
                paths.push(e.path());
            }
        }
    }
    paths.sort();
    let mut wrong = Vec::new();
    let mut several = 0;
    for (n, path) in paths.iter().enumerate() {
        let text = std::fs::read_to_string(path).expect("readable");
        let file = dir.join(format!("spoiled{n}.vr"));
        std::fs::write(&file, spoiled(&text, n as u64 + 1)).expect("written");
        let theirs = veri_cli::check(&load(&file), false);
        let (_, ours, code) = run_all(exe, &["check", file.to_str().unwrap()]);
        if theirs.stderr.matches("\n[V").count() > 0 {
            several += 1;
        }
        if ours != theirs.stderr || code != theirs.code {
            wrong.push(format!(
                "{} (from {}): exit {code}:\n{ours}\nRust, exit {}:\n{}",
                file.display(),
                path.display(),
                theirs.code,
                theirs.stderr
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(several >= 50, "only {several} files with several errors");
}
