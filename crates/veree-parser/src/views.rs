//! `style` and `view` declarations. Their words (`style`, `state`,
//! `text`, `button`, `input`, `image`, `link`, `column`, `row`,
//! `on click`, `alt`, `bind`, `to`) are only words in these places, so
//! they stay usable as names.

use crate::{BlockCtx, PResult, Parser};
use veree_ast::*;
use veree_diagnostics::codes;
use veree_lexer::{Keyword, TokenKind};

impl Parser {
    /// Whether the next tokens start `style name:`.
    pub(crate) fn at_style_decl(&self) -> bool {
        matches!(self.peek(), TokenKind::Ident(w) if w == "style")
            && matches!(self.peek_at(1), TokenKind::Ident(_))
            && *self.peek_at(2) == TokenKind::Colon
    }

    /// Whether the next tokens start `theme:`.
    pub(crate) fn at_theme_decl(&self) -> bool {
        matches!(self.peek(), TokenKind::Ident(w) if w == "theme")
            && *self.peek_at(1) == TokenKind::Colon
    }

    /// `theme:` and its indented `name: value` lines.
    pub(crate) fn theme_decl(&mut self) -> PResult<ItemKind> {
        let start = self.bump().span;
        self.expect(&TokenKind::Colon)?;
        let lines = self.prop_lines(start, "a theme")?;
        Ok(ItemKind::Theme { lines })
    }

    /// `style name:` and its indented `property: value` lines.
    pub(crate) fn style_decl(&mut self) -> PResult<ItemKind> {
        let start = self.bump().span;
        let name = self.value_name("a style name")?;
        self.expect(&TokenKind::Colon)?;
        let lines = self.prop_lines(start, "a style")?;
        Ok(ItemKind::Style { name, lines })
    }

    /// The indented `name: value` lines of a style or a theme.
    fn prop_lines(
        &mut self,
        start: veree_diagnostics::Span,
        what: &str,
    ) -> PResult<Vec<StyleLine>> {
        self.open_lines()?;
        let mut lines = Vec::new();
        while !self.at(&TokenKind::Dedent) && !self.at(&TokenKind::Eof) {
            if let Some(c) = self.comment_token() {
                self.end_line()?;
                lines.push(StyleLine::Comment(c));
                continue;
            }
            let name = self.value_name("a name, such as `padding`")?;
            self.expect(&TokenKind::Colon)?;
            let value = self.expr()?;
            self.line_done()?;
            lines.push(StyleLine::Prop(StyleProp { name, value }));
        }
        self.eat(&TokenKind::Dedent);
        if !lines.iter().any(|l| matches!(l, StyleLine::Prop(_))) {
            return Err(self
                .error(
                    codes::EXPECTED,
                    start,
                    format!("{what} needs at least one value"),
                )
                .with_hint("write lines such as `padding: 8`, indented"));
        }
        Ok(lines)
    }

    /// `view Name(params):`, its `requires`, `state` and `invariant` lines,
    /// then the nodes it shows.
    pub(crate) fn view_decl(&mut self) -> PResult<ItemKind> {
        let start = self.bump().span;
        let name = self.type_name("a view name")?;
        let params = self.params(false)?;
        self.expect(&TokenKind::Colon)?;
        self.open_lines()?;
        let requires = self.view_rules(Keyword::Requires)?;
        let mut states = Vec::new();
        while matches!(self.peek(), TokenKind::Ident(w) if w == "state")
            && matches!(self.peek_at(1), TokenKind::Ident(_))
        {
            self.bump();
            let name = self.value_name("the state's name")?;
            self.expect(&TokenKind::Eq)?;
            let value = self.expr()?;
            self.line_done()?;
            states.push(ViewState { name, value });
        }
        let invariants = self.view_rules(Keyword::Invariant)?;
        let body = self.view_lines()?;
        if !body
            .iter()
            .any(|n| !matches!(n.kind, ViewNodeKind::Comment(_)))
        {
            return Err(self
                .error(codes::EXPECTED, start, "a view needs something to show")
                .with_hint("add a line such as `text \"Hello\"`"));
        }
        Ok(ItemKind::View(ViewDecl {
            name,
            params,
            requires,
            states,
            invariants,
            body,
        }))
    }

    /// Lines `requires cond` or `invariant cond` of a view.
    fn view_rules(&mut self, word: Keyword) -> PResult<Vec<ExprId>> {
        let mut rules = Vec::new();
        while self.eat_kw(word) {
            rules.push(self.expr()?);
            self.line_done()?;
        }
        Ok(rules)
    }

    /// The end of a header line, then the indent of its block.
    fn open_lines(&mut self) -> PResult<()> {
        if !self.eat(&TokenKind::Newline) {
            return Err(self.unexpected("end of line"));
        }
        if !self.eat(&TokenKind::Indent) {
            return Err(self
                .unexpected("an indented block")
                .with_hint("indent the block's lines by 4 spaces"));
        }
        Ok(())
    }

    /// The end of a line that takes no trailing comment.
    fn line_done(&mut self) -> PResult<()> {
        if let Some(c) = self.end_line()? {
            return Err(self
                .error(codes::EXPECTED, c.span, "a comment here would be lost")
                .with_hint("put the comment on its own line above"));
        }
        Ok(())
    }

    /// Indented node lines up to the end of the block.
    fn view_lines(&mut self) -> PResult<Vec<ViewNode>> {
        let mut nodes = Vec::new();
        while !self.at(&TokenKind::Dedent) && !self.at(&TokenKind::Eof) {
            nodes.push(self.view_node()?);
        }
        self.eat(&TokenKind::Dedent);
        Ok(nodes)
    }

    /// The nodes after a `:`: one on the same line, or an indented block.
    fn view_block(&mut self) -> PResult<Vec<ViewNode>> {
        if !self.at(&TokenKind::Newline) {
            return Ok(vec![self.view_node()?]);
        }
        let start = self.span();
        self.open_lines()?;
        let nodes = self.view_lines()?;
        if !nodes
            .iter()
            .any(|n| !matches!(n.kind, ViewNodeKind::Comment(_)))
        {
            return Err(self
                .error(
                    codes::EXPECTED,
                    start,
                    "a block of a view needs a line to show",
                )
                .with_hint("add a line such as `text \"Hello\"`"));
        }
        Ok(nodes)
    }

    /// `style: name` after a node, or nothing.
    fn style_ref(&mut self) -> PResult<Option<Name>> {
        if self.word_colon("style") {
            return Ok(Some(self.ui_name(false)?));
        }
        Ok(None)
    }

    /// A style name (`card`) or view name (`Help`), or one from a module
    /// through its alias (`parts.card`, `parts.Help`), as one name.
    fn ui_name(&mut self, view: bool) -> PResult<Name> {
        let what = if view { "a view name" } else { "a style name" };
        let module = matches!(self.peek(), TokenKind::Ident(w) if crate::is_snake_case(w))
            && *self.peek_at(1) == TokenKind::Dot;
        let alias = if module {
            let a = self.ident("a module")?;
            self.bump();
            Some(a)
        } else {
            None
        };
        let name = if view {
            self.type_name(what)?
        } else {
            self.value_name(what)?
        };
        Ok(match alias {
            Some(a) => Name {
                text: format!("{}.{}", a.text, name.text),
                span: a.span.to(name.span),
            },
            None => name,
        })
    }

    /// Eat `word:` if it comes next.
    fn word_colon(&mut self, word: &str) -> bool {
        let here = matches!(self.peek(), TokenKind::Ident(w) if w == word)
            && *self.peek_at(1) == TokenKind::Colon;
        if here {
            self.bump();
            self.bump();
        }
        here
    }

    /// Expect `word:`.
    fn expect_word(&mut self, word: &str, hint: &str) -> PResult<()> {
        if self.word_colon(word) {
            return Ok(());
        }
        Err(self.unexpected(&format!("`{word}:`")).with_hint(hint))
    }

    fn view_node(&mut self) -> PResult<ViewNode> {
        let blank_before = self.blank_before();
        let start = self.span();
        let word = match self.peek() {
            TokenKind::Ident(w) => w.clone(),
            _ => String::new(),
        };
        let kind = match self.peek().clone() {
            TokenKind::Comment { .. } => {
                let c = self.comment_token().expect("at a comment");
                self.end_line()?;
                ViewNodeKind::Comment(c)
            }
            TokenKind::Keyword(Keyword::If) => self.view_if()?,
            TokenKind::Keyword(Keyword::For) => {
                self.bump();
                let var = self.value_name("a variable name")?;
                self.expect(&TokenKind::Keyword(Keyword::In))?;
                let items = self.additive()?;
                let hi = if self.eat(&TokenKind::DotDot) {
                    Some(self.additive()?)
                } else {
                    None
                };
                self.expect(&TokenKind::Colon)?;
                let body = self.view_block()?;
                ViewNodeKind::For {
                    var,
                    items,
                    hi,
                    body,
                }
            }
            _ if word == "text" => {
                self.bump();
                let value = self.expr()?;
                let style = self.style_ref()?;
                self.line_done()?;
                ViewNodeKind::Text { value, style }
            }
            _ if word == "button" => {
                self.bump();
                let label = self.expr()?;
                let style = self.style_ref()?;
                let on = matches!(self.peek(), TokenKind::Ident(w) if w == "on");
                if !on || !matches!(self.peek_at(1), TokenKind::Ident(w) if w == "click") {
                    return Err(self.unexpected("`on click:`").with_hint(
                        "a button says what a click does: `button \"Add\" on click: n += 1`",
                    ));
                }
                self.bump();
                self.bump();
                self.expect(&TokenKind::Colon)?;
                let on_click = self.block(BlockCtx::Other)?;
                ViewNodeKind::Button {
                    label,
                    style,
                    on_click,
                }
            }
            _ if word == "image" => {
                self.bump();
                let src = self.expr()?;
                self.expect_word(
                    "alt",
                    "every image says what it shows: `image \"cat.png\" alt: \"A cat\"`",
                )?;
                let alt = self.expr()?;
                self.line_done()?;
                ViewNodeKind::Image { src, alt }
            }
            _ if word == "input" => {
                self.bump();
                let label = self.expr()?;
                self.expect_word(
                    "bind",
                    "an input names the state it changes: `input \"Name\" bind: name`",
                )?;
                let bind = self.value_name("a state name")?;
                self.line_done()?;
                ViewNodeKind::Input { label, bind }
            }
            _ if word == "link" => {
                self.bump();
                let label = self.expr()?;
                self.expect_word(
                    "to",
                    "a link names the view it shows: `link \"Help\" to: Help`",
                )?;
                let to = self.ui_name(true)?;
                let style = self.style_ref()?;
                self.line_done()?;
                ViewNodeKind::Link { label, to, style }
            }
            _ if word == "column" || word == "row" => {
                self.bump();
                let (mut gap, mut style) = (None, None);
                if self.eat(&TokenKind::LParen) {
                    if self.word_colon("gap") {
                        gap = Some(self.expr()?);
                        if !self.at(&TokenKind::RParen) {
                            self.expect(&TokenKind::Comma)?;
                        }
                    }
                    if self.word_colon("style") {
                        style = Some(self.ui_name(false)?);
                    }
                    if gap.is_none() && style.is_none() {
                        return Err(self.unexpected("`gap:` or `style:`").with_hint(
                            "write `column(gap: 8, style: card):`, either part alone, or `column:`",
                        ));
                    }
                    self.expect(&TokenKind::RParen)?;
                }
                self.expect(&TokenKind::Colon)?;
                let children = self.view_block()?;
                ViewNodeKind::Stack {
                    row: word == "row",
                    gap,
                    style,
                    children,
                }
            }
            TokenKind::Ident(w)
                if w.starts_with(|c: char| c.is_ascii_uppercase())
                    || (*self.peek_at(1) == TokenKind::Dot
                        && matches!(self.peek_at(2), TokenKind::Ident(v) if v.starts_with(|c: char| c.is_ascii_uppercase()))) =>
            {
                let e = self.expr()?;
                if !matches!(self.ast.expr(e).kind, ExprKind::Call { .. }) {
                    let span = self.ast.expr(e).span;
                    return Err(self
                        .error(
                            codes::EXPECTED,
                            span,
                            "expected another view, such as `Counter(start: 0)`",
                        )
                        .with_hint(
                            "a view shows other views by calling them with named arguments",
                        ));
                }
                self.line_done()?;
                ViewNodeKind::Use(e)
            }
            TokenKind::Keyword(Keyword::Requires | Keyword::Invariant) => {
                return Err(self.unexpected("a line of a view").with_hint(
                    "a view starts with its `requires` lines, then its `state` lines, then its `invariant` lines",
                ));
            }
            _ => {
                return Err(self
                    .unexpected("a line of a view")
                    .with_hint("a view shows `text`, `button`, `input`, `image`, `link`, `column`, `row`, `if`, `for` or another view"));
            }
        };
        Ok(ViewNode {
            kind,
            span: start.to(self.prev_span()),
            blank_before,
        })
    }

    /// `if` / `elif` / `else` in a view.
    fn view_if(&mut self) -> PResult<ViewNodeKind> {
        let mut branches = Vec::new();
        let mut otherwise = None;
        self.bump();
        loop {
            let cond = self.expr()?;
            self.expect(&TokenKind::Colon)?;
            branches.push((cond, self.view_block()?));
            if self.eat_kw(Keyword::Elif) {
                continue;
            }
            if self.eat_kw(Keyword::Else) {
                self.expect(&TokenKind::Colon)?;
                otherwise = Some(self.view_block()?);
            }
            break;
        }
        Ok(ViewNodeKind::If {
            branches,
            otherwise,
        })
    }
}
