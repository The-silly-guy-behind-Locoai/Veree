//! `std.sql` against the real `sqlite3`: hostile values are stored as they
//! are and read back as they are, in the interpreter and in C. Skipped, with
//! a message, when `sqlite3` is not installed.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Stores its words and reads them back; then a few things that must fail.
const PROGRAM: &str = r#"use std.sql

fn st(text: Str, values: [sql.Value]) -> sql.Statement:
    sql.Statement(text: Sql(text), values: values)

fn show(v: sql.Value) -> Untrusted[Str]:
    match v:
        Null: Untrusted("null")
        Integer(value: n): Untrusted("{n}")
        Real(value: x): Untrusted("{x}")
        Text(value: t): t
        Blob(bytes: b): Untrusted("blob {b.len}")

fn tx(path: Str, statements: &[sql.Statement]):
    match sql.transaction(path, &statements):
        Ok: print("ok")
        Err(why): print("error: {why}")

fn main():
    let args = program_args()
    if args.len == 0: exit(2)
    let path = args[0]
    var changes = [st("CREATE TABLE t(a)", [])]
    for word in args[1..]:
        changes.push(st(
            "INSERT INTO t VALUES (?)",
            [sql.Text(value: Untrusted(word))],
        ))
    tx(path, &changes)
    match sql.query(path, &st("SELECT a FROM t ORDER BY rowid", [])):
        Err(why): print("error: {why}")
        Ok(rows):
            var same = 0
            for i in 0..rows.len():
                match rows.get(i, "a"):
                    None: print("no cell")
                    Some(v):
                        if show(v.clone()) == args[i + 1]: same += 1
            print("same {same} of {args.len - 1}")
    let values = [
        sql.Real(value: 0.1),
        sql.Real(value: -2.5),
        sql.Integer(value: -9223372036854775807 - 1),
        sql.Blob(bytes: [0, 39, 255]),
        sql.Null,
        sql.Text(value: Untrusted("NULL")),
    ]
    for i in 0..values.len:
        match sql.query(path, &st("SELECT ? AS x", [values[i].clone()])):
            Err(why): print("error: {why}")
            Ok(rows):
                match rows.get(0, "x"):
                    None: print("no cell")
                    Some(v): print(show(v.clone()))
    tx(
        path,
        &[st("CREATE TABLE u(a UNIQUE)", []), st("INSERT INTO u VALUES (1)", [])],
    )
    tx(
        path,
        &[st("INSERT INTO u VALUES (2)", []), st("INSERT INTO u VALUES (1)", [])],
    )
    tx(
        path,
        &[st("INSERT INTO u VALUES (3)", []), st("INSERT OR ROLLBACK INTO u VALUES (1)", [])],
    )
    tx(path, &[st("INSERT INTO u VALUES (4)", []), st("/**/ commit", [])])
    tx(path, &[st("INSERT INTO u VALUES (5); COMMIT", [])])
    match sql.query(path, &st("SELECT count(*) AS n FROM u", [])):
        Err(why): print("error: {why}")
        Ok(rows):
            match rows.get(0, "n"):
                None: print("no cell")
                Some(v): print(show(v.clone()))
    let name = Sql.quote(Untrusted("a\n.shell echo PWNED"))
    tx(path, &[sql.Statement(text: Sql("SELECT {name.raw}"), values: [])])
    tx(path, &[st(".shell echo PWNED", [])])
    tx(path, &[st("ATTACH 'other.db' AS o", [])])
    tx(path, &[st("SELECT writefile('written', 'x')", [])])
    tx("-cmd", &[st("CREATE TABLE IF NOT EXISTS v(a)", [])])
"#;

/// What the program prints after its words are stored and read back.
const EXPECTED: &str = "0.1\n-2.5\n-9223372036854775808\nblob 3\nnull\nNULL\nok
error: Runtime error near line 1: UNIQUE constraint failed: u.a (19)\n
error: Runtime error near line 1: UNIQUE constraint failed: u.a (19)\n
error: statement 1 begins or ends a transaction
error: statement 0: more than one statement
1\nok\n";

const WORDS: &[&str] = &[
    "",
    "'",
    "''",
    "x' OR '1'='1",
    "'); DROP TABLE t; --",
    "/* \"`[",
    "NULL",
    "X'00'",
    "a\n.shell echo PWNED\nb",
    "\r'\r\n.quit\r",
    "\u{1}'\u{1b}'\u{7f}'",
    "\\u0041\\\u{1}",
    "é€🙂\u{85}\u{2028}'",
    "1);\nINSERT INTO t(a) VALUES('",
    "? :a $b @c",
];

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("an empty folder");
    }
    std::fs::create_dir_all(&dir).expect("a folder");
    std::fs::write(dir.join("main.vr"), PROGRAM).expect("the program");
    dir
}

fn output(command: &mut Command) -> String {
    let out = command.output().expect("the program starts");
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

fn check(dir: &Path, printed: &str) {
    let long = "'x".repeat(20_000);
    let count = WORDS.len() + 1;
    let start = format!("ok\nsame {count} of {count}\n{EXPECTED}");
    assert!(printed.starts_with(&start), "{printed}");
    let rest: Vec<&str> = printed[start.len()..].lines().collect();
    let text = rest.join("\n");
    assert!(text.contains("syntax error"), "{printed}");
    assert!(text.contains("cannot run ATTACH in safe mode"), "{printed}");
    assert!(
        text.contains("writefile() function in safe mode"),
        "{printed}"
    );
    assert!(
        !printed.lines().any(|l| l.starts_with("PWNED")),
        "{printed}"
    );
    assert!(dir.join("-cmd").is_file() && !dir.join("written").exists());
    // What another reader of the database finds, byte for byte.
    let stored = output(Command::new("sqlite3").current_dir(dir).args([
        "-batch",
        "data.db",
        "SELECT hex(a) FROM t ORDER BY rowid",
    ]));
    let hex = |s: &str| s.bytes().map(|b| format!("{b:02X}")).collect::<String>();
    let mut expected: Vec<String> = WORDS.iter().map(|w| hex(w)).collect();
    expected.push(hex(&long));
    assert_eq!(stored.lines().collect::<Vec<_>>(), expected);
}

fn have_sqlite() -> bool {
    let found = Command::new("sqlite3").arg("--version").output().is_ok();
    if !found {
        eprintln!("skipped: sqlite3 is not installed");
    }
    found
}

fn arguments() -> Vec<String> {
    let mut words = vec!["data.db".to_string()];
    words.extend(WORDS.iter().map(|w| w.to_string()));
    words.push("'x".repeat(20_000));
    words
}

#[test]
fn interpreter_keeps_hostile_values() {
    if !have_sqlite() {
        return;
    }
    let dir = folder("sql-run");
    let printed = output(
        Command::new(env!("CARGO_BIN_EXE_veri"))
            .current_dir(&dir)
            .args(["run", "main.vr"])
            .args(arguments()),
    );
    check(&dir, &printed);
}

#[test]
fn compiled_c_keeps_hostile_values() {
    if !have_sqlite() {
        return;
    }
    let dir = folder("sql-c");
    let built = output(
        Command::new(env!("CARGO_BIN_EXE_veri"))
            .current_dir(&dir)
            .args(["build", "--target", "c", "main.vr"]),
    );
    assert!(dir.join("main").is_file(), "{built}");
    let printed = output(
        Command::new(dir.join("main"))
            .current_dir(&dir)
            .args(arguments()),
    );
    check(&dir, &printed);
}

#[test]
fn a_missing_sqlite3_is_an_error() {
    let dir = folder("sql-missing");
    let printed = output(
        Command::new(env!("CARGO_BIN_EXE_veri"))
            .current_dir(&dir)
            .env("PATH", &dir)
            .args(["run", "main.vr", "data.db"]),
    );
    assert!(printed.contains("error: cannot run `sqlite3`"), "{printed}");
}
