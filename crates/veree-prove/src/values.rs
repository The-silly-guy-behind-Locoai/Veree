//! Showing the values of a counterexample as Veree source text, so that
//! the failing call can be written down and run.

use crate::exec::Exec;
use crate::sorts;
use veree_ast::tast::*;
use veree_diagnostics::str_literal;

/// Arrays longer than this are shown by their length only.
const MAX_SHOWN: i64 = 12;
/// Values nested deeper than this are shown as `...`.
const MAX_DEPTH: usize = 4;
/// Strings longer than this are shown by their length only.
const MAX_STR: i64 = 40;

impl Exec<'_> {
    /// The value of `term`, of type `ty`, in the current model. Arrays are
    /// read from the heap at function entry: this shows inputs.
    pub fn show_value(&mut self, term: &str, ty: &Ty, depth: usize) -> String {
        if depth > MAX_DEPTH {
            self.exact = false;
            return "...".into();
        }
        // A type as written: a secret is shown wrapped, and the solver's
        // names come from the erased type.
        if let Ty::Secret(inner) = ty {
            return format!("Secret({})", self.show_value(term, inner, depth));
        }
        if let Ty::Untrusted(inner) = ty {
            return format!("Untrusted({})", self.show_value(term, inner, depth));
        }
        let written = ty.clone();
        let ty = &erased(ty);
        // What a cell holds is not modeled, so the call cannot be written.
        if matches!(sorts::resolve_distinct(self.prog, ty), Ty::Shared(_)) {
            self.exact = false;
            let lock = matches!(ty, Ty::Distinct(_));
            return if lock { "a lock" } else { "a cell" }.into();
        }
        if let Ty::Distinct(id) = ty {
            let inner = self.show_value(term, &sorts::resolve_distinct(self.prog, ty), depth);
            // A refinement type's value is written as its base value.
            if self.prog.refinement(ty).is_some() {
                return inner;
            }
            return format!("{}({inner})", self.prog.type_def(*id).name());
        }
        let ty = ty.clone();
        match &ty {
            Ty::Array(_) => {
                let Ty::Array(elem) = &written else {
                    unreachable!("an array")
                };
                self.show_array(term, elem, depth)
            }
            Ty::Str => self.show_str(term),
            Ty::F64 => match crate::model::float(&self.value_of(term)) {
                Some(x) if x.is_finite() => veree_interp::format_f64(x),
                Some(x) => {
                    self.exact = false;
                    veree_interp::format_f64(x)
                }
                None => {
                    self.exact = false;
                    "?".into()
                }
            },
            Ty::Struct(id) => {
                let TypeDef::Struct { name, fields } = self.prog.type_def(*id) else {
                    return "?".into();
                };
                let (_, accessors) = sorts::ctor(self.prog, &ty, 0);
                let fields = self.written_fields(*id, 0, fields);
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
                let fields = self.written_fields(*id, tag as usize, &v.fields);
                let parts = self.show_fields(term, &fields, &accessors, depth);
                format!("{}({parts})", v.name)
            }
            Ty::Option(_) => match self.tag_of(term, &ty) {
                0 => "None".into(),
                _ => {
                    let (_, acc) = sorts::ctor(self.prog, &ty, 1);
                    let Ty::Option(inner) = &written else {
                        unreachable!("an option")
                    };
                    let v = self.show_value(&format!("({} {term})", acc[0]), inner, depth + 1);
                    format!("Some({v})")
                }
            },
            Ty::Result(..) => {
                let Ty::Result(ok, err) = &written else {
                    unreachable!("a result")
                };
                let tag = self.tag_of(term, &ty);
                let (_, acc) = sorts::ctor(self.prog, &ty, tag);
                let (word, inner) = if tag == 0 { ("Ok", ok) } else { ("Err", err) };
                let v = self.show_value(&format!("({} {term})", acc[0]), inner, depth + 1);
                format!("{word}({v})")
            }
            _ => self.value_of(term),
        }
    }

    /// The fields of variant `tag` of type `id`, with their written types.
    fn written_fields(&self, id: TypeId, tag: usize, fields: &[FieldDef]) -> Vec<(String, Ty)> {
        let written = self.prog.written_fields.get(&id).map(|lists| &lists[tag]);
        fields
            .iter()
            .enumerate()
            .map(|(i, f)| {
                (
                    f.name.clone(),
                    written.map_or(f.ty.clone(), |w| w[i].clone()),
                )
            })
            .collect()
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
            self.exact = false;
            return format!("(an array of length {n})");
        }
        let heap = init.heap[&sorts::heap_name(self.prog, &erased(elem))].clone();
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

    /// A string: a literal of the program if the model makes it equal to
    /// one, else text of the right length, with the bytes the model gives
    /// it in programs that look into text.
    fn show_str(&mut self, term: &str) -> String {
        let value = self.value_of(term);
        let literals: Vec<(String, String)> = self
            .strings
            .iter()
            .map(|(t, c)| (t.clone(), c.clone()))
            .collect();
        for (text, constant) in literals {
            if self.value_of(&constant) == value {
                return str_literal(&text);
            }
        }
        let n = crate::model::int(&self.value_of(&format!("(str_len {term})"))).unwrap_or(-1);
        if (0..=MAX_STR).contains(&n) {
            let terms: Vec<String> = match self.reads_text {
                true => (0..n).map(|k| format!("(str_byte {term} {k})")).collect(),
                false => Vec::new(),
            };
            let bytes = self.smt.values(&terms);
            let shown = (0..n as usize).map(|k| shown_byte(bytes.get(k)));
            format!("\"{}\"", shown.collect::<String>())
        } else {
            self.exact = false;
            format!("(a string of length {n})")
        }
    }

    /// The failing call written as Veree source, if the function can be
    /// called from `main` and every input could be written down.
    pub fn call_text(&self, inputs: &[(String, String)]) -> Option<String> {
        let f = self.top;
        let in_main_file = self.sources.file_of(f.span.start).base == 0;
        let generic = f.locals.iter().any(|l| mentions_param(&l.ty));
        let in_view = self.prog.view_fns.contains(&self.top_id());
        if !self.exact || !in_main_file || generic || f.name == "main" || in_view {
            return None;
        }
        let name = f.name.split('[').next().unwrap_or(&f.name);
        // A value lent with `&mut` needs a variable: set one up first.
        let mut setup = String::new();
        let mut values: Vec<String> = Vec::new();
        for ((_, v), (p, mode)) in inputs.iter().zip(f.params.iter().zip(&f.modes)) {
            let local = &f.locals[p.0 as usize].name;
            values.push(match mode {
                ParamMode::Owned => v.clone(),
                ParamMode::Shared if local == "self" => v.clone(),
                ParamMode::Shared => format!("&{v}"),
                ParamMode::Mut => {
                    let var = if local == "self" {
                        "it"
                    } else {
                        local.as_str()
                    };
                    setup += &format!("var {var} = {v}\n");
                    if local == "self" {
                        var.to_string()
                    } else {
                        format!("&mut {var}")
                    }
                }
            });
        }
        let is_method = f
            .params
            .first()
            .is_some_and(|p| f.locals[p.0 as usize].name == "self");
        Some(if is_method {
            let method = name.rsplit('.').next().unwrap_or(name);
            format!("{setup}{}.{method}({})", values[0], values[1..].join(", "))
        } else {
            format!("{setup}{name}({})", values.join(", "))
        })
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

/// A byte of a string in a counterexample: `a` where the model gives none
/// that can stand in a literal by itself.
fn shown_byte(value: Option<&String>) -> String {
    match value.and_then(|v| v.parse::<u8>().ok()) {
        Some(b'\n') => "\\n".into(),
        Some(b'\t') => "\\t".into(),
        Some(b) if (32..127).contains(&b) && !b"\"\\{}".contains(&b) => char::from(b).into(),
        _ => "a".into(),
    }
}

fn mentions_param(ty: &Ty) -> bool {
    match ty {
        Ty::Param(_) => true,
        Ty::Array(t) | Ty::Option(t) => mentions_param(t),
        Ty::Result(a, b) => mentions_param(a) || mentions_param(b),
        _ => false,
    }
}

/// `ty` with every `Secret[T]` replaced by `T`, as the solver knows it.
fn erased(ty: &Ty) -> Ty {
    match ty {
        Ty::Secret(t) | Ty::Untrusted(t) => erased(t),
        Ty::Array(t) => Ty::Array(Box::new(erased(t))),
        Ty::Option(t) => Ty::Option(Box::new(erased(t))),
        Ty::Result(t, e) => Ty::Result(Box::new(erased(t)), Box::new(erased(e))),
        t => t.clone(),
    }
}
