use super::*;

fn expanded(src: &str) -> Result<String, Vec<&'static str>> {
    let ast = veree_parser::parse(src).expect("parses");
    let file = veree_diagnostics::SourceFile::new("t.vr", src);
    match expand(&[ast], &[vec![]], &[String::new()], &Sources::one(file)) {
        Ok(out) => Ok(veree_ast::dump_ast(&out[0])),
        Err(d) => Err(d.iter().map(|d| d.code.id).collect()),
    }
}

#[test]
fn expression_macro_keeps_the_tree() {
    let out = expanded("macro square(x) = x * x\n\nfn f(n: i64) -> i64: square!(n + 1)\n").unwrap();
    assert!(!out.contains("MacroCall"));
    assert!(out.contains("Binary *\n      Binary +"), "{out}");
}

#[test]
fn block_macro_splices_and_renames() {
    let src = "macro swap(a, b):\n    let t = a\n    a = b\n    b = t\n\nfn f():\n    var t = 1\n    var u = 2\n    swap!(t, u)\n";
    let out = expanded(src).unwrap();
    assert!(out.contains("Let t__1"), "{out}");
    assert!(out.contains("Name t\n"), "{out}");
}

#[test]
fn errors() {
    assert_eq!(
        expanded("fn f() -> i64: nope!(1)\n").unwrap_err(),
        ["V0159"]
    );
    assert_eq!(
        expanded("macro m(x) = x\n\nfn f() -> i64: m!(1, 2)\n").unwrap_err(),
        ["V0160"]
    );
    assert_eq!(
        expanded("macro m(x) = m!(x)\n\nfn f() -> i64: m!(1)\n").unwrap_err()[0],
        "V0160"
    );
    let block_as_value = "macro m(x):\n    print(x)\n\nfn f():\n    let y = m!(1)\n";
    assert_eq!(expanded(block_as_value).unwrap_err(), ["V0160"]);
}

#[test]
fn code_macro_runs_on_the_argument_text() {
    let src =
        "macro fn twice(e: Str) -> Str: \"{e} + {e}\"\n\nfn f(n: i64) -> i64: twice!(n * 2)\n";
    let out = expanded(src).unwrap();
    assert!(out.contains("Binary +\n      Binary *"), "{out}");
    let lines =
        "macro fn show(e: Str) -> Str: \"let v = {e}\\nprint(v)\"\n\nfn f():\n    show!(1)\n";
    let out = expanded(lines).unwrap();
    assert!(out.contains("Let v__1"), "{out}");
}

#[test]
fn code_macro_errors() {
    let not_str = "macro fn m(e: i64) -> Str: \"1\"\n\nfn f() -> i64: m!(1)\n";
    assert_eq!(expanded(not_str).unwrap_err(), ["V0160"]);
    let bad_text = "macro fn m(e: Str) -> Str: \"(\"\n\nfn f() -> i64: m!(1)\n";
    assert_eq!(expanded(bad_text).unwrap_err(), ["V0160"]);
    let traps = "macro fn m(e: Str) -> Str:\n    assert e.len > 5\n    e\n\nfn f() -> i64: m!(1)\n";
    assert_eq!(expanded(traps).unwrap_err(), ["V0160"]);
    let wrong_type = "macro fn m(e: Str) -> Str: 1\n\nfn f() -> i64: m!(1)\n";
    assert_eq!(expanded(wrong_type).unwrap_err(), ["V0103"]);
}
