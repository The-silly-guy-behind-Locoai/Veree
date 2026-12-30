//! `view` declarations. Each expression of a view, and each click
//! handler, becomes a function of the names in scope at that point: the
//! view's parameters, its states, then the variables of enclosing `for`
//! nodes. Handlers take the states as `&mut`; the rest is read only. The
//! functions are listed in `TProgram.view_fns`, compiled only by the web
//! target, and must be pure.

use crate::Checker;
use crate::closures::free_names;
use veree_ast::tast::view::{TNode, TRule, TView};
use veree_ast::tast::*;
use veree_ast::{BlockId, ExprId, ItemKind, Name, ViewDecl, ViewNode, ViewNodeKind};
use veree_diagnostics::{Span, codes};

/// A view's name and its parameters' names and types.
pub(crate) type Sig = (String, Vec<(String, Ty)>);

/// A name in scope inside a view.
#[derive(Clone)]
pub(crate) struct Named {
    pub(crate) name: String,
    pub(crate) ty: Ty,
    pub(crate) span: Span,
    pub(crate) state: bool,
}

pub(crate) enum Body {
    Expr(ExprId, &'static str),
    /// A `requires` or `invariant` line.
    Rule(ExprId),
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
    pub(crate) fn ui_key<'k>(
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
        let key = self.key(&v.name.text);
        let requires = self.view_rules(&key, &v.requires, &params_only, "requires");
        if params.is_empty()
            && let Some(e) = v.requires.first()
        {
            self.error_hint(
                codes::BAD_VIEW,
                self.ast.expr(*e).span,
                "a view without parameters needs nothing from where it is shown",
                "state what holds of its states with `invariant`, after the `state` lines",
            );
        }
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
        let invariants = self.invariants(&key, &v.invariants, &scope);
        let body = self.nodes(&key, &v.body, &mut scope, sigs);
        TView {
            name: key,
            params: params.iter().map(|(n, _)| n.clone()).collect(),
            requires,
            states,
            invariants,
            body,
        }
    }

    /// The function of the names in `scope` for each rule of view `key`.
    fn view_rules(
        &mut self,
        key: &str,
        rules: &[ExprId],
        scope: &[Named],
        word: &str,
    ) -> Vec<TRule> {
        let mut out = Vec::new();
        for e in rules {
            let label = format!("{key} {word}");
            let (func, _) = self.view_fn(&label, scope, Body::Rule(*e), Some(Ty::Bool));
            let text = self.text(self.ast.expr(*e).span);
            out.push(TRule { func, text });
        }
        out
    }

    /// A view's `invariant` lines, which read its states only: they are
    /// checked when a state changes, and a parameter can change without
    /// that.
    fn invariants(&mut self, key: &str, rules: &[ExprId], scope: &[Named]) -> Vec<TRule> {
        let mut good = Vec::new();
        for e in rules {
            let mut names = Vec::new();
            free_names(self.ast, *e, &mut Vec::new(), &mut names);
            let is_param = |n: &str| scope.iter().any(|s| s.name == n && !s.state);
            match names.iter().find(|(n, _)| is_param(n)) {
                Some((name, span)) => self.error_hint(
                    codes::BAD_VIEW,
                    *span,
                    format!("an `invariant` of a view reads its states only, and `{name}` is a parameter"),
                    "a parameter can change while the states stay; say what must hold of it with `requires`",
                ),
                None => good.push(*e),
            }
        }
        let states: Vec<Named> = scope.iter().filter(|n| n.state).cloned().collect();
        self.view_rules(key, &good, &states, "invariant")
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
                    span: n.span,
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
}
