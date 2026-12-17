//! Calls to function sources that may be generic, and methods: `x.f()`
//! on a value and `Type.f()` on a type.

use crate::Checker;
use crate::generics::Bindings;
use veri_ast::tast::*;
use veri_ast::{ExprId, ExprKind, Name};
use veri_diagnostics::{Span, codes};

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
            for a in args {
                self.expr(*a, None);
            }
            return self.error_expr(span);
        }
        let mut b = Bindings::new();
        // The receiver first, then the written arguments.
        for (v, pat) in pre.iter().zip(&s.params) {
            let vty = self.ty_of(*v).clone();
            let _ = self.unify(pat, &vty, &mut b);
        }
        let mut values = pre;
        for (a, pat) in args.iter().zip(&s.params[values.len()..]) {
            let h = if self.all_bound(pat, &s.generics, &b) {
                Some(self.subst(pat, &b))
            } else {
                None
            };
            let v = self.expr(*a, h.as_ref());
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
        for (v, pat) in values.iter().zip(&s.params) {
            let want = self.subst(pat, &b);
            self.require(*v, &want, &format!("an argument of `{}`", s.name));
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
    fn owner_name(&self, ty: &Ty) -> Option<String> {
        match ty {
            Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => Some(
                self.instance_of
                    .get(id)
                    .map(|(n, _)| n.clone())
                    .unwrap_or_else(|| self.prog.type_def(*id).name().to_string()),
            ),
            _ => None,
        }
    }

    /// `Type.f(args)` on a user type's name. Returns `None` if `recv` is
    /// not the name of a type.
    pub(crate) fn associated_call(
        &mut self,
        recv: ExprId,
        name: &Name,
        args: &[ExprId],
        hint: Option<&Ty>,
        span: Span,
    ) -> Option<TExprId> {
        let ExprKind::Name(tname) = &self.ast.expr(recv).kind else {
            return None;
        };
        if self.lookup(tname).is_some()
            || !(self.type_names.contains_key(tname) || self.generic_types.contains_key(tname))
        {
            return None;
        }
        let key = (tname.clone(), name.text.clone());
        let Some(&src) = self.methods.get(&key) else {
            let msg = format!("`{tname}` has no function `{}`", name.text);
            self.error(codes::BAD_CALL, name.span, msg);
            for a in args {
                self.expr(*a, None);
            }
            return Some(self.error_expr(span));
        };
        if self.sources[src].has_self {
            let msg = format!("`{}` is a method", self.sources[src].name);
            let hint = format!("call it on a value: `x.{}(...)`", name.text);
            self.error_hint(codes::BAD_CALL, span, msg, hint);
            return Some(self.error_expr(span));
        }
        Some(self.call_source(src, vec![], args, hint, span))
    }

    /// `x.f(args)` where `x` has a user type with method `f`. Returns
    /// `None` if there is no such method.
    pub(crate) fn value_method(
        &mut self,
        r: TExprId,
        name: &Name,
        args: &[ExprId],
        hint: Option<&Ty>,
        span: Span,
    ) -> Option<TExprId> {
        let owner = self.owner_name(self.ty_of(r))?;
        let &src = self.methods.get(&(owner.clone(), name.text.clone()))?;
        if !self.sources[src].has_self {
            let msg = format!("`{}` has no `self`", self.sources[src].name);
            let hint = format!("call it on the type: `{owner}.{}(...)`", name.text);
            self.error_hint(codes::BAD_CALL, span, msg, hint);
            return Some(self.error_expr(span));
        }
        Some(self.call_source(src, vec![r], args, hint, span))
    }
}
