//! Syntax errors in the driver: after an error the parser in Veree goes
//! on at the next line in column 1, as veree-parser does, and the lexer
//! keeps every error, so a file with several mistakes gets Rust's
//! reports, all of them, in Rust's order. The files are the golden run
//! programs and examples with a few mistakes put in at lines picked by a
//! fixed generator. Then every golden program and example with a word
//! changed or a line moved: whatever the error is, both say the same.

use super::spread::spread;
use super::{driver, load, repo_root, run_all, work};
use std::path::{Path, PathBuf};

/// Things a program written in a hurry might hold: lexer errors,
/// statements outside a function, habits from other languages, characters
/// that are wide, take no room or are blank.
const MISTAKES: [&str; 20] = [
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
    " \"\\é\"",
    " \"日本\" $",
    " 😀",
    "\u{3000}e\u{301}",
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
        let theirs = veree_cli::check(&load(&file), false);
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

/// Copy the programs and manifests under `from` to `to`.
fn copy_programs(from: &Path, to: &Path, paths: &mut Vec<PathBuf>) {
    std::fs::create_dir_all(to).expect("a folder for the copies");
    for e in std::fs::read_dir(from).expect("readable").flatten() {
        let (path, copy) = (e.path(), to.join(e.file_name()));
        let kind = path.extension().and_then(|x| x.to_str());
        if path.is_dir() {
            copy_programs(&path, &copy, paths);
        } else if matches!(kind, Some("vr" | "toml")) {
            std::fs::copy(&path, &copy).expect("copied");
            if kind == Some("vr") {
                paths.push(copy);
            }
        }
    }
}

/// Where the words of `line` are.
fn words(line: &str) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (i, b) in line.bytes().enumerate() {
        if !(b.is_ascii_alphanumeric() || b == b'_') {
            continue;
        }
        match out.last_mut() {
            Some((_, end)) if *end == i => *end = i + 1,
            _ => out.push((i, i + 1)),
        }
    }
    out
}

/// `text` with one or two small changes: a word replaced by another of the
/// file, a line gone, written twice, moved in or out, or a sign put in.
fn altered(text: &str, seed: u64) -> String {
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut pick = |n: usize| (next(&mut state) % n.max(1) as u64) as usize;
    for _ in 0..1 + pick(2) {
        let i = pick(lines.len());
        let line = lines[i].clone();
        match pick(8) {
            0..=3 => {
                let other = lines[pick(lines.len())].clone();
                let (here, there) = (words(&line), words(&other));
                if let (Some(a), Some(b)) =
                    (here.get(pick(here.len())), there.get(pick(there.len())))
                {
                    lines[i] = format!("{}{}{}", &line[..a.0], &other[b.0..b.1], &line[a.1..]);
                }
            }
            4 => lines[i].clear(),
            5 => lines.insert(i, line),
            6 if line.starts_with("    ") => lines[i] = line[4..].to_string(),
            6 => lines[i] = format!("    {line}"),
            _ => {
                let signs = [
                    "(", ")", "[", "]", ":", ",", ".", "&", "=", "-", "!", "@", "\"", "é",
                ];
                let mut at = pick(line.len() + 1);
                while !line.is_char_boundary(at) {
                    at -= 1;
                }
                lines[i].insert_str(at, signs[pick(signs.len())]);
            }
        }
    }
    lines.join("\n")
}

#[test]
fn driver_words_errors_like_rust() {
    let exe = driver();
    let dir = work("altered");
    let _ = std::fs::remove_dir_all(&dir);
    let mut paths = Vec::new();
    for folder in ["tests/golden", "examples"] {
        copy_programs(&repo_root().join(folder), &dir.join(folder), &mut paths);
    }
    paths.sort();
    let (refused, wrong) = spread(&paths, |path, count, wrong| {
        let text = std::fs::read_to_string(path).expect("readable");
        let rest = path.strip_prefix(&dir).expect("in the folder");
        let seed = rest.to_string_lossy().bytes().fold(7u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        for turn in 0..3 {
            let name = path.file_stem().expect("a name").to_string_lossy();
            let file = path.with_file_name(format!("{name}_altered{turn}.vr"));
            std::fs::write(&file, altered(&text, seed.wrapping_add(turn))).expect("written");
            let theirs = veree_cli::check(&load(&file), false);
            let (_, ours, code) = run_all(exe, &["check", file.to_str().unwrap()]);
            *count += usize::from(theirs.code != 0);
            if ours != theirs.stderr || code != theirs.code {
                wrong.push(format!(
                    "{}: exit {code}:\n{ours}\nRust, exit {}:\n{}",
                    file.display(),
                    theirs.code,
                    theirs.stderr
                ));
            }
        }
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(refused >= 1000, "only {refused} programs refused");
}
