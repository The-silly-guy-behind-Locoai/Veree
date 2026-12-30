//! Generic types and functions, by copying.
//!
//! A generic body is checked once with its type parameters as
//! `Ty::Param`; that check reports every error. Each use with concrete
//! type arguments then gets its own type definition or function, so the
//! backends only ever see concrete types. Type arguments of a call or a
//! constructor are inferred from its arguments and from the expected type.

use crate::Checker;
use veree_ast::tast::*;
use veree_ast::{Arg, ItemKind};
use veree_diagnostics::{Span, codes};

/// Bindings of type parameters found so far.
pub(crate) type Bindings = Vec<(String, Ty)>;

/// The most copies of generic functions one program may need. More means
/// a generic function calls itself with ever larger types.
const MAX_FN_INSTANCES: usize = 2000;

/// How deeply making one copy of a generic type may need further copies.
/// Only a type that contains itself with a larger argument goes deeper.
const MAX_TYPE_DEPTH: usize = 64;

/// How deeply `ty` nests other types.
fn nesting(ty: &Ty) -> usize {
    match ty {
        Ty::Array(t) | Ty::Option(t) | Ty::Shared(t) | Ty::Secret(t) | Ty::Untrusted(t) => {
            1 + nesting(t)
        }
        Ty::Result(a, b) => 1 + nesting(a).max(nesting(b)),
        Ty::Fn(ps, r) => 1 + ps.iter().map(nesting).max().unwrap_or(0).max(nesting(r)),
        _ => 0,
    }
}

impl Checker<'_> {
    /// The type `name[args]` of a generic type.
    pub(crate) fn instance_ty(&mut self, name: &str, args: Vec<Ty>) -> Ty {
        if self.type_depth >= MAX_TYPE_DEPTH {
            // Reported by `report_type_depth`: errors inside copies of
            // types are dropped.
            self.type_depth_error
                .get_or_insert_with(|| name.to_string());
            return Ty::Error;
        }
        let id = self.instantiate_type(name, args, false);
        match self.prog.type_def(id) {
            TypeDef::Sum { .. } => Ty::Sum(id),
            _ => Ty::Struct(id),
        }
    }

    /// The type definition of `name[args]`, made on first use. Errors in
    /// its fields are reported only when `report` is set (for the check of
    /// the generic type itself), not again for every use.
    pub(crate) fn instantiate_type(&mut self, name: &str, args: Vec<Ty>, report: bool) -> TypeId {
        let key = (name.to_string(), args.clone());
        if let Some(&id) = self.instances.get(&key) {
            return id;
        }
        let (module, index, params) = self.generic_types[name].clone();
        let prev = self.enter(module);
        let arg_names: Vec<String> = args.iter().map(|a| self.prog.ty_name(a)).collect();
        let display = format!("{name}[{}]", arg_names.join(", "));
        let kind = &self.ast.items[index].kind;
        let def = match kind {
            ItemKind::Sum { .. } => TypeDef::Sum {
                name: display,
                variants: vec![],
            },
            _ => TypeDef::Struct {
                name: display,
                fields: vec![],
            },
        };
        let id = TypeId(self.prog.types.len() as u32);
        self.prog.types.push(def);
        self.instances.insert(key, id);
        self.instance_of
            .insert(id, (name.to_string(), args.clone()));
        let saved = std::mem::replace(&mut self.type_env, params.into_iter().zip(args).collect());
        let errors = self.diags.len();
        self.type_depth += 1;
        self.fill_type(kind, id);
        self.type_depth -= 1;
        self.finish_state_copy(name, id, report);
        self.apply_attrs(name, id);
        if !report {
            self.diags.truncate(errors);
        }
        self.type_env = saved;
        self.enter(prev);
        id
    }

    /// Report a generic type that contains itself with a larger type
    /// argument, if one was found.
    pub(crate) fn report_type_depth(&mut self) {
        if let Some(name) = self.type_depth_error.take() {
            let span = self.generic_type_span(&name);
            let msg = format!("generic types are nested more than {MAX_TYPE_DEPTH} deep");
            self.error_hint(
                codes::RECURSIVE_TYPE,
                span,
                msg,
                format!("`{name}` probably contains itself with a larger type argument"),
            );
        }
    }

    pub(crate) fn generic_type_span(&self, name: &str) -> Span {
        self.type_span(name)
    }

    /// True if `ty` mentions a type parameter anywhere.
    pub(crate) fn has_param(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Param(_) => true,
            Ty::Array(t) | Ty::Option(t) | Ty::Shared(t) => self.has_param(t),
            Ty::Result(a, b) => self.has_param(a) || self.has_param(b),
            Ty::Fn(ps, r) => ps.iter().any(|p| self.has_param(p)) || self.has_param(r),
            Ty::Struct(id) | Ty::Sum(id) => self
                .instance_of
                .get(id)
                .is_some_and(|(_, args)| args.iter().any(|a| self.has_param(a))),
            _ => false,
        }
    }

    /// `ty` with the bound type parameters replaced.
    pub(crate) fn subst(&mut self, ty: &Ty, b: &Bindings) -> Ty {
        match ty {
            Ty::Param(n) => b
                .iter()
                .find(|(m, _)| m == n)
                .map_or_else(|| ty.clone(), |(_, t)| t.clone()),
            Ty::Array(t) => Ty::Array(Box::new(self.subst(t, b))),
            Ty::Option(t) => Ty::Option(Box::new(self.subst(t, b))),
            Ty::Shared(t) => Ty::Shared(Box::new(self.subst(t, b))),
            Ty::Result(t, e) => Ty::Result(Box::new(self.subst(t, b)), Box::new(self.subst(e, b))),
            Ty::Fn(ps, r) => {
                let ps = ps.iter().map(|p| self.subst(p, b)).collect();
                Ty::Fn(ps, Box::new(self.subst(r, b)))
            }
            Ty::Struct(id) | Ty::Sum(id) => match self.instance_of.get(id).cloned() {
                Some((name, args)) => {
                    let new: Vec<Ty> = args.iter().map(|a| self.subst(a, b)).collect();
                    if new == args {
                        ty.clone()
                    } else {
                        self.instance_ty(&name, new)
                    }
                }
                None => ty.clone(),
            },
            _ => ty.clone(),
        }
    }

    /// Match `pat` (which mentions type parameters) against `actual`,
    /// binding parameters. False if they cannot match.
    pub(crate) fn unify(&self, pat: &Ty, actual: &Ty, b: &mut Bindings) -> bool {
        if actual.is_bottom() {
            return true;
        }
        match (pat, actual) {
            (Ty::Param(n), _) => match b.iter().find(|(m, _)| m == n) {
                Some((_, bound)) => bound == actual,
                None => {
                    b.push((n.clone(), actual.clone()));
                    true
                }
            },
            (Ty::Array(p), Ty::Array(a))
            | (Ty::Option(p), Ty::Option(a))
            | (Ty::Shared(p), Ty::Shared(a)) => self.unify(p, a, b),
            (Ty::Result(p, q), Ty::Result(a, c)) => self.unify(p, a, b) && self.unify(q, c, b),
            (Ty::Fn(ps, r), Ty::Fn(xs, s)) => {
                ps.len() == xs.len()
                    && ps.iter().zip(xs).all(|(p, x)| self.unify(p, x, b))
                    && self.unify(r, s, b)
            }
            (Ty::Struct(p), Ty::Struct(a)) | (Ty::Sum(p), Ty::Sum(a)) => {
                match (self.instance_of.get(p), self.instance_of.get(a)) {
                    (Some((n, ps)), Some((m, xs))) if n == m => {
                        ps.iter().zip(xs).all(|(p, x)| self.unify(p, x, b))
                    }
                    _ => p == a,
                }
            }
            _ => pat == actual,
        }
    }

    /// True if every one of `generics` that `ty` mentions is bound.
    pub(crate) fn all_bound(&self, ty: &Ty, generics: &[String], b: &Bindings) -> bool {
        let mut mentioned = Bindings::new();
        self.collect_params(ty, &mut mentioned);
        mentioned
            .iter()
            .all(|(n, _)| !generics.contains(n) || b.iter().any(|(m, _)| m == n))
    }

    fn collect_params(&self, ty: &Ty, out: &mut Bindings) {
        match ty {
            Ty::Param(n) => {
                if !out.iter().any(|(m, _)| m == n) {
                    out.push((n.clone(), Ty::Error));
                }
            }
            Ty::Array(t) | Ty::Option(t) | Ty::Shared(t) => self.collect_params(t, out),
            Ty::Result(a, c) => {
                self.collect_params(a, out);
                self.collect_params(c, out);
            }
            Ty::Fn(ps, r) => {
                ps.iter().for_each(|p| self.collect_params(p, out));
                self.collect_params(r, out);
            }
            Ty::Struct(id) | Ty::Sum(id) => {
                if let Some((_, args)) = self.instance_of.get(id) {
                    for a in args.clone() {
                        self.collect_params(&a, out);
                    }
                }
            }
            _ => {}
        }
    }

    /// The concrete copy of function source `src` for `args`, made (and
    /// queued for checking) on first use.
    pub(crate) fn instantiate_fn(&mut self, src: usize, args: Vec<Ty>, span: Span) -> Option<FnId> {
        let key = (src, args.clone());
        if let Some(&id) = self.fn_instances.get(&key) {
            return Some(id);
        }
        // A type argument nested deeper than generic types may be means the
        // function calls itself with a larger type each time; stop before
        // every pass over types has to recurse that deep.
        let deep = args.iter().any(|a| nesting(a) > MAX_TYPE_DEPTH);
        if deep || self.fn_instances.len() >= MAX_FN_INSTANCES {
            if !self.fn_instances.contains_key(&(usize::MAX, vec![])) {
                let msg = if deep {
                    format!(
                        "a copy of a generic function nests types more than {MAX_TYPE_DEPTH} deep"
                    )
                } else {
                    format!("too many copies of generic functions (more than {MAX_FN_INSTANCES})")
                };
                self.error_hint(
                    codes::BAD_CALL,
                    span,
                    msg,
                    "a generic function probably calls itself with a larger type each time",
                );
                // Report once; the placeholder entry stops further reports.
                self.fn_instances.insert((usize::MAX, vec![]), FnId(0));
            }
            return None;
        }
        let s = self.sources[src].clone();
        let b: Bindings = s
            .generics
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        let mut locals = Vec::new();
        for (p, ty) in s.decl.params.iter().zip(&s.params) {
            let ty = self.subst(ty, &b);
            locals.push(Local {
                name: p.name.text.clone(),
                ty,
                mutable: false,
            });
        }
        let ret = self.subst(&s.ret, &b);
        let arg_names: Vec<String> = args.iter().map(|a| self.prog.ty_name(a)).collect();
        let id = FnId(self.prog.fns.len() as u32);
        self.prog.fns.push(TFn {
            name: format!("{}[{}]", s.name, arg_names.join(", ")),
            params: (0..locals.len() as u32).map(LocalId).collect(),
            ret,
            locals,
            requires: vec![],
            ensures: vec![],
            olds: vec![],
            result: LocalId(0),
            body: TExprId(0),
            span: s.decl.name.span,
            effects: vec![],
            modes: s.modes.clone(),
            no_alloc: None,
            stack: None,
            decreases: None,
            level: Level::Checked,
        });
        self.fn_instances.insert(key, id);
        self.pending.push_back((id, src, args));
        Some(id)
    }

    /// `Name(field: ...)` of a generic struct, or of variant `tag` of a
    /// generic sum type, with its type arguments taken from the expected
    /// type or inferred from the fields.
    pub(crate) fn generic_construct(
        &mut self,
        template: &str,
        tag: Option<u32>,
        args: &[Arg],
        hint: Option<&Ty>,
        span: Span,
    ) -> TExprId {
        if let Some(Ty::Struct(id) | Ty::Sum(id)) = hint
            && self.instance_of.get(id).is_some_and(|(n, _)| n == template)
        {
            let id = *id;
            return match tag {
                Some(tag) => self.variant(id, tag, args, span),
                None => self.construct(id, args, span),
            };
        }
        let params = self.generic_types[template].2.clone();
        let open: Vec<Ty> = params.iter().cloned().map(Ty::Param).collect();
        let open_id = self.instantiate_type(template, open, false);
        let (what, fields) = match (self.prog.type_def(open_id).clone(), tag) {
            (TypeDef::Struct { fields, .. }, _) => (template.to_string(), fields),
            (TypeDef::Sum { variants, .. }, Some(tag)) => {
                let v = &variants[tag as usize];
                (v.name.clone(), v.fields.clone())
            }
            _ => unreachable!("generic struct or sum type"),
        };
        if fields.is_empty() {
            let msg = format!("variant `{what}` has no fields");
            self.error_hint(
                codes::BAD_FIELDS,
                span,
                msg,
                format!("write `{what}` without parentheses"),
            );
            return self.error_expr(span);
        }
        let mut b = Bindings::new();
        let Some(values) = self.named_fields_infer(&what, &fields, args, &params, &mut b, span)
        else {
            return self.error_expr(span);
        };
        if let Some(missing) = params.iter().find(|p| !b.iter().any(|(n, _)| n == *p)) {
            let msg = format!("cannot tell what `{missing}` is in this `{what}`");
            let hint = format!(
                "add a type annotation, like `let x: {template}[{}] = ...`",
                params.join(", ")
            );
            self.error_hint(codes::CANNOT_INFER, span, msg, hint);
            return self.error_expr(span);
        }
        let targs: Vec<Ty> = params
            .iter()
            .map(|p| b.iter().find(|(n, _)| n == p).expect("bound").1.clone())
            .collect();
        let ty = self.instance_ty(template, targs);
        let kind = match tag {
            Some(tag) => TExprKind::Variant(tag, values),
            None => TExprKind::Struct(values),
        };
        self.add(kind, ty, span)
    }
}
