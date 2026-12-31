//! Values as Veree source text, for what a failing test shows: the two
//! sides of a comparison, and generated inputs.

use crate::format::format_f64;
use crate::value::Value;
use veree_ast::tast::{TProgram, Ty, TypeDef};
use veree_diagnostics::str_literal;

/// The longest value a report shows, in bytes.
pub const SHOWN: usize = 200;

/// `text`, cut after [`SHOWN`] bytes (at a whole character).
pub fn cut(text: &str) -> String {
    if text.len() <= SHOWN {
        return text.to_string();
    }
    let mut end = SHOWN;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &text[..end])
}

/// A value of type `ty` as it would be written, cut when long.
pub fn show_cut(prog: &TProgram, v: &Value, ty: &Ty) -> String {
    let mut out = String::new();
    write(prog, v, ty, SHOWN, &mut out);
    cut(&out)
}

/// A value of type `ty` as it would be written, whole.
pub fn show(prog: &TProgram, v: &Value, ty: &Ty) -> String {
    let mut out = String::new();
    write(prog, v, ty, usize::MAX, &mut out);
    out
}

/// A type's name as a constructor writes it: without type arguments.
fn constructor(name: &str) -> &str {
    name.split('[').next().unwrap_or(name)
}

/// Append `v`; stops adding parts once `out` is longer than `limit`.
fn write(prog: &TProgram, v: &Value, ty: &Ty, limit: usize, out: &mut String) {
    if out.len() > limit {
        return;
    }
    match (v, ty) {
        (_, Ty::Secret(t) | Ty::Untrusted(t) | Ty::Measure(t, _)) => write(prog, v, t, limit, out),
        (Value::Int(i), _) if !matches!(ty, Ty::Distinct(_)) => *out += &i.to_string(),
        (Value::Float(f), _) if !matches!(ty, Ty::Distinct(_)) => *out += &format_f64(*f),
        (Value::Bool(b), _) if !matches!(ty, Ty::Distinct(_)) => *out += &b.to_string(),
        (Value::Str(s), _) if !matches!(ty, Ty::Distinct(_)) => *out += &str_literal(s),
        (Value::Unit, _) => *out += "()",
        (Value::Array(items), Ty::Array(elem)) => {
            *out += "[";
            for (i, item) in items.borrow().iter().enumerate() {
                if out.len() > limit {
                    break;
                }
                if i > 0 {
                    *out += ", ";
                }
                write(prog, item, elem, limit, out);
            }
            *out += "]";
        }
        (Value::Variant(tag, fields), Ty::Option(t)) => match (tag, fields.first()) {
            (1, Some(x)) => call(prog, "Some", &[("", x, t)], limit, out),
            _ => *out += "None",
        },
        (Value::Variant(tag, fields), Ty::Result(t, e)) => {
            let (name, ty) = if *tag == 0 { ("Ok", t) } else { ("Err", e) };
            if let Some(x) = fields.first() {
                call(prog, name, &[("", x, ty)], limit, out);
            }
        }
        (_, Ty::Distinct(id)) => {
            let TypeDef::Distinct { name, base, refine } = prog.type_def(*id) else {
                return;
            };
            // A refined type has no constructor: its values are written
            // as their base's.
            if refine.is_some() {
                write(prog, v, base, limit, out);
            } else {
                call(prog, constructor(name), &[("", v, base)], limit, out);
            }
        }
        (Value::Struct(values), Ty::Struct(id)) => {
            let TypeDef::Struct { name, fields } = prog.type_def(*id) else {
                return;
            };
            let parts: Vec<(&str, &Value, &Ty)> = fields
                .iter()
                .zip(values)
                .map(|(f, v)| (f.name.as_str(), v, &f.ty))
                .collect();
            call(prog, constructor(name), &parts, limit, out);
        }
        (Value::Variant(tag, values), Ty::Sum(id)) => {
            let TypeDef::Sum { variants, .. } = prog.type_def(*id) else {
                return;
            };
            let variant = &variants[*tag as usize];
            let parts: Vec<(&str, &Value, &Ty)> = variant
                .fields
                .iter()
                .zip(values)
                .map(|(f, v)| (f.name.as_str(), v, &f.ty))
                .collect();
            if parts.is_empty() {
                *out += &variant.name;
            } else {
                call(prog, &variant.name, &parts, limit, out);
            }
        }
        (Value::Cell(_), _) => *out += "<shared>",
        _ => *out += "<value>",
    }
}

/// `name(part, part)`, each part named unless its name is empty.
fn call(
    prog: &TProgram,
    name: &str,
    parts: &[(&str, &Value, &Ty)],
    limit: usize,
    out: &mut String,
) {
    *out += name;
    *out += "(";
    for (i, (field, v, ty)) in parts.iter().enumerate() {
        if out.len() > limit {
            break;
        }
        if i > 0 {
            *out += ", ";
        }
        if !field.is_empty() {
            *out += field;
            *out += ": ";
        }
        write(prog, v, ty, limit, out);
    }
    *out += ")";
}
