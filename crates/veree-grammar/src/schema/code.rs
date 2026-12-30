//! The schema of statements, expressions and views.

use super::*;

pub(super) fn stmts(def: &mut impl FnMut(&str, Value)) {
    def(
        "Stmt",
        obj(vec![
            req("kind", r("StmtKind")),
            may("blank_before", boolean()),
            may("comment", opt(r("Comment"))),
        ]),
    );
    let contract = names(&[
        "Requires",
        "Ensures",
        "Alloc",
        "Stack",
        "Invariant",
        "Decreases",
        "Trusted",
    ]);
    def(
        "StmtKind",
        one_of(vec![
            variant(
                "Let",
                obj(vec![
                    may("mutable", boolean()),
                    req("name", r("Name")),
                    may("ty", opt(r("Type"))),
                    req("value", r("Expr")),
                ]),
            ),
            variant(
                "Assign",
                obj(vec![
                    req("target", r("Expr")),
                    req("op", names(&["Set", "Add", "Sub", "Mul"])),
                    req("value", r("Expr")),
                ]),
            ),
            variant("Expr", r("Expr")),
            variant("Return", opt(r("Expr"))),
            unit("Break"),
            unit("Continue"),
            variant("Assert", r("Expr")),
            variant("Contract", tuple(vec![contract, r("Expr")])),
            variant("Examples", r("Block")),
            variant("Scope", r("Block")),
            variant("Spawn", r("Block")),
            variant("Comment", r("Comment")),
        ]),
    );
}

pub(super) fn exprs(def: &mut impl FnMut(&str, Value)) {
    let binop = names(&[
        "Add", "Sub", "Mul", "Div", "Rem", "Eq", "Ne", "Lt", "Le", "Gt", "Ge", "And", "Or",
        "Implies",
    ]);
    let e = || r("Expr");
    def(
        "ExprKind",
        one_of(vec![
            variant("Int", count()),
            variant("Float", tuple(vec![json!({ "type": "number" }), string()])),
            variant("Bool", boolean()),
            variant(
                "Str",
                list(one_of(vec![
                    variant("Text", string()),
                    variant("Expr", e()),
                ])),
            ),
            unit("Unit"),
            variant("Name", string()),
            variant("Unary", tuple(vec![names(&["Neg", "Not"]), e()])),
            variant(
                "Borrow",
                obj(vec![may("mutable", boolean()), req("inner", e())]),
            ),
            variant("Binary", tuple(vec![binop.clone(), e(), e()])),
            variant("Chain", tuple(vec![e(), list(tuple(vec![binop, e()]))])),
            variant(
                "Call",
                obj(vec![
                    req("callee", r("Name")),
                    may(
                        "args",
                        list(obj(vec![may("name", opt(r("Name"))), req("value", e())])),
                    ),
                ]),
            ),
            variant(
                "MacroCall",
                obj(vec![req("name", r("Name")), may("args", list(e()))]),
            ),
            variant(
                "Measure",
                obj(vec![
                    req("base", r("Name")),
                    req("unit", r("UnitExpr")),
                    req("arg", e()),
                ]),
            ),
            variant(
                "MethodCall",
                obj(vec![
                    req("recv", e()),
                    req("name", r("Name")),
                    may("type_args", list(r("Type"))),
                    may("args", list(e())),
                ]),
            ),
            variant("Field", tuple(vec![e(), r("Name")])),
            variant("Index", tuple(vec![e(), e()])),
            variant("Slice", tuple(vec![e(), opt(e()), opt(e())])),
            variant("Is", tuple(vec![e(), r("Name")])),
            variant("Array", list(e())),
            variant(
                "If",
                obj(vec![
                    may("branches", list(tuple(vec![e(), r("Block")]))),
                    may("else_block", opt(r("Block"))),
                ]),
            ),
            variant(
                "Match",
                obj(vec![
                    req("scrutinee", e()),
                    may("comment", opt(r("Comment"))),
                    may("arms", list(member(r("Arm")))),
                ]),
            ),
            variant(
                "For",
                obj(vec![req("kind", r("ForKind")), req("body", r("Block"))]),
            ),
            variant("Unsafe", r("Block")),
            variant("Quote", r("Block")),
            variant("Splice", e()),
            variant(
                "Lambda",
                obj(vec![
                    may("params", list(r("Param"))),
                    req("ret", opt(r("Type"))),
                    req("body", e()),
                ]),
            ),
            variant(
                "Quantified",
                obj(vec![
                    req("q", names(&["Forall", "Exists"])),
                    req("var", r("Name")),
                    req("lo", e()),
                    req("hi", e()),
                    req("body", e()),
                ]),
            ),
        ]),
    );
    def(
        "ForKind",
        one_of(vec![
            unit("Forever"),
            variant("While", e()),
            variant("Each", obj(vec![req("var", r("Name")), req("iter", e())])),
            variant(
                "Range",
                obj(vec![req("var", r("Name")), req("lo", e()), req("hi", e())]),
            ),
        ]),
    );
    def(
        "Arm",
        obj(vec![req("pattern", r("Pattern")), req("body", r("Block"))]),
    );
    def(
        "Pattern",
        one_of(vec![
            variant(
                "Variant",
                obj(vec![
                    req("name", r("Name")),
                    may(
                        "bindings",
                        opt(list(obj(vec![
                            req("field", r("Name")),
                            may("rename", opt(r("Name"))),
                        ]))),
                    ),
                ]),
            ),
            unit("Wildcard"),
        ]),
    );
}

pub(super) fn views(def: &mut impl FnMut(&str, Value)) {
    def(
        "StyleLine",
        one_of(vec![
            variant(
                "Prop",
                obj(vec![req("name", r("Name")), req("value", r("Expr"))]),
            ),
            variant("Comment", r("Comment")),
        ]),
    );
    def(
        "ViewDecl",
        obj(vec![
            req("name", r("Name")),
            may("params", list(r("Param"))),
            may("requires", list(r("Expr"))),
            may(
                "states",
                list(obj(vec![req("name", r("Name")), req("value", r("Expr"))])),
            ),
            may("invariants", list(r("Expr"))),
            may("body", list(r("ViewNode"))),
        ]),
    );
    def(
        "ViewNode",
        obj(vec![
            req("kind", r("ViewNodeKind")),
            may("blank_before", boolean()),
        ]),
    );
    let style = || may("style", opt(r("Name")));
    let nodes = || list(r("ViewNode"));
    def(
        "ViewNodeKind",
        one_of(vec![
            variant("Text", obj(vec![req("value", r("Expr")), style()])),
            variant(
                "Button",
                obj(vec![
                    req("label", r("Expr")),
                    style(),
                    req("on_click", r("Block")),
                ]),
            ),
            variant(
                "Image",
                obj(vec![req("src", r("Expr")), req("alt", r("Expr"))]),
            ),
            variant(
                "Input",
                obj(vec![req("label", r("Expr")), req("bind", r("Name"))]),
            ),
            variant(
                "Link",
                obj(vec![req("label", r("Expr")), req("to", r("Name")), style()]),
            ),
            variant(
                "Stack",
                obj(vec![
                    may("row", boolean()),
                    may("gap", opt(r("Expr"))),
                    style(),
                    may("children", nodes()),
                ]),
            ),
            variant(
                "If",
                obj(vec![
                    may("branches", list(tuple(vec![r("Expr"), nodes()]))),
                    may("otherwise", opt(nodes())),
                ]),
            ),
            variant(
                "For",
                obj(vec![
                    req("var", r("Name")),
                    req("items", r("Expr")),
                    may("hi", opt(r("Expr"))),
                    may("body", nodes()),
                ]),
            ),
            variant("Use", r("Expr")),
            variant("Comment", r("Comment")),
        ]),
    );
}
