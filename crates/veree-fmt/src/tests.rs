use super::*;

fn fmt(src: &str) -> String {
    let once = format_source(src).unwrap_or_else(|d| panic!("parse failed: {d:?}"));
    let twice = format_source(&once).unwrap_or_else(|d| panic!("reparse failed: {d:?}\n{once}"));
    assert_eq!(once, twice, "formatting is not idempotent");
    once
}

#[test]
fn rewrites_compound_assignment() {
    let out = fmt("fn f():\n    var x = 1\n    x = x + 2\n    x = x - (1 - 2)\n    x = 2 + x\n");
    assert_eq!(
        out,
        "fn f():\n    var x = 1\n    x += 2\n    x -= 1 - 2\n    x = 2 + x\n"
    );
}

#[test]
fn removes_final_return() {
    let out = fmt("fn f(x: i32) -> i32:\n    if x > 0:\n        return 1\n    return 2\n");
    assert_eq!(out, "fn f(x: i32) -> i32:\n    if x > 0: return 1\n    2\n");
    let out =
        fmt("fn g(x: i32) -> i32:\n    if x > 0:\n        return 1\n    else:\n        return 2\n");
    assert_eq!(out, "fn g(x: i32) -> i32:\n    if x > 0: 1\n    else: 2\n");
}

#[test]
fn one_statement_blocks_join_header() {
    let out = fmt("fn f(x: i64) -> i64:\n    if x < 0:\n        -x\n    else:\n        x\n");
    assert_eq!(out, "fn f(x: i64) -> i64:\n    if x < 0: -x\n    else: x\n");
}

#[test]
fn removes_redundant_parens_and_unit_return() {
    let out = fmt(
        "fn f(a: i32, b: i32) -> ():\n    let c = ((a + b)) * (a)\n    let d = a + (b * 2)\n    print(c)\n",
    );
    assert_eq!(
        out,
        "fn f(a: i32, b: i32):\n    let c = (a + b) * a\n    let d = a + b * 2\n    print(c)\n"
    );
}

#[test]
fn keeps_comments_and_blank_lines() {
    let src = "# top\n\n## Doc for f.\nfn f():  # header\n    # inside\n    let x = 1  # trailing\n\n    print(x)\ntype P:\n    x: i32  # field\n";
    let out = fmt(src);
    assert_eq!(
        out,
        "# top\n\n## Doc for f.\nfn f():  # header\n    # inside\n    let x = 1  # trailing\n\n    print(x)\n\ntype P:\n    x: i32  # field\n"
    );
}

#[test]
fn match_and_quantifiers() {
    let src = "fn f(s: Shape) -> f64:\n    ensures (forall i in 0..3: i >= 0) and true\n    match s:\n        Circle(r):\n            r\n        Rect(w, h): w * h\n";
    let out = fmt(src);
    assert!(out.contains("        Circle(r): r\n"));
    assert!(out.contains("ensures (forall i in 0..3: i >= 0) and true"));
}

#[test]
fn strings_are_reescaped() {
    let out = fmt("fn f():\n    print(\"a\\tb {1 + 2} \\{x\\}\")\n");
    assert_eq!(out, "fn f(): print(\"a\\tb {1 + 2} \\{x\\}\")\n");
}

#[test]
fn long_lists_are_broken_one_item_per_line() {
    let src = "fn f():\n    let xs = [first_function_name(1, 2, 3), second_function_name(4, 5, 6), third_one(7)]\n    print(xs.len)\n";
    let out = fmt(src);
    assert_eq!(
        out,
        "fn f():\n    let xs = [\n        first_function_name(1, 2, 3),\n        second_function_name(4, 5, 6),\n        third_one(7),\n    ]\n    print(xs.len)\n"
    );
    // Broken lists join again when they fit.
    assert_eq!(
        fmt("fn f(): print(g(\n    1,\n    2,\n))\n"),
        "fn f(): print(g(1, 2))\n"
    );
    // Items that are still too long are broken in turn; named arguments
    // keep their names.
    let src = "fn f():\n    let r = Rectangle(corner: Point(x: 1000000000000, y: 2000000000000, z: 3000000000000), width: 4)\n";
    assert_eq!(
        fmt(src),
        "fn f():\n    let r = Rectangle(\n        corner: Point(x: 1000000000000, y: 2000000000000, z: 3000000000000),\n        width: 4,\n    )\n"
    );
    assert_eq!(fmt(&out), out);
}
