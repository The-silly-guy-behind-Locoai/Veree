//! Type declarations and type expressions.

use crate::Checker;
use veree_ast::tast::*;
use veree_ast::{ItemKind, TypeExprId, TypeExprKind};
use veree_diagnostics::{Span, codes};

/// Names that user types and variants may not take.
const BUILTIN_TYPE_NAMES: &[&str] = &[
    "Str",
    "Option",
    "Result",
    "Secret",
    "Untrusted",
    "Html",
    "Sql",
    "ShellArg",
    "SafePath",
    "Shared",
    "Channel",
    "Lock",
    "Exit",
    "Syntax",
    "Some",
    "None",
    "Ok",
    "Err",
];

impl Checker<'_> {
    /// Register every type name first, then resolve field types, so types
    /// can refer to each other in any order.
    pub(crate) fn declare_types(&mut self) {
        // (module, item, type) for each type whose fields come next.
        let mut to_fill: Vec<(usize, usize, TypeId)> = Vec::new();
        for m in 0..self.modules.len() {
            self.enter(m);
            let ast = self.ast;
            for (index, item) in ast.items.iter().enumerate() {
                self.declare_type(m, index, item, &mut to_fill);
                self.declare_opaque(item);
            }
        }
        for (m, index, id) in to_fill {
            self.enter(m);
            let kind = &self.ast.items[index].kind;
            self.fill_type(kind, id);
        }
        self.enter(0);
        // Check each generic type once, with its parameters left open.
        let mut generics: Vec<(String, Vec<String>)> = self
            .generic_types
            .iter()
            .map(|(n, (_, _, ps))| (n.clone(), ps.clone()))
            .collect();
        generics.sort();
        for (name, params) in generics {
            let args = params.into_iter().map(Ty::Param).collect();
            self.instantiate_type(&name, args, true);
        }
        self.report_type_depth();
        self.check_recursion();
    }

    /// Register the type declared by `item` (item `index` of module `m`),
    /// if it is one, under its qualified name.
    fn declare_type(
        &mut self,
        m: usize,
        index: usize,
        item: &veree_ast::Item,
        to_fill: &mut Vec<(usize, usize, TypeId)>,
    ) {
        let no_params = Vec::new();
        let (name, params) = match &item.kind {
            ItemKind::Struct { name, params, .. } | ItemKind::Sum { name, params, .. } => {
                (name, params)
            }
            ItemKind::Distinct { name, .. } => (name, &no_params),
            _ => return,
        };
        let key = self.key(&name.text);
        let variants: &[veree_ast::Variant] = match &item.kind {
            ItemKind::Sum { variants, .. } => variants,
            _ => &[],
        };
        let free = self.name_is_free(&name.text, name.span);
        if free {
            self.declare_attrs(&key, item);
            self.decl_spans.insert(key.clone(), name.span);
            if item.public {
                self.public.insert(key.clone());
            }
        }
        // The variants of a sum type, under their qualified names.
        let mut tags = Vec::new();
        for (tag, v) in variants.iter().enumerate() {
            if self.name_is_free(&v.name.text, v.name.span) {
                let vkey = self.key(&v.name.text);
                self.decl_spans.insert(vkey.clone(), v.name.span);
                if item.public {
                    self.public.insert(vkey.clone());
                }
                tags.push((vkey, tag as u32));
            }
        }
        if !params.is_empty() {
            // A generic type: each use with type arguments becomes its own
            // type (see `instantiate_type`).
            if free {
                let names = self.type_param_names(params);
                self.generic_types.insert(key.clone(), (m, index, names));
                if let ItemKind::Struct { states, .. } = &item.kind {
                    self.declare_states(&key, states);
                }
                for (vkey, tag) in tags {
                    self.generic_variants.insert(vkey, (key.clone(), tag));
                }
            }
            return;
        }
        let id = TypeId(self.prog.types.len() as u32);
        self.prog.types.push(match &item.kind {
            ItemKind::Struct { .. } => TypeDef::Struct {
                name: key.clone(),
                fields: vec![],
            },
            ItemKind::Sum { .. } => TypeDef::Sum {
                name: key.clone(),
                variants: vec![],
            },
            _ => TypeDef::Distinct {
                name: key.clone(),
                base: Ty::Error,
                refine: None,
            },
        });
        if free {
            self.apply_attrs(&key, id);
            self.type_names.insert(key, id);
        }
        // The second type of a name is filled too: its variants are known.
        if free || matches!(item.kind, ItemKind::Struct { .. } | ItemKind::Sum { .. }) {
            to_fill.push((m, index, id));
        }
        for (vkey, tag) in tags {
            self.variants.insert(vkey, (id, tag));
        }
    }

    /// The names of type parameters, each reported if it is taken.
    pub(crate) fn type_param_names(&mut self, params: &[veree_ast::Name]) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for p in params {
            if names.contains(&p.text) {
                self.duplicate(&p.text, p.span);
            } else if self.type_names.contains_key(&self.key(&p.text))
                || self.generic_types.contains_key(&self.key(&p.text))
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

    /// True if no type, generic type or variant of the current module has
    /// this name yet; otherwise report it.
    pub(crate) fn name_is_free(&mut self, name: &str, span: Span) -> bool {
        let key = self.key(name);
        if BUILTIN_TYPE_NAMES.contains(&name) {
            self.builtin_clash(name, span);
            false
        } else if self.type_names.contains_key(&key)
            || self.variants.contains_key(&key)
            || self.generic_types.contains_key(&key)
            || self.generic_variants.contains_key(&key)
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
                let fields: Vec<&veree_ast::Field> = fields
                    .iter()
                    .filter_map(|m| match m {
                        veree_ast::Member::Item { item, .. } => Some(item),
                        veree_ast::Member::Comment { .. } => None,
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
                    let fields: Vec<&veree_ast::Field> = v.fields.iter().flatten().collect();
                    defs.push(VariantDef {
                        name: v.name.text.clone(),
                        fields: self.field_defs(&fields),
                    });
                }
                if let TypeDef::Sum { variants, .. } = &mut self.prog.types[id.0 as usize] {
                    *variants = defs;
                }
            }
            ItemKind::Distinct {
                base,
                pred: Some(pred),
                ..
            } => {
                let ty = self.resolve(*base);
                if let TypeDef::Distinct { base, .. } = &mut self.prog.types[id.0 as usize] {
                    *base = ty.clone();
                }
                self.declare_refinement(id, &ty, *pred);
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

    fn field_defs(&mut self, fields: &[&veree_ast::Field]) -> Vec<FieldDef> {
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
            TypeExprKind::Number(_) => {
                let msg = "a number is not a type";
                let hint = "a number is a type argument only as a lock's level: `Lock[2]`";
                self.error_hint(codes::UNKNOWN_TYPE, span, msg, hint);
                Ty::Error
            }
            TypeExprKind::Measure { base, unit } => self.resolve_measure(base, unit),
            TypeExprKind::Fn { params, ret } => {
                let params = params.iter().map(|p| self.resolve(*p)).collect();
                let ret = ret.map(|r| self.resolve(r)).unwrap_or(Ty::Unit);
                Ty::Fn(params, Box::new(ret))
            }
            TypeExprKind::Array(inner) => Ty::Array(Box::new(self.resolve(*inner))),
            TypeExprKind::Ref { .. } => {
                self.error_hint(
                    codes::BAD_BORROW,
                    span,
                    "a borrowed type can only be the type of a parameter",
                    "borrows are lent to one call and cannot be stored; use the type without `&` here",
                );
                Ty::Error
            }
            TypeExprKind::Named { name, args } => {
                if let Some(ty) = self.resolve_stateful(name, args, span) {
                    return ty;
                }
                if name.text == "Lock"
                    && let [arg] = args[..]
                    && let TypeExprKind::Number(n) = self.ast.ty(arg).kind
                {
                    return Ty::Distinct(self.lock_type(Some(n)));
                }
                let args: Vec<Ty> = args.iter().map(|a| self.resolve(*a)).collect();
                if args.is_empty() && crate::untrusted::SAFE_TYPES.contains(&name.text.as_str()) {
                    return Ty::Distinct(self.safe_type(&name.text));
                }
                if args.is_empty() && name.text == "Lock" {
                    return Ty::Distinct(self.lock_type(None));
                }
                if args.is_empty() && name.text == veree_ast::tast::system::EXIT_TYPE {
                    return Ty::Struct(self.exit_type());
                }
                if args.is_empty() && name.text == veree_ast::syntax::SYNTAX_TYPE {
                    return Ty::Struct(self.syntax_type());
                }
                if args.is_empty()
                    && let Some((_, t)) = self.type_env.iter().rev().find(|(n, _)| *n == name.text)
                {
                    return t.clone();
                }
                let builtin = matches!(
                    name.text.as_str(),
                    "i32"
                        | "i64"
                        | "f64"
                        | "bool"
                        | "Str"
                        | "Option"
                        | "Result"
                        | "Secret"
                        | "Untrusted"
                        | "Shared"
                        | "Channel"
                );
                let key = if builtin {
                    name.text.clone()
                } else {
                    match self.resolve_key(&name.text, name.span) {
                        Some(key) => key,
                        None => return Ty::Error,
                    }
                };
                if let Some((_, _, params)) = self.generic_types.get(&key) {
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
                    return self.instance_ty(&key, args);
                }
                let want = match name.text.as_str() {
                    "Option" | "Secret" | "Untrusted" | "Shared" | "Channel" => 1,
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
                    "Shared" => self.shared_type(args.next().unwrap_or(Ty::Error), span),
                    "Channel" => match args.next() {
                        Some(t) if !t.is_bottom() => Ty::Shared(Box::new(Ty::Array(Box::new(t)))),
                        _ => Ty::Error,
                    },
                    "Secret" => self.secret_type(args.next().unwrap_or(Ty::Error), span),
                    "Untrusted" => self.untrusted_type(args.next().unwrap_or(Ty::Error), span),
                    "Result" => {
                        let ok = args.next().unwrap_or(Ty::Error);
                        let err = args.next().unwrap_or(Ty::Error);
                        Ty::Result(Box::new(ok), Box::new(err))
                    }
                    other => match self.type_names.get(&key) {
                        Some(&tid) => match self.prog.type_def(tid) {
                            TypeDef::Struct { .. } => Ty::Struct(tid),
                            TypeDef::Sum { .. } => Ty::Sum(tid),
                            TypeDef::Distinct { .. } => Ty::Distinct(tid),
                        },
                        None => {
                            let hint = if self.variants.contains_key(&key)
                                || self.generic_variants.contains_key(&key)
                            {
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
}
