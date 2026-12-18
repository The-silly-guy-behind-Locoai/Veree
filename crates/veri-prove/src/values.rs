//! Showing the values of a counterexample as Veri would print them.

use crate::exec::Exec;
use crate::sorts;
use veri_ast::tast::*;

/// Arrays longer than this are shown by their length only.
const MAX_SHOWN: i64 = 12;
/// Values nested deeper than this are shown as `...`.
const MAX_DEPTH: usize = 4;

impl Exec<'_> {
    /// The value of `term`, of type `ty`, in the current model. Arrays are
    /// read from the heap at function entry: this shows inputs.
    pub fn show_value(&mut self, term: &str, ty: &Ty, depth: usize) -> String {
        if depth > MAX_DEPTH {
            return "...".into();
        }
        let ty = sorts::resolve_distinct(self.prog, ty);
        match &ty {
            Ty::Array(elem) => self.show_array(term, elem, depth),
            Ty::Str => {
                let n = self.value_of(&format!("(str_len {term})"));
                format!("(a string of length {n})")
            }
            Ty::F64 => match crate::model::float(&self.value_of(term)) {
                Some(x) => veri_interp::format_f64(x),
                None => "?".into(),
            },
            Ty::Struct(id) => {
                let TypeDef::Struct { name, fields } = self.prog.type_def(*id) else {
                    return "?".into();
                };
                let (_, accessors) = sorts::ctor(self.prog, &ty, 0);
                let fields: Vec<(String, Ty)> = fields
                    .iter()
                    .map(|f| (f.name.clone(), f.ty.clone()))
                    .collect();
                let parts = self.show_fields(term, &fields, &accessors, depth);
                format!("{name}({parts})")
            }
            Ty::Sum(id) => {
                let TypeDef::Sum { variants, .. } = self.prog.type_def(*id) else {
                    return "?".into();
                };
                let tag = self.tag_of(term, &ty);
                let v = &variants[tag as usize];
                if v.fields.is_empty() {
                    return v.name.clone();
                }
                let (_, accessors) = sorts::ctor(self.prog, &ty, tag);
                let fields: Vec<(String, Ty)> = v
                    .fields
                    .iter()
                    .map(|f| (f.name.clone(), f.ty.clone()))
                    .collect();
                let parts = self.show_fields(term, &fields, &accessors, depth);
                format!("{}({parts})", v.name)
            }
            Ty::Option(inner) => match self.tag_of(term, &ty) {
                0 => "None".into(),
                _ => {
                    let (_, acc) = sorts::ctor(self.prog, &ty, 1);
                    let v = self.show_value(&format!("({} {term})", acc[0]), inner, depth + 1);
                    format!("Some({v})")
                }
            },
            Ty::Result(ok, err) => {
                let tag = self.tag_of(term, &ty);
                let (_, acc) = sorts::ctor(self.prog, &ty, tag);
                let (word, inner) = if tag == 0 { ("Ok", ok) } else { ("Err", err) };
                let v = self.show_value(&format!("({} {term})", acc[0]), inner, depth + 1);
                format!("{word}({v})")
            }
            _ => self.value_of(term),
        }
    }

    fn show_fields(
        &mut self,
        term: &str,
        fields: &[(String, Ty)],
        accessors: &[String],
        depth: usize,
    ) -> String {
        let mut parts = Vec::new();
        for ((name, ty), acc) in fields.iter().zip(accessors) {
            let v = self.show_value(&format!("({acc} {term})"), ty, depth + 1);
            parts.push(format!("{name}: {v}"));
        }
        parts.join(", ")
    }

    fn show_array(&mut self, r: &str, elem: &Ty, depth: usize) -> String {
        let Some(init) = self.initial.clone() else {
            return "?".into();
        };
        let len = self.value_of(&format!("(select {} {r})", init.lens));
        let Some(n) = crate::model::int(&len) else {
            return "?".into();
        };
        if n > MAX_SHOWN {
            return format!("(an array of length {n})");
        }
        let heap = init.heap[&sorts::heap_name(self.prog, elem)].clone();
        let items: Vec<String> = (0..n)
            .map(|i| {
                self.show_value(
                    &format!("(select (select {heap} {r}) {i})"),
                    elem,
                    depth + 1,
                )
            })
            .collect();
        format!("[{}]", items.join(", "))
    }

    /// Which variant `term` is.
    fn tag_of(&mut self, term: &str, ty: &Ty) -> u32 {
        for tag in 0..sorts::tags(self.prog, ty) {
            let (c, _) = sorts::ctor(self.prog, ty, tag);
            if self.value_of(&format!("((_ is {c}) {term})")) == "true" {
                return tag;
            }
        }
        0
    }

    fn value_of(&mut self, term: &str) -> String {
        let mut v = self.smt.values(&[term.to_string()]);
        v.pop().unwrap_or_else(|| "?".into())
    }
}
