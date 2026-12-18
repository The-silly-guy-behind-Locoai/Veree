//! The tree dump of traits and type parameter bounds.

use crate::ast::*;
use crate::dump::Dumper;

impl Dumper<'_> {
    pub(crate) fn trait_decl(&mut self, name: &Name, members: &[Member<TraitItem>]) {
        self.line(0, &format!("Trait {}", name.text));
        for m in members {
            match m {
                Member::Item { item, .. } => match item {
                    TraitItem::Sig { name, params, ret } => {
                        let ret = ret.map(|t| self.ty(t)).unwrap_or_else(|| "()".into());
                        let text =
                            format!("Sig {}({}) -> {ret}", name.text, self.param_list(params));
                        self.line(1, &text);
                    }
                    TraitItem::Law { name, params, body } => {
                        let text = format!("Law {}({})", name.text, self.param_list(params));
                        self.line(1, &text);
                        self.block(2, *body);
                    }
                },
                Member::Comment { comment, .. } => self.comment(1, comment),
            }
        }
    }

    fn param_list(&self, params: &[Param]) -> String {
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

/// `[T: Show + Ord, U]`.
pub fn bounded(params: &[Name], bounds: &[Vec<Name>]) -> String {
    if params.is_empty() {
        return String::new();
    }
    let parts: Vec<String> = params
        .iter()
        .enumerate()
        .map(|(i, p)| match bounds.get(i) {
            Some(b) if !b.is_empty() => {
                let names: Vec<&str> = b.iter().map(|n| n.text.as_str()).collect();
                format!("{}: {}", p.text, names.join(" + "))
            }
            _ => p.text.clone(),
        })
        .collect();
    format!("[{}]", parts.join(", "))
}
