//! The tree dump of `style` and `view` declarations.

use crate::ast::*;
use crate::dump::Dumper;
use crate::view::*;

impl Dumper<'_> {
    pub(crate) fn style_decl(&mut self, name: &Name, lines: &[StyleLine]) {
        self.line(0, &format!("Style {}", name.text));
        for l in lines {
            match l {
                StyleLine::Prop(p) => {
                    self.line(1, &format!("Prop {}", p.name.text));
                    self.expr(2, p.value);
                }
                StyleLine::Comment(c) => self.comment(1, c),
            }
        }
    }

    pub(crate) fn view_decl(&mut self, v: &ViewDecl) {
        let params: Vec<String> = v
            .params
            .iter()
            .map(|p| match p.ty {
                Some(t) => format!("{}: {}", p.name.text, self.ty(t)),
                None => p.name.text.clone(),
            })
            .collect();
        self.line(0, &format!("View {}({})", v.name.text, params.join(", ")));
        for e in &v.requires {
            self.line(1, "Requires");
            self.expr(2, *e);
        }
        for s in &v.states {
            self.line(1, &format!("State {}", s.name.text));
            self.expr(2, s.value);
        }
        for e in &v.invariants {
            self.line(1, "Invariant");
            self.expr(2, *e);
        }
        self.nodes(1, &v.body);
    }

    fn nodes(&mut self, depth: usize, nodes: &[ViewNode]) {
        for n in nodes {
            self.node(depth, n);
        }
    }

    fn node(&mut self, depth: usize, n: &ViewNode) {
        let styled = |what: &str, style: &Option<Name>| match style {
            Some(s) => format!("{what} style {}", s.text),
            None => what.to_string(),
        };
        match &n.kind {
            ViewNodeKind::Text { value, style } => {
                self.line(depth, &styled("Text", style));
                self.expr(depth + 1, *value);
            }
            ViewNodeKind::Button {
                label,
                style,
                on_click,
            } => {
                self.line(depth, &styled("Button", style));
                self.expr(depth + 1, *label);
                self.line(depth + 1, "OnClick");
                self.block(depth + 2, *on_click);
            }
            ViewNodeKind::Image { src, alt } => {
                self.line(depth, "Image");
                self.expr(depth + 1, *src);
                self.line(depth + 1, "Alt");
                self.expr(depth + 2, *alt);
            }
            ViewNodeKind::Input { label, bind } => {
                self.line(depth, &format!("Input bind {}", bind.text));
                self.expr(depth + 1, *label);
            }
            ViewNodeKind::Link { label, to, style } => {
                self.line(depth, &styled(&format!("Link to {}", to.text), style));
                self.expr(depth + 1, *label);
            }
            ViewNodeKind::Stack {
                row,
                gap,
                style,
                children,
            } => {
                let what = if *row { "Row" } else { "Column" };
                self.line(depth, &styled(what, style));
                if let Some(g) = gap {
                    self.line(depth + 1, "Gap");
                    self.expr(depth + 2, *g);
                }
                self.nodes(depth + 1, children);
            }
            ViewNodeKind::If {
                branches,
                otherwise,
            } => {
                for (i, (cond, body)) in branches.iter().enumerate() {
                    self.line(depth, if i == 0 { "If" } else { "Elif" });
                    self.expr(depth + 1, *cond);
                    self.nodes(depth + 1, body);
                }
                if let Some(body) = otherwise {
                    self.line(depth, "Else");
                    self.nodes(depth + 1, body);
                }
            }
            ViewNodeKind::For {
                var,
                items,
                hi,
                body,
            } => {
                self.line(depth, &format!("For {}", var.text));
                self.expr(depth + 1, *items);
                if let Some(hi) = hi {
                    self.line(depth + 1, "To");
                    self.expr(depth + 2, *hi);
                }
                self.nodes(depth + 1, body);
            }
            ViewNodeKind::Use(e) => {
                self.line(depth, "Use");
                self.expr(depth + 1, *e);
            }
            ViewNodeKind::Comment(c) => self.comment(depth, c),
        }
    }
}
