//! The grammar of Veri source in canonical layout, over characters.
//!
//! Indentation is part of the grammar: a statement at depth d starts with
//! 4d spaces, so the rules for statements and blocks come once per depth,
//! up to [`MAX_DEPTH`]. Expressions are written without precedence (an
//! operand, then any number of operator and operand pairs): every valid
//! expression matches, and so does no malformed one, which is what a
//! decoder needs. Expressions come in two forms: flat (on one line) and
//! nested (inside brackets, where the formatter may break lines).
//!
//! The grammar accepts every program `veri fmt` prints (tested on every
//! formatted file in the repository); it also accepts some that the
//! checker rejects, such as keywords used as names.

use crate::grammar::*;

/// The deepest statement the grammar allows. A function body is depth 1.
pub const MAX_DEPTH: usize = 8;

/// The grammar; its first rule is `root`, a whole file.
pub fn veri() -> Grammar {
    let mut g = Grammar::default();
    items(&mut g);
    crate::views::views(&mut g);
    for d in 0..=MAX_DEPTH {
        statements(&mut g, d);
    }
    expressions(&mut g, "");
    expressions(&mut g, "-n");
    types(&mut g);
    lexical(&mut g);
    g
}

fn ind(d: usize) -> E {
    lit(&"    ".repeat(d))
}

fn nl() -> E {
    lit("\n")
}

fn trailing() -> E {
    opt(seq(vec![lit("  "), r("comment")]))
}

/// `open items close`, where items are separated by `, ` or broken over
/// lines (with a trailing comma, as the formatter writes them).
fn list(open: &str, item: E, close: &str) -> E {
    let lead = opt(seq(vec![nl(), star(lit(" "))]));
    let sep = alt(vec![lit(", "), seq(vec![lit(","), nl(), star(lit(" "))])]);
    let trail = opt(seq(vec![opt(lit(",")), nl(), star(lit(" "))]));
    seq(vec![
        lit(open),
        opt(seq(vec![
            lead,
            item.clone(),
            star(seq(vec![sep, item])),
            trail,
        ])),
        lit(close),
    ])
}

fn items(g: &mut Grammar) {
    g.rule("root", star(alt(vec![nl(), r("item")])));
    g.rule(
        "item",
        alt(vec![
            seq(vec![r("comment"), nl()]),
            seq(vec![lit("@level "), r("ident"), nl()]),
            seq(vec![lit("module "), r("dotted"), trailing(), nl()]),
            seq(vec![lit("use "), r("dotted"), trailing(), nl()]),
            seq(vec![
                star(seq(vec![lit("@"), r("ident"), nl()])),
                opt(lit("pub ")),
                r("type-decl"),
            ]),
            seq(vec![opt(lit("pub ")), r("fn-0")]),
            seq(vec![lit("test "), r("string"), r("block-0")]),
            seq(vec![opt(lit("pub ")), lit("macro "), r("fn-0")]),
            seq(vec![
                opt(lit("pub ")),
                lit("macro "),
                r("ident"),
                list("(", r("ident"), ")"),
                alt(vec![
                    seq(vec![lit(" = "), r("expr"), trailing(), nl()]),
                    r("block-0"),
                ]),
            ]),
            r("style-decl"),
            r("view-decl"),
            r("impl"),
            r("trait"),
        ]),
    );
    let field_line = seq(vec![
        star(nl()),
        ind(1),
        alt(vec![
            r("comment"),
            seq(vec![r("ident"), lit(": "), r("type"), trailing()]),
        ]),
        nl(),
    ]);
    g.rule(
        "type-decl",
        seq(vec![
            lit("type "),
            r("ident"),
            opt(r("state-params")),
            alt(vec![
                seq(vec![lit(":"), trailing(), nl(), plus(field_line)]),
                seq(vec![lit(" = "), r("type-rhs"), trailing(), nl()]),
            ]),
        ]),
    );
    let state_param = seq(vec![
        r("ident"),
        opt(seq(vec![
            lit(": "),
            r("ident"),
            star(seq(vec![lit(" or "), r("ident")])),
        ])),
    ]);
    g.rule(
        "state-params",
        seq(vec![
            lit("["),
            state_param.clone(),
            star(seq(vec![lit(", "), state_param])),
            lit("]"),
        ]),
    );
    let field = seq(vec![r("ident"), lit(": "), r("type")]);
    let variant = seq(vec![
        r("ident"),
        opt(seq(vec![
            lit("("),
            field.clone(),
            star(seq(vec![lit(", "), field])),
            lit(")"),
        ])),
    ]);
    g.rule(
        "type-rhs",
        alt(vec![
            lit("unit"),
            seq(vec![lit("distinct "), r("type")]),
            seq(vec![r("type"), lit(" where "), r("expr")]),
            seq(vec![variant.clone(), star(seq(vec![lit(" or "), variant]))]),
        ]),
    );
    let tparam = seq(vec![
        r("ident"),
        opt(seq(vec![
            lit(": "),
            r("ident"),
            star(seq(vec![lit(" + "), r("ident")])),
        ])),
    ]);
    g.rule(
        "type-params",
        seq(vec![
            lit("["),
            tparam.clone(),
            star(seq(vec![lit(", "), tparam])),
            lit("]"),
        ]),
    );
    let param = alt(vec![
        lit("&mut self"),
        lit("self"),
        seq(vec![r("ident"), lit(": "), r("type")]),
    ]);
    g.rule("params", list("(", param, ")"));
    g.rule(
        "fn-head",
        seq(vec![
            lit("fn "),
            r("ident"),
            opt(r("type-params")),
            r("params"),
            opt(seq(vec![lit(" -> "), r("type")])),
            opt(seq(vec![
                lit(" ! "),
                r("ident"),
                star(seq(vec![lit(", "), r("ident")])),
            ])),
        ]),
    );
    for d in 0..2 {
        g.rule(
            &format!("fn-{d}"),
            seq(vec![r("fn-head"), r(&format!("block-{d}"))]),
        );
    }
    let method = seq(vec![
        star(nl()),
        ind(1),
        alt(vec![
            seq(vec![r("comment"), nl()]),
            seq(vec![opt(lit("pub ")), r("fn-1")]),
        ]),
    ]);
    g.rule(
        "impl",
        seq(vec![
            lit("impl "),
            r("ident"),
            opt(seq(vec![lit(" for "), r("ident")])),
            opt(r("type-params")),
            lit(":"),
            trailing(),
            nl(),
            plus(method),
        ]),
    );
    let member = seq(vec![
        star(nl()),
        ind(1),
        alt(vec![
            seq(vec![r("comment"), nl()]),
            seq(vec![
                lit("fn "),
                r("ident"),
                r("params"),
                opt(seq(vec![lit(" -> "), r("type")])),
                nl(),
            ]),
            seq(vec![lit("law "), r("ident"), r("params"), r("block-1")]),
        ]),
    ]);
    g.rule(
        "trait",
        seq(vec![
            lit("trait "),
            r("ident"),
            lit(":"),
            trailing(),
            nl(),
            plus(member),
        ]),
    );
}

/// The statement rules for depth `d`: `block-d` (a `:` and the block that
/// follows a header at depth d), `stmt-d`, `if-d`, `match-d`, `for-d`.
fn statements(g: &mut Grammar, d: usize) {
    let inline = seq(vec![lit(" "), r("simple"), trailing(), nl()]);
    let block = if d < MAX_DEPTH {
        let line = seq(vec![
            star(nl()),
            ind(d + 1),
            alt(vec![
                seq(vec![r("comment"), nl()]),
                r(&format!("stmt-{}", d + 1)),
            ]),
        ]);
        seq(vec![
            lit(":"),
            alt(vec![inline, seq(vec![trailing(), nl(), plus(line)])]),
        ])
    } else {
        seq(vec![lit(":"), inline])
    };
    g.rule(&format!("block-{d}"), block);
    if d == 0 {
        return;
    }
    let block_d = r(&format!("block-{d}"));
    let mut kinds = vec![
        r(&format!("if-{d}")),
        r(&format!("for-{d}")),
        seq(vec![lit("unsafe"), block_d.clone()]),
        seq(vec![lit("quote"), block_d.clone()]),
    ];
    if d < MAX_DEPTH {
        kinds.push(r(&format!("match-{d}")));
    }
    let bexpr = alt(kinds);
    let head = alt(vec![
        seq(vec![
            alt(vec![lit("let "), lit("var ")]),
            r("ident"),
            opt(seq(vec![lit(": "), r("type")])),
            lit(" = "),
        ]),
        lit("return "),
        seq(vec![r("expr"), r("assign-op")]),
    ]);
    g.rule(
        &format!("stmt-{d}"),
        alt(vec![
            seq(vec![r("simple"), trailing(), nl()]),
            seq(vec![lit("examples"), block_d.clone()]),
            seq(vec![lit("scope"), block_d.clone()]),
            seq(vec![lit("spawn"), block_d.clone()]),
            seq(vec![opt(head), bexpr]),
        ]),
    );
    g.rule(
        &format!("if-{d}"),
        seq(vec![
            lit("if "),
            r("expr"),
            block_d.clone(),
            star(seq(vec![ind(d), lit("elif "), r("expr"), block_d.clone()])),
            opt(seq(vec![ind(d), lit("else"), block_d.clone()])),
        ]),
    );
    if d < MAX_DEPTH {
        let arm = seq(vec![
            star(nl()),
            ind(d + 1),
            alt(vec![
                seq(vec![r("comment"), nl()]),
                seq(vec![r("pattern"), r(&format!("block-{}", d + 1))]),
            ]),
        ]);
        g.rule(
            &format!("match-{d}"),
            seq(vec![
                lit("match "),
                r("expr"),
                lit(":"),
                trailing(),
                nl(),
                plus(arm),
            ]),
        );
    }
    g.rule(
        &format!("for-{d}"),
        seq(vec![
            lit("for"),
            opt(alt(vec![
                seq(vec![lit(" "), r("ident"), lit(" in "), r("expr")]),
                seq(vec![lit(" "), r("expr")]),
            ])),
            block_d,
        ]),
    );
    if d == 1 {
        shared_statements(g);
    }
}

/// Rules used at every depth.
fn shared_statements(g: &mut Grammar) {
    g.rule(
        "simple",
        alt(vec![
            seq(vec![
                alt(vec![lit("let "), lit("var ")]),
                r("ident"),
                opt(seq(vec![lit(": "), r("type")])),
                lit(" = "),
                r("expr"),
            ]),
            seq(vec![lit("return"), opt(seq(vec![lit(" "), r("expr")]))]),
            lit("break"),
            lit("continue"),
            seq(vec![lit("assert "), r("expr")]),
            seq(vec![lit("ensures alloc "), r("int")]),
            seq(vec![
                alt(vec![
                    lit("requires "),
                    lit("ensures "),
                    lit("invariant "),
                    lit("decreases "),
                    lit("trusted ensures "),
                ]),
                r("expr"),
            ]),
            seq(vec![r("expr"), opt(seq(vec![r("assign-op"), r("expr")]))]),
        ]),
    );
    g.rule(
        "assign-op",
        alt(vec![lit(" = "), lit(" += "), lit(" -= "), lit(" *= ")]),
    );
    let binding = seq(vec![r("ident"), opt(seq(vec![lit(": "), r("ident")]))]);
    g.rule(
        "pattern",
        alt(vec![
            lit("_"),
            seq(vec![
                r("ident"),
                opt(seq(vec![
                    lit("("),
                    binding.clone(),
                    star(seq(vec![lit(", "), binding])),
                    lit(")"),
                ])),
            ]),
        ]),
    );
}

/// Expressions; `f` is "" (flat) or "-n" (nested inside brackets).
fn expressions(g: &mut Grammar, f: &str) {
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
    g.rule(
        &format!("primary{f}"),
        alt(vec![
            r("number"),
            r("string"),
            quant,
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

fn types(g: &mut Grammar) {
    let targ = alt(vec![r("type"), r("unit"), r("int")]);
    g.rule(
        "type",
        alt(vec![
            seq(vec![lit("&"), opt(lit("mut ")), r("type")]),
            lit("()"),
            seq(vec![lit("["), r("type"), lit("]")]),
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

fn lexical(g: &mut Grammar) {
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
