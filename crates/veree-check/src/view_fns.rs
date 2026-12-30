//! The parts of a view that become functions: a view used inside another
//! with its arguments, the state an `input` binds, link targets, style
//! references, gaps, and the function made for each expression and click
//! handler (see views.rs).

use crate::views::{Body, Named, Sig};
use crate::{Checker, FnCtx, Mode};
use veree_ast::tast::view::TNode;
use veree_ast::tast::*;
use veree_ast::{ExprId, ExprKind, Name, StrPiece};
use veree_diagnostics::codes;

impl Checker<'_> {
    /// `Other(a: e)`: the view used and a function for each argument.
    pub(crate) fn view_use(
        &mut self,
        view: &str,
        e: ExprId,
        scope: &[Named],
        sigs: &[Sig],
    ) -> Option<TNode> {
        let ExprKind::Call { callee, args } = &self.ast.expr(e).kind else {
            return None;
        };
        let key = self.ui_key(callee, sigs.iter().map(|(n, _)| n))?;
        if key.is_empty() {
            return None;
        }
        let Some(index) = sigs.iter().position(|(n, _)| *n == key) else {
            self.error_hint(
                codes::BAD_VIEW,
                callee.span,
                format!("there is no view named `{}`", callee.text),
                "a view shows other views, declared with `view Name(...):`",
            );
            return None;
        };
        let params = &sigs[index].1;
        let mut fns = vec![None; params.len()];
        for arg in args {
            let Some(name) = &arg.name else {
                let span = self.ast.expr(arg.value).span;
                self.error_hint(
                    codes::BAD_VIEW,
                    span,
                    "a view's arguments are named",
                    format!("write `{}(name: value)`", callee.text),
                );
                return None;
            };
            let Some(i) = params.iter().position(|(n, _)| *n == name.text) else {
                self.error(
                    codes::BAD_VIEW,
                    name.span,
                    format!("view `{}` has no parameter `{}`", callee.text, name.text),
                );
                return None;
            };
            let label = format!("{view} argument {}", name.text);
            let want = Some(params[i].1.clone());
            fns[i] = Some(
                self.view_fn(&label, scope, Body::Expr(arg.value, "an argument"), want)
                    .0,
            );
        }
        let missing: Vec<&str> = params
            .iter()
            .zip(&fns)
            .filter(|(_, f)| f.is_none())
            .map(|((n, _), _)| n.as_str())
            .collect();
        if !missing.is_empty() {
            self.error(
                codes::BAD_VIEW,
                callee.span,
                format!("view `{}` needs `{}`", callee.text, missing.join("`, `")),
            );
            return None;
        }
        Some(TNode::Use {
            view: index,
            args: fns.into_iter().flatten().collect(),
            span: self.ast.expr(e).span,
        })
    }

    /// The index of the `Str` state an input changes.
    pub(crate) fn bound_state(&mut self, bind: &Name, scope: &[Named]) -> Option<usize> {
        let states: Vec<&Named> = scope.iter().filter(|n| n.state).collect();
        let Some(i) = states.iter().position(|n| n.name == bind.text) else {
            self.error_hint(
                codes::BAD_VIEW,
                bind.span,
                format!("`{}` is not a state of this view", bind.text),
                "an input changes a state: declare it with `state name = \"\"`",
            );
            return None;
        };
        if !matches!(states[i].ty, Ty::Str | Ty::Error) {
            let name = self.name(&states[i].ty);
            self.error_hint(
                codes::BAD_VIEW,
                bind.span,
                format!(
                    "an input changes a `Str` state, and `{}` is `{name}`",
                    bind.text
                ),
                "keep the text in a `Str` state and convert it where it is used",
            );
            return None;
        }
        Some(i)
    }

    pub(crate) fn link_target(&mut self, to: &Name, sigs: &[Sig]) -> Option<usize> {
        let key = self.ui_key(to, sigs.iter().map(|(n, _)| n))?;
        if key.is_empty() {
            return None;
        }
        match sigs.iter().position(|(n, _)| *n == key) {
            Some(i) if sigs[i].1.is_empty() => Some(i),
            Some(_) => {
                self.error_hint(
                    codes::BAD_VIEW,
                    to.span,
                    format!("a link cannot go to `{}`: it has parameters", to.text),
                    "a link shows a whole page, a view without parameters",
                );
                None
            }
            None => {
                self.error(
                    codes::BAD_VIEW,
                    to.span,
                    format!("there is no view named `{}`", to.text),
                );
                None
            }
        }
    }

    pub(crate) fn style_ref(&mut self, style: &Option<Name>) -> Option<usize> {
        let s = style.as_ref()?;
        let names: Vec<String> = self.prog.styles.iter().map(|t| t.name.clone()).collect();
        let key = self.ui_key(s, names.iter())?;
        if key.is_empty() {
            return None;
        }
        let found = self.prog.styles.iter().position(|t| t.name == key);
        if found.is_none() {
            self.error(
                codes::BAD_VIEW,
                s.span,
                format!("there is no style named `{}`", s.text),
            );
        }
        found
    }

    pub(crate) fn gap(&mut self, g: ExprId) -> Option<i64> {
        let e = self.ast.expr(g);
        if let ExprKind::Int(n) = e.kind
            && n <= 10_000
        {
            return Some(n as i64);
        }
        self.error_hint(
            codes::BAD_VIEW,
            e.span,
            "`gap` needs a whole number of pixels, such as `8`",
            "a layout's sizes are written out, not computed",
        );
        None
    }

    /// Whether `e` is a string literal with nothing but spaces.
    pub(crate) fn blank_text(&self, e: ExprId) -> bool {
        match &self.ast.expr(e).kind {
            ExprKind::Str(pieces) => pieces
                .iter()
                .all(|p| matches!(p, StrPiece::Text(t) if t.trim().is_empty())),
            _ => false,
        }
    }

    /// A function of the names in `scope` from `body`; its type is `want`
    /// or, without one, the body's.
    pub(crate) fn view_fn(
        &mut self,
        label: &str,
        scope: &[Named],
        body: Body,
        want: Option<Ty>,
    ) -> (FnId, Ty) {
        let handler = matches!(body, Body::Handler(_));
        self.home = label.to_string();
        let ret = if handler {
            Some(Ty::Unit)
        } else {
            want.clone()
        };
        self.f = FnCtx {
            ret: ret.clone(),
            ..FnCtx::default()
        };
        self.push_scope();
        let mut modes = Vec::new();
        for n in scope {
            let mutable = handler && n.state;
            let id = self.declare(&n.name, n.ty.clone(), mutable, n.span);
            if mutable {
                modes.push(ParamMode::Mut);
            } else {
                self.f.lent.push(id);
                modes.push(ParamMode::Shared);
            }
        }
        let (v, span) = match body {
            Body::Expr(e, what) => {
                let mut v = self.expr_mode(e, Mode::Value(want.clone()), true);
                if let Some(w) = &want {
                    v = self.coerce(v, w, what);
                }
                // A value read from the view's names is copied out, since
                // the function only borrows them.
                let ty = self.ty_of(v).clone();
                let span = self.ast.expr(e).span;
                let v = if self.prog.is_copy(&ty) || ty.is_bottom() {
                    v
                } else {
                    self.add(TExprKind::Clone(v), ty, span)
                };
                (v, span)
            }
            Body::Rule(e) => {
                let span = self.ast.expr(e).span;
                (self.contract(e, span, false).cond, span)
            }
            Body::Handler(b) => {
                let block = self.ast.block(b);
                let v = self.stmts(&block.stmts, Mode::Discard, true, block.span);
                (v, block.span)
            }
        };
        self.pop_scope();
        let ty = ret.unwrap_or_else(|| self.ty_of(v).clone());
        let result = self.hidden_local("result", ty.clone());
        let f = std::mem::take(&mut self.f);
        let id = FnId(self.prog.fns.len() as u32);
        self.prog.fns.push(TFn {
            name: label.to_string(),
            params: (0..scope.len() as u32).map(LocalId).collect(),
            ret: ty.clone(),
            locals: f.locals,
            requires: vec![],
            ensures: vec![],
            olds: vec![],
            result,
            body: v,
            span,
            effects: vec![],
            modes,
            no_alloc: None,
            stack: None,
            decreases: None,
            level: self.level(),
        });
        self.prog.view_fns.push(id);
        (id, ty)
    }
}
