//! Printing top-level items: functions, `impl` blocks and types.

use super::Printer;
use crate::MAX_WIDTH;
use veree_ast::*;

impl Printer<'_> {
    pub(crate) fn item(&mut self, item: &Item) {
        // Attributes in one order: `@linear` before `@must_use`.
        let mut attrs: Vec<&str> = item.attrs.iter().map(|a| a.text.as_str()).collect();
        attrs.sort();
        for a in attrs {
            self.out.push_str(&format!("@{a}\n"));
        }
        if item.public {
            self.out.push_str("pub ");
        }
        match &item.kind {
            ItemKind::Level(level) => self.out.push_str(&format!("@level {}\n", level.text)),
            ItemKind::Module { path, comment } => {
                self.out.push_str(&format!("module {}", path.text));
                self.trailing(comment);
                self.out.push('\n');
            }
            ItemKind::Use { path, comment } => {
                self.out.push_str(&format!("use {}", path.text));
                self.trailing(comment);
                self.out.push('\n');
            }
            ItemKind::Comment(c) => {
                self.comment(c);
                self.out.push('\n');
            }
            ItemKind::Fn(f) => self.fn_decl(f),
            ItemKind::Style { name, lines } => self.style_decl(name, lines),
            ItemKind::Theme { lines } => self.theme_decl(lines),
            ItemKind::View(v) => self.view_decl(v),
            ItemKind::Macro(veree_ast::MacroDecl {
                body: veree_ast::MacroBody::Code(f),
                ..
            }) => {
                self.out.push_str("macro ");
                self.fn_decl(f);
            }
            ItemKind::Macro(m) => {
                let params: Vec<&str> = m.params.iter().map(|p| p.text.as_str()).collect();
                self.out
                    .push_str(&format!("macro {}({})", m.name.text, params.join(", ")));
                match m.body {
                    veree_ast::MacroBody::Expr(e) => {
                        let text = self.expr(e);
                        self.out.push_str(&format!(" = {text}"));
                        self.trailing(&m.comment);
                        self.out.push('\n');
                    }
                    veree_ast::MacroBody::Block(b) => self.block(b, false),
                    veree_ast::MacroBody::Code(_) => unreachable!("printed above"),
                }
            }
            ItemKind::Extern {
                library,
                header,
                comment,
                members,
            } => self.extern_block(library, header, comment, members),
            ItemKind::Test {
                name, params, body, ..
            } => {
                let head = format!("test \"{}\"", crate::expr::escape(name));
                if params.is_empty() {
                    self.out.push_str(&head);
                } else {
                    let params = self.param_texts(params);
                    self.header(&format!("{head} "), &params, "");
                }
                self.block(*body, false);
            }
            ItemKind::Trait {
                name,
                comment,
                members,
            } => self.trait_decl(name, comment, members),
            ItemKind::Impl {
                target,
                params,
                trait_name,
                comment,
                fns,
            } => {
                let of = trait_name
                    .as_ref()
                    .map_or(String::new(), |t| format!("{} for ", t.text));
                self.out
                    .push_str(&format!("impl {of}{}{}:", target.text, type_params(params)));
                self.trailing(comment);
                self.out.push('\n');
                self.indent += 1;
                // The same rule as for top-level items: one blank line after
                // a method, the source's choice after a comment.
                let mut prev_was_comment: Option<bool> = None;
                for m in fns {
                    let (is_comment, blank_before) = match m {
                        Member::Item { blank_before, .. } => (false, *blank_before),
                        Member::Comment { blank_before, .. } => (true, *blank_before),
                    };
                    if let Some(prev_comment) = prev_was_comment
                        && (!prev_comment || blank_before)
                    {
                        self.out.push('\n');
                    }
                    self.pad();
                    match m {
                        Member::Item { item, .. } => self.fn_decl(item),
                        Member::Comment { comment, .. } => {
                            self.comment(comment);
                            self.out.push('\n');
                        }
                    }
                    prev_was_comment = Some(is_comment);
                }
                self.indent -= 1;
            }
            ItemKind::Struct {
                name,
                params,
                states,
                comment,
                fields,
            } => {
                let params = veree_ast::state_params(params, states);
                self.out.push_str(&format!("type {}{params}:", name.text));
                self.trailing(comment);
                self.out.push('\n');
                self.indent += 1;
                self.members(fields, |p, f| {
                    let text = format!("{}: {}", f.name.text, p.ty(f.ty));
                    p.out.push_str(&text);
                });
                self.indent -= 1;
            }
            ItemKind::Sum {
                name,
                params,
                variants,
            } => {
                let vs: Vec<String> = variants.iter().map(|v| self.variant(v)).collect();
                self.out.push_str(&format!(
                    "type {}{} = {}\n",
                    name.text,
                    type_params(params),
                    vs.join(" or ")
                ));
            }
            ItemKind::Unit { name } => self.out.push_str(&format!("type {} = unit\n", name.text)),
            ItemKind::Distinct { name, base, pred } => {
                let base = self.ty(*base);
                let text = match pred {
                    Some(p) => format!("type {} = {base} where {}\n", name.text, self.expr(*p)),
                    None => format!("type {} = distinct {base}\n", name.text),
                };
                self.out.push_str(&text);
            }
        }
    }

    /// Each parameter as it is written.
    fn param_texts(&mut self, params: &[Param]) -> Vec<String> {
        params
            .iter()
            .map(|p| match p.ty {
                Some(t) => format!("{}: {}", p.name.text, self.ty(t)),
                None if p.mut_self => "&mut self".to_string(),
                None => p.name.text.clone(),
            })
            .collect()
    }

    /// `head(params)ret`, one parameter per line if it is too long, like a
    /// long argument list.
    fn header(&mut self, head: &str, params: &[String], ret: &str) {
        let flat = format!("{head}({}){ret}:", params.join(", "));
        if self.current_line_width() + flat.chars().count() <= MAX_WIDTH || params.is_empty() {
            self.out
                .push_str(&format!("{head}({}){ret}", params.join(", ")));
        } else {
            self.out.push_str(&format!("{head}(\n"));
            let pad = "    ".repeat(self.indent + 1);
            for p in params {
                self.out.push_str(&format!("{pad}{p},\n"));
            }
            self.pad();
            self.out.push_str(&format!("){ret}"));
        }
    }

    /// A function: header (one parameter per line if it is too long) and
    /// body, at the current indentation.
    pub(crate) fn fn_decl(&mut self, f: &FnDecl) {
        self.signature(f);
        self.block(f.body, true);
    }

    /// Everything of a function's header up to its `:`.
    pub(crate) fn signature(&mut self, f: &FnDecl) {
        let params = self.param_texts(&f.params);
        let ret = match f.ret {
            Some(ret) if !matches!(self.ast.ty(ret).kind, TypeExprKind::Unit) => {
                format!(" -> {}", self.ty(ret))
            }
            _ => String::new(),
        };
        // Effects are listed in alphabetical order.
        let mut effects: Vec<&str> = f.effects.iter().map(|e| e.text.as_str()).collect();
        effects.sort();
        let ret = if effects.is_empty() {
            ret
        } else {
            format!("{ret} ! {}", effects.join(", "))
        };
        let public = if f.public { "pub " } else { "" };
        let head = format!(
            "{public}fn {}{}",
            f.name.text,
            bounded(&f.type_params, &f.bounds)
        );
        self.header(&head, &params, &ret);
    }

    /// Print an indented list of members (fields or match arms) with their
    /// comments. `print_item` writes the item without the line end, unless
    /// it ends with a block (which writes its own).
    pub(crate) fn members<T>(
        &mut self,
        members: &[Member<T>],
        mut print_item: impl FnMut(&mut Self, &T),
    ) {
        for (i, m) in members.iter().enumerate() {
            let (blank, comment_line) = match m {
                Member::Item { blank_before, .. } => (*blank_before, None),
                Member::Comment {
                    comment,
                    blank_before,
                } => (*blank_before, Some(comment)),
            };
            if blank && i > 0 {
                self.out.push('\n');
            }
            self.pad();
            match (m, comment_line) {
                (_, Some(c)) => {
                    self.comment(c);
                    self.out.push('\n');
                }
                (Member::Item { item, comment, .. }, None) => {
                    print_item(self, item);
                    if !self.out.ends_with('\n') {
                        self.trailing(comment);
                        self.out.push('\n');
                    }
                }
                _ => {}
            }
        }
    }

    pub(crate) fn variant(&self, v: &Variant) -> String {
        match &v.fields {
            None => v.name.text.clone(),
            Some(fs) => {
                let fs: Vec<String> = fs
                    .iter()
                    .map(|f| format!("{}: {}", f.name.text, self.ty(f.ty)))
                    .collect();
                format!("{}({})", v.name.text, fs.join(", "))
            }
        }
    }

    pub(crate) fn ty(&self, id: TypeExprId) -> String {
        match &self.ast.ty(id).kind {
            TypeExprKind::Unit => "()".into(),
            TypeExprKind::Number(n) => n.to_string(),
            TypeExprKind::Array(inner) => format!("[{}]", self.ty(*inner)),
            TypeExprKind::Ref { mutable, inner } => {
                format!("&{}{}", if *mutable { "mut " } else { "" }, self.ty(*inner))
            }
            TypeExprKind::Measure { base, unit } => format!("{}[{}]", base.text, unit.canonical()),
            TypeExprKind::Named { name, args } if args.is_empty() => name.text.clone(),
            TypeExprKind::Named { name, args } => {
                let args: Vec<String> = args.iter().map(|a| self.ty(*a)).collect();
                format!("{}[{}]", name.text, args.join(", "))
            }
            TypeExprKind::Fn { params, ret } => {
                let params: Vec<String> = params.iter().map(|a| self.ty(*a)).collect();
                format!("fn({}){}", params.join(", "), self.ret_text(*ret))
            }
        }
    }

    /// ` -> T` after a function type or lambda; nothing for `()`.
    pub(crate) fn ret_text(&self, ret: Option<TypeExprId>) -> String {
        match ret {
            Some(t) if !matches!(self.ast.ty(t).kind, TypeExprKind::Unit) => {
                format!(" -> {}", self.ty(t))
            }
            _ => String::new(),
        }
    }
}
