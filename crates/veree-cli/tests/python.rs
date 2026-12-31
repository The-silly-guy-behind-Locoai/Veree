//! `std.python` against the real `python3`: values go there and back as they
//! are, names and text cannot become code, and what goes wrong comes back as
//! an error, in the interpreter and in C. Skipped, with a message, when
//! `python3` is not installed.

use std::path::{Path, PathBuf};
use std::process::Command;

const PROGRAM: &str = r#"use std.json
use std.python

fn value(j: json.Json) -> python.Arg: python.Value(value: j)

fn text(s: Str) -> json.Json: json.Text(s: Untrusted(s))

fn number(n: i64) -> json.Json: json.Whole(n: n)

fn show(answer: &Result[json.Json, Untrusted[Str]]):
    match answer:
        Err(why): print("error: {why}")
        Ok(v):
            match json.write(&v):
                Err(why): print("error: {why}")
                Ok(line): print(line)

fn all(todo: &[python.Step]):
    match python.batch(&todo):
        Err(why): print("error: {why}")
        Ok(results): show(&Ok(json.List(items: results.clone())))

fn main():
    for word in program_args(): show(&python.call("copy", "copy", [text(word)]))
    show(&python.call("copy", "copy", [number(-9223372036854775807 - 1)]))
    show(&python.call("copy", "copy", [json.Real(x: 0.1)]))
    show(&python.call("math", "floor", [json.Real(x: 2.5)]))
    show(&python.call("datetime", "date.fromordinal.__name__.upper", []))
    show(&python.call("builtins", "pow", [number(2), number(64)]))
    show(&python.call("builtins", "float", [text("nan")]))
    show(&python.call("fractions", "Fraction", [text("1/3")]))
    show(&python.call("math", "sqrt", [number(-1)]))
    show(&python.call("no_such_module", "f", []))
    show(&python.call("os; print(1)", "f", []))
    show(&python.call("math", "sqrt); print(1", []))
    show(&python.call("sys", "exit", [number(0)]))
    show(&python.call("os", "_exit", [number(3)]))
    show(&python.call("builtins", "print", [text("printed, not answered")]))
    show(&python.call("os", "system", [text("echo from a child")]))
    show(&python.call("statistics", "mean", []))
    all(
        &[python.function("builtins", "str", [value(text("a-b-c"))]), python.method(0, "split", [value(text("-"))]), python.function("builtins", "sorted", [python.result(1), python.Named(name: "reverse", value: json.Flag(on: true))]), python.function("builtins", "list", [python.Items(items: [python.Items(items: [python.result(2), value(number(1))])])]), python.function("builtins", "dict", [python.NamedEarlier(name: "parts", step: 1)]), python.function("builtins", "complex", [value(number(2))]).held(), python.attribute(5, "real")],
    )
    all(&[python.function("builtins", "str", [python.result(0)])])
    all(&[python.method(-1 + 1, "upper", [])])
    let gone = python.Python(program: "no-such-python")
    show(&gone.call("math", "floor", [number(1)]))
    show(&python.call("sys", "flags.isolated.__int__", []))
"#;

/// The start of each line after the words.
const EXPECTED: &[&str] = &[
    "-9223372036854775808",
    "0.1",
    "2",
    "\"FROMORDINAL\"",
    "error: OverflowError: an integer does not fit in an i64",
    "error: ValueError: Out of range float values are not JSON compliant",
    "error: TypeError: Fraction has no JSON form (hold it)",
    "error: ValueError: math domain error",
    "error: ModuleNotFoundError: No module named 'no_such_module'",
    "error: ModuleNotFoundError: No module named 'os; print(1)'",
    "error: AttributeError: module 'math' has no attribute 'sqrt); print(1'",
    "error: SystemExit: 0",
    "error: python ended with code 3 and no answer: ",
    "null",
    "0",
    "error: TypeError: ",
    "[\"a-b-c\",[\"a\",\"b\",\"c\"],[\"c\",\"b\",\"a\"],[[[\"c\",\"b\",\"a\"],1]],\
     {\"parts\":[\"a\",\"b\",\"c\"]},null,2.0]",
    "error: IndexError: step 0 is not an earlier step",
    "error: IndexError: step 0 is not an earlier step",
    "error: cannot run `no-such-python`: not found",
    "1",
];

const WORDS: &[&str] = &[
    "",
    "plain",
    "'\"\\",
    "a\nb\r\tc",
    "__import__('os').system('echo PWNED')",
    "\\u0041 {} %s $(echo PWNED)",
    "é€🙂\u{2028}\u{1}",
];

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("an empty folder");
    }
    std::fs::create_dir_all(&dir).expect("a folder");
    std::fs::write(dir.join("main.vr"), PROGRAM).expect("the program");
    // Modules in the current folder or on PYTHONPATH must not be imported.
    for module in ["statistics.py", "fractions.py", "copy.py"] {
        std::fs::write(dir.join(module), "print('PWNED')\n").expect("a module");
    }
    dir
}

fn output(command: &mut Command) -> String {
    let out = command.output().expect("the program starts");
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

fn found() -> bool {
    let found = Command::new("python3").arg("--version").output().is_ok();
    if !found {
        eprintln!("skipping: python3 is not installed");
    }
    found
}

#[test]
fn interpreter_and_c() {
    if !found() {
        return;
    }
    let dir = folder("python_calls");
    let veree = env!("CARGO_BIN_EXE_veree");
    let run = output(
        Command::new(veree)
            .current_dir(&dir)
            .env("PYTHONPATH", &dir)
            .args(["run", "main.vr"])
            .args(WORDS),
    );
    let built = output(
        Command::new(veree)
            .current_dir(&dir)
            .args(["build", "--target", "c", "main.vr"]),
    );
    assert!(built.starts_with("built "), "{built}");
    let compiled = output(
        Command::new(dir.join("main"))
            .current_dir(&dir)
            .env("PYTHONPATH", &dir)
            .args(WORDS),
    );
    for printed in [run, compiled] {
        let lines: Vec<&str> = printed.lines().collect();
        for (i, word) in WORDS.iter().enumerate() {
            let read = as_json(word);
            assert_eq!(lines[i], read, "{printed}");
        }
        let rest = &lines[WORDS.len()..];
        assert_eq!(rest.len(), EXPECTED.len(), "{printed}");
        for (line, start) in rest.iter().zip(EXPECTED) {
            assert!(line.starts_with(start), "{line}\n{printed}");
        }
        assert!(!lines.iter().any(|l| l.starts_with("PWNED")), "{printed}");
    }
}

/// `word` as `json.write` writes it.
fn as_json(word: &str) -> String {
    serde_json::to_string(word).expect("text")
}
