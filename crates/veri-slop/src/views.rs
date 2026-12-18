//! The names a `view` reads: its parameters and states, the variables of
//! its `for` nodes, and the functions its expressions call.

use crate::walk::{Kind, Walk};
use veri_ast::{ExprKind, ViewDecl, ViewNode, ViewNodeKind};

pub fn view(w: &mut Walk, v: &ViewDecl) {
    for p in &v.params {
        w.declare(&p.name, Kind::Param);
    }
    for s in &v.states {
        w.expr(s.value);
        w.declare(&s.name, Kind::Let);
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
