//! C libraries (`extern` blocks): programs built as C call a small library
//! compiled here, the C library and the maths library; what C is given
//! lives for the call and is freed once (checked with AddressSanitizer);
//! and every other way to run such a program says how to build it.

use std::path::{Path, PathBuf};
use std::process::Command;

const LIBRARY: &str = r#"#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef struct Counter { int64_t n; } Counter;
Counter *counter_new(int64_t n) { Counter *c = malloc(sizeof *c); c->n = n; return c; }
int64_t counter_add(Counter *c, int64_t k) { return c->n += k; }
void counter_free(Counter *c) { free(c); }
Counter *counter_missing(void) { return NULL; }
int64_t counter_peek(Counter *c) { return c == NULL ? -1 : c->n; }
int64_t sum64(const int64_t *p, int64_t n) {
    int64_t s = 0;
    for (int64_t i = 0; i < n; i++) s += p[i];
    return s;
}
int32_t sum32(const int32_t *p, int64_t n) {
    int32_t s = 0;
    for (int64_t i = 0; i < n; i++) s += p[i];
    return s;
}
void scale(double *p, int64_t n, double by) { for (int64_t i = 0; i < n; i++) p[i] *= by; }
const char *greet(const char *name) {
    static char buf[64];
    snprintf(buf, sizeof buf, "hi %s", name);
    return buf;
}
/* Points into the argument: it must be copied before that is freed. */
const char *tail(const char *s) { return s[0] ? s + 1 : NULL; }
const char *bad_utf8(void) { return "a\xff" "b"; }
_Bool is_even(int32_t x) { return x % 2 == 0; }
int64_t lies(int64_t x) { return x - 1; }
"#;

const PROGRAM: &str = r#"extern "veree_test":
    header "veree_test.h"
    type Counter
    fn counter_new(n: i64) -> Counter
    fn counter_add(counter: &Counter, k: i64) -> i64
    fn counter_free(counter: Counter)
    fn counter_missing() -> Option[Counter]
    fn counter_peek(counter: &Option[Counter]) -> i64
    fn sum64(xs: &[i64], n: i64) -> i64:
        requires 0 <= n <= xs.len
    fn sum32(xs: &[i32], n: i64) -> i32:
        requires 0 <= n <= xs.len
    fn scale(xs: &mut [f64], n: i64, factor: f64):
        requires 0 <= n <= xs.len
    fn greet(name: Str) -> Option[Untrusted[Str]]
    fn tail(text: Str) -> Option[Untrusted[Str]]
    fn bad_utf8() -> Option[Untrusted[Str]]
    fn is_even(x: i32) -> bool
    fn lies(x: i64) -> i64:
        trusted result >= x

extern "m":
    pure fn cbrt(x: f64) -> f64

extern "c":
    fn strlen(text: Str) -> i64
    fn atoll(text: Str) -> i64

fn show(text: Option[Untrusted[Str]]):
    match text:
        Some(t): print(t)
        None: print("NULL")

fn main():
    let args = program_args()
    var what = ""
    if args.len > 0: what = args[0]
    if what == "null": counter_free(counter_new_or_stop())
    if what == "lies": print(lies(5))
    let counter = counter_new(5)
    print(counter_add(&counter, 2))
    print(counter_add(&counter, 3))
    counter_free(counter)
    let none = counter_missing()
    print(counter_peek(&none))
    match none:
        Some(c): counter_free(c)
        None: print("none")
    let xs = [1, 2, 3]
    print(sum64(&xs, xs.len))
    let empty: [i64] = []
    print(sum64(&empty, 0))
    let ys: [i32] = [4, 5]
    print(sum32(&ys, 2))
    var zs = [1.0, 2.0]
    scale(&mut zs, 2, 1.5)
    print(zs[1])
    for i in 0..1000:
        let name = "number {i}"
        match greet(name):
            Some(t):
                if i == 999: print(t)
            None: print("NULL")
    show(tail("abc"))
    show(tail(""))
    show(bad_utf8())
    print(is_even(4))
    print(cbrt(27.0))
    print(strlen("four"))
    print(atoll("-12"))

fn counter_new_or_stop() -> Counter:
    match counter_missing():
        Some(c): c
        None: counter_missing_forced()

extern "veree_test":
    fn counter_missing_forced() -> Counter
"#;

const HEADER: &str = r#"#include <stdbool.h>
#include <stdint.h>
typedef struct Counter Counter;
Counter *counter_new(int64_t n);
int64_t counter_add(Counter *c, int64_t k);
void counter_free(Counter *c);
Counter *counter_missing(void);
int64_t counter_peek(Counter *c);
int64_t sum64(const int64_t *p, int64_t n);
int32_t sum32(const int32_t *p, int64_t n);
void scale(double *p, int64_t n, double by);
const char *greet(const char *name);
const char *tail(const char *s);
const char *bad_utf8(void);
_Bool is_even(int32_t x);
int64_t lies(int64_t x);
"#;

const EXPECTED: &str =
    "7\n10\n-1\nnone\n6\n0\n9\n3.0\nhi number 999\nbc\nNULL\na\u{fffd}b\ntrue\n3.0\n4\n-12\n";

fn output(command: &mut Command) -> (String, Option<i32>) {
    let out = command.output().expect("the program starts");
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (text, out.status.code())
}

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("an empty folder");
    }
    // The library in folders of their own, one with a space in its name.
    std::fs::create_dir_all(dir.join("the lib")).expect("a folder");
    std::fs::create_dir_all(dir.join("include")).expect("a folder");
    let more = "Counter *counter_missing_forced(void) { return NULL; }\n";
    std::fs::write(dir.join("lib.c"), format!("{LIBRARY}{more}")).expect("the library");
    let forced = "Counter *counter_missing_forced(void);\n";
    std::fs::write(
        dir.join("include/veree_test.h"),
        format!("{HEADER}{forced}"),
    )
    .expect("a header");
    std::fs::write(dir.join("main.vr"), PROGRAM).expect("the program");
    let (said, code) = output(
        Command::new("cc")
            .current_dir(&dir)
            .args(["-c", "-o", "lib.o", "lib.c"]),
    );
    assert_eq!(code, Some(0), "{said}");
    let (said, code) = output(Command::new("ar").current_dir(&dir).args([
        "rcs",
        "the lib/libveree_test.a",
        "lib.o",
    ]));
    assert_eq!(code, Some(0), "{said}");
    dir
}

fn veree(dir: &Path, args: &[&str]) -> (String, Option<i32>) {
    output(
        Command::new(env!("CARGO_BIN_EXE_veree"))
            .current_dir(dir)
            .args(args),
    )
}

fn build(dir: &Path, extra: &[&str]) {
    let mut args = vec![
        "build",
        "--target",
        "c",
        "--link-dir",
        "the lib",
        "--include-dir",
        "include",
    ];
    args.extend(extra);
    args.push("main.vr");
    let (said, code) = veree(dir, &args);
    assert_eq!(code, Some(0), "{said}");
}

fn check_runs(program: &Path) {
    let (printed, code) = output(&mut Command::new(program));
    assert_eq!((printed.as_str(), code), (EXPECTED, Some(0)));
    for (word, message) in [
        ("null", "`counter_missing_forced` returned NULL"),
        ("lies", "trusted ensures of `lies` failed: result >= x"),
    ] {
        let (said, code) = output(Command::new(program).arg(word));
        assert_eq!(code, Some(101), "{word}: {said}");
        assert!(said.contains(message), "{word}: {said}");
    }
}

#[test]
fn calls_a_library_in_c() {
    if cfg!(windows) {
        return;
    }
    let dir = folder("ffi_calls");
    build(&dir, &[]);
    check_runs(&dir.join("main"));
    build(&dir, &["--threads"]);
    check_runs(&dir.join("main"));
    // The same C with AddressSanitizer: nothing is read after it is freed,
    // or freed twice.
    build(&dir, &[]);
    let (said, code) = output(Command::new("cc").current_dir(&dir).args([
        "-std=c11",
        "-g",
        "-fsanitize=address,undefined",
        "-fno-sanitize-recover=all",
        "-I",
        "include",
        "-o",
        "checked",
        "main.c",
        "-L",
        "the lib",
        "-lveree_test",
        "-lm",
    ]));
    assert_eq!(code, Some(0), "{said}");
    check_runs(&dir.join("checked"));
}

#[test]
fn proved_checks_leave_the_trusted_ones() {
    if Command::new("z3").arg("-version").output().is_err() {
        eprintln!("skipping: z3 is not installed");
        return;
    }
    let dir = folder("ffi_proved");
    build(&dir, &["--proved"]);
    check_runs(&dir.join("main"));
}

#[test]
fn every_other_way_says_to_build_c() {
    let dir = folder("ffi_refused");
    let refused = "so this program can only be built with `veree build --target c`";
    for args in [
        &["run", "main.vr"][..],
        &["build", "--target", "js", "main.vr"],
        &["build", "--target", "wasm", "main.vr"],
        &["build", "--target", "wasi", "main.vr"],
        &["build", "--target", "native", "main.vr"],
        &["build", "--target", "llvm", "main.vr"],
    ] {
        let (said, code) = veree(&dir, args);
        assert_eq!(code, Some(1), "{args:?}: {said}");
        assert!(
            said.contains(refused) && said.contains("V0178"),
            "{args:?}: {said}"
        );
    }
    // Nothing reached from the tests calls C: they run.
    std::fs::write(
        dir.join("main.vr"),
        "extern \"c\":\n    fn abs(x: i32) -> i32\n\nfn twice(x: i64) -> i64:\n    ensures result == x * 2\n    requires_small(x)\n\nfn requires_small(x: i64) -> i64:\n    if -100 < x and x < 100: x * 2\n    else: 0\n\nfn main(): print(twice(i64(abs(-1))))\n",
    )
    .expect("the program");
    let (said, _) = veree(&dir, &["test", "main.vr"]);
    assert!(said.contains("property twice"), "{said}");
}

#[test]
fn a_library_name_is_never_an_option() {
    let dir = folder("ffi_names");
    for (lib, header) in [
        ("-evil", "a.h"),
        ("a b", "a.h"),
        ("m", "../a.h"),
        ("m", "a.h>\\n#include <b.h"),
    ] {
        let program =
            format!("extern \"{lib}\":\n    header \"{header}\"\n    fn f()\n\nfn main(): f()\n");
        std::fs::write(dir.join("main.vr"), program).expect("the program");
        let (said, code) = veree(&dir, &["build", "--target", "c", "main.vr"]);
        assert_eq!(code, Some(1), "{lib} {header}: {said}");
        assert!(said.contains("V0175"), "{lib} {header}: {said}");
    }
}
