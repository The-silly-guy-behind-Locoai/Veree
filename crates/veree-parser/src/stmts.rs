//! Blocks and statements.

use crate::{BlockCtx, PResult, Parser};
use veree_ast::*;
use veree_diagnostics::{Span, codes};
use veree_lexer::{Keyword, TokenKind};

impl Parser {
    /// Parse a block after its header's `:`. Either an indented block on the
    /// following lines, or one simple statement on the header line.
    pub(crate) fn block(&mut self, ctx: BlockCtx) -> PResult<BlockId> {
        let start = self.span();
        let header_comment = self.comment_token();
        if header_comment.is_some() || self.at(&TokenKind::Newline) {
            if !self.eat(&TokenKind::Newline) {
                return Err(self.unexpected("end of line"));
            }
            let mut stmts: Vec<Stmt> = self
                .leading_comments()?
                .into_iter()
                .map(|(c, blank_before)| Stmt {
                    span: c.span,
                    kind: StmtKind::Comment(c),
                    blank_before,
                    comment: None,
                })
                .collect();
            if !self.eat(&TokenKind::Indent) {
                return Err(self
                    .unexpected("an indented block")
                    .with_hint("indent the block's lines by 4 spaces"));
            }
            while !self.at(&TokenKind::Dedent) && !self.at(&TokenKind::Eof) {
                stmts.push(self.stmt(false)?);
            }
            self.eat(&TokenKind::Dedent);
            if !stmts
                .iter()
                .any(|s| !matches!(s.kind, StmtKind::Comment(_)))
            {
                return Err(self
                    .error(
                        codes::EXPECTED,
                        start,
                        "a block needs at least one statement",
                    )
                    .with_hint("write `()` for a block that does nothing"));
            }
            check_contracts(&stmts, ctx)?;
            let span = start.to(self.prev_span());
            return Ok(self.ast.add_block(Block {
                stmts,
                span,
                header_comment,
            }));
        }
        if self.at_line_end() {
            return Err(self.unexpected("a statement or an indented block"));
        }
        let stmt = self.stmt(true)?;
        let stmts = vec![stmt];
        check_contracts(&stmts, ctx)?;
        let span = start.to(self.prev_span());
        Ok(self.ast.add_block(Block {
            stmts,
            span,
            header_comment: None,
        }))
    }

    /// Parse one statement, including the end of its line. `inline` is true
    /// for the single statement of a block written on its header line.
    pub(crate) fn stmt(&mut self, inline: bool) -> PResult<Stmt> {
        let blank_before = self.blank_before();
        let start = self.span();
        if let Some(c) = self.comment_token() {
            self.end_line()?;
            if matches!(
                self.peek(),
                TokenKind::Keyword(Keyword::Elif | Keyword::Else)
            ) {
                return Err(self
                    .error(
                        codes::MISPLACED_COMMENT,
                        c.span,
                        "comment between an `if` block and its `elif` or `else`",
                    )
                    .with_hint("move the comment inside one of the blocks"));
            }
            return Ok(Stmt {
                kind: StmtKind::Comment(c),
                span: start,
                blank_before,
                comment: None,
            });
        }
        let kind = self.stmt_kind(inline)?;
        let span = start.to(self.prev_span());
        // A statement that ends with an indented block has already consumed
        // its line end.
        let comment = if matches!(self.prev(), Some(TokenKind::Newline | TokenKind::Dedent)) {
            None
        } else {
            self.end_line()?
        };
        Ok(Stmt {
            kind,
            span,
            blank_before,
            comment,
        })
    }

    fn stmt_kind(&mut self, inline: bool) -> PResult<StmtKind> {
        let start = self.span();
        match self.peek().clone() {
            TokenKind::Keyword(Keyword::Let) | TokenKind::Keyword(Keyword::Var) => {
                let mutable = self.at_kw(Keyword::Var);
                self.bump();
                let name = self.value_name("a variable name")?;
                let ty = if self.eat(&TokenKind::Colon) {
                    Some(self.type_expr()?)
                } else {
                    None
                };
                self.expect(&TokenKind::Eq)?;
                let value = self.rhs(inline)?;
                Ok(StmtKind::Let {
                    mutable,
                    name,
                    ty,
                    value,
                })
            }
            TokenKind::Keyword(Keyword::Return) => {
                self.bump();
                if self.at_line_end() {
                    Ok(StmtKind::Return(None))
                } else {
                    Ok(StmtKind::Return(Some(self.rhs(inline)?)))
                }
            }
            TokenKind::Keyword(Keyword::Break) => {
                self.bump();
                Ok(StmtKind::Break)
            }
            TokenKind::Keyword(Keyword::Continue) => {
                self.bump();
                Ok(StmtKind::Continue)
            }
            TokenKind::Keyword(Keyword::Assert) => {
                self.bump();
                Ok(StmtKind::Assert(self.rhs(inline)?))
            }
            TokenKind::Keyword(
                k @ (Keyword::Requires | Keyword::Ensures | Keyword::Invariant | Keyword::Decreases),
            ) => {
                self.bump();
                let alloc = k == Keyword::Ensures
                    && matches!(self.peek(), TokenKind::Ident(w) if w == "alloc")
                    && matches!(self.peek_at(1), TokenKind::Int(_));
                if alloc {
                    self.bump();
                }
                let stack = k == Keyword::Ensures && self.at_stack_bound();
                if stack {
                    self.bump();
                    self.bump();
                }
                let kind = match k {
                    Keyword::Requires => ContractKind::Requires,
                    Keyword::Ensures if alloc => ContractKind::Alloc,
                    Keyword::Ensures if stack => ContractKind::Stack,
                    Keyword::Ensures => ContractKind::Ensures,
                    Keyword::Invariant => ContractKind::Invariant,
                    _ => ContractKind::Decreases,
                };
                Ok(StmtKind::Contract(kind, self.rhs(inline)?))
            }
            TokenKind::Ident(w)
                if w == "trusted" && *self.peek_at(1) == TokenKind::Keyword(Keyword::Ensures) =>
            {
                self.bump();
                self.bump();
                Ok(StmtKind::Contract(ContractKind::Trusted, self.rhs(inline)?))
            }
            TokenKind::Ident(w) if w == "examples" && *self.peek_at(1) == TokenKind::Colon => {
                self.bump();
                self.bump();
                Ok(StmtKind::Examples(self.block(BlockCtx::Examples)?))
            }
            TokenKind::Ident(w)
                if (w == "scope" || w == "spawn") && *self.peek_at(1) == TokenKind::Colon =>
            {
                let scope = w == "scope";
                self.bump();
                self.bump();
                let body = self.block(BlockCtx::Other)?;
                Ok(if scope {
                    StmtKind::Scope(body)
                } else {
                    StmtKind::Spawn(body)
                })
            }
            TokenKind::Keyword(Keyword::Elif | Keyword::Else) => Err(self
                .error(codes::EXPECTED, start, "`elif` or `else` without a matching `if`")
                .with_hint("`elif` and `else` must line up with their `if`")),
            TokenKind::Keyword(k) if k.is_reserved_only() => Err(self.error(
                codes::RESERVED,
                start,
                format!("`{}` is reserved for a later version of Veree", k.as_str()),
            )),
            TokenKind::Ident(word)
                if matches!(word.as_str(), "while" | "loop" | "do")
                    && !matches!(
                        self.peek_at(1),
                        TokenKind::Eq | TokenKind::LParen | TokenKind::Dot | TokenKind::LBracket
                    ) =>
            {
                Err(self
                    .error(codes::NO_WHILE, start, format!("Veree has no `{word}` loop"))
                    .with_hint("`for` is the only loop: `for cond:` repeats while cond is true, `for:` repeats forever"))
            }
            TokenKind::Indent => Err(self
                .error(codes::BAD_INDENT, start, "unexpected indentation")
                .with_hint("this line is indented more than the line before it")),
            _ => {
                let target = self.rhs(inline)?;
                self.after_expr_stmt(target, inline)
            }
        }
    }

    /// After an expression at the start of a statement: an assignment, or a
    /// plain expression statement.
    fn after_expr_stmt(&mut self, target: ExprId, inline: bool) -> PResult<StmtKind> {
        let op = match self.peek() {
            TokenKind::Eq => AssignOp::Set,
            TokenKind::PlusEq => AssignOp::Add,
            TokenKind::MinusEq => AssignOp::Sub,
            TokenKind::StarEq => AssignOp::Mul,
            TokenKind::SlashEq | TokenKind::PercentEq => {
                let op = self.peek().punct_text();
                return Err(self
                    .error(
                        codes::EXPECTED,
                        self.span(),
                        format!("`{op}` is not a Veree operator"),
                    )
                    .with_hint(format!("write `x = x {} e`", &op[..1])));
            }
            TokenKind::PlusPlus | TokenKind::MinusMinus => {
                let (op, fix) = if self.at(&TokenKind::PlusPlus) {
                    ("++", "+= 1")
                } else {
                    ("--", "-= 1")
                };
                return Err(self
                    .error(
                        codes::NO_INCREMENT,
                        self.span(),
                        format!("Veree has no `{op}` operator"),
                    )
                    .with_hint(format!("write `x {fix}`")));
            }
            _ => return Ok(StmtKind::Expr(target)),
        };
        self.check_place(target)?;
        self.bump();
        let value = self.rhs(inline)?;
        Ok(StmtKind::Assign { target, op, value })
    }

    fn check_place(&self, id: ExprId) -> PResult<()> {
        let e = self.ast.expr(id);
        match &e.kind {
            ExprKind::Name(_) => Ok(()),
            ExprKind::Field(base, _) | ExprKind::Index(base, _) => self.check_place(*base),
            _ => Err(self
                .error(
                    codes::BAD_ASSIGN_TARGET,
                    e.span,
                    "cannot assign to this expression",
                )
                .with_hint("assign to a variable, a field like `p.x`, or an element like `xs[i]`")),
        }
    }
}

/// Contract clauses must be the first lines of a function body (`requires`
/// then `ensures`) or of a loop body (`invariant` then `decreases`).
fn check_contracts(stmts: &[Stmt], ctx: BlockCtx) -> PResult<()> {
    if ctx == BlockCtx::Examples {
        return check_examples(stmts);
    }
    let mut leading = true;
    let mut last: Option<ContractKind> = None;
    let mut examples = false;
    for s in stmts {
        match &s.kind {
            StmtKind::Comment(_) => {}
            StmtKind::Examples(_) => {
                if ctx != BlockCtx::Fn {
                    return Err(misplaced(
                        s.span,
                        "`examples:` is only allowed at the start of a function body".into(),
                    ));
                }
                if !leading || examples {
                    return Err(misplaced(
                        s.span,
                        "`examples:` comes once, after `requires` and `ensures` and before the other statements".into(),
                    ));
                }
                examples = true;
            }
            StmtKind::Contract(kind, _) if examples => {
                return Err(misplaced(
                    s.span,
                    format!("`{}` must come before `examples:`", kind.as_str()),
                ));
            }
            StmtKind::Contract(kind, _) => {
                let allowed = match kind {
                    ContractKind::Requires
                    | ContractKind::Ensures
                    | ContractKind::Alloc
                    | ContractKind::Stack => ctx == BlockCtx::Fn,
                    ContractKind::Invariant => ctx == BlockCtx::Loop,
                    ContractKind::Decreases => ctx == BlockCtx::Loop || ctx == BlockCtx::Fn,
                    ContractKind::Trusted => ctx == BlockCtx::Unsafe,
                };
                let name = kind.as_str();
                if !allowed {
                    let place = match kind {
                        ContractKind::Requires
                        | ContractKind::Ensures
                        | ContractKind::Alloc
                        | ContractKind::Stack => "a function body",
                        ContractKind::Trusted => "an `unsafe:` block",
                        ContractKind::Decreases => "a function body or a `for` loop body",
                        _ => "a `for` loop body",
                    };
                    return Err(misplaced(
                        s.span,
                        format!("`{name}` is only allowed at the start of {place}"),
                    ));
                }
                if !leading {
                    return Err(misplaced(
                        s.span,
                        format!("`{name}` must come before the other statements of the block"),
                    ));
                }
                if let Some(prev) = last {
                    let order = |k: ContractKind| {
                        matches!(
                            k,
                            ContractKind::Ensures
                                | ContractKind::Alloc
                                | ContractKind::Stack
                                | ContractKind::Decreases
                        )
                    };
                    if order(prev) && !order(*kind) {
                        return Err(misplaced(
                            s.span,
                            format!("`{name}` must come before `{}`", prev.as_str()),
                        ));
                    }
                }
                last = Some(*kind);
            }
            _ => leading = false,
        }
    }
    Ok(())
}

/// Each line of `examples:` is an expression.
fn check_examples(stmts: &[Stmt]) -> PResult<()> {
    for s in stmts {
        if !matches!(s.kind, StmtKind::Expr(_) | StmtKind::Comment(_)) {
            return Err(veree_diagnostics::Diagnostic::new(
                codes::EXPECTED,
                s.span,
                "each line of `examples:` is a `bool` expression",
            )
            .with_hint("write a call and its expected result, such as `double(2) == 4`"));
        }
    }
    Ok(())
}

fn misplaced(span: Span, msg: String) -> veree_diagnostics::Diagnostic {
    veree_diagnostics::Diagnostic::new(codes::MISPLACED_CONTRACT, span, msg).with_hint(
        "a function body starts with `requires` lines, then `ensures` and `decreases` lines, then `examples:`; a loop body starts with `invariant` then `decreases` lines; an `unsafe:` block starts with `trusted ensures` lines",
    )
}
