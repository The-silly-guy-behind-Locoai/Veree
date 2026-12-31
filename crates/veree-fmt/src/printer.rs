//! Items, blocks and statements.

mod externs;
mod items;
mod traits;
mod views;

use crate::MAX_WIDTH;
use veree_ast::*;

pub struct Printer<'a> {
    pub(crate) ast: &'a Ast,
    out: String,
    indent: usize,
    /// In an `extern` block, `trusted ensures` is written `trusted`.
    in_extern: bool,
}

/// The items in order, except that each run of `use` lines is sorted by
/// module path.
fn sorted_uses(items: &[Item]) -> Vec<&Item> {
    let mut out: Vec<&Item> = Vec::new();
    let mut run: Vec<&Item> = Vec::new();
    let path = |i: &Item| match &i.kind {
        ItemKind::Use { path, .. } => path.text.clone(),
        _ => String::new(),
    };
    for item in items {
        if matches!(item.kind, ItemKind::Use { .. }) {
            run.push(item);
            continue;
        }
        run.sort_by_key(|i| path(i));
        out.append(&mut run);
        out.push(item);
    }
    run.sort_by_key(|i| path(i));
    out.append(&mut run);
    out
}

impl<'a> Printer<'a> {
    pub fn new(ast: &'a Ast) -> Printer<'a> {
        Printer {
            ast,
            out: String::new(),
            indent: 0,
            in_extern: false,
        }
    }

    pub fn file(mut self) -> String {
        let mut prev: Option<&Item> = None;
        for item in sorted_uses(&self.ast.items) {
            let is_comment = |i: &Item| matches!(i.kind, ItemKind::Comment(_));
            let is_use = |i: &Item| matches!(i.kind, ItemKind::Use { .. });
            if let Some(p) = prev {
                // Between two declarations, or after a declaration: always one
                // blank line, except between `use` lines. After a comment,
                // keep the source's choice.
                let level_then_module = matches!(p.kind, ItemKind::Level(_))
                    && matches!(item.kind, ItemKind::Module { .. });
                let blank = if (is_use(p) && is_use(item)) || level_then_module {
                    false
                } else {
                    !is_comment(p) || item.blank_before
                };
                if blank {
                    self.out.push('\n');
                }
            }
            self.item(item);
            prev = Some(item);
        }
        self.out
    }

    fn contract_word(&self, kind: ContractKind) -> &'static str {
        match kind {
            ContractKind::Trusted if self.in_extern => "trusted",
            _ => kind.as_str(),
        }
    }

    fn pad(&mut self) {
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
    }

    fn current_line_width(&self) -> usize {
        let start = self.out.rfind('\n').map(|i| i + 1).unwrap_or(0);
        self.out[start..].chars().count()
    }

    fn comment(&mut self, c: &Comment) {
        self.out.push_str(&comment_text(c));
    }

    fn trailing(&mut self, c: &Option<Comment>) {
        if let Some(c) = c {
            self.out.push_str("  ");
            self.comment(c);
        }
    }

    /// Print a block after its header, starting with the `:`. `tail` is true
    /// when the block's value is the function's result.
    fn block(&mut self, id: BlockId, tail: bool) {
        let block = self.ast.block(id);
        let real: Vec<&Stmt> = block
            .stmts
            .iter()
            .filter(|s| !matches!(s.kind, StmtKind::Comment(_)))
            .collect();
        if block.header_comment.is_none() && block.stmts.len() == 1 && self.is_simple(real[0]) {
            let line = self.simple_stmt(real[0], tail);
            let comment_width = real[0]
                .comment
                .as_ref()
                .map(|c| 2 + comment_text(c).chars().count())
                .unwrap_or(0);
            let width = self.current_line_width() + 2 + line.chars().count() + comment_width;
            if width <= MAX_WIDTH {
                self.out.push_str(": ");
                self.out.push_str(&line);
                self.trailing(&real[0].comment);
                self.out.push('\n');
                return;
            }
        }
        self.out.push(':');
        self.trailing(&block.header_comment);
        self.out.push('\n');
        self.indent += 1;
        let last_real = block
            .stmts
            .iter()
            .rposition(|s| !matches!(s.kind, StmtKind::Comment(_)));
        let mut first = true;
        for (i, stmt) in block.stmts.iter().enumerate() {
            let is_tail = tail && Some(i) == last_real;
            if is_tail && matches!(stmt.kind, StmtKind::Return(None)) && real.len() > 1 {
                continue;
            }
            if stmt.blank_before && !first {
                self.out.push('\n');
            }
            first = false;
            self.stmt(stmt, is_tail);
        }
        self.indent -= 1;
    }

    /// A statement that fits on one line and contains no block.
    fn is_simple(&self, s: &Stmt) -> bool {
        let not_block = |e: &ExprId| {
            !matches!(
                self.ast.expr(*e).kind,
                ExprKind::If { .. }
                    | ExprKind::Match { .. }
                    | ExprKind::For { .. }
                    | ExprKind::Unsafe(_)
                    | ExprKind::Quote(_)
            )
        };
        match &s.kind {
            StmtKind::Expr(e) | StmtKind::Assert(e) => not_block(e),
            StmtKind::Let { value, .. } | StmtKind::Assign { value, .. } => not_block(value),
            StmtKind::Return(e) => e.as_ref().is_none_or(not_block),
            StmtKind::Break | StmtKind::Continue => true,
            StmtKind::Contract(..)
            | StmtKind::Examples(_)
            | StmtKind::Scope(_)
            | StmtKind::Spawn(_)
            | StmtKind::Comment(_) => false,
        }
    }

    /// The text of a simple statement.
    fn simple_stmt(&self, s: &Stmt, tail: bool) -> String {
        match &s.kind {
            StmtKind::Expr(e) => self.expr(*e),
            StmtKind::Assert(e) => format!("assert {}", self.expr(*e)),
            StmtKind::Let {
                mutable,
                name,
                ty,
                value,
            } => {
                let kw = if *mutable { "var" } else { "let" };
                let ty = ty.map(|t| format!(": {}", self.ty(t))).unwrap_or_default();
                format!("{kw} {}{ty} = {}", name.text, self.expr(*value))
            }
            StmtKind::Assign { target, op, value } => {
                let (op, value) = self.canonical_assign(*target, *op, *value);
                format!(
                    "{} {} {}",
                    self.expr(*target),
                    op.as_str(),
                    self.expr(value)
                )
            }
            StmtKind::Return(None) if tail => "()".into(),
            StmtKind::Return(None) => "return".into(),
            StmtKind::Return(Some(e)) if tail => self.expr(*e),
            StmtKind::Return(Some(e)) => format!("return {}", self.expr(*e)),
            StmtKind::Break => "break".into(),
            StmtKind::Continue => "continue".into(),
            StmtKind::Contract(kind, e) => {
                format!("{} {}", self.contract_word(*kind), self.expr(*e))
            }
            StmtKind::Examples(_) | StmtKind::Scope(_) | StmtKind::Spawn(_) => {
                unreachable!("`examples:`, `scope:` and `spawn:` are printed as blocks")
            }
            StmtKind::Comment(c) => comment_text(c),
        }
    }

    fn stmt(&mut self, s: &Stmt, tail: bool) {
        self.pad();
        let (prefix, rhs) = match &s.kind {
            StmtKind::Expr(e) => (String::new(), *e),
            StmtKind::Assert(e) => ("assert ".to_string(), *e),
            StmtKind::Contract(kind, e) => (format!("{} ", self.contract_word(*kind)), *e),
            StmtKind::Let {
                mutable,
                name,
                ty,
                value,
            } => {
                let kw = if *mutable { "var" } else { "let" };
                let ty = ty.map(|t| format!(": {}", self.ty(t))).unwrap_or_default();
                (format!("{kw} {}{ty} = ", name.text), *value)
            }
            StmtKind::Assign { target, op, value } => {
                let (op, value) = self.canonical_assign(*target, *op, *value);
                (format!("{} {} ", self.expr(*target), op.as_str()), value)
            }
            StmtKind::Return(Some(e)) if tail => (String::new(), *e),
            StmtKind::Return(Some(e)) => ("return ".to_string(), *e),
            StmtKind::Examples(b) | StmtKind::Scope(b) | StmtKind::Spawn(b) => {
                self.out.push_str(match s.kind {
                    StmtKind::Examples(_) => "examples",
                    StmtKind::Scope(_) => "scope",
                    _ => "spawn",
                });
                self.block(*b, false);
                return;
            }
            _ => {
                let line = self.simple_stmt(s, tail);
                self.out.push_str(&line);
                self.trailing(&s.comment);
                self.out.push('\n');
                return;
            }
        };
        let rhs_tail = tail && matches!(s.kind, StmtKind::Expr(_) | StmtKind::Return(_));
        self.out.push_str(&prefix);
        if !self.block_expr(rhs, rhs_tail) {
            let comment = s
                .comment
                .as_ref()
                .map(|c| 2 + comment_text(c).chars().count());
            let start = self.current_line_width();
            let text = self.wrapped(rhs, start, self.indent, comment.unwrap_or(0));
            self.out.push_str(&text);
            self.trailing(&s.comment);
            self.out.push('\n');
        }
    }

    /// Print `if`, `match` or `for` at the current position. Returns false
    /// (printing nothing) for any other expression.
    fn block_expr(&mut self, id: ExprId, tail: bool) -> bool {
        match &self.ast.expr(id).kind {
            ExprKind::If {
                branches,
                else_block,
            } => {
                for (i, (cond, block)) in branches.iter().enumerate() {
                    if i > 0 {
                        self.pad();
                        self.out.push_str("elif ");
                    } else {
                        self.out.push_str("if ");
                    }
                    let start = self.current_line_width();
                    let cond = self.wrapped(*cond, start, self.indent, 1);
                    self.out.push_str(&cond);
                    self.block(*block, tail);
                }
                if let Some(b) = else_block {
                    self.pad();
                    self.out.push_str("else");
                    self.block(*b, tail);
                }
                true
            }
            ExprKind::Match {
                scrutinee,
                comment,
                arms,
            } => {
                let s = self.expr(*scrutinee);
                self.out.push_str(&format!("match {s}:"));
                self.trailing(comment);
                self.out.push('\n');
                self.indent += 1;
                self.members(arms, |p, arm| {
                    let pat = pattern_text(&arm.pattern);
                    p.out.push_str(&pat);
                    p.block(arm.body, tail);
                });
                self.indent -= 1;
                true
            }
            ExprKind::For { kind, body } => {
                let header = match kind {
                    ForKind::Forever => "for".to_string(),
                    ForKind::While(c) => {
                        let start = self.current_line_width() + 4;
                        format!("for {}", self.wrapped(*c, start, self.indent, 1))
                    }
                    ForKind::Each { var, iter } => {
                        format!("for {} in {}", var.text, self.expr(*iter))
                    }
                    ForKind::Range { var, lo, hi } => format!(
                        "for {} in {}..{}",
                        var.text,
                        self.expr_prec(*lo, prec::ADD),
                        self.expr_prec(*hi, prec::ADD)
                    ),
                };
                self.out.push_str(&header);
                self.block(*body, false);
                true
            }
            ExprKind::Unsafe(body) => {
                self.out.push_str("unsafe");
                self.block(*body, tail);
                true
            }
            // The code a `quote:` writes is kept as written: a final
            // `return` in it is not this function's.
            ExprKind::Quote(body) => {
                self.out.push_str("quote");
                self.block(*body, false);
                true
            }
            _ => false,
        }
    }
}

fn comment_text(c: &Comment) -> String {
    let marker = if c.doc { "##" } else { "#" };
    if c.text.is_empty() {
        marker.to_string()
    } else {
        format!("{marker} {}", c.text)
    }
}
