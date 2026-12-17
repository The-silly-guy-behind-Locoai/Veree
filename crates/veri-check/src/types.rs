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
        for (index, item) in ast.items.iter().enumerate() {
            let (name, params, def) = match &item.kind {
                ItemKind::Struct { name, params, .. } => (
                    name,
                    params,
                    TypeDef::Struct {
                        name: name.text.clone(),
                        fields: vec![],
                    },
                ),
                ItemKind::Sum { name, params, .. } => (
                    name,
                    params,
                    TypeDef::Sum {
                        name: name.text.clone(),
                        variants: vec![],
                    },
                ),
                ItemKind::Distinct { name, .. } => (
                    name,
                    &Vec::new(),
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
            if !params.is_empty() {
                // A generic type: each use with type arguments becomes its
                // own type (see `instantiate_type`).
                item_ids.push(None);
                if self.name_is_free(&name.text, name.span) {
                    let names = self.type_param_names(params);
                    self.generic_types.insert(name.text.clone(), (index, names));
                }
                if let ItemKind::Sum { variants, .. } = &item.kind {
                    for (tag, v) in variants.iter().enumerate() {
                        if self.name_is_free(&v.name.text, v.name.span) {
                            self.generic_variants
                                .insert(v.name.text.clone(), (name.text.clone(), tag as u32));
                        }
                    }
                }
                continue;
            }
            let id = TypeId(self.prog.types.len() as u32);
            self.prog.types.push(def);
            item_ids.push(
                self.claim_type_name(&name.text, name.span, id)
                    .then_some(id),
            );
            if let ItemKind::Sum { variants, .. } = &item.kind {
                for (tag, v) in variants.iter().enumerate() {
                    if self.name_is_free(&v.name.text, v.name.span) {
                        self.variants.insert(v.name.text.clone(), (id, tag as u32));
                    }
                }
            }
        }
        for (item, id) in ast.items.iter().zip(item_ids) {
            if let Some(id) = id {
                self.fill_type(&item.kind, id);
            }
        }
        // Check each generic type once, with its parameters left open.
        let mut generics: Vec<(String, Vec<String>)> = self
            .generic_types
            .iter()
            .map(|(n, (_, ps))| (n.clone(), ps.clone()))
            .collect();
        generics.sort();
        for (name, params) in generics {
            let args = params.into_iter().map(Ty::Param).collect();
            self.instantiate_type(&name, args, true);
        }
        self.report_type_depth();
        self.check_recursion();
    }

    /// The names of type parameters, each reported if it is taken.
    pub(crate) fn type_param_names(&mut self, params: &[veri_ast::Name]) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for p in params {
            if names.contains(&p.text) {
                self.duplicate(&p.text, p.span);
            } else if self.type_names.contains_key(&p.text)
                || self.generic_types.contains_key(&p.text)
                || BUILTIN_TYPE_NAMES.contains(&p.text.as_str())
                || matches!(p.text.as_str(), "i32" | "i64" | "f64" | "bool")
            {
                let msg = format!("type parameter `{}` has the name of a type", p.text);
                self.error_hint(codes::DUPLICATE, p.span, msg, "use a short name like `T`");
            }
            names.push(p.text.clone());
        }
        names
    }

    /// True if no type, generic type or variant has this name yet;
    /// otherwise report it.
    fn name_is_free(&mut self, name: &str, span: Span) -> bool {
        if BUILTIN_TYPE_NAMES.contains(&name) {
            self.builtin_clash(name, span);
            false
        } else if self.type_names.contains_key(name)
            || self.variants.contains_key(name)
            || self.generic_types.contains_key(name)
            || self.generic_variants.contains_key(name)
        {
            self.duplicate(name, span);
            false
        } else {
            true
        }
    }

    /// Resolve the fields (or variants, or base type) of type item `kind`
    /// into the type definition `id`, with the current type parameters.
    pub(crate) fn fill_type(&mut self, kind: &ItemKind, id: TypeId) {
        match kind {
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

    /// Register a type name; false if the name is taken.
    fn claim_type_name(&mut self, name: &str, span: Span, id: TypeId) -> bool {
        let free = self.name_is_free(name, span);
        if free {
            self.type_names.insert(name.to_string(), id);
        }
        free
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
                if args.is_empty()
                    && let Some((_, t)) = self.type_env.iter().rev().find(|(n, _)| *n == name.text)
                {
                    return t.clone();
                }
                if let Some((_, params)) = self.generic_types.get(&name.text) {
                    if args.len() != params.len() {
                        let msg = format!(
                            "`{}` takes {} type argument(s), found {}",
                            name.text,
                            params.len(),
                            args.len()
                        );
                        let hint = format!("write `{}[{}]`", name.text, params.join(", "));
                        self.error_hint(codes::UNKNOWN_TYPE, span, msg, hint);
                        return Ty::Error;
                    }
                    if args.contains(&Ty::Error) {
                        return Ty::Error;
                    }
                    let name = name.text.clone();
                    return self.instance_ty(&name, args);
                }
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
                && n.text == name.split('[').next().unwrap_or(name)
            {
                return n.span;
            }
        }
        Span::default()
    }
}
