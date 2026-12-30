//! Printing traits: one signature per line, a blank line before each law.

use super::Printer;
use veree_ast::*;

impl Printer<'_> {
    pub(crate) fn trait_decl(
        &mut self,
        name: &Name,
        comment: &Option<Comment>,
        members: &[Member<TraitItem>],
    ) {
        self.out.push_str(&format!("trait {}:", name.text));
        self.trailing(comment);
        self.out.push('\n');
        self.indent += 1;
        let mut first = true;
        for m in members {
            let blank = match m {
                Member::Item {
                    item: TraitItem::Law { .. },
                    ..
                } => !first,
                Member::Item { .. } => false,
                Member::Comment { blank_before, .. } => *blank_before && !first,
            };
            if blank {
                self.out.push('\n');
            }
            first = false;
            self.pad();
            match m {
                Member::Item { item, comment, .. } => match item {
                    TraitItem::Sig { name, params, ret } => {
                        let ret = match ret {
                            Some(r) if !matches!(self.ast.ty(*r).kind, TypeExprKind::Unit) => {
                                format!(" -> {}", self.ty(*r))
                            }
                            _ => String::new(),
                        };
                        let text = format!("fn {}({}){ret}", name.text, self.param_text(params));
                        self.out.push_str(&text);
                        self.trailing(comment);
                        self.out.push('\n');
                    }
                    TraitItem::Law { name, params, body } => {
                        let text = format!("law {}({})", name.text, self.param_text(params));
                        self.out.push_str(&text);
                        self.block(*body, true);
                    }
                },
                Member::Comment { comment, .. } => {
                    self.comment(comment);
                    self.out.push('\n');
                }
            }
        }
        self.indent -= 1;
    }

    pub(crate) fn param_text(&self, params: &[Param]) -> String {
        let parts: Vec<String> = params
            .iter()
            .map(|p| match p.ty {
                Some(t) => format!("{}: {}", p.name.text, self.ty(t)),
                None if p.mut_self => "&mut self".to_string(),
                None => p.name.text.clone(),
            })
            .collect();
        parts.join(", ")
    }
}
