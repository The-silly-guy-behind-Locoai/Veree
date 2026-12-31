//! Printing `extern` blocks.

use super::Printer;
use veree_ast::*;

impl Printer<'_> {
    pub(crate) fn extern_block(
        &mut self,
        library: &Name,
        header: &Option<Name>,
        comment: &Option<Comment>,
        members: &[Member<ExternItem>],
    ) {
        let quoted = |n: &Name| format!("\"{}\"", crate::expr::escape(&n.text));
        self.out.push_str(&format!("extern {}:", quoted(library)));
        self.trailing(comment);
        self.out.push('\n');
        self.indent += 1;
        if let Some(h) = header {
            self.pad();
            self.out.push_str(&format!("header {}\n", quoted(h)));
        }
        for (i, m) in members.iter().enumerate() {
            let blank = match m {
                Member::Item { blank_before, .. } | Member::Comment { blank_before, .. } => {
                    *blank_before
                }
            };
            if blank && (i > 0 || header.is_some()) {
                self.out.push('\n');
            }
            self.pad();
            match m {
                Member::Comment { comment, .. } => {
                    self.comment(comment);
                    self.out.push('\n');
                }
                Member::Item { item, comment, .. } => self.extern_item(item, comment),
            }
        }
        self.indent -= 1;
    }

    fn extern_item(&mut self, item: &ExternItem, comment: &Option<Comment>) {
        match item {
            ExternItem::Type { public, name } => {
                let public = if *public { "pub " } else { "" };
                self.out.push_str(&format!("{public}type {}", name.text));
                self.trailing(comment);
                self.out.push('\n');
            }
            ExternItem::Fn { pure, decl, .. } => {
                if decl.public {
                    self.out.push_str("pub ");
                }
                if *pure {
                    self.out.push_str("pure ");
                }
                let mut head = decl.clone();
                head.public = false;
                self.signature(&head);
                let lines = &self.ast.block(decl.body).stmts;
                if !lines.is_empty() {
                    self.out.push(':');
                }
                self.trailing(comment);
                self.out.push('\n');
                self.indent += 1;
                self.in_extern = true;
                for (i, stmt) in lines.iter().enumerate() {
                    if stmt.blank_before && i > 0 {
                        self.out.push('\n');
                    }
                    self.stmt(stmt, false);
                }
                self.in_extern = false;
                self.indent -= 1;
            }
        }
    }
}
