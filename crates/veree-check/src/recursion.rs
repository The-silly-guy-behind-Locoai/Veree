//! Recursive types: a struct or sum type may contain itself only through
//! an array, which gives every value a finite size.

use crate::Checker;
use veree_ast::tast::*;
use veree_diagnostics::{Span, codes};

impl Checker<'_> {
    /// A struct or sum type may not contain itself except through an array.
    pub(crate) fn check_recursion(&mut self) {
        for start in 0..self.prog.types.len() {
            let start = TypeId(start as u32);
            let mut stack = self.contained(start);
            let mut seen = Vec::new();
            while let Some(t) = stack.pop() {
                if t == start {
                    let name = self.prog.type_def(start).name().to_string();
                    let span = self.type_span(&name);
                    self.error_hint(
                        codes::RECURSIVE_TYPE,
                        span,
                        format!("type `{name}` contains itself, so it would have infinite size"),
                        "store the recursive part in an array, like `children: [Tree]`",
                    );
                    break;
                }
                if !seen.contains(&t) {
                    seen.push(t);
                    stack.extend(self.contained(t));
                }
            }
        }
    }

    /// User types stored directly (not behind an array) inside type `id`.
    pub(crate) fn contained(&self, id: TypeId) -> Vec<TypeId> {
        let mut out = Vec::new();
        let tys: Vec<&Ty> = match self.prog.type_def(id) {
            TypeDef::Struct { fields, .. } => fields.iter().map(|f| &f.ty).collect(),
            TypeDef::Sum { variants, .. } => variants
                .iter()
                .flat_map(|v| v.fields.iter().map(|f| &f.ty))
                .collect(),
            TypeDef::Distinct { .. } => vec![],
        };
        fn walk(t: &Ty, out: &mut Vec<TypeId>) {
            match t {
                Ty::Struct(id) | Ty::Sum(id) => out.push(*id),
                Ty::Option(t) | Ty::Shared(t) => walk(t, out),
                Ty::Result(a, b) => {
                    walk(a, out);
                    walk(b, out);
                }
                _ => {}
            }
        }
        for t in tys {
            walk(t, &mut out);
        }
        out
    }

    /// Where a type is declared, by its name (`Pair[i64, Str]` is a copy
    /// of `Pair`).
    pub(crate) fn type_span(&self, name: &str) -> Span {
        let base = name.split('[').next().unwrap_or(name);
        self.decl_spans.get(base).copied().unwrap_or_default()
    }
}
