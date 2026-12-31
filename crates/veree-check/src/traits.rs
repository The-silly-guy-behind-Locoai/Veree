//! Traits: `trait Show:` with function signatures and laws,
//! `impl Show for Point:`, and bounds on type parameters (`fn f[T: Show]`).
//!
//! Generic functions are monomorphized, so a trait only matters while a
//! generic body is checked with its type parameters open: there a call on
//! a bounded `T` (`x.show()`, `T.empty()`) is typed from the trait's
//! signature. In each concrete copy the same call is an ordinary method
//! call on the concrete type. A call that makes a copy checks that every
//! type argument implements its bounds.

use crate::Checker;
use crate::generics::Bindings;
use veree_ast::tast::*;
use veree_ast::{ExprId, ItemKind, Member, Name, TraitItem};
use veree_diagnostics::{Span, codes};

/// A trait as declared: its signatures in terms of `Self`.
#[derive(Clone)]
pub(crate) struct TraitInfo {
    pub module: usize,
    /// The trait's index among its module's items.
    pub item: usize,
    pub sigs: Vec<TraitSig>,
}

#[derive(Clone)]
pub(crate) struct TraitSig {
    pub name: String,
    pub has_self: bool,
    pub param_names: Vec<String>,
    pub params: Vec<Ty>,
    pub modes: Vec<ParamMode>,
    pub ret: Ty,
}

/// An `impl Trait for Type:` block, checked against its trait once every
/// function is declared.
#[derive(Clone)]
pub(crate) struct ImplInfo {
    pub module: usize,
    pub trait_name: Name,
    pub owner: String,
    pub self_ty: Ty,
    pub fns: Vec<Name>,
    pub generic: bool,
}

/// The type of a built-in type that `impl Trait for NAME:` may name.
pub(crate) fn builtin_owner(name: &str) -> Option<Ty> {
    match name {
        "i32" => Some(Ty::I32),
        "i64" => Some(Ty::I64),
        "f64" => Some(Ty::F64),
        "bool" => Some(Ty::Bool),
        "Str" => Some(Ty::Str),
        _ => None,
    }
}

/// The methods every value has. A type cannot define its own: a copy of a
/// generic function would call that one instead.
pub(crate) const ANY_VALUE: &[&str] = &["clone", "hash"];

/// Methods every value of a built-in type has, which a trait's function
/// may not be named after when it is implemented for one.
const BUILTIN_METHODS: &[&str] = &[
    "clone",
    "hash",
    "to_i64",
    "near",
    "ct_eq",
    "byte",
    "try_into",
    "bit_and",
    "bit_or",
    "bit_xor",
    "bit_not",
    "shift_left",
    "shift_right",
    "shift_right_zeros",
    "count_ones",
];

fn self_is(ty: &Ty) -> Bindings {
    vec![("Self".to_string(), ty.clone())]
}

impl Checker<'_> {
    pub(crate) fn declare_traits(&mut self) {
        for m in 0..self.modules.len() {
            self.enter(m);
            let ast = self.ast;
            for (index, item) in ast.items.iter().enumerate() {
                let ItemKind::Trait { name, members, .. } = &item.kind else {
                    continue;
                };
                let key = self.key(&name.text);
                if self.traits.contains_key(&key) || self.decl_spans.contains_key(&key) {
                    self.duplicate(&name.text, name.span);
                    continue;
                }
                self.decl_spans.insert(key.clone(), name.span);
                if item.public {
                    self.public.insert(key.clone());
                }
                let saved =
                    std::mem::replace(&mut self.type_env, self_is(&Ty::Param("Self".into())));
                let mut sigs: Vec<TraitSig> = Vec::new();
                for member in members {
                    let Member::Item {
                        item: TraitItem::Sig { name, params, ret },
                        ..
                    } = member
                    else {
                        continue;
                    };
                    if sigs.iter().any(|s| s.name == name.text) {
                        self.duplicate(&name.text, name.span);
                        continue;
                    }
                    let mut modes = Vec::new();
                    let types = params
                        .iter()
                        .map(|p| match p.ty {
                            None => {
                                modes.push(if p.mut_self {
                                    ParamMode::Mut
                                } else {
                                    ParamMode::Shared
                                });
                                Ty::Param("Self".into())
                            }
                            Some(t) => {
                                let (mode, t) = self.param_type(t);
                                modes.push(mode);
                                self.resolve(t)
                            }
                        })
                        .collect();
                    sigs.push(TraitSig {
                        name: name.text.clone(),
                        has_self: params.first().is_some_and(|p| p.ty.is_none()),
                        param_names: params.iter().map(|p| p.name.text.clone()).collect(),
                        params: types,
                        modes,
                        ret: ret.map_or(Ty::Unit, |t| self.resolve(t)),
                    });
                }
                self.type_env = saved;
                self.traits.insert(
                    key,
                    TraitInfo {
                        module: m,
                        item: index,
                        sigs,
                    },
                );
            }
        }
        self.enter(0);
    }

    /// The traits named in a bound, by qualified name; unknown ones are
    /// reported.
    pub(crate) fn bound_keys(&mut self, names: &[Name]) -> Vec<String> {
        let mut out = Vec::new();
        for n in names {
            let Some(key) = self.resolve_key(&n.text, n.span) else {
                continue;
            };
            if self.traits.contains_key(&key) {
                out.push(key);
            } else {
                let msg = format!("unknown trait `{}`", n.text);
                self.error(codes::UNKNOWN_TYPE, n.span, msg);
            }
        }
        out
    }

    /// Each `impl Trait for Type:` has exactly the trait's functions, with
    /// its signatures (`Self` being the type).
    pub(crate) fn check_impls(&mut self) {
        for imp in self.pending_impls.clone() {
            self.enter(imp.module);
            let t = &imp.trait_name;
            let Some(key) = self.bound_keys(std::slice::from_ref(t)).pop() else {
                continue;
            };
            if imp.generic {
                let msg = "an `impl` of a trait for a generic type is not supported yet";
                self.error(codes::UNKNOWN_TYPE, t.span, msg);
                continue;
            }
            let short = imp
                .owner
                .rsplit('.')
                .next()
                .unwrap_or(&imp.owner)
                .to_string();
            if !self.impls.insert((key.clone(), imp.owner.clone())) {
                let msg = format!("`{short}` already implements `{}`", t.text);
                self.error(codes::DUPLICATE, t.span, msg);
                continue;
            }
            let sigs = self.traits[&key].sigs.clone();
            if builtin_owner(&imp.owner).is_some()
                && let Some(f) = imp
                    .fns
                    .iter()
                    .find(|f| BUILTIN_METHODS.contains(&f.text.as_str()))
            {
                let msg = format!("`{short}` already has a method `{}`", f.text);
                let hint = format!("rename `{}` in `{}`", f.text, t.text);
                self.error_hint(codes::DUPLICATE, f.span, msg, hint);
                continue;
            }
            let b = self_is(&imp.self_ty);
            let mut missing = Vec::new();
            for sig in &sigs {
                let src = imp
                    .fns
                    .iter()
                    .any(|f| f.text == sig.name)
                    .then(|| {
                        self.methods
                            .get(&(imp.owner.clone(), sig.name.clone()))
                            .copied()
                    })
                    .flatten();
                let params: Vec<Ty> = sig.params.iter().map(|p| self.subst(p, &b)).collect();
                let ret = self.subst(&sig.ret, &b);
                let text = self.sig_text(sig, &params, &ret);
                let Some(src) = src else {
                    missing.push(format!("`{text}`"));
                    continue;
                };
                let s = &self.sources[src];
                if s.has_self != sig.has_self
                    || s.params != params
                    || s.ret != ret
                    || s.modes != sig.modes
                {
                    let span = s.decl.name.span;
                    let msg = format!(
                        "`{}` does not match its signature in `{}`",
                        sig.name, t.text
                    );
                    self.error_hint(codes::TYPE_MISMATCH, span, msg, format!("write `{text}`"));
                }
            }
            if !missing.is_empty() {
                let msg = format!("`{short}` is missing functions of `{}`", t.text);
                let hint = format!("add {} to the `impl`", missing.join(", "));
                self.error_hint(codes::MISSING_IMPL, t.span, msg, hint);
            }
            for f in &imp.fns {
                if !sigs.iter().any(|s| s.name == f.text) {
                    let msg = format!("`{}` is not a function of `{}`", f.text, t.text);
                    let hint = format!("put other functions in a separate `impl {short}:` block");
                    self.error_hint(codes::BAD_CALL, f.span, msg, hint);
                }
            }
        }
        self.enter(0);
    }

    /// `fn combine(a: Sum, b: Sum) -> Sum`.
    fn sig_text(&self, sig: &TraitSig, params: &[Ty], ret: &Ty) -> String {
        let parts: Vec<String> = sig
            .param_names
            .iter()
            .zip(params)
            .enumerate()
            .map(|(i, (n, t))| {
                let lent = match sig.modes[i] {
                    ParamMode::Owned => "",
                    ParamMode::Shared => "&",
                    ParamMode::Mut => "&mut ",
                };
                match (i == 0 && sig.has_self, sig.modes[i]) {
                    (true, ParamMode::Mut) => "&mut self".to_string(),
                    (true, _) => n.clone(),
                    _ => format!("{n}: {lent}{}", self.name(t)),
                }
            })
            .collect();
        let ret = if *ret == Ty::Unit {
            String::new()
        } else {
            format!(" -> {}", self.name(ret))
        };
        format!("fn {}({}){ret}", sig.name, parts.join(", "))
    }

    /// A call on an open type parameter inside a generic body: `x.f(...)`
    /// (with `recv`) or `T.f(...)`. It is typed from the signature in one
    /// of the parameter's traits; the concrete copies call the method.
    pub(crate) fn trait_call(
        &mut self,
        param: &str,
        name: &Name,
        recv: Option<TExprId>,
        args: &[ExprId],
        span: Span,
    ) -> TExprId {
        let traits: Vec<String> = self
            .bounds
            .iter()
            .filter(|(p, _)| p == param)
            .flat_map(|(_, ts)| ts.clone())
            .collect();
        let found = traits.iter().find_map(|t| {
            let sig = self.traits[t].sigs.iter().find(|s| s.name == name.text)?;
            Some(sig.clone())
        });
        let Some(sig) = found else {
            let msg = format!("`{param}` has no function `{}`", name.text);
            let hint = if traits.is_empty() {
                format!(
                    "add a bound to the type parameter, like `[{param}: Show]`, naming a trait with `{}`",
                    name.text
                )
            } else {
                let shown: Vec<&str> = traits
                    .iter()
                    .map(|t| t.rsplit('.').next().unwrap_or(t))
                    .collect();
                format!(
                    "its traits ({}) do not declare `{}`",
                    shown.join(", "),
                    name.text
                )
            };
            self.error_hint(codes::BAD_CALL, name.span, msg, hint);
            self.check_args(args.iter().copied());
            return self.error_expr(span);
        };
        if sig.has_self != recv.is_some() {
            let (msg, hint) = if sig.has_self {
                (
                    format!("`{}` is a method", sig.name),
                    format!("call it on a value: `x.{}(...)`", sig.name),
                )
            } else {
                (
                    format!("`{}` has no `self`", sig.name),
                    format!("call it on the type: `{param}.{}(...)`", sig.name),
                )
            };
            self.error_hint(codes::BAD_CALL, span, msg, hint);
            return self.error_expr(span);
        }
        let b = self_is(&Ty::Param(param.to_string()));
        let skip = usize::from(recv.is_some());
        if args.len() + skip != sig.params.len() {
            let msg = format!(
                "`{}` takes {} argument(s), found {}",
                sig.name,
                sig.params.len() - skip,
                args.len()
            );
            self.error(codes::ARG_COUNT, span, msg);
            self.check_args(args.iter().copied());
            return self.error_expr(span);
        }
        for (i, (a, p)) in args.iter().zip(&sig.params[skip..]).enumerate() {
            let want = self.subst(p, &b);
            let mode = sig.modes[skip + i];
            let v = self.argument_value(*a, mode, Some(&want), &sig.name);
            self.coerce_argument(v, mode, &want, &format!("an argument of `{}`", sig.name));
        }
        let ret = self.subst(&sig.ret, &b);
        // Only the type matters here: generic bodies are not compiled.
        self.add(TExprKind::Error, ret, span)
    }

    /// Before a call makes a copy of generic function `src`: every type
    /// argument implements the traits its parameter is bounded by.
    pub(crate) fn check_bounds(&mut self, src: usize, b: &Bindings, span: Span) -> bool {
        let s = self.sources[src].clone();
        let mut ok = true;
        for (param, traits) in &s.bounds {
            let Some((_, ty)) = b.iter().find(|(n, _)| n == param) else {
                continue;
            };
            for t in traits {
                let has = match ty {
                    Ty::Error => true,
                    Ty::Param(p) => self.bounds.iter().any(|(q, ts)| q == p && ts.contains(t)),
                    _ => self
                        .owner_name(ty)
                        .is_some_and(|o| self.impls.contains(&(t.clone(), o))),
                };
                if !has {
                    let short = t.rsplit('.').next().unwrap_or(t);
                    let shown = self.name(ty);
                    let msg = format!(
                        "`{shown}` does not implement `{short}`, which `{}` needs for `{param}`",
                        s.decl.name.text
                    );
                    let hint = match ty {
                        Ty::Param(p) => {
                            format!("add the bound to the type parameter: `[{p}: {short}]`")
                        }
                        _ => format!("add `impl {short} for {shown}:` with the trait's functions"),
                    };
                    self.error_hint(codes::MISSING_IMPL, span, msg, hint);
                    ok = false;
                }
            }
        }
        ok
    }
}
