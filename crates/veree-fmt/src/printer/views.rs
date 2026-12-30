//! Printing `style` and `view` declarations.

use super::Printer;
use crate::MAX_WIDTH;
use veree_ast::*;

impl Printer<'_> {
    pub(crate) fn theme_decl(&mut self, lines: &[StyleLine]) {
        self.out.push_str("theme:\n");
        self.prop_lines(lines);
    }

    pub(crate) fn style_decl(&mut self, name: &Name, lines: &[StyleLine]) {
        self.out.push_str(&format!("style {}:\n", name.text));
        self.prop_lines(lines);
    }

    fn prop_lines(&mut self, lines: &[StyleLine]) {
        self.indent += 1;
        for l in lines {
            self.pad();
            match l {
                StyleLine::Prop(p) => {
                    let line = format!("{}: {}\n", p.name.text, self.expr(p.value));
                    self.out.push_str(&line);
                }
                StyleLine::Comment(c) => {
                    self.comment(c);
                    self.out.push('\n');
                }
            }
        }
        self.indent -= 1;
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
        self.out
            .push_str(&format!("view {}({}):\n", v.name.text, params.join(", ")));
        self.indent += 1;
        self.view_rules("requires", &v.requires);
        for s in &v.states {
            self.pad();
            let line = format!("state {} = {}\n", s.name.text, self.expr(s.value));
            self.out.push_str(&line);
        }
        self.view_rules("invariant", &v.invariants);
        let none = v.requires.is_empty() && v.states.is_empty() && v.invariants.is_empty();
        self.view_nodes(&v.body, none);
        self.indent -= 1;
    }

    fn view_rules(&mut self, word: &str, rules: &[ExprId]) {
        for e in rules {
            self.pad();
            let line = format!("{word} {}\n", self.expr(*e));
            self.out.push_str(&line);
        }
    }

    fn view_nodes(&mut self, nodes: &[ViewNode], mut first: bool) {
        for n in nodes {
            if n.blank_before && !first {
                self.out.push('\n');
            }
            first = false;
            self.pad();
            self.view_node(n);
        }
    }

    fn view_node(&mut self, n: &ViewNode) {
        if let Some(line) = self.leaf_text(n) {
            self.out.push_str(&line);
            self.out.push('\n');
            return;
        }
        match &n.kind {
            ViewNodeKind::Button {
                label,
                style,
                on_click,
            } => {
                let head = format!("button {}{} on click", self.expr(*label), styled(style));
                self.out.push_str(&head);
                self.block(*on_click, false);
            }
            ViewNodeKind::Stack {
                row,
                gap,
                style,
                children,
            } => {
                let mut args = Vec::new();
                if let Some(g) = gap {
                    args.push(format!("gap: {}", self.expr(*g)));
                }
                if let Some(s) = style {
                    args.push(format!("style: {}", s.text));
                }
                let word = if *row { "row" } else { "column" };
                let head = if args.is_empty() {
                    word.to_string()
                } else {
                    format!("{word}({})", args.join(", "))
                };
                self.out.push_str(&head);
                self.view_children(children);
            }
            ViewNodeKind::If {
                branches,
                otherwise,
            } => {
                for (i, (cond, body)) in branches.iter().enumerate() {
                    if i > 0 {
                        self.pad();
                    }
                    let word = if i == 0 { "if" } else { "elif" };
                    let head = format!("{word} {}", self.expr(*cond));
                    self.out.push_str(&head);
                    self.view_children(body);
                }
                if let Some(body) = otherwise {
                    self.pad();
                    self.out.push_str("else");
                    self.view_children(body);
                }
            }
            ViewNodeKind::For {
                var,
                items,
                hi,
                body,
            } => {
                let mut head = format!("for {} in {}", var.text, self.expr(*items));
                if let Some(hi) = hi {
                    head.push_str(&format!("..{}", self.expr(*hi)));
                }
                self.out.push_str(&head);
                self.view_children(body);
            }
            ViewNodeKind::Comment(c) => {
                self.comment(c);
                self.out.push('\n');
            }
            _ => unreachable!("leaf nodes are printed above"),
        }
    }

    /// A node that fits on one line by itself, as text.
    fn leaf_text(&self, n: &ViewNode) -> Option<String> {
        Some(match &n.kind {
            ViewNodeKind::Text { value, style } => {
                format!("text {}{}", self.expr(*value), styled(style))
            }
            ViewNodeKind::Image { src, alt } => {
                format!("image {} alt: {}", self.expr(*src), self.expr(*alt))
            }
            ViewNodeKind::Input { label, bind } => {
                format!("input {} bind: {}", self.expr(*label), bind.text)
            }
            ViewNodeKind::Link { label, to, style } => {
                format!(
                    "link {} to: {}{}",
                    self.expr(*label),
                    to.text,
                    styled(style)
                )
            }
            ViewNodeKind::Use(e) => self.expr(*e),
            _ => return None,
        })
    }

    /// The nodes after a header: one short line on the header, else an
    /// indented block.
    fn view_children(&mut self, nodes: &[ViewNode]) {
        if let [only] = nodes
            && let Some(line) = self.leaf_text(only)
            && self.current_line_width() + 2 + line.chars().count() <= MAX_WIDTH
        {
            self.out.push_str(&format!(": {line}\n"));
            return;
        }
        self.out.push_str(":\n");
        self.indent += 1;
        self.view_nodes(nodes, true);
        self.indent -= 1;
    }
}

fn styled(style: &Option<Name>) -> String {
    style
        .as_ref()
        .map_or(String::new(), |s| format!(" style: {}", s.text))
}
