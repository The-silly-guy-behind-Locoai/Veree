//! Function signatures: declaring every function, and checking each
//! body (in `bodies`) and each generic copy.

use crate::{Checker, FnSource};
use veree_ast::tast::*;
use veree_ast::{FnDecl, ItemKind, Member, Name};
use veree_diagnostics::{Span, codes};

/// Function names that are built in and cannot be redefined.
const BUILTIN_FNS: &[&str] = &[
    "print",
    "old",
    "i32",
    "i64",
    "f64",
    "todo",
    "random",
    "now",
    "program_args",
    "read_file",
    "write_file",
    "run_program",
    "exchange",
    "exchange_tls",
    "open_port",
    "open_port_tls",
    "next_request",
    "read_request",
    "send_reply",
    "eprint",
    "exit",
];

/// What checking a function body produces.
pub(crate) struct Checked {
    pub(crate) locals: Vec<Local>,
    pub(crate) requires: Vec<TContract>,
    pub(crate) ensures: Vec<TContract>,
    pub(crate) olds: Vec<(LocalId, TExprId)>,
    pub(crate) result: LocalId,
    pub(crate) body: TExprId,
    pub(crate) no_alloc: Option<Span>,
    pub(crate) stack: Option<(i64, Span)>,
    pub(crate) decreases: Option<TContract>,
}

impl<'a> Checker<'a> {
    pub(crate) fn declare_fns(&mut self) {
        for m in 0..self.modules.len() {
            self.enter(m);
            self.declare_module_fns();
        }
        self.enter(0);
    }

    fn declare_module_fns(&mut self) {
        let ast = self.ast;
        for item in &ast.items {
            match &item.kind {
                ItemKind::Fn(decl) => self.declare_fn(decl, None, item.public, item.span),
                ItemKind::Extern { .. } => self.declare_externs(&item.kind),
                ItemKind::Impl {
                    target,
                    params,
                    fns,
                    trait_name,
                    ..
                } => {
                    let Some(owner) = self.impl_owner(target, params, trait_name.is_some()) else {
                        self.bad_impls.push(target.span);
                        continue;
                    };
                    if let Some(t) = trait_name {
                        self.pending_impls.push(crate::traits::ImplInfo {
                            module: self.module,
                            trait_name: t.clone(),
                            owner: owner.name.clone(),
                            self_ty: owner.self_ty.clone(),
                            fns: fns
                                .iter()
                                .filter_map(|m| match m {
                                    Member::Item { item, .. } => Some(item.name.clone()),
                                    Member::Comment { .. } => None,
                                })
                                .collect(),
                            generic: !params.is_empty(),
                        });
                    }
                    for m in fns {
                        if let Member::Item { item, .. } = m {
                            self.declare_fn(item, Some(&owner), item.public, item.name.span);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// The type an `impl` block is for, with its type parameters, or
    /// `None` after reporting why it cannot have one.
    fn impl_owner(&mut self, target: &Name, params: &[Name], of_trait: bool) -> Option<Owner> {
        if let Some(self_ty) = crate::traits::builtin_owner(&target.text) {
            if !of_trait {
                let t = &target.text;
                let msg = format!("`{t}` is a built-in type, so its methods come from traits");
                let hint = format!(
                    "write `impl Trait for {t}:` with a trait's functions, or a function with a parameter of type `{t}`"
                );
                self.error_hint(codes::UNKNOWN_TYPE, target.span, msg, hint);
                return None;
            }
            if let Some(p) = params.first() {
                let msg = format!("`{}` has no type parameters", target.text);
                self.error(codes::UNKNOWN_TYPE, p.span, msg);
                return None;
            }
            return Some(Owner {
                name: target.text.clone(),
                self_ty,
                generics: vec![],
            });
        }
        let name = self.key(&target.text);
        let (self_ty, want) = if let Some(&id) = self.type_names.get(&name) {
            let ty = match self.prog.type_def(id) {
                TypeDef::Struct { .. } => Ty::Struct(id),
                TypeDef::Sum { .. } => Ty::Sum(id),
                TypeDef::Distinct { .. } => Ty::Distinct(id),
            };
            (ty, vec![])
        } else if let Some((_, _, ps)) = self.generic_types.get(&name).cloned() {
            let args = ps.iter().cloned().map(Ty::Param).collect();
            (self.instance_ty(&name, args), ps)
        } else {
            let msg = format!("unknown type `{}`", target.text);
            self.error_hint(
                codes::UNKNOWN_TYPE,
                target.span,
                msg,
                "`impl` adds functions to a type declared in this file",
            );
            return None;
        };
        let generics = self.type_param_names(params);
        let states = self.state_params.get(&name).cloned().unwrap_or_default();
        if let Some(p) = params
            .iter()
            .find(|p| states.iter().flatten().any(|s| *s == p.text))
        {
            let msg = format!("`impl` cannot add methods for the one state `{}`", p.text);
            let hint = format!(
                "write `impl {name}{}:` for every state, and a function like `fn f(x: {name}[{}])` for one",
                type_params_text(&want),
                p.text
            );
            self.error_hint(codes::UNKNOWN_TYPE, p.span, msg, hint);
            return None;
        }
        if generics != want {
            let msg = if want.is_empty() {
                format!("`{name}` has no type parameters")
            } else {
                format!("`{name}` has type parameters")
            };
            let hint = format!("write `impl {name}{}:`", type_params_text(&want));
            self.error_hint(codes::UNKNOWN_TYPE, target.span, msg, hint);
            return None;
        }
        Some(Owner {
            name,
            self_ty,
            generics,
        })
    }

    /// Record a function or method, and make its `TFn` now unless it is
    /// generic (then each use makes a copy).
    pub(crate) fn declare_fn(
        &mut self,
        decl: &'a FnDecl,
        owner: Option<&Owner>,
        public: bool,
        span: Span,
    ) {
        let name = &decl.name;
        let full = match owner {
            Some(o) => format!("{}.{}", o.name, name.text),
            None => self.key(&name.text),
        };
        let mut generics = owner.map(|o| o.generics.clone()).unwrap_or_default();
        for p in &decl.type_params {
            if generics.contains(&p.text) {
                self.duplicate(&p.text, p.span);
            }
        }
        generics.extend(self.type_param_names(&decl.type_params));
        let saved = std::mem::replace(
            &mut self.type_env,
            generics
                .iter()
                .map(|g| (g.clone(), Ty::Param(g.clone())))
                .collect(),
        );
        let has_self = decl.params.first().is_some_and(|p| p.ty.is_none());
        let mut modes = Vec::new();
        let params: Vec<Ty> = decl
            .params
            .iter()
            .map(|p| match (p.ty, owner) {
                (Some(t), _) => {
                    let (mode, t) = self.param_type(t);
                    modes.push(mode);
                    self.resolve(t)
                }
                (None, Some(o)) => {
                    modes.push(if p.mut_self {
                        ParamMode::Mut
                    } else {
                        ParamMode::Shared
                    });
                    o.self_ty.clone()
                }
                (None, None) => {
                    modes.push(ParamMode::Owned);
                    Ty::Error
                }
            })
            .collect();
        let ret = decl.ret.map(|t| self.resolve(t)).unwrap_or(Ty::Unit);
        self.type_env = saved;
        let mut bounds = Vec::new();
        for (p, names) in decl.type_params.iter().zip(&decl.bounds) {
            if !names.is_empty() {
                let keys = self.bound_keys(names);
                bounds.push((p.text.clone(), keys));
            }
        }

        let src = self.sources.len();
        let taken = match owner {
            Some(o) => self
                .methods
                .contains_key(&(o.name.clone(), name.text.clone())),
            None => self.fn_sources.contains_key(&full),
        };
        if owner.is_none() && BUILTIN_FNS.contains(&name.text.as_str()) {
            let msg = format!("`{}` is a built-in function", name.text);
            self.error(codes::DUPLICATE, name.span, msg);
        } else if owner.is_some_and(|o| crate::traits::builtin_owner(&o.name).is_none())
            && crate::traits::ANY_VALUE.contains(&name.text.as_str())
        {
            let msg = format!("every value has a method `{}` already", name.text);
            self.error_hint(codes::DUPLICATE, name.span, msg, "choose another name");
        } else if taken {
            self.duplicate(&full, name.span);
        } else if let Some(o) = owner {
            self.methods
                .insert((o.name.clone(), name.text.clone()), src);
        } else {
            self.fn_sources.insert(full.clone(), src);
            self.decl_spans.insert(full.clone(), name.span);
            if public {
                self.public.insert(full.clone());
            }
        }
        let fixed = generics.is_empty().then(|| {
            let id = FnId(self.prog.fns.len() as u32);
            self.prog
                .fns
                .push(new_fn(&full, decl, &params, &modes, &ret, span));
            id
        });
        // Calls mean the first of two functions with one name.
        if let (Some(id), None, false) = (fixed, owner, taken) {
            self.fn_names.entry(full.clone()).or_insert(id);
        }
        if owner.is_none() && self.module == 0 && name.text == "main" {
            if !params.is_empty() || ret != Ty::Unit || !generics.is_empty() {
                self.error_hint(
                    codes::BAD_MAIN,
                    name.span,
                    "`main` must take no parameters and return nothing",
                    "write `fn main():`",
                );
            }
            self.prog.main = fixed;
        }
        self.sources.push(FnSource {
            decl,
            module: self.module,
            public,
            name: full,
            generics,
            has_self,
            params,
            ret,
            fixed,
            bounds,
            modes,
        });
    }

    /// The mode of a parameter's written type, and the type without `&`.
    pub(crate) fn param_type(
        &self,
        t: veree_ast::TypeExprId,
    ) -> (ParamMode, veree_ast::TypeExprId) {
        match self.ast.ty(t).kind {
            veree_ast::TypeExprKind::Ref { mutable, inner } => {
                let mode = if mutable {
                    ParamMode::Mut
                } else {
                    ParamMode::Shared
                };
                (mode, inner)
            }
            _ => (ParamMode::Owned, t),
        }
    }

    /// Check every function body. A generic one is checked once with its
    /// type parameters open; that check reports its errors, and the
    /// result is dropped.
    pub(crate) fn check_fns(&mut self) {
        for src in 0..self.sources.len() {
            let s = self.sources[src].clone();
            self.enter(s.module);
            self.type_env = s
                .generics
                .iter()
                .map(|g| (g.clone(), Ty::Param(g.clone())))
                .collect();
            self.bounds = s.bounds.clone();
            match s.fixed {
                Some(id) => {
                    let tfn = self.prog.func(id).clone();
                    let checked = self.check_body(s.decl, &tfn, Some(id));
                    self.store(id, checked);
                }
                None => {
                    let tfn = new_fn(
                        &s.name,
                        s.decl,
                        &s.params,
                        &s.modes,
                        &s.ret,
                        s.decl.name.span,
                    );
                    self.template = true;
                    self.check_body(s.decl, &tfn, None);
                    self.template = false;
                }
            }
        }
        self.type_env.clear();
        self.bounds.clear();
        self.enter(0);
    }

    /// Check the copies of generic functions that the program uses. Their
    /// templates were checked already, so this runs only on a program
    /// without errors.
    pub(crate) fn check_instances(&mut self) {
        if !self.diags.is_empty() {
            return;
        }
        self.in_instance = true;
        // In the order they were made, which is the order of their ids.
        while let Some((id, src, args)) = self.pending.pop_front() {
            let s = self.sources[src].clone();
            self.enter(s.module);
            self.type_env = s.generics.iter().cloned().zip(args).collect();
            let tfn = self.prog.func(id).clone();
            let checked = self.check_body(s.decl, &tfn, Some(id));
            self.store(id, checked);
        }
        self.in_instance = false;
        self.type_env.clear();
        self.enter(0);
    }

    fn store(&mut self, id: FnId, c: Checked) {
        let out = &mut self.prog.fns[id.0 as usize];
        out.locals = c.locals;
        out.requires = c.requires;
        out.ensures = c.ensures;
        out.olds = c.olds;
        out.result = c.result;
        out.body = c.body;
        out.no_alloc = c.no_alloc;
        out.stack = c.stack;
        out.decreases = c.decreases;
        out.level = self.levels[self.module];
    }
}

/// The type an `impl` block adds functions to.
pub(crate) struct Owner {
    name: String,
    self_ty: Ty,
    generics: Vec<String>,
}

fn type_params_text(params: &[String]) -> String {
    if params.is_empty() {
        String::new()
    } else {
        format!("[{}]", params.join(", "))
    }
}

/// A function with its signature and an empty body, filled in when the
/// body is checked.
fn new_fn(
    name: &str,
    decl: &FnDecl,
    params: &[Ty],
    modes: &[ParamMode],
    ret: &Ty,
    span: Span,
) -> TFn {
    let locals: Vec<Local> = decl
        .params
        .iter()
        .zip(params)
        .map(|(p, ty)| Local {
            name: p.name.text.clone(),
            ty: ty.clone(),
            mutable: false,
        })
        .collect();
    TFn {
        name: name.to_string(),
        params: (0..locals.len() as u32).map(LocalId).collect(),
        ret: ret.clone(),
        locals,
        requires: vec![],
        ensures: vec![],
        olds: vec![],
        result: LocalId(0),
        body: TExprId(0),
        span,
        effects: vec![],
        modes: modes.to_vec(),
        no_alloc: None,
        stack: None,
        decreases: None,
        level: Level::Checked,
    }
}
