//! Refinement types: `type Percent = i64 where self <= 100`.
//!
//! A refinement type is a distinct type with a predicate. Unlike a
//! distinct type it converts both ways without being written:
//!
//! - a value of the base type becomes a `Percent` wherever a `Percent` is
//!   expected (a typed `let`, an argument, a field, a result), through a
//!   `Refine` node that checks the predicate;
//! - reading a `Percent` (a local, a field, an element, a call's result)
//!   gives the base type at once, through an `Unwrap` node, so every
//!   operator works on it unchanged.
//!
//! The predicate becomes a function from the base type to `bool`, named
//! `Percent.where`, so every backend checks it with an ordinary call.

use crate::{Checker, FnCtx};
use veree_ast::ExprId;
use veree_ast::tast::*;
use veree_diagnostics::{Span, codes};

impl Checker<'_> {
    /// Make the predicate function of refinement type `id`, whose base is
    /// resolved; its body is checked later by `check_refinements`.
    pub(crate) fn declare_refinement(&mut self, id: TypeId, base: &Ty, pred: ExprId) {
        let allowed = matches!(
            base,
            Ty::I32
                | Ty::I64
                | Ty::F64
                | Ty::Measure(..)
                | Ty::Bool
                | Ty::Str
                | Ty::Array(_)
                | Ty::Error
        );
        if !allowed {
            let span = self.ast.expr(pred).span;
            let msg = format!(
                "a refinement type must refine a number, bool, Str or an array, not {}",
                self.name(base)
            );
            self.error(codes::UNKNOWN_TYPE, span, msg);
        }
        let name = self.prog.type_def(id).name().to_string();
        let span = self.ast.expr(pred).span;
        let fid = FnId(self.prog.fns.len() as u32);
        self.prog.fns.push(TFn {
            name: format!("{name}.where"),
            params: vec![LocalId(0)],
            ret: Ty::Bool,
            locals: vec![Local {
                name: "self".into(),
                ty: base.clone(),
                mutable: false,
            }],
            requires: vec![],
            ensures: vec![],
            olds: vec![],
            result: LocalId(0),
            body: TExprId(0),
            span,
            effects: vec![],
            modes: vec![ParamMode::Owned],
            no_alloc: None,
            stack: None,
            decreases: None,
            level: self.level(),
        });
        let text = self.text(span);
        if let TypeDef::Distinct { refine, .. } = &mut self.prog.types[id.0 as usize] {
            *refine = Some(Refinement { pred: fid, text });
        }
        self.refinements
            .push((self.module, base.clone(), pred, fid));
    }

    /// Check each predicate: a condition about `self`, written like a
    /// contract.
    pub(crate) fn check_refinements(&mut self) {
        for (module, base, pred, fid) in self.refinements.clone() {
            self.enter(module);
            self.f = FnCtx {
                ret: Some(Ty::Bool),
                ..FnCtx::default()
            };
            self.push_scope();
            let span = self.ast.expr(pred).span;
            self.declare("self", base, false, span);
            let c = self.contract(pred, span, false);
            self.pop_scope();
            let result = self.hidden_local("result", Ty::Bool);
            let f = &mut self.prog.fns[fid.0 as usize];
            f.locals = std::mem::take(&mut self.f.locals);
            f.result = result;
            f.body = c.cond;
        }
        self.enter(0);
    }

    /// The base type of a refinement type; any other type unchanged.
    pub(crate) fn unrefined(&self, ty: &Ty) -> Ty {
        match ty {
            Ty::Distinct(id) => match self.prog.type_def(*id) {
                TypeDef::Distinct {
                    base,
                    refine: Some(_),
                    ..
                } => base.clone(),
                _ => ty.clone(),
            },
            _ => ty.clone(),
        }
    }

    /// A value read from somewhere with a refinement type is used as its
    /// base type.
    pub(crate) fn read_refined(&mut self, id: TExprId) -> TExprId {
        let ty = self.ty_of(id).clone();
        let base = self.unrefined(&ty);
        if base == ty {
            return id;
        }
        let span = self.prog.expr(id).span;
        self.add(TExprKind::Unwrap(id), base, span)
    }

    /// Check that `id` has type `want`, as `require` does; a value of the
    /// base type of a refinement type `want` becomes one, with a check.
    pub(crate) fn coerce(&mut self, id: TExprId, want: &Ty, context: &str) -> TExprId {
        if self.prog.refinement(want).is_some() && *self.ty_of(id) == self.unrefined(want) {
            let span = self.prog.expr(id).span;
            return self.add(TExprKind::Refine(id), want.clone(), span);
        }
        self.require(id, want, context);
        id
    }

    /// The value of argument `a` of `fname`, passed as `mode`. What is
    /// lent with `&mut` is the place itself, not what is read from it: a
    /// refined place stays one, so the callee keeps its predicate.
    pub(crate) fn argument_value(
        &mut self,
        a: ExprId,
        mode: ParamMode,
        want: Option<&Ty>,
        fname: &str,
    ) -> TExprId {
        let arg = self.argument(a, mode, fname);
        let v = self.expr(arg, want);
        match mode {
            ParamMode::Mut => self.refined_place(v),
            _ => v,
        }
    }

    /// The refined value that `v` reads as its base, or `v` itself.
    pub(crate) fn refined_place(&self, v: TExprId) -> TExprId {
        match self.prog.expr(v).kind {
            TExprKind::Unwrap(p) if self.prog.refinement(self.ty_of(p)).is_some() => p,
            _ => v,
        }
    }

    /// A change of the array `t`, or of the place `t` inside one: the
    /// predicate of a refined array is about all of it, so its parts do
    /// not change where nothing would check it.
    pub(crate) fn check_whole(&mut self, t: TExprId) {
        let mut at = t;
        loop {
            at = match self.prog.expr(at).kind {
                TExprKind::Index(base, _) | TExprKind::Field(base, _) => base,
                TExprKind::Unwrap(_) => {
                    let place = self.refined_place(at);
                    if place != at {
                        let ty = self.name(&self.ty_of(place).clone());
                        let span = self.prog.expr(place).span;
                        let text = self.text(span);
                        let msg = format!(
                            "cannot change part of `{text}`: `{ty}` says something about the whole array"
                        );
                        let hint = format!(
                            "change a copy and assign it, which checks it: `var next = {text}.clone()`, the change, then `{text} = next`"
                        );
                        self.error_hint(codes::IMMUTABLE, span, msg, hint);
                    }
                    return;
                }
                _ => return,
            };
        }
    }

    /// `coerce` for an argument passed as `mode`: a place lent with `&mut`
    /// has the parameter's type already, or the callee could leave a
    /// value there that the place's own type rules out.
    pub(crate) fn coerce_argument(
        &mut self,
        v: TExprId,
        mode: ParamMode,
        want: &Ty,
        context: &str,
    ) -> TExprId {
        if mode != ParamMode::Mut {
            return self.coerce(v, want, context);
        }
        self.require(v, want, context);
        v
    }

    /// `Percent(x)`: refinement types are not created by a call.
    pub(crate) fn refined_call(&mut self, name: &str, span: Span) -> TExprId {
        let msg = format!("`{name}` is a refinement type, so it is not created with a call");
        let hint = format!(
            "give the value its type, like `let p: {name} = 50`; the value is checked against the refinement there"
        );
        self.error_hint(codes::BAD_CALL, span, msg, hint);
        self.error_expr(span)
    }
}
