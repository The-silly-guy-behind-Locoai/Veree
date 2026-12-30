//! The syntax tree as JSON, and back, for tools that write programs as
//! data. In the JSON a child sits where it is used: an expression as
//! `{"expr": KIND}`, a block as `{"block": {"stmts": [...]}}` and a type
//! as `{"type": KIND}`, where KIND is the node's kind as serde writes an
//! enum (`{"Name": "x"}`, `{"Int": 3}`, `"Unit"`). Spans are left out
//! and `blank_before` may be: a tree read back is printed by `veree fmt`
//! and checked as source.

use crate::ast::*;
use crate::expr::Expr;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value, json};

/// An arena ID as `{"$expr": n}` (or `$block`, `$type`) inside the flat
/// form, which [`to_json`] and [`from_json`] turn into nested nodes.
macro_rules! arena_ref {
    ($id:ident, $key:literal) => {
        impl Serialize for $id {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                json!({ $key: self.0 }).serialize(s)
            }
        }

        impl<'de> Deserialize<'de> for $id {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let v = Value::deserialize(d)?;
                v.get($key)
                    .and_then(Value::as_u64)
                    .map(|n| $id(n as u32))
                    .ok_or_else(|| D::Error::custom(concat!("expected a reference ", $key)))
            }
        }
    };
}

arena_ref!(ExprId, "$expr");
arena_ref!(BlockId, "$block");
arena_ref!(TypeExprId, "$type");

/// The flat form of the arenas.
#[derive(Serialize, Deserialize)]
struct Flat {
    items: Vec<Item>,
    exprs: Vec<Expr>,
    blocks: Vec<Block>,
    types: Vec<TypeExpr>,
}

/// The tree as nested JSON: `{"items": [...]}`.
pub fn to_json(ast: &Ast) -> Value {
    let flat = Flat {
        items: ast.items.clone(),
        exprs: ast.exprs.clone(),
        blocks: ast.blocks.clone(),
        types: ast.types.clone(),
    };
    let flat = serde_json::to_value(&flat).expect("the tree serializes");
    let arena = |k: &str| flat[k].as_array().cloned().unwrap_or_default();
    let arenas = [arena("exprs"), arena("blocks"), arena("types")];
    json!({ "items": inline(&flat["items"], &arenas) })
}

fn inline(v: &Value, arenas: &[Vec<Value>; 3]) -> Value {
    match v {
        Value::Object(m) => {
            if m.len() == 1 {
                for (i, (key, name)) in [("$expr", "expr"), ("$block", "block"), ("$type", "type")]
                    .into_iter()
                    .enumerate()
                {
                    if let Some(n) = m.get(key).and_then(Value::as_u64) {
                        let node = &arenas[i][n as usize];
                        // An expression or type is shown by its kind.
                        let shown = if i == 1 { node } else { &node["kind"] };
                        return json!({ name: inline(shown, arenas) });
                    }
                }
            }
            Value::Object(
                m.iter()
                    .map(|(k, x)| (k.clone(), inline(x, arenas)))
                    .collect(),
            )
        }
        Value::Array(xs) => Value::Array(xs.iter().map(|x| inline(x, arenas)).collect()),
        _ => v.clone(),
    }
}

/// Read a tree written as [`to_json`] writes it.
pub fn from_json(v: &Value) -> Result<Ast, String> {
    let mut arenas: [Vec<Value>; 3] = Default::default();
    let items = flatten(
        v.get("items").ok_or("expected an object with \"items\"")?,
        &mut arenas,
    );
    let [exprs, blocks, types] = arenas;
    let flat = json!({ "items": items, "exprs": exprs, "blocks": blocks, "types": types });
    let flat: Flat = serde_json::from_value(flat).map_err(|e| e.to_string())?;
    Ok(Ast {
        items: flat.items,
        exprs: flat.exprs,
        blocks: flat.blocks,
        types: flat.types,
    })
}

fn flatten(v: &Value, arenas: &mut [Vec<Value>; 3]) -> Value {
    match v {
        Value::Object(m) => {
            if m.len() == 1 {
                for (i, (name, key)) in [("expr", "$expr"), ("block", "$block"), ("type", "$type")]
                    .into_iter()
                    .enumerate()
                {
                    if let Some(node) = m.get(name) {
                        let node = flatten(node, arenas);
                        let stored = if i == 1 {
                            node
                        } else {
                            json!({ "kind": node })
                        };
                        arenas[i].push(stored);
                        return json!({ key: arenas[i].len() - 1 });
                    }
                }
            }
            let m: Map<String, Value> = m
                .iter()
                .map(|(k, x)| (k.clone(), flatten(x, arenas)))
                .collect();
            Value::Object(m)
        }
        Value::Array(xs) => Value::Array(xs.iter().map(|x| flatten(x, arenas)).collect()),
        _ => v.clone(),
    }
}
