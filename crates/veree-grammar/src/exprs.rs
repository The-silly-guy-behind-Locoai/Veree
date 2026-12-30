//! The expression, type and lexical rules of the grammar (see veree.rs):
//! expressions without precedence in a flat and a nested form, written
//! types, and names, numbers, strings and comments over characters.

use crate::grammar::*;
use crate::veree::{list, nl};

/// Expressions; `f` is "" (flat) or "-n" (nested inside brackets).
pub(crate) fn expressions(g: &mut Grammar, f: &str) {
    let w = if f.is_empty() {
        lit(" ")
    } else {
        alt(vec![lit(" "), seq(vec![nl(), star(lit(" "))])])
    };
    let n = |name: &str| r(&format!("{name}{f}"));
    let op = alt([
        "+", "-", "*", "/", "%", "^", "==", "!=", "<=", ">=", "<", ">", "and", "or", "implies",
        "is",
    ]
    .iter()
    .map(|s| lit(s))
    .collect());
    let sep = alt(vec![seq(vec![w.clone(), op, w]), lit("..")]);
    g.rule(
        &format!("expr{f}"),
        seq(vec![n("unary"), star(seq(vec![sep, n("unary")]))]),
    );
    g.rule(
        &format!("unary{f}"),
        seq(vec![
            star(alt(vec![lit("-"), lit("not "), lit("&mut "), lit("&")])),
            n("primary"),
            star(r("suffix")),
        ]),
    );
    let quant = seq(vec![
        alt(vec![lit("forall "), lit("exists ")]),
        r("ident"),
        lit(" in "),
        n("expr"),
        lit(": "),
        n("expr"),
    ]);
    // A lambda: `fn(x: i64) -> i64: x * k`.
    let param = seq(vec![r("ident"), lit(": "), r("type")]);
    let lambda = seq(vec![
        lit("fn("),
        opt(seq(vec![param.clone(), star(seq(vec![lit(", "), param]))])),
        lit(")"),
        opt(seq(vec![lit(" -> "), r("type")])),
        lit(": "),
        n("expr"),
    ]);
    g.rule(
        &format!("primary{f}"),
        alt(vec![
            r("number"),
            r("string"),
            quant,
            lambda,
            r("ident"),
            lit("()"),
            list("(", r("expr-n"), ")"),
            list("[", r("expr-n"), "]"),
            // A splice; the grammar allows it outside `quote:` too.
            seq(vec![lit("{"), r("expr-n"), lit("}")]),
        ]),
    );
    if f.is_empty() {
        let arg = seq(vec![opt(seq(vec![r("ident"), lit(": ")])), r("expr-n")]);
        let index = alt(vec![
            r("expr-n"),
            seq(vec![lit(".."), r("expr-n")]),
            seq(vec![r("expr-n"), lit("..")]),
            lit(".."),
        ]);
        g.rule(
            "suffix",
            alt(vec![
                seq(vec![lit("."), r("ident")]),
                seq(vec![lit("["), index, lit("]")]),
                list("(", arg, ")"),
                seq(vec![lit("!"), list("(", r("expr-n"), ")")]),
            ]),
        );
    }
}

pub(crate) fn types(g: &mut Grammar) {
    let targ = alt(vec![r("type"), r("unit"), r("int")]);
    g.rule(
        "type",
        alt(vec![
            seq(vec![lit("&"), opt(lit("mut ")), r("type")]),
            lit("()"),
            seq(vec![lit("["), r("type"), lit("]")]),
            seq(vec![
                lit("fn("),
                opt(seq(vec![r("type"), star(seq(vec![lit(", "), r("type")]))])),
                lit(")"),
                opt(seq(vec![lit(" -> "), r("type")])),
            ]),
            seq(vec![
                r("ident"),
                opt(seq(vec![lit("."), r("ident")])),
                opt(seq(vec![
                    lit("["),
                    targ.clone(),
                    star(seq(vec![lit(", "), targ])),
                    lit("]"),
                ])),
            ]),
        ]),
    );
    let factor = alt(vec![
        seq(vec![
            r("ident"),
            opt(seq(vec![lit("^"), opt(lit("-")), r("int")])),
        ]),
        seq(vec![lit("("), r("unit"), lit(")")]),
        lit("1"),
    ]);
    g.rule(
        "unit",
        seq(vec![
            factor.clone(),
            star(seq(vec![alt(vec![lit("*"), lit("/")]), factor])),
        ]),
    );
}

pub(crate) fn lexical(g: &mut Grammar) {
    g.rule(
        "ident",
        seq(vec![
            class(&[('a', 'z'), ('A', 'Z'), ('_', '_')]),
            star(class(&[('a', 'z'), ('A', 'Z'), ('0', '9'), ('_', '_')])),
        ]),
    );
    g.rule(
        "dotted",
        seq(vec![r("ident"), star(seq(vec![lit("."), r("ident")]))]),
    );
    let digits = plus(class(&[('0', '9')]));
    g.rule("int", digits.clone());
    g.rule(
        "number",
        seq(vec![
            digits.clone(),
            opt(seq(vec![lit("."), digits.clone()])),
            opt(seq(vec![
                class(&[('e', 'e'), ('E', 'E')]),
                opt(class(&[('+', '+'), ('-', '-')])),
                digits,
            ])),
        ]),
    );
    let escape = seq(vec![
        lit("\\"),
        class(&[
            ('n', 'n'),
            ('t', 't'),
            ('r', 'r'),
            ('\\', '\\'),
            ('"', '"'),
            ('{', '{'),
            ('}', '}'),
        ]),
    ]);
    g.rule(
        "string",
        seq(vec![
            lit("\""),
            star(alt(vec![
                not("\"\\{}\n"),
                escape,
                seq(vec![lit("{"), r("expr"), lit("}")]),
            ])),
            lit("\""),
        ]),
    );
    g.rule("comment", seq(vec![lit("#"), star(not("\n"))]));
}
