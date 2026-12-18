//! `view` declarations. Each expression of a view, and each click
//! handler, becomes a function of the names in scope at that point: the
//! view's parameters, its states, then the variables of enclosing `for`
//! nodes. Handlers take the states as `&mut`; the rest is read only. The
//! functions are listed in `TProgram.view_fns`, compiled only by the web
//! target, and must be pure.

use crate::{Checker, FnCtx, Mode};
use veri_ast::tast::view::{TNode, TView};
use veri_ast::tast::*;
use veri_ast::{
    BlockId, ExprId, ExprKind, ItemKind, Name, StrPiece, ViewDecl, ViewNode, ViewNodeKind,
};
use veri_diagnostics::{Span, codes};

/// A view's name and its parameters' names and types.
type Sig = (String, Vec<(String, Ty)>);

/// A name in scope inside a view.
#[derive(Clone)]
struct Named {
    name: String,
    ty: Ty,
    span: Span,
    state: bool,
}

enum Body {
    Expr(ExprId, &'static str),
    Handler(BlockId),
}

impl Checker<'_> {
    /// Check every `view` of every file into `TProgram.views`, each by
    /// its qualified name (`ui.parts.Counter`); `pub` ones are also in
    /// `ui_public`.
    pub(crate) fn check_views(&mut self) {
        let prev = self.enter(0);
        let mut decls: Vec<(usize, &ViewDecl)> = Vec::new();
        for m in 0..self.modules.len() {
            let ast = self.modules[m].ast;
            for item in &ast.items {
                if let ItemKind::View(v) = &item.kind {
                    decls.push((m, v));
                    if item.public {
                        let key = self.key_in(m, &v.name.text);
                        self.ui_public.insert(key);
                    }
                }
            }
        }
        let mut sigs: Vec<Sig> = Vec::new();
        for (m, v) in &decls {
            self.enter(*m);
            let key = self.key(&v.name.text);
            if sigs.iter().any(|(n, _)| *n == key) {
                self.error(
                    codes::DUPLICATE,
                    v.name.span,
                    format!("view `{}` is defined twice", v.name.text),
                );
            }
            let params = v
                .params
                .iter()
                .map(|p| {
                    let ty = p.ty.map_or(Ty::Error, |t| self.resolve(t));
                    (p.name.text.clone(), ty)
                })
                .collect();
            sigs.push((key, params));
        }
        for (i, (m, v)) in decls.iter().enumerate() {
            self.enter(*m);
            let view = self.view(v, &sigs[i].1, &sigs);
            self.prog.views.push(view);
        }
        self.enter(prev);
    }

    /// The qualified name of a style or view written `name` or
    /// `alias.name`, if it is one of `known`. One from another module
    /// must be `pub`.
    fn ui_key<'k>(
        &mut self,
        written: &Name,
        mut known: impl Iterator<Item = &'k String>,
    ) -> Option<String> {
        let key = match written.text.split_once('.') {
            None => self.key(&written.text),
            Some((alias, rest)) => {
                let Some(m) = self.module_alias(alias) else {
                    self.error_hint(
                        codes::UNKNOWN_NAME,
                        written.span,
                        format!("unknown module `{alias}`"),
                        format!("add `use {alias}` at the top of the file"),
                    );
                    return Some(String::new());
                };
                let key = self.key_in(m, rest);
                if !self.ui_public.contains(&key) && known.any(|k| *k == key) {
                    self.private_error(rest, m, written.span);
                }
                key
            }
        };
        Some(key)
    }

    /// After effects are known: a view's code has none.
    pub(crate) fn check_view_effects(&mut self) {
        for f in self.prog.view_fns.clone() {
            let tfn = &self.prog.fns[f.0 as usize];
            if let Some(e) = tfn.effects.first() {
                let (span, e) = (tfn.span, e.clone());
                self.error_hint(
                    codes::BAD_VIEW,
                    span,
                    format!("a view's code has the effect `{e}`"),
                    "a view only computes what it shows; it cannot print, read input, loop forever or start tasks",
                );
            }
        }
    }

    fn view(&mut self, v: &ViewDecl, params: &[(String, Ty)], sigs: &[Sig]) -> TView {
        let mut scope: Vec<Named> = v
            .params
            .iter()
            .zip(params)
            .map(|(p, (name, ty))| Named {
                name: name.clone(),
                ty: ty.clone(),
                span: p.name.span,
                state: false,
            })
            .collect();
        let params_only = scope.clone();
        let mut states = Vec::new();
        for s in &v.states {
            let label = format!("{} state {}", self.key(&v.name.text), s.name.text);
            let (f, ty) = self.view_fn(&label, &params_only, Body::Expr(s.value, ""), None);
            self.add_name(
                &mut scope,
                Named {
                    name: s.name.text.clone(),
                    ty,
                    span: s.name.span,
                    state: true,
                },
            );
            states.push((s.name.text.clone(), f));
        }
        let key = self.key(&v.name.text);
        let body = self.nodes(&key, &v.body, &mut scope, sigs);
        TView {
            name: key,
            params: params.iter().map(|(n, _)| n.clone()).collect(),
            states,
            body,
        }
    }

    /// Add `n` to the scope unless the name is taken.
    fn add_name(&mut self, scope: &mut Vec<Named>, n: Named) {
        if scope.iter().any(|m| m.name == n.name) {
            self.error_hint(
                codes::SHADOWING,
                n.span,
                format!("`{}` is already defined in this view", n.name),
                "choose a different name",
            );
            return;
        }
        scope.push(n);
    }

    fn nodes(
        &mut self,
        view: &str,
        nodes: &[ViewNode],
        scope: &mut Vec<Named>,
        sigs: &[Sig],
    ) -> Vec<TNode> {
        nodes
            .iter()
            .filter_map(|n| self.node(view, n, scope, sigs))
            .collect()
    }

    fn node(
        &mut self,
        view: &str,
        n: &ViewNode,
        scope: &mut Vec<Named>,
        sigs: &[Sig],
    ) -> Option<TNode> {
        let label = |what: &str| format!("{view} {what}");
        let str_fn = |c: &mut Self, e: ExprId, what: &'static str| {
            c.view_fn(&label(what), scope, Body::Expr(e, what), Some(Ty::Str))
                .0
        };
        Some(match &n.kind {
            ViewNodeKind::Comment(_) => return None,
            ViewNodeKind::Text { value, style } => TNode::Text {
                value: str_fn(self, *value, "the text shown"),
                style: self.style_ref(style),
            },
            ViewNodeKind::Button {
                label: text,
                style,
                on_click,
            } => {
                let text = str_fn(self, *text, "button label");
                let style = self.style_ref(style);
                let (on_click, _) =
                    self.view_fn(&label("click"), scope, Body::Handler(*on_click), None);
                TNode::Button {
                    label: text,
                    style,
                    on_click,
                }
            }
            ViewNodeKind::Image { src, alt } => {
                if self.blank_text(*alt) {
                    let span = self.ast.expr(*alt).span;
                    self.error_hint(
                        codes::NO_ALT,
                        span,
                        "an image's `alt` text is empty",
                        "say what the image shows, for people who cannot see it",
                    );
                }
                TNode::Image {
                    src: str_fn(self, *src, "image source"),
                    alt: str_fn(self, *alt, "image alt text"),
                }
            }
            ViewNodeKind::Input { label: text, bind } => {
                if self.blank_text(*text) {
                    let span = self.ast.expr(*text).span;
                    self.error_hint(
                        codes::NO_ALT,
                        span,
                        "an input's label is empty",
                        "say what goes in the field, such as `input \"Your name\" bind: name`",
                    );
                }
                let label = str_fn(self, *text, "an input's label");
                TNode::Input {
                    label,
                    state: self.bound_state(bind, scope)?,
                }
            }
            ViewNodeKind::Link {
                label: text,
                to,
                style,
            } => TNode::Link {
                label: str_fn(self, *text, "link"),
                to: self.link_target(to, sigs)?,
                style: self.style_ref(style),
            },
            ViewNodeKind::Stack {
                row,
                gap,
                style,
                children,
            } => TNode::Stack {
                row: *row,
                gap: gap.and_then(|g| self.gap(g)),
                style: self.style_ref(style),
                children: self.nodes(view, children, scope, sigs),
            },
            ViewNodeKind::If {
                branches,
                otherwise,
            } => {
                let mut checked = Vec::new();
                for (cond, body) in branches {
                    let f = self
                        .view_fn(
                            &label("condition"),
                            scope,
                            Body::Expr(*cond, "a condition"),
                            Some(Ty::Bool),
                        )
                        .0;
                    checked.push((f, self.nodes(view, body, scope, sigs)));
                }
                let otherwise = match otherwise {
                    Some(body) => self.nodes(view, body, scope, sigs),
                    None => Vec::new(),
                };
                TNode::If {
                    branches: checked,
                    otherwise,
                }
            }
            ViewNodeKind::For {
                var,
                items,
                hi,
                body,
            } => self.view_for(view, var, *items, *hi, body, scope, sigs),
            ViewNodeKind::Use(e) => self.view_use(view, *e, scope, sigs)?,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn view_for(
        &mut self,
        view: &str,
        var: &Name,
        items: ExprId,
        hi: Option<ExprId>,
        body: &[ViewNode],
        scope: &mut Vec<Named>,
        sigs: &[Sig],
    ) -> TNode {
        let label = format!("{view} for");
        let (items_fn, items_ty, hi_fn, elem) = match hi {
            Some(hi) => {
                let i64 = Some(Ty::I64);
                let (lo, _) =
                    self.view_fn(&label, scope, Body::Expr(items, "a range"), i64.clone());
                let (hi, _) = self.view_fn(&label, scope, Body::Expr(hi, "a range"), i64);
                (lo, Ty::I64, Some(hi), Ty::I64)
            }
            None => {
                let (f, ty) = self.view_fn(&label, scope, Body::Expr(items, ""), None);
                let elem = match &ty {
                    Ty::Array(t) => (**t).clone(),
                    _ => Ty::Error,
                };
                (f, ty, None, elem)
            }
        };
        if hi.is_none() && !matches!(items_ty, Ty::Array(_) | Ty::Error) {
            let span = self.ast.expr(items).span;
            let name = self.name(&items_ty);
            self.error_hint(
                codes::BAD_VIEW,
                span,
                format!("`for` in a view goes over an array, not `{name}`"),
                "write `for x in xs:` or `for i in 0..n:`",
            );
        }
        let mark = scope.len();
        self.add_name(
            scope,
            Named {
                name: var.text.clone(),
                ty: elem,
                span: var.span,
                state: false,
            },
        );
        let body = self.nodes(view, body, scope, sigs);
        scope.truncate(mark);
        TNode::For {
            items: items_fn,
            hi: hi_fn,
            body,
        }
    }

    /// `Other(a: e)`: the view used and a function for each argument.
    fn view_use(&mut self, view: &str, e: ExprId, scope: &[Named], sigs: &[Sig]) -> Option<TNode> {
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
        })
    }

    /// The index of the `Str` state an input changes.
    fn bound_state(&mut self, bind: &Name, scope: &[Named]) -> Option<usize> {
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

    fn link_target(&mut self, to: &Name, sigs: &[Sig]) -> Option<usize> {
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

    fn style_ref(&mut self, style: &Option<Name>) -> Option<usize> {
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

    fn gap(&mut self, g: ExprId) -> Option<i64> {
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
    fn blank_text(&self, e: ExprId) -> bool {
        match &self.ast.expr(e).kind {
            ExprKind::Str(pieces) => pieces
                .iter()
                .all(|p| matches!(p, StrPiece::Text(t) if t.trim().is_empty())),
            _ => false,
        }
    }

    /// A function of the names in `scope` from `body`; its type is `want`
    /// or, without one, the body's.
    fn view_fn(
        &mut self,
        label: &str,
        scope: &[Named],
        body: Body,
        want: Option<Ty>,
    ) -> (FnId, Ty) {
        let handler = matches!(body, Body::Handler(_));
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
                let v = self.expr_mode(e, Mode::Value(want.clone()), true);
                if let Some(w) = &want {
                    self.require(v, w, what);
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
            level: self.level(),
        });
        self.prog.view_fns.push(id);
        (id, ty)
    }
}
