//! Runtime values.

use crate::format::format_f64;
use std::cell::RefCell;
use std::rc::Rc;

/// A runtime value. Integers of every width are stored as i64; the static
/// type decides the range checks. Arrays are shared references (assigning
/// an array does not copy it, as in the C backend); structs and variants
/// are copied.
#[derive(Clone, Debug)]
pub enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(Rc<str>),
    Unit,
    Array(Rc<RefCell<Vec<Value>>>),
    Struct(Vec<Value>),
    /// A variant of a sum type, Option or Result: tag and fields.
    Variant(u32, Vec<Value>),
    /// A shared cell (and a lock, a cell holding whether it is held):
    /// copies reach the same cell.
    Cell(Rc<RefCell<Value>>),
}

impl Value {
    /// A copy with new arrays: `x.clone()`.
    pub fn deep_clone(&self) -> Value {
        match self {
            Value::Array(items) => {
                let copy = items.borrow().iter().map(Value::deep_clone).collect();
                Value::Array(Rc::new(RefCell::new(copy)))
            }
            Value::Struct(fields) => Value::Struct(fields.iter().map(Value::deep_clone).collect()),
            Value::Variant(tag, fields) => {
                Value::Variant(*tag, fields.iter().map(Value::deep_clone).collect())
            }
            other => other.clone(),
        }
    }

    pub fn int(&self) -> i64 {
        match self {
            Value::Int(i) => *i,
            other => unreachable!("checked program: expected an integer, found {other:?}"),
        }
    }

    pub fn float(&self) -> f64 {
        match self {
            Value::Float(f) => *f,
            other => unreachable!("checked program: expected a float, found {other:?}"),
        }
    }

    pub fn bool(&self) -> bool {
        match self {
            Value::Bool(b) => *b,
            other => unreachable!("checked program: expected a bool, found {other:?}"),
        }
    }

    /// The text `print` shows for a printable value.
    pub fn text(&self) -> Rc<str> {
        match self {
            Value::Str(s) => s.clone(),
            _ => unreachable!("checked: a Str"),
        }
    }

    pub fn display(&self) -> String {
        match self {
            Value::Int(i) => i.to_string(),
            Value::Float(f) => format_f64(*f),
            Value::Bool(b) => b.to_string(),
            Value::Str(s) => s.to_string(),
            Value::Unit => "()".into(),
            other => unreachable!("checked program: {other:?} is not printable"),
        }
    }
}

/// The `Syntax` value of a tree: the struct of its kind, text and kids.
pub fn tree_value(t: &veree_ast::syntax::Tree) -> Value {
    let kids = t.kids.iter().map(tree_value).collect();
    Value::Struct(vec![
        Value::Str(t.kind.as_str().into()),
        Value::Str(t.text.as_str().into()),
        Value::Array(Rc::new(RefCell::new(kids))),
    ])
}

/// The tree a `Syntax` value holds.
pub fn value_tree(v: &Value) -> veree_ast::syntax::Tree {
    let text = |v: &Value| match v {
        Value::Str(s) => s.to_string(),
        _ => unreachable!("a `Syntax` field of text"),
    };
    match v {
        Value::Struct(fields) => match fields.as_slice() {
            [kind, words, Value::Array(kids)] => veree_ast::syntax::Tree {
                kind: text(kind),
                text: text(words),
                kids: kids.borrow().iter().map(value_tree).collect(),
            },
            _ => unreachable!("a `Syntax` value has three fields"),
        },
        _ => unreachable!("a `Syntax` value is a struct"),
    }
}
