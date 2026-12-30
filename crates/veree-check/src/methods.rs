//! Calls to function sources that may be generic, and methods: `x.f()`
//! on a value and `Type.f()` on a type.

use crate::Checker;
use crate::generics::Bindings;
use veree_ast::tast::*;
use veree_ast::{ExprId, ExprKind, Name};
use veree_diagnostics::{Span, codes};

impl Checker<'_> {
    /// Call function source `src`. `pre` holds arguments already checked
    /// (a method's receiver); `args` are the rest.
    pub(crate) fn call_source(
        &mut self,
        src: usize,
        pre: Vec<TExprId>,
        args: &[ExprId],
        hint: Option<&Ty>,
        span: Span,
    ) -> TExprId {
        let s = self.sources[src].clone();
        let shown = if s.has_self {
            s.params.len() - 1
        } else {
            s.params.len()
        };
        if pre.len() + args.len() != s.params.len() {
            let msg = format!(
                "`{}` takes {shown} argument(s), found {}",
                s.name,
                pre.len() + args.len() - (s.params.len() - shown)
            );
            self.error(codes::ARG_COUNT, span, msg);
            self.check_args(args.iter().copied());
            return self.error_expr(span);
        }
        let mut b = Bindings::new();
        // The receiver first, then the written arguments.
        for (v, pat) in pre.iter().zip(&s.params) {
            let vty = self.ty_of(*v).clone();
            let _ = self.unify(pat, &vty, &mut b);
        }
        let mut values = pre;
        let skip = values.len();
        for (i, (a, pat)) in args.iter().zip(&s.params[skip..]).enumerate() {
            let h = if self.all_bound(pat, &s.generics, &b) {
                Some(self.subst(pat, &b))
            } else {
                None
            };
            let v = self.argument_value(*a, s.modes[skip + i], h.as_ref(), &s.name);
            let vty = self.ty_of(v).clone();
            // A mismatch is reported below, against the substituted type.
            let _ = self.unify(pat, &vty, &mut b);
            values.push(v);
        }
        if let Some(h) = hint {
            let mut extra = b.clone();
            if self.unify(&s.ret, h, &mut extra) {
                b = extra;
            }
        }
        if !s.bounds.is_empty() && !self.check_bounds(src, &b, span) {
            return self.error_expr(span);
        }
        if let Some(open) = s.generics.iter().find(|g| !b.iter().any(|(n, _)| n == *g)) {
            let msg = format!("cannot tell what `{open}` is in this call to `{}`", s.name);
            self.error_hint(
                codes::CANNOT_INFER,
                span,
                msg,
                "add a type annotation to the variable that holds the result",
            );
            return self.error_expr(span);
        }
        for ((v, pat), mode) in values.iter_mut().zip(&s.params).zip(&s.modes) {
            let want = self.subst(pat, &b);
            *v = self.coerce_argument(*v, *mode, &want, &format!("an argument of `{}`", s.name));
        }
        let ret = self.subst(&s.ret, &b);
        let fid = match s.fixed {
            Some(fid) => fid,
            None => {
                let targs: Vec<Ty> = s
                    .generics
                    .iter()
                    .map(|g| b.iter().find(|(n, _)| n == g).expect("bound").1.clone())
                    .collect();
                if targs.iter().any(|t| self.has_param(t) || t.is_bottom()) {
                    // Inside a generic body that is being checked: no copy
                    // is made, only the type matters.
                    return self.add(TExprKind::Error, ret, span);
                }
                match self.instantiate_fn(src, targs, span) {
                    Some(fid) => fid,
                    None => return self.error_expr(span),
                }
            }
        };
        self.add(TExprKind::Call(fid, values), ret, span)
    }

    /// The type name methods of a value of type `ty` are found under.
    pub(crate) fn owner_name(&self, ty: &Ty) -> Option<String> {
        match ty {
            Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => Some(
                self.instance_of
                    .get(id)
                    .map(|(n, _)| n.clone())
                    .unwrap_or_else(|| self.prog.type_def(*id).name().to_string()),
            ),
            Ty::I32 | Ty::I64 | Ty::F64 | Ty::Bool | Ty::Str => Some(self.name(ty)),
            _ => None,
        }
    }

    /// `alias.f(args)` where `alias` is a module this file uses. Returns
    /// `None` if `recv` is not the name of such a module.
    pub(crate) fn module_call(
        &mut self,
        recv: ExprId,
        name: &Name,
        args: &[ExprId],
        hint: Option<&Ty>,
        span: Span,
    ) -> Option<TExprId> {
        let ExprKind::Name(alias) = &self.ast.expr(recv).kind else {
            return None;
        };
        let alias = alias.clone();
        let key = self.module_fn_key(&alias, &name.text, name.span)?;
        let Some(&src) = self.fn_sources.get(&key) else {
            let module = self.modules[self.module_alias(&alias)?].name.clone();
            let msg = format!("module `{module}` has no function `{}`", name.text);
            self.error(codes::UNKNOWN_NAME, name.span, msg);
            self.check_args(args.iter().copied());
            return Some(self.error_expr(span));
        };
        Some(self.call_source(src, vec![], args, hint, span))
    }

    /// `Type.f(args)` on a user type's name (`Point` or `geo.Point`).
    /// Returns `None` if `recv` is not the name of a type.
    pub(crate) fn associated_call(
        &mut self,
        recv: ExprId,
        name: &Name,
        args: &[ExprId],
        hint: Option<&Ty>,
        span: Span,
    ) -> Option<TExprId> {
        let recv_expr = self.ast.expr(recv);
        let ExprKind::Name(tname) = &recv_expr.kind else {
            return None;
        };
        let last = tname.rsplit('.').next().unwrap_or(tname);
        if self.lookup(tname).is_some() || !last.starts_with(|c: char| c.is_ascii_uppercase()) {
            return None;
        }
        let tname = tname.clone();
        // `T.f()` on a type parameter: through its traits while the body is
        // generic, on the concrete type in a copy.
        let param = self.type_env.iter().rev().find(|(n, _)| *n == tname);
        if let Some((_, ty)) = param.cloned() {
            if let Ty::Param(p) = &ty {
                return Some(self.trait_call(p, name, None, args, span));
            }
            let src = self
                .owner_name(&ty)
                .and_then(|o| self.methods.get(&(o, name.text.clone())).copied());
            let Some(src) = src else {
                let msg = format!("`{}` has no function `{}`", self.name(&ty), name.text);
                self.error(codes::BAD_CALL, name.span, msg);
                self.check_args(args.iter().copied());
                return Some(self.error_expr(span));
            };
            return Some(self.call_source(src, vec![], args, hint, span));
        }
        let Some(key) = self.resolve_key(&tname, recv_expr.span) else {
            self.check_args(args.iter().copied());
            return Some(self.error_expr(span));
        };
        if !(self.type_names.contains_key(&key) || self.generic_types.contains_key(&key)) {
            return None;
        }
        let Some(&src) = self.methods.get(&(key, name.text.clone())) else {
            let msg = format!("`{tname}` has no function `{}`", name.text);
            self.error(codes::BAD_CALL, name.span, msg);
            self.check_args(args.iter().copied());
            return Some(self.error_expr(span));
        };
        if self.sources[src].has_self {
            let msg = format!("`{}` is a method", self.sources[src].name);
            let hint = format!("call it on a value: `x.{}(...)`", name.text);
            self.error_hint(codes::BAD_CALL, span, msg, hint);
            return Some(self.error_expr(span));
        }
        self.check_method_visible(src, name.span);
        Some(self.call_source(src, vec![], args, hint, span))
    }

    /// A method from another module must be `pub`.
    fn check_method_visible(&mut self, src: usize, span: Span) {
        let s = &self.sources[src];
        if s.module != self.module && !s.public {
            let (name, m) = (s.decl.name.text.clone(), s.module);
            self.private_error(&name, m, span);
        }
    }

    /// `x.f(args)` where `x` has a user type with method `f`. Returns
    /// `None` if there is no such method.
    pub(crate) fn value_method(
        &mut self,
        r: TExprId,
        recv: ExprId,
        name: &Name,
        args: &[ExprId],
        hint: Option<&Ty>,
        span: Span,
    ) -> Option<TExprId> {
        if let Ty::Param(p) = self.ty_of(r).clone() {
            return Some(self.trait_call(&p, name, Some(r), args, span));
        }
        // A refinement type's own methods come before those of its base.
        let place = self.refined_place(r);
        let find = |r: TExprId| {
            let owner = self.owner_name(self.ty_of(r))?;
            let &src = self.methods.get(&(owner.clone(), name.text.clone()))?;
            Some((r, owner, src))
        };
        let (mut r, owner, src) = find(place).or_else(|| find(r))?;
        self.check_method_visible(src, name.span);
        if !self.sources[src].has_self {
            let msg = format!("`{}` has no `self`", self.sources[src].name);
            let short = owner.rsplit('.').next().unwrap_or(&owner);
            let hint = format!("call it on the type: `{short}.{}(...)`", name.text);
            self.error_hint(codes::BAD_CALL, span, msg, hint);
            return Some(self.error_expr(span));
        }
        // `x.f()` lends `x`, mutably for a `&mut self` method.
        if self.sources[src].modes.first() == Some(&ParamMode::Mut) {
            self.lend_mut(recv);
            r = place;
        }
        Some(self.call_source(src, vec![r], args, hint, span))
    }
}
