//! The tree dump of items: functions, types, `impl` blocks and `use`.

use crate::ExternItem;
use crate::ast::*;
use crate::dump::{Dumper, type_params};
use veree_diagnostics::quoted;

impl Dumper<'_> {
    pub(crate) fn fn_decl(&mut self, depth: usize, f: &FnDecl) {
        let params: Vec<String> = f
            .params
            .iter()
            .map(|p| match p.ty {
                Some(t) => format!("{}: {}", p.name.text, self.ty(t)),
                None if p.mut_self => "&mut self".to_string(),
                None => p.name.text.clone(),
            })
            .collect();
        let ret = f.ret.map(|t| self.ty(t)).unwrap_or_else(|| "()".into());
        let effects: Vec<&str> = f.effects.iter().map(|e| e.text.as_str()).collect();
        let effects = if effects.is_empty() {
            String::new()
        } else {
            format!(" ! {}", effects.join(", "))
        };
        let text = format!(
            "{}Fn {}{}({}) -> {}{effects}",
            if f.public { "Pub " } else { "" },
            f.name.text,
            crate::dump_traits::bounded(&f.type_params, &f.bounds),
            params.join(", "),
            ret
        );
        self.line(depth, &text);
        self.block(depth + 1, f.body);
    }

    pub(crate) fn item(&mut self, item: &Item) {
        for a in &item.attrs {
            self.line(0, &format!("Attr {}", a.text));
        }
        if item.public {
            self.line(0, "Pub");
        }
        self.mark(item.span);
        match &item.kind {
            ItemKind::Module { path, .. } => self.line(0, &format!("Module {}", path.text)),
            ItemKind::Level(level) => self.line(0, &format!("Level {}", level.text)),
            ItemKind::Use { path, .. } => self.line(0, &format!("Use {}", path.text)),
            ItemKind::Fn(f) => self.fn_decl(0, f),
            ItemKind::Style { name, lines } => self.style_decl(name, lines),
            ItemKind::Theme { lines } => {
                let name = Name {
                    text: "theme".into(),
                    span: item.span,
                };
                self.style_decl(&name, lines);
            }
            ItemKind::View(v) => self.view_decl(v),
            ItemKind::Trait { name, members, .. } => self.trait_decl(name, members),
            ItemKind::Impl {
                target,
                params,
                trait_name,
                fns,
                ..
            } => {
                let of = trait_name
                    .as_ref()
                    .map_or(String::new(), |t| format!("{} for ", t.text));
                self.line(
                    0,
                    &format!("Impl {of}{}{}", target.text, type_params(params)),
                );
                for m in fns {
                    match m {
                        Member::Item { item, .. } => self.fn_decl(1, item),
                        Member::Comment { comment, .. } => self.comment(1, comment),
                    }
                }
            }
            ItemKind::Struct {
                name,
                params,
                states,
                fields,
                ..
            } => {
                let params = crate::dump::state_params(params, states);
                self.line(0, &format!("Struct {}{params}", name.text));
                for m in fields {
                    match m {
                        Member::Item { item, .. } => {
                            let text = format!("Field {}: {}", item.name.text, self.ty(item.ty));
                            self.line(1, &text);
                        }
                        Member::Comment { comment, .. } => self.comment(1, comment),
                    }
                }
            }
            ItemKind::Sum {
                name,
                params,
                variants,
            } => {
                self.line(0, &format!("Sum {}{}", name.text, type_params(params)));
                for v in variants {
                    let fields = match &v.fields {
                        None => String::new(),
                        Some(fs) => {
                            let fs: Vec<String> = fs
                                .iter()
                                .map(|f| format!("{}: {}", f.name.text, self.ty(f.ty)))
                                .collect();
                            format!("({})", fs.join(", "))
                        }
                    };
                    self.line(1, &format!("Variant {}{}", v.name.text, fields));
                }
            }
            ItemKind::Unit { name } => self.line(0, &format!("Unit {}", name.text)),
            ItemKind::Distinct { name, base, pred } => {
                let kind = if pred.is_some() {
                    "Refined"
                } else {
                    "Distinct"
                };
                let text = format!("{kind} {} = {}", name.text, self.ty(*base));
                self.line(0, &text);
                if let Some(p) = pred {
                    self.line(1, "Where");
                    self.expr(2, *p);
                }
            }
            ItemKind::Test {
                name, params, body, ..
            } => {
                let mut head = format!("Test {}", quoted(name));
                if !params.is_empty() {
                    let params: Vec<String> = params
                        .iter()
                        .filter_map(|p| Some(format!("{}: {}", p.name.text, self.ty(p.ty?))))
                        .collect();
                    head = format!("{head} ({})", params.join(", "));
                }
                self.line(0, &head);
                self.block(1, *body);
            }
            ItemKind::Macro(m) => {
                let params: Vec<&str> = m.params.iter().map(|p| p.text.as_str()).collect();
                let head = format!("Macro {}({})", m.name.text, params.join(", "));
                match m.body {
                    crate::MacroBody::Expr(e) => {
                        self.line(0, &format!("{head} ="));
                        self.expr(1, e);
                    }
                    crate::MacroBody::Block(b) => {
                        self.line(0, &head);
                        self.block(1, b);
                    }
                    crate::MacroBody::Code(ref f) => {
                        self.line(0, "Macro fn");
                        self.fn_decl(1, f);
                    }
                }
            }
            ItemKind::Extern {
                library,
                header,
                members,
                ..
            } => {
                self.line(0, &format!("Extern {}", quoted(&library.text)));
                if let Some(h) = header {
                    self.line(1, &format!("Header {}", quoted(&h.text)));
                }
                for m in members {
                    match m {
                        Member::Item { item, .. } => match item {
                            ExternItem::Type { public, name } => {
                                let p = if *public { "Pub " } else { "" };
                                self.line(1, &format!("{p}Type {}", name.text));
                            }
                            ExternItem::Fn { pure, decl, .. } => {
                                if *pure {
                                    self.line(1, "Pure");
                                }
                                self.fn_decl(1, decl);
                            }
                        },
                        Member::Comment { comment, .. } => self.comment(1, comment),
                    }
                }
            }
            ItemKind::Comment(c) => self.comment(0, c),
        }
    }
}
