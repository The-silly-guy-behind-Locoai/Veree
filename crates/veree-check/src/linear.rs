//! `@linear` and `@must_use` types. A linear value must be used up exactly
//! once: moved into a call, returned, or stored in another linear value.
//! The ownership pass reports one that is dropped (`ownership/linear.rs`).
//! A `@must_use` value, like an `Option` or a `Result`, cannot be thrown
//! away as a statement.

use crate::Checker;
use veree_ast::Item;
use veree_ast::tast::*;
use veree_diagnostics::codes;

impl Checker<'_> {
    /// Remember the attributes of the type `key` declared by `item`.
    pub(crate) fn declare_attrs(&mut self, key: &str, item: &Item) {
        if item.attrs.is_empty() {
            return;
        }
        if !matches!(
            item.kind,
            veree_ast::ItemKind::Struct { .. } | veree_ast::ItemKind::Sum { .. }
        ) {
            let a = &item.attrs[0];
            let msg = format!("`@{}` marks a struct or sum type", a.text);
            self.error(codes::LINEAR, a.span, msg);
            return;
        }
        let names = item.attrs.iter().map(|a| a.text.clone()).collect();
        self.type_attrs.insert(key.to_string(), names);
    }

    /// Give type `id`, declared as `key` (or a copy of it), its attributes.
    pub(crate) fn apply_attrs(&mut self, key: &str, id: TypeId) {
        let Some(attrs) = self.type_attrs.get(key) else {
            return;
        };
        if attrs.iter().any(|a| a == "linear") {
            self.prog.linear.insert(id);
            self.prog.moves.insert(id);
        }
        if attrs.iter().any(|a| a == "must_use") {
            self.prog.must_use.insert(id);
        }
    }

    pub(crate) fn is_must_use(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Struct(id) | Ty::Sum(id) if self.prog.must_use.contains(id))
    }

    /// Only a linear type may hold a linear value (`Option` and `Result`
    /// may too), and no array may: dropping the holder would drop it.
    pub(crate) fn check_linear_holders(&mut self) {
        let mut bad: Vec<(String, String)> = Vec::new();
        for (i, def) in self.prog.types.iter().enumerate() {
            let id = TypeId(i as u32);
            // The second type of a name counts as the first does.
            let first = self.type_names.get(def.name()).unwrap_or(&id);
            let linear = self.prog.linear.contains(&id) || self.prog.linear.contains(first);
            let fields: Vec<&FieldDef> = match def {
                TypeDef::Struct { fields, .. } => fields.iter().collect(),
                TypeDef::Sum { variants, .. } => variants.iter().flat_map(|v| &v.fields).collect(),
                TypeDef::Distinct { .. } => continue,
            };
            for f in fields {
                if linear_in_array(&self.prog, &f.ty) {
                    bad.push((
                        def.name().to_string(),
                        format!("the field `{}` is an array of linear values", f.name),
                    ));
                } else if !linear && self.prog.is_linear(&f.ty) {
                    bad.push((
                        def.name().to_string(),
                        format!("the field `{}` holds a linear value", f.name),
                    ));
                }
            }
        }
        bad.dedup();
        for (ty_name, what) in bad {
            let base = ty_name.split('[').next().unwrap_or(&ty_name).to_string();
            let span = self.type_span(&base);
            let msg = format!("{what}, but `{base}` is not linear");
            let hint = if what.contains("array") {
                "an array can drop its elements; keep linear values in their own variables"
                    .to_string()
            } else {
                format!("mark `{base}` with `@linear` too, so it is used up as well")
            };
            self.error_hint(codes::LINEAR, span, msg, hint);
        }
    }
}

/// Whether `ty` has an array of linear values somewhere.
pub(crate) fn linear_in_array(prog: &TProgram, ty: &Ty) -> bool {
    match ty {
        Ty::Array(t) => prog.is_linear(t) || linear_in_array(prog, t),
        Ty::Option(t) => linear_in_array(prog, t),
        Ty::Result(t, e) => linear_in_array(prog, t) || linear_in_array(prog, e),
        _ => false,
    }
}
