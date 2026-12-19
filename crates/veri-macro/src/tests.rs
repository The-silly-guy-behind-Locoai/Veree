use super::*;

fn expanded(src: &str) -> Result<String, Vec<&'static str>> {
    let ast = veri_parser::parse(src).expect("parses");
    match expand(&[ast], &[vec![]]) {
        Ok(out) => Ok(veri_ast::dump_ast(&out[0])),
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
