//! Function values: `fn(x: i64) -> i64: x * k`, a named function used as
//! a value, and calls of values (`f(3)` where `f` is one).
//!
//! A lambda's body is checked as a function of its own: the names it uses
//! from the code around it come first, as parameters holding copies, then
//! its own parameters. Function values are pure and copied, so a lambda
//! copies only values that hold no array. closures/lower.rs turns them into
//! sum types and calls once the program is checked.

mod lower;

pub(crate) use lower::lower;

use crate::{Checker, FnCtx};
use veree_ast::parts::{Part, expr_parts};
use veree_ast::tast::*;
use veree_ast::{Arg, Ast, ExprId, ExprKind, Param, TypeExprId};
use veree_diagnostics::{Span, codes};

impl Checker<'_> {
    /// `fn(params) -> ret: body`.
    pub(crate) fn lambda(
        &mut self,
        params: &[Param],
        ret: Option<TypeExprId>,
        body: ExprId,
        span: Span,
    ) -> TExprId {
        if self.f.in_contract {
            let msg = "a contract cannot make a function value";
            let hint = "say what must hold with plain expressions, or call a named function";
            self.error_hint(codes::BAD_FN_VALUE, span, msg, hint);
            return self.error_expr(span);
        }
        let types: Vec<Ty> = params
            .iter()
            .map(|p| p.ty.map_or(Ty::Error, |t| self.resolve(t)))
            .collect();
        let ret = ret.map_or(Ty::Unit, |r| self.resolve(r));
        for p in params {
            if self.lookup(&p.name.text).is_some() {
                self.error_hint(
                    codes::SHADOWING,
                    p.name.span,
                    format!("`{}` is already defined in this function", p.name.text),
                    "Veree does not allow a name to be declared again; choose a different name",
                );
            }
        }
        // Numbered in source order within the function: `main/fn1`.
        let count = self.lambdas.entry(self.home.clone()).or_default();
        *count += 1;
        let name = format!("{}/fn{count}", self.home);
        let mut free = Vec::new();
        free_names(
            self.ast,
            body,
            &mut params.iter().map(|p| p.name.text.clone()).collect(),
            &mut free,
        );
        let mut captured = Vec::new();
        for (name, at) in free {
            let Some(local) = self.lookup(&name) else {
                continue;
            };
            let ty = self.f.locals[local.0 as usize].ty.clone();
            if !self.copyable(&ty) {
                let msg = format!(
                    "a function value copies what it uses, and `{name}` is a {}, which is not copied",
                    self.name(&ty)
                );
                let hint = "pass it to the function as a parameter instead";
                self.error_hint(codes::BAD_FN_VALUE, at, msg, hint);
                return self.error_expr(span);
            }
            captured.push((name, local, ty));
        }
        let outer = std::mem::replace(
            &mut self.f,
            FnCtx {
                ret: Some(ret.clone()),
                ..FnCtx::default()
            },
        );
        self.push_scope();
        for (name, _, ty) in &captured {
            self.declare(name, ty.clone(), false, span);
        }
        for (p, ty) in params.iter().zip(&types) {
            self.declare(&p.name.text, ty.clone(), false, p.name.span);
        }
        let v = self.expr(body, Some(&ret));
        let v = self.coerce(v, &ret, "the result of the function value");
        self.pop_scope();
        let result = self.hidden_local("result", ret.clone());
        let inner = std::mem::replace(&mut self.f, outer);
        let count = (captured.len() + params.len()) as u32;
        let func = FnId(self.prog.fns.len() as u32);
        self.prog.fns.push(TFn {
            name,
            params: (0..count).map(LocalId).collect(),
            ret: ret.clone(),
            locals: inner.locals,
            requires: vec![],
            ensures: vec![],
            olds: vec![],
            result,
            body: v,
            span,
            effects: vec![],
            modes: vec![ParamMode::Owned; count as usize],
            no_alloc: None,
            stack: None,
            decreases: None,
            level: self.level(),
        });
        if self.template {
            self.prog.dropped.push(func);
        }
        let captures = captured
            .into_iter()
            .map(|(_, local, ty)| self.add(TExprKind::Local(local), ty, span))
            .collect();
        let ty = Ty::Fn(types, Box::new(ret));
        self.add(
            TExprKind::Closure(Closure::Lambda { func, captures }),
            ty,
            span,
        )
    }

    /// Whether a function value may copy a value of type `ty`.
    fn copyable(&self, ty: &Ty) -> bool {
        let linear = |c: &Checker, t: &Ty| match t {
            Ty::Struct(id) | Ty::Sum(id) => {
                c.prog.linear.contains(id) || c.prog.must_use.contains(id)
            }
            _ => false,
        };
        ty.is_bottom() || (self.prog.is_copy(ty) && !linear(self, ty))
    }

    /// Function `fid`, named where a value is wanted.
    pub(crate) fn fn_value(&mut self, fid: FnId, name: &str, span: Span) -> TExprId {
        let f = self.prog.func(fid);
        if f.modes.iter().any(|m| *m != ParamMode::Owned) {
            let msg = format!("`{name}` borrows a parameter, so it cannot be a function value");
            let hint = "a function value takes its arguments by value; wrap the call in one: `fn(x: T) -> R: f(&x)`";
            self.error_hint(codes::BAD_FN_VALUE, span, msg, hint);
            return self.error_expr(span);
        }
        let params = f
            .params
            .iter()
            .map(|p| f.locals[p.0 as usize].ty.clone())
            .collect();
        let ty = Ty::Fn(params, Box::new(f.ret.clone()));
        self.add(TExprKind::Closure(Closure::Named(fid)), ty, span)
    }

    /// `f(args)` where local `f` holds a function value.
    pub(crate) fn value_call(
        &mut self,
        local: LocalId,
        at: Span,
        args: &[Arg],
        span: Span,
    ) -> TExprId {
        let l = &self.f.locals[local.0 as usize];
        let (name, ty) = (l.name.clone(), l.ty.clone());
        let Ty::Fn(params, ret) = &ty else {
            unreachable!("a call of a value is a call of a function value");
        };
        if let Some(named) = args.iter().find_map(|a| a.name.as_ref()) {
            let msg = format!("`{name}` takes positional arguments, not named ones");
            self.error(codes::BAD_CALL, named.span, msg);
            return self.error_expr(span);
        }
        if args.len() != params.len() {
            let msg = format!(
                "`{name}` takes {} argument(s), found {}",
                params.len(),
                args.len()
            );
            self.error(codes::ARG_COUNT, span, msg);
            self.check_args(args.iter().map(|a| a.value));
            return self.error_expr(span);
        }
        let callee = self.add(TExprKind::Local(local), ty.clone(), at);
        let mut values = Vec::new();
        for (a, p) in args.iter().zip(params) {
            let v = self.expr(a.value, Some(p));
            values.push(self.coerce(v, p, &format!("an argument of `{name}`")));
        }
        let kind = TExprKind::Closure(Closure::Call(callee, values));
        self.add(kind, (**ret).clone(), span)
    }

    /// Function values are pure: neither a lambda's body nor a function
    /// named as a value may have effects. Runs after effects are inferred.
    pub(crate) fn check_fn_value_effects(&mut self) {
        for i in 0..self.prog.exprs.len() {
            let e = &self.prog.exprs[i];
            let (func, named) = match &e.kind {
                TExprKind::Closure(Closure::Lambda { func, .. }) => (*func, false),
                TExprKind::Closure(Closure::Named(func)) => (*func, true),
                _ => continue,
            };
            let f = self.prog.func(func);
            if f.effects.is_empty() || self.prog.dropped.contains(&func) {
                continue;
            }
            let effects = f.effects.join("`, `");
            let msg = if named {
                format!(
                    "`{}` has effects (`{effects}`), so it cannot be a function value",
                    f.name
                )
            } else {
                format!("a function value cannot have effects, and this one has `{effects}`")
            };
            let hint = "function values are pure; call the function directly where its effects are allowed";
            let span = e.span;
            self.error_hint(codes::BAD_FN_VALUE, span, msg, hint);
        }
    }
}

/// The names `e` uses that `bound` does not hold, each once, in order.
pub(crate) fn free_names(
    ast: &Ast,
    e: ExprId,
    bound: &mut Vec<String>,
    out: &mut Vec<(String, Span)>,
) {
    let mut note = |name: &str, span: Span, bound: &[String]| {
        if !bound.iter().any(|b| b == name) && !out.iter().any(|(n, _)| n == name) {
            out.push((name.to_string(), span));
        }
    };
    let expr = ast.expr(e);
    match &expr.kind {
        ExprKind::Name(n) => note(n, expr.span, bound),
        ExprKind::Call { callee, .. } => note(&callee.text, callee.span, bound),
        ExprKind::Lambda { params, body, .. } => {
            let depth = bound.len();
            bound.extend(params.iter().map(|p| p.name.text.clone()));
            free_names(ast, *body, bound, out);
            bound.truncate(depth);
            return;
        }
        ExprKind::Quantified {
            var, lo, hi, body, ..
        } => {
            free_names(ast, *lo, bound, out);
            free_names(ast, *hi, bound, out);
            bound.push(var.text.clone());
            free_names(ast, *body, bound, out);
            bound.pop();
            return;
        }
        _ => {}
    }
    for part in expr_parts(ast, e) {
        if let Part::Expr(p) = part {
            free_names(ast, p, bound, out);
        }
    }
}
