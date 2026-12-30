//! The names a `view` reads: its parameters and states, the variables of
//! its `for` nodes, and the functions its expressions call.

use crate::walk::{Kind, Walk};
use veree_ast::{Ast, ExprKind, ItemKind, StyleLine, ViewDecl, ViewNode, ViewNodeKind};
use veree_diagnostics::{Diagnostic, codes};

/// The names of the theme that a file's styles use (`theme.name`).
pub fn theme_uses(ast: &Ast) -> Vec<String> {
    let mut used = Vec::new();
    for item in &ast.items {
        if let ItemKind::Style { lines, .. } = &item.kind {
            for line in lines {
                if let StyleLine::Prop(p) = line
                    && let ExprKind::Field(base, field) = &ast.expr(p.value).kind
                    && matches!(&ast.expr(*base).kind, ExprKind::Name(n) if n == "theme")
                {
                    used.push(field.text.clone());
                }
            }
        }
    }
    used
}

/// `theme:` values that no style uses, in this file or (`elsewhere`)
/// in the program's modules.
pub fn unused_theme(ast: &Ast, elsewhere: &[String], out: &mut Vec<Diagnostic>) {
    let mut used = theme_uses(ast);
    used.extend_from_slice(elsewhere);
    for item in &ast.items {
        let ItemKind::Theme { lines } = &item.kind else {
            continue;
        };
        for line in lines {
            if let StyleLine::Prop(p) = line
                && !used.contains(&p.name.text)
            {
                out.push(
                    Diagnostic::new(
                        codes::UNUSED,
                        p.name.span,
                        format!("`theme.{}` is never used", p.name.text),
                    )
                    .with_hint("remove it, or use it in a style"),
                );
            }
        }
    }
}

pub fn view(w: &mut Walk, v: &ViewDecl) {
    for p in &v.params {
        w.declare(&p.name, Kind::Param);
    }
    for e in &v.requires {
        w.expr(*e);
    }
    for s in &v.states {
        w.expr(s.value);
        w.declare(&s.name, Kind::Let);
    }
    for e in &v.invariants {
        w.expr(*e);
    }
    nodes(w, &v.body);
}

fn nodes(w: &mut Walk, nodes: &[ViewNode]) {
    for n in nodes {
        node(w, n);
    }
}

fn node(w: &mut Walk, n: &ViewNode) {
    match &n.kind {
        ViewNodeKind::Text { value, .. } => w.expr(*value),
        ViewNodeKind::Button {
            label, on_click, ..
        } => {
            w.expr(*label);
            w.block(*on_click);
        }
        ViewNodeKind::Image { src, alt } => {
            w.expr(*src);
            w.expr(*alt);
        }
        ViewNodeKind::Link { label, .. } => w.expr(*label),
        // The field shows the state and changes it: a read and a write.
        ViewNodeKind::Input { label, bind } => {
            w.expr(*label);
            w.read_name(&bind.text);
        }
        ViewNodeKind::Stack { gap, children, .. } => {
            if let Some(g) = gap {
                w.expr(*g);
            }
            nodes(w, children);
        }
        ViewNodeKind::If {
            branches,
            otherwise,
        } => {
            for (cond, body) in branches {
                w.expr(*cond);
                w.scoped(|w| nodes(w, body));
            }
            if let Some(body) = otherwise {
                w.scoped(|w| nodes(w, body));
            }
        }
        ViewNodeKind::For {
            var,
            items,
            hi,
            body,
        } => {
            w.expr(*items);
            if let Some(hi) = hi {
                w.expr(*hi);
            }
            w.scoped(|w| {
                w.declare(var, Kind::Loop);
                nodes(w, body);
            });
        }
        // The view used is not a function: walk only its arguments.
        ViewNodeKind::Use(e) => {
            if let ExprKind::Call { args, .. } = &w.ast().expr(*e).kind {
                for a in args {
                    w.expr(a.value);
                }
            }
        }
        ViewNodeKind::Comment(_) => {}
    }
}
