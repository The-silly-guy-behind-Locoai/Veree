use super::*;

fn ok(src: &str) -> String {
    match parse(src) {
        Ok(ast) => veree_ast::dump_ast(&ast),
        Err(d) => panic!("parse failed: {d:?}"),
    }
}

fn err(src: &str) -> &'static str {
    match parse(src) {
        Ok(_) => panic!("expected an error"),
        Err(d) => d[0].code.id,
    }
}

#[test]
fn parses_max_of() {
    let src = "fn max_of(xs: [i32]) -> i32:
    requires xs.len > 0
    ensures forall j in 0..xs.len: result >= xs[j]
    var best = xs[0]
    for i in 1..xs.len:
        invariant forall j in 0..i: best >= xs[j]
        if xs[i] > best: best = xs[i]
    best
";
    let dump = ok(src);
    assert!(dump.contains("Fn max_of(xs: [i32]) -> i32"));
    assert!(dump.contains("Forall j"));
    assert!(dump.contains("For range i"));
}

#[test]
fn chained_comparison() {
    let dump = ok("fn f(lo: i64, x: i64, hi: i64) -> bool: lo <= x <= hi\n");
    assert!(dump.contains("Chain <= <="));
}

#[test]
fn if_as_value() {
    let dump = ok("fn f(x: i32) -> i32:\n    let y = if x > 0: 1\n    else: 2\n    y\n");
    assert!(dump.contains("Else"));
}

#[test]
fn rejected_forms() {
    assert_eq!(err("fn f():\n    while true:\n        ()\n"), "V0011");
    assert_eq!(err("fn f():\n    x++\n"), "V0019");
    assert_eq!(err("fn F():\n    ()\n"), "V0012");
    assert_eq!(err("fn f():\n    let x = 1\n    requires x > 0\n"), "V0014");
    assert_eq!(err("fn f():\n    1 = 2\n"), "V0017");
    assert_eq!(err("fn f():\n    print(if a: 1)\n"), "V0015");
    assert_eq!(err("ghost fn f():\n    ()\n"), "V0013");
}
