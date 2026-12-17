//! Type declarations and type expressions.

use crate::Checker;
use veri_ast::tast::*;
use veri_ast::{ItemKind, TypeExprId, TypeExprKind};
use veri_diagnostics::{Span, codes};

/// Names that user types and variants may not take.
const BUILTIN_TYPE_NAMES: &[&str] = &["Str", "Option", "Result", "Some", "None", "Ok", "Err"];

impl Checker<'_> {
    /// Register every type name first, then resolve field types, so types
    /// can refer to each other in any order.
    pub(crate) fn declare_types(&mut self) {
        let ast = self.ast;
        let mut item_ids = Vec::new();
        for item in &ast.items {
            let (name, def) = match &item.kind {
                ItemKind::Struct { name, .. } => (
                    name,
                    TypeDef::Struct {
                        name: name.text.clone(),
                        fields: vec![],
                    },
                ),
                ItemKind::Sum { name, .. } => (
                    name,
                    TypeDef::Sum {
                        name: name.text.clone(),
                        variants: vec![],
                    },
                ),
                ItemKind::Distinct { name, .. } => (
                    name,
                    TypeDef::Distinct {
                        name: name.text.clone(),
                        base: Ty::Error,
                    },
                ),
                _ => {
                    item_ids.push(None);
                    continue;
                }
            };
            let id = TypeId(self.prog.types.len() as u32);
            self.prog.types.push(def);
            item_ids.push(
                self.claim_type_name(&name.text, name.span, id)
                    .then_some(id),
            );
            if let ItemKind::Sum { variants, .. } = &item.kind {
                for (tag, v) in variants.iter().enumerate() {
                    if self.variants.contains_key(&v.name.text)
                        || self.type_names.contains_key(&v.name.text)
                    {
                        self.duplicate(&v.name.text, v.name.span);
                    } else if BUILTIN_TYPE_NAMES.contains(&v.name.text.as_str()) {
                        self.builtin_clash(&v.name.text, v.name.span);
                    } else {
                        self.variants.insert(v.name.text.clone(), (id, tag as u32));
                    }
                }
            }
        }
        for (item, id) in ast.items.iter().zip(item_ids) {
            let Some(id) = id else {
                continue;
            };
            match &item.kind {
                ItemKind::Struct { fields, .. } => {
                    let fields: Vec<&veri_ast::Field> = fields
                        .iter()
                        .filter_map(|m| match m {
                            veri_ast::Member::Item { item, .. } => Some(item),
                            veri_ast::Member::Comment { .. } => None,
                        })
                        .collect();
                    let defs = self.field_defs(&fields);
                    if let TypeDef::Struct { fields, .. } = &mut self.prog.types[id.0 as usize] {
                        *fields = defs;
                    }
                }
                ItemKind::Sum { variants, .. } => {
                    let mut defs = Vec::new();
                    for v in variants {
                        let fields: Vec<&veri_ast::Field> = v.fields.iter().flatten().collect();
                        defs.push(VariantDef {
                            name: v.name.text.clone(),
                            fields: self.field_defs(&fields),
                        });
                    }
                    if let TypeDef::Sum { variants, .. } = &mut self.prog.types[id.0 as usize] {
                        *variants = defs;
                    }
                }
                ItemKind::Distinct { base, .. } => {
                    let ty = self.resolve(*base);
                    if !matches!(
                        ty,
                        Ty::I32 | Ty::I64 | Ty::F64 | Ty::Bool | Ty::Str | Ty::Error
                    ) {
                        let span = self.ast.ty(*base).span;
                        let msg = format!(
                            "a distinct type must wrap i32, i64, f64, bool or Str, not {}",
                            self.name(&ty)
                        );
                        self.error(codes::UNKNOWN_TYPE, span, msg);
                    }
                    if let TypeDef::Distinct { base, .. } = &mut self.prog.types[id.0 as usize] {
                        *base = ty;
                    }
                }
                _ => {}
            }
        }
        self.check_recursion();
    }

    /// Register a type name; false if the name is taken.
    fn claim_type_name(&mut self, name: &str, span: Span, id: TypeId) -> bool {
        if BUILTIN_TYPE_NAMES.contains(&name) {
            self.builtin_clash(name, span);
            false
        } else if self.type_names.contains_key(name) || self.variants.contains_key(name) {
            self.duplicate(name, span);
            false
        } else {
            self.type_names.insert(name.to_string(), id);
            true
        }
    }

    pub(crate) fn duplicate(&mut self, name: &str, span: Span) {
        self.error(
            codes::DUPLICATE,
            span,
            format!("`{name}` is defined more than once"),
        );
    }

    fn builtin_clash(&mut self, name: &str, span: Span) {
        self.error(
            codes::DUPLICATE,
            span,
            format!("`{name}` is a built-in name"),
        );
    }

    fn field_defs(&mut self, fields: &[&veri_ast::Field]) -> Vec<FieldDef> {
        let mut defs: Vec<FieldDef> = Vec::new();
        for f in fields {
            if defs.iter().any(|d| d.name == f.name.text) {
                self.duplicate(&f.name.text, f.name.span);
                continue;
            }
            let ty = self.resolve(f.ty);
            defs.push(FieldDef {
                name: f.name.text.clone(),
                ty,
            });
        }
        defs
    }

    /// Resolve a written type to a [`Ty`].
    pub(crate) fn resolve(&mut self, id: TypeExprId) -> Ty {
        let texpr = self.ast.ty(id);
        let span = texpr.span;
        match &texpr.kind {
            TypeExprKind::Unit => Ty::Unit,
            TypeExprKind::Array(inner) => Ty::Array(Box::new(self.resolve(*inner))),
            TypeExprKind::Named { name, args } => {
                let args: Vec<Ty> = args.iter().map(|a| self.resolve(*a)).collect();
                let want = match name.text.as_str() {
                    "Option" => 1,
                    "Result" => 2,
                    _ => 0,
                };
                if args.len() != want {
                    let msg = format!(
                        "`{}` takes {want} type argument(s), found {}",
                        name.text,
                        args.len()
                    );
                    self.error(codes::UNKNOWN_TYPE, span, msg);
                    return Ty::Error;
                }
                let mut args = args.into_iter();
                match name.text.as_str() {
                    "i32" => Ty::I32,
                    "i64" => Ty::I64,
                    "f64" => Ty::F64,
                    "bool" => Ty::Bool,
                    "Str" => Ty::Str,
                    "Option" => Ty::Option(Box::new(args.next().unwrap_or(Ty::Error))),
                    "Result" => {
                        let ok = args.next().unwrap_or(Ty::Error);
                        let err = args.next().unwrap_or(Ty::Error);
                        Ty::Result(Box::new(ok), Box::new(err))
                    }
                    other => match self.type_names.get(other) {
                        Some(&tid) => match self.prog.type_def(tid) {
                            TypeDef::Struct { .. } => Ty::Struct(tid),
                            TypeDef::Sum { .. } => Ty::Sum(tid),
                            TypeDef::Distinct { .. } => Ty::Distinct(tid),
                        },
                        None => {
                            let hint = if self.variants.contains_key(other) {
                                format!("`{other}` is a variant; use the name of its sum type")
                            } else {
                                "phase 1 types are i32, i64, f64, bool, Str, (), [T], Option[T], Result[T, E] and your own types".into()
                            };
                            self.error_hint(
                                codes::UNKNOWN_TYPE,
                                span,
                                format!("unknown type `{other}`"),
                                hint,
                            );
                            Ty::Error
                        }
                    },
                }
            }
        }
    }

    /// A struct or sum type may not contain itself except through an array.
    fn check_recursion(&mut self) {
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
    fn contained(&self, id: TypeId) -> Vec<TypeId> {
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
                Ty::Option(t) => walk(t, out),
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

    fn type_span(&self, name: &str) -> Span {
        for item in &self.ast.items {
            if let ItemKind::Struct { name: n, .. } | ItemKind::Sum { name: n, .. } = &item.kind
                && n.text == name
            {
                return n.span;
            }
        }
        Span::default()
    }
}
