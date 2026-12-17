//! Items, blocks and statements.

use crate::MAX_WIDTH;
use veri_ast::*;

pub struct Printer<'a> {
    pub(crate) ast: &'a Ast,
    out: String,
    indent: usize,
}

impl<'a> Printer<'a> {
    pub fn new(ast: &'a Ast) -> Printer<'a> {
        Printer {
            ast,
            out: String::new(),
            indent: 0,
        }
    }

    pub fn file(mut self) -> String {
        let mut prev_was_comment: Option<bool> = None;
        for item in &self.ast.items {
            let is_comment = matches!(item.kind, ItemKind::Comment(_));
            if let Some(prev_comment) = prev_was_comment {
                // Between two declarations, or after a declaration: always one
                // blank line. Otherwise keep the source's choice.
                let blank = (!prev_comment) || (item.blank_before);
                if blank {
                    self.out.push('\n');
                }
            }
            self.item(item);
            prev_was_comment = Some(is_comment);
        }
        self.out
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

    fn item(&mut self, item: &Item) {
        match &item.kind {
            ItemKind::Comment(c) => {
                self.comment(c);
                self.out.push('\n');
            }
            ItemKind::Fn(f) => {
                let params: Vec<String> = f
                    .params
                    .iter()
                    .map(|p| format!("{}: {}", p.name.text, self.ty(p.ty)))
                    .collect();
                self.out
                    .push_str(&format!("fn {}({})", f.name.text, params.join(", ")));
                if let Some(ret) = f.ret
                    && !matches!(self.ast.ty(ret).kind, TypeExprKind::Unit)
                {
                    let ret = self.ty(ret);
                    self.out.push_str(&format!(" -> {ret}"));
                }
                self.block(f.body, true);
            }
            ItemKind::Struct {
                name,
                comment,
                fields,
            } => {
                self.out.push_str(&format!("type {}:", name.text));
                self.trailing(comment);
                self.out.push('\n');
                self.indent += 1;
                self.members(fields, |p, f| {
                    let text = format!("{}: {}", f.name.text, p.ty(f.ty));
                    p.out.push_str(&text);
                });
                self.indent -= 1;
            }
            ItemKind::Sum { name, variants } => {
                let vs: Vec<String> = variants.iter().map(|v| self.variant(v)).collect();
                self.out
                    .push_str(&format!("type {} = {}\n", name.text, vs.join(" or ")));
            }
            ItemKind::Distinct { name, base } => {
                let base = self.ty(*base);
                self.out
                    .push_str(&format!("type {} = distinct {base}\n", name.text));
            }
        }
    }

    /// Print an indented list of members (fields or match arms) with their
    /// comments. `print_item` writes the item without the line end, unless
    /// it ends with a block (which writes its own).
    fn members<T>(&mut self, members: &[Member<T>], mut print_item: impl FnMut(&mut Self, &T)) {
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

    fn variant(&self, v: &Variant) -> String {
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
            TypeExprKind::Array(inner) => format!("[{}]", self.ty(*inner)),
            TypeExprKind::Named { name, args } if args.is_empty() => name.text.clone(),
            TypeExprKind::Named { name, args } => {
                let args: Vec<String> = args.iter().map(|a| self.ty(*a)).collect();
                format!("{}[{}]", name.text, args.join(", "))
            }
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
                ExprKind::If { .. } | ExprKind::Match { .. } | ExprKind::For { .. }
            )
        };
        match &s.kind {
            StmtKind::Expr(e) | StmtKind::Assert(e) => not_block(e),
            StmtKind::Let { value, .. } | StmtKind::Assign { value, .. } => not_block(value),
            StmtKind::Return(e) => e.as_ref().is_none_or(not_block),
            StmtKind::Break | StmtKind::Continue => true,
            StmtKind::Contract(..) | StmtKind::Comment(_) => false,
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
            StmtKind::Contract(kind, e) => format!("{} {}", kind.as_str(), self.expr(*e)),
            StmtKind::Comment(c) => comment_text(c),
        }
    }

    /// `x = x + e` is written `x += e`.
    fn canonical_assign(&self, target: ExprId, op: AssignOp, value: ExprId) -> (AssignOp, ExprId) {
        if op != AssignOp::Set {
            return (op, value);
        }
        if let ExprKind::Binary(bin, left, right) = &self.ast.expr(value).kind {
            let new_op = match bin {
                BinOp::Add => AssignOp::Add,
                BinOp::Sub => AssignOp::Sub,
                BinOp::Mul => AssignOp::Mul,
                _ => return (op, value),
            };
            if self.same_place(target, *left) {
                return (new_op, *right);
            }
        }
        (op, value)
    }

    /// Structural equality of two simple places with no side effects.
    fn same_place(&self, a: ExprId, b: ExprId) -> bool {
        match (&self.ast.expr(a).kind, &self.ast.expr(b).kind) {
            (ExprKind::Name(x), ExprKind::Name(y)) => x == y,
            (ExprKind::Int(x), ExprKind::Int(y)) => x == y,
            (ExprKind::Field(x, f), ExprKind::Field(y, g)) => {
                f.text == g.text && self.same_place(*x, *y)
            }
            (ExprKind::Index(x, i), ExprKind::Index(y, j)) => {
                self.same_place(*x, *y) && self.same_place(*i, *j)
            }
            _ => false,
        }
    }

    fn stmt(&mut self, s: &Stmt, tail: bool) {
        self.pad();
        let (prefix, rhs) = match &s.kind {
            StmtKind::Expr(e) => (String::new(), *e),
            StmtKind::Assert(e) => ("assert ".to_string(), *e),
            StmtKind::Contract(kind, e) => (format!("{} ", kind.as_str()), *e),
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
            let comment = s.comment.as_ref().map(|c| 2 + comment_text(c).chars().count());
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
                    let cond = self.expr(*cond);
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
                    ForKind::While(c) => format!("for {}", self.expr(*c)),
                    ForKind::Each { var, iter } => {
                        format!("for {} in {}", var.text, self.expr(*iter))
                    }
                    ForKind::Range { var, lo, hi } => format!(
                        "for {} in {}..{}",
                        var.text,
                        self.expr_prec(*lo, 5),
                        self.expr_prec(*hi, 5)
                    ),
                };
                self.out.push_str(&header);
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
