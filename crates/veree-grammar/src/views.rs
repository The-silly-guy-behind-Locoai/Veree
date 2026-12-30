//! The grammar of `style` and `view` declarations. View nodes, like
//! statements, come once per depth.

use crate::grammar::*;
use crate::veree::MAX_DEPTH;

fn ind(d: usize) -> E {
    lit(&"    ".repeat(d))
}

fn nl() -> E {
    lit("\n")
}

pub fn views(g: &mut Grammar) {
    let prop = seq(vec![
        star(nl()),
        ind(1),
        alt(vec![
            r("comment"),
            seq(vec![r("ident"), lit(": "), r("expr")]),
        ]),
        nl(),
    ]);
    g.rule(
        "style-decl",
        seq(vec![
            alt(vec![
                seq(vec![opt(lit("pub ")), lit("style "), r("ident")]),
                lit("theme"),
            ]),
            lit(":"),
            nl(),
            plus(prop),
        ]),
    );
    let rule = |word: &str| seq(vec![ind(1), lit(word), r("expr"), nl()]);
    let state = seq(vec![
        ind(1),
        lit("state "),
        r("ident"),
        lit(" = "),
        r("expr"),
        nl(),
    ]);
    g.rule(
        "view-decl",
        seq(vec![
            opt(lit("pub ")),
            lit("view "),
            r("ident"),
            r("params"),
            lit(":"),
            nl(),
            star(rule("requires ")),
            star(state),
            star(rule("invariant ")),
            plus(seq(vec![star(nl()), ind(1), r("vnode-1")])),
        ]),
    );
    // A style or view, maybe from a module: `card`, `parts.card`.
    g.rule(
        "ui-name",
        seq(vec![r("ident"), opt(seq(vec![lit("."), r("ident")]))]),
    );
    let style = opt(seq(vec![lit(" style: "), r("ui-name")]));
    g.rule(
        "vleaf",
        alt(vec![
            seq(vec![lit("text "), r("expr"), style.clone()]),
            seq(vec![lit("image "), r("expr"), lit(" alt: "), r("expr")]),
            seq(vec![lit("input "), r("expr"), lit(" bind: "), r("ident")]),
            seq(vec![
                lit("link "),
                r("expr"),
                lit(" to: "),
                r("ui-name"),
                style.clone(),
            ]),
            r("expr"),
        ]),
    );
    g.rule(
        "stack-head",
        seq(vec![
            alt(vec![lit("column"), lit("row")]),
            opt(seq(vec![
                lit("("),
                alt(vec![
                    seq(vec![
                        lit("gap: "),
                        r("expr"),
                        opt(seq(vec![lit(", style: "), r("ui-name")])),
                    ]),
                    seq(vec![lit("style: "), r("ui-name")]),
                ]),
                lit(")"),
            ])),
        ]),
    );
    for d in 1..=MAX_DEPTH {
        nodes(g, d, style.clone());
    }
}

fn nodes(g: &mut Grammar, d: usize, style: E) {
    let inline = seq(vec![lit(" "), r("vleaf"), nl()]);
    let vblock = if d < MAX_DEPTH {
        let line = seq(vec![star(nl()), ind(d + 1), r(&format!("vnode-{}", d + 1))]);
        seq(vec![
            lit(":"),
            alt(vec![inline, seq(vec![nl(), plus(line)])]),
        ])
    } else {
        seq(vec![lit(":"), inline])
    };
    g.rule(&format!("vblock-{d}"), vblock);
    let vblock = r(&format!("vblock-{d}"));
    g.rule(
        &format!("vnode-{d}"),
        alt(vec![
            seq(vec![r("comment"), nl()]),
            seq(vec![r("vleaf"), nl()]),
            seq(vec![
                lit("button "),
                r("expr"),
                style,
                lit(" on click"),
                r(&format!("block-{d}")),
            ]),
            seq(vec![r("stack-head"), vblock.clone()]),
            seq(vec![
                lit("if "),
                r("expr"),
                vblock.clone(),
                star(seq(vec![ind(d), lit("elif "), r("expr"), vblock.clone()])),
                opt(seq(vec![ind(d), lit("else"), vblock.clone()])),
            ]),
            seq(vec![
                lit("for "),
                r("ident"),
                lit(" in "),
                r("expr"),
                opt(seq(vec![lit(".."), r("expr")])),
                vblock,
            ]),
        ]),
    );
}
