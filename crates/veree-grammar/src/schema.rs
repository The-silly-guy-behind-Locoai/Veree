//! A JSON Schema (draft 2020-12) of the syntax tree as JSON, the form
//! `veree ast --json` writes and `veree fmt --from-json` reads (veree-ast
//! src/json.rs). It follows serde's layout of the AST types: a struct is
//! an object, a unit variant a string, any other variant an object with
//! one key, a tuple an array. A child node sits where it is used, as
//! `{"expr": ...}`, `{"block": ...}` or `{"type": ...}`. A field that is
//! an `Option`, or that has a default, may be left out.
//!
//! The schema is written out by hand next to the types; a test checks
//! the tree of every program in the repository against it.

use serde_json::{Map, Value, json};

mod code;
use code::{exprs, stmts, views};

/// A field of an object: its name, its schema, and whether it is needed.
struct F(&'static str, Value, bool);

/// A field that must be there.
fn req(name: &'static str, v: Value) -> F {
    F(name, v, true)
}

/// A field that may be left out (an `Option` or a list with a default).
fn may(name: &'static str, v: Value) -> F {
    F(name, v, false)
}

fn r(def: &str) -> Value {
    json!({ "$ref": format!("#/$defs/{def}") })
}

fn obj(fields: Vec<F>) -> Value {
    let mut props = Map::new();
    let mut required = Vec::new();
    for F(name, v, needed) in fields {
        props.insert(name.into(), v);
        if needed {
            required.push(Value::from(name));
        }
    }
    json!({
        "type": "object",
        "properties": props,
        "required": required,
        "additionalProperties": false,
    })
}

/// A variant with data: `{"Name": v}`.
fn variant(name: &'static str, v: Value) -> Value {
    obj(vec![req(name, v)])
}

/// A variant without data: `"Name"`.
fn unit(name: &str) -> Value {
    json!({ "const": name })
}

fn tuple(items: Vec<Value>) -> Value {
    let n = items.len();
    json!({ "type": "array", "prefixItems": items, "items": false, "minItems": n })
}

fn list(v: Value) -> Value {
    json!({ "type": "array", "items": v })
}

fn opt(v: Value) -> Value {
    json!({ "anyOf": [v, { "type": "null" }] })
}

fn one_of(vs: Vec<Value>) -> Value {
    json!({ "oneOf": vs })
}

fn string() -> Value {
    json!({ "type": "string" })
}

fn boolean() -> Value {
    json!({ "type": "boolean" })
}

fn count() -> Value {
    json!({ "type": "integer", "minimum": 0 })
}

fn names(list_of: &[&str]) -> Value {
    one_of(list_of.iter().map(|n| unit(n)).collect())
}

/// `Member<T>`: an item with its comment, or a comment line.
fn member(item: Value) -> Value {
    one_of(vec![
        variant(
            "Item",
            obj(vec![
                req("item", item),
                may("blank_before", boolean()),
                may("comment", opt(r("Comment"))),
            ]),
        ),
        variant(
            "Comment",
            obj(vec![
                req("comment", r("Comment")),
                may("blank_before", boolean()),
            ]),
        ),
    ])
}

/// The schema, as pretty JSON.
pub fn json_schema() -> String {
    let mut defs = Map::new();
    let mut def = |name: &str, v: Value| {
        defs.insert(name.into(), v);
    };
    def("Name", obj(vec![req("text", string())]));
    def(
        "Comment",
        obj(vec![req("text", string()), may("doc", boolean())]),
    );
    def("Expr", obj(vec![req("expr", r("ExprKind"))]));
    def("Block", obj(vec![req("block", r("BlockBody"))]));
    def("Type", obj(vec![req("type", r("TypeKind"))]));
    def(
        "BlockBody",
        obj(vec![
            may("stmts", list(r("Stmt"))),
            may("header_comment", opt(r("Comment"))),
        ]),
    );
    items(&mut def);
    types(&mut def);
    stmts(&mut def);
    exprs(&mut def);
    views(&mut def);
    let schema = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Veree syntax tree",
        "description": "A Veree program as `veree ast --json` writes it and `veree fmt --from-json` reads it.",
        "type": "object",
        "properties": { "items": list(r("Item")) },
        "additionalProperties": false,
        "$defs": defs,
    });
    serde_json::to_string_pretty(&schema).expect("the schema serializes") + "\n"
}

fn items(def: &mut impl FnMut(&str, Value)) {
    def(
        "Item",
        obj(vec![
            req("kind", r("ItemKind")),
            may("attrs", list(r("Name"))),
            may("public", boolean()),
            may("blank_before", boolean()),
        ]),
    );
    let comment = || may("comment", opt(r("Comment")));
    let params = || may("params", list(r("Name")));
    def(
        "ItemKind",
        one_of(vec![
            variant("Level", r("Name")),
            variant("Module", obj(vec![req("path", r("Name")), comment()])),
            variant("Use", obj(vec![req("path", r("Name")), comment()])),
            variant("Fn", r("FnDecl")),
            variant(
                "Struct",
                obj(vec![
                    req("name", r("Name")),
                    params(),
                    may("states", list(list(r("Name")))),
                    comment(),
                    may("fields", list(member(r("Field")))),
                ]),
            ),
            variant(
                "Sum",
                obj(vec![
                    req("name", r("Name")),
                    params(),
                    may("variants", list(r("Variant"))),
                ]),
            ),
            variant(
                "Distinct",
                obj(vec![
                    req("name", r("Name")),
                    req("base", r("Type")),
                    may("pred", opt(r("Expr"))),
                ]),
            ),
            variant("Unit", obj(vec![req("name", r("Name"))])),
            variant(
                "Trait",
                obj(vec![
                    req("name", r("Name")),
                    comment(),
                    may("members", list(member(r("TraitItem")))),
                ]),
            ),
            variant(
                "Impl",
                obj(vec![
                    req("target", r("Name")),
                    params(),
                    may("trait_name", opt(r("Name"))),
                    comment(),
                    may("fns", list(member(r("FnDecl")))),
                ]),
            ),
            variant(
                "Style",
                obj(vec![
                    req("name", r("Name")),
                    may("lines", list(r("StyleLine"))),
                ]),
            ),
            variant("Theme", obj(vec![may("lines", list(r("StyleLine")))])),
            variant("View", r("ViewDecl")),
            variant(
                "Test",
                obj(vec![
                    req("name", string()),
                    may("params", list(r("Param"))),
                    req("body", r("Block")),
                ]),
            ),
            variant(
                "Macro",
                obj(vec![
                    req("name", r("Name")),
                    params(),
                    req(
                        "body",
                        one_of(vec![
                            variant("Expr", r("Expr")),
                            variant("Block", r("Block")),
                            variant("Code", r("FnDecl")),
                        ]),
                    ),
                    comment(),
                ]),
            ),
            variant(
                "Extern",
                obj(vec![
                    req("library", r("Name")),
                    may("header", opt(r("Name"))),
                    comment(),
                    may("members", list(member(r("ExternItem")))),
                ]),
            ),
            variant("Comment", r("Comment")),
        ]),
    );
    def(
        "ExternItem",
        one_of(vec![
            variant(
                "Type",
                obj(vec![may("public", boolean()), req("name", r("Name"))]),
            ),
            variant(
                "Fn",
                obj(vec![
                    may("public", boolean()),
                    may("pure", boolean()),
                    req("decl", r("FnDecl")),
                ]),
            ),
        ]),
    );
    def(
        "FnDecl",
        obj(vec![
            may("public", boolean()),
            req("name", r("Name")),
            may("type_params", list(r("Name"))),
            may("bounds", list(list(r("Name")))),
            may("params", list(r("Param"))),
            may("ret", opt(r("Type"))),
            may("effects", list(r("Name"))),
            req("body", r("Block")),
        ]),
    );
    def(
        "Param",
        obj(vec![
            req("name", r("Name")),
            may("mut_self", boolean()),
            may("ty", opt(r("Type"))),
        ]),
    );
    def(
        "Field",
        obj(vec![req("name", r("Name")), req("ty", r("Type"))]),
    );
    def(
        "Variant",
        obj(vec![
            req("name", r("Name")),
            may("fields", opt(list(r("Field")))),
        ]),
    );
    def(
        "TraitItem",
        one_of(vec![
            variant(
                "Sig",
                obj(vec![
                    req("name", r("Name")),
                    may("params", list(r("Param"))),
                    may("ret", opt(r("Type"))),
                ]),
            ),
            variant(
                "Law",
                obj(vec![
                    req("name", r("Name")),
                    may("params", list(r("Param"))),
                    req("body", r("Block")),
                ]),
            ),
        ]),
    );
}

fn types(def: &mut impl FnMut(&str, Value)) {
    def(
        "TypeKind",
        one_of(vec![
            variant(
                "Named",
                obj(vec![req("name", r("Name")), may("args", list(r("Type")))]),
            ),
            variant("Array", r("Type")),
            variant(
                "Ref",
                obj(vec![may("mutable", boolean()), req("inner", r("Type"))]),
            ),
            variant(
                "Measure",
                obj(vec![req("base", r("Name")), req("unit", r("UnitExpr"))]),
            ),
            variant("Number", count()),
            unit("Unit"),
            variant(
                "Fn",
                obj(vec![
                    may("params", list(r("Type"))),
                    req("ret", opt(r("Type"))),
                ]),
            ),
        ]),
    );
    def(
        "UnitExpr",
        obj(vec![may(
            "factors",
            list(tuple(vec![r("Name"), json!({ "type": "integer" })])),
        )]),
    );
}
