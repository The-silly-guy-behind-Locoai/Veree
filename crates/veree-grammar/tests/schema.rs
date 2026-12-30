//! The JSON schema describes the tree of every program in the
//! repository, and rejects trees that are not programs.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn vr_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            vr_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "vr") {
            out.push(p);
        }
    }
}

/// Where `v` breaks `schema`, if it does: the subset of JSON Schema the
/// schema uses.
fn invalid(root: &Value, schema: &Value, v: &Value, at: &str) -> Option<String> {
    let fail = |why: &str| Some(format!("{at}: {why}"));
    if let Some(r) = schema.get("$ref").and_then(Value::as_str) {
        let name = r.strip_prefix("#/$defs/").expect("local reference");
        return invalid(root, &root["$defs"][name], v, at);
    }
    if let Some(c) = schema.get("const")
        && c != v
    {
        return fail(&format!("expected {c}"));
    }
    if let Some(options) = schema.get("oneOf").and_then(Value::as_array) {
        let fits = options
            .iter()
            .filter(|o| invalid(root, o, v, at).is_none())
            .count();
        if fits != 1 {
            return fail(&format!("matches {fits} of the options, not one: {v}"));
        }
    }
    if let Some(options) = schema.get("anyOf").and_then(Value::as_array)
        && options.iter().all(|o| invalid(root, o, v, at).is_some())
    {
        return fail(&format!("matches none of the options: {v}"));
    }
    let ty = schema.get("type").and_then(Value::as_str);
    let ok = match ty {
        None => true,
        Some("object") => v.is_object(),
        Some("array") => v.is_array(),
        Some("string") => v.is_string(),
        Some("boolean") => v.is_boolean(),
        Some("null") => v.is_null(),
        Some("number") => v.is_number(),
        Some("integer") => v.is_i64() || v.is_u64(),
        Some(t) => panic!("type {t} is not handled"),
    };
    if !ok {
        return fail(&format!("expected {}, found {v}", ty.unwrap_or("?")));
    }
    if schema.get("minimum").is_some() && v.as_i64().is_some_and(|n| n < 0) {
        return fail("expected at least 0");
    }
    if let Some(o) = v.as_object() {
        let props = schema["properties"].as_object();
        for need in schema["required"].as_array().into_iter().flatten() {
            let need = need.as_str().expect("a field name");
            if !o.contains_key(need) {
                return fail(&format!("`{need}` is missing"));
            }
        }
        for (k, field) in o {
            match props.and_then(|p| p.get(k)) {
                Some(s) => {
                    if let Some(e) = invalid(root, s, field, &format!("{at}.{k}")) {
                        return Some(e);
                    }
                }
                None if schema["additionalProperties"] == json!(false) => {
                    return fail(&format!("`{k}` is not a field here"));
                }
                None => {}
            }
        }
    }
    if let Some(a) = v.as_array() {
        let prefix = schema["prefixItems"].as_array().map_or(&[][..], |p| &p[..]);
        if let Some(min) = schema["minItems"].as_u64()
            && (a.len() as u64) < min
        {
            return fail("too few items");
        }
        for (i, item) in a.iter().enumerate() {
            let s = match prefix.get(i) {
                Some(s) => s,
                None if schema["items"] == json!(false) => return fail("too many items"),
                None => &schema["items"],
            };
            if s.is_object()
                && let Some(e) = invalid(root, s, item, &format!("{at}[{i}]"))
            {
                return Some(e);
            }
        }
    }
    None
}

fn schema() -> Value {
    serde_json::from_str(&veree_grammar::json_schema()).expect("the schema is JSON")
}

#[test]
fn describes_every_program() {
    let schema = schema();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    vr_files(&root.join("examples"), &mut files);
    vr_files(&root.join("tests/golden"), &mut files);
    files.sort();
    let mut checked = 0;
    for path in &files {
        let text = std::fs::read_to_string(path).expect("readable");
        let Ok(ast) = veree_parser::parse(&text) else {
            continue;
        };
        let tree = veree_ast::json::to_json(&ast);
        if let Some(e) = invalid(&schema, &schema, &tree, "tree") {
            panic!("{}: {e}", path.display());
        }
        checked += 1;
    }
    assert!(checked > 300, "only {checked} programs checked");
}

#[test]
fn rejects_what_is_not_a_tree() {
    let schema = schema();
    let bad = [
        json!({ "items": [{ "kind": { "Fn": { "name": { "text": "f" } } } }] }),
        json!({ "items": [{ "kind": { "Fun": {} } }] }),
        json!({ "items": [], "extra": 1 }),
        json!({ "items": [{ "kind": { "Comment": { "text": 3 } } }] }),
        json!({ "items": [{ "kind": { "Level": { "text": "proved" } }, "blank_before": "no" }] }),
    ];
    for tree in &bad {
        assert!(
            invalid(&schema, &schema, tree, "tree").is_some(),
            "accepted {tree}"
        );
    }
}
