//! A program with secrets wipes memory before it frees it: `free` is
//! replaced by one that looks through each block for the secret first.

use super::{outcome, root};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

const CHECK: &str = r#"#ifdef __linux__
#define _GNU_SOURCE
#endif
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifdef __APPLE__
#include <malloc/malloc.h>
#define CHECK_SIZE malloc_size
#else
#include <malloc.h>
#define CHECK_SIZE malloc_usable_size
#endif
static inline void check_free(void *p) {
    const char *mark = "open-sesame";
    size_t n = p ? CHECK_SIZE(p) : 0, m = strlen(mark);
    for (size_t i = 0; i + m <= n; i++) {
        if (memcmp((char *)p + i, mark, m) == 0) {
            fprintf(stderr, "a secret was left in freed memory\n");
            exit(9);
        }
    }
    free(p);
}
#define free(p) check_free(p)
"#;

/// What `program`, built by `veree`, prints when it reads the secret.
fn run(veree: &Path, work: &Path, name: &str, program: &str) -> String {
    let check = work.join("check.h");
    std::fs::write(&check, CHECK).expect("write the header");
    let cc = work.join("wipe-cc");
    let script = format!("#!/bin/sh\nexec cc -include '{}' \"$@\"\n", check.display());
    std::fs::write(&cc, script).expect("write the compiler script");
    let made = Command::new("chmod").arg("+x").arg(&cc).status();
    assert!(made.is_ok_and(|s| s.success()), "chmod");
    let file = work.join(format!("{name}.vr"));
    std::fs::write(&file, program).expect("write the program");
    let mut build = Command::new(veree);
    build.args(["build", "--target", "c"]).arg(&file);
    let built = outcome(build.env("CC", &cc));
    assert!(built.ends_with("exit 0"), "{built}");
    let mut child = Command::new(work.join(name))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the program runs");
    let mut stdin = child.stdin.take().expect("piped");
    stdin.write_all(b"open-sesame\n").expect("written");
    drop(stdin);
    let out = child.wait_with_output().expect("the program ends");
    let text = [out.stdout, out.stderr].concat();
    let code = out.status.code().unwrap_or(-1);
    format!("{}exit {code}", String::from_utf8_lossy(&text))
}

pub fn check(veree: &Path, name: &str) {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(name)
        .join("wipe");
    std::fs::create_dir_all(&work).expect("make a work directory");
    let path = root().join("examples/passphrase.vr");
    let program = std::fs::read_to_string(path).expect("the example");
    let got = run(veree, &work, "passphrase", &program);
    assert_eq!(got, "welcome\nexit 0");
    // The same reading without a secret: the check finds what is left.
    let plain = "fn main():\n    match read_line():\n        Some(line): print(line.len)\n        None: print(0)\n";
    let left = run(veree, &work, "plain", plain);
    assert!(left.contains("a secret was left"), "{left}");
}
