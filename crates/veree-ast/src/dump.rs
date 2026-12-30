//! A readable tree dump of the parsed AST, for `veree ast` and golden tests.

use crate::ast::*;
use crate::expr::*;
use std::fmt::Write;
use veree_diagnostics::{Span, quoted};

pub fn dump_ast(ast: &Ast) -> String {
    dump(ast, false)
}

/// The dump with source spans: each line of an item, statement, block,
/// expression or comment ends with ` @start..end`.
pub fn dump_ast_spans(ast: &Ast) -> String {
    dump(ast, true)
}

/// The dump of one expression: the lines a `Syntax` value is made of.
pub fn dump_expr(ast: &Ast, id: ExprId) -> String {
    let mut d = Dumper {
        ast,
        out: String::new(),
        spans: false,
        next: None,
    };
    d.expr(0, id);
    d.out
}

/// The dump of one block.
pub fn dump_block(ast: &Ast, id: BlockId) -> String {
    let mut d = Dumper {
        ast,
        out: String::new(),
        spans: false,
        next: None,
    };
    d.block(0, id);
    d.out
}

fn dump(ast: &Ast, spans: bool) -> String {
    let mut d = Dumper {
        ast,
        out: String::new(),
        spans,
        next: None,
    };
    for item in &ast.items {
        d.item(item);
    }
    d.out
}

pub(crate) struct Dumper<'a> {
    pub ast: &'a Ast,
    pub out: String,
    /// Whether lines end with their node's span.
    pub spans: bool,
    /// The span of the node whose line comes next.
    pub next: Option<Span>,
}

impl Dumper<'_> {
    pub(crate) fn line(&mut self, depth: usize, text: &str) {
        let pad = "  ".repeat(depth);
        match self.next.take() {
            Some(s) if self.spans => {
                let _ = writeln!(self.out, "{pad}{text} @{}..{}", s.start, s.end);
            }
            _ => {
                let _ = writeln!(self.out, "{pad}{text}");
            }
        }
    }

    /// Give the next line this span.
    pub(crate) fn mark(&mut self, span: Span) {
        self.next = Some(span);
    }

    pub(crate) fn comment(&mut self, depth: usize, c: &Comment) {
        self.mark(c.span);
        let kind = if c.doc { "DocComment" } else { "Comment" };
        self.line(depth, &format!("{kind} {}", quoted(&c.text)));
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
                // As the formatter writes it: no `-> ()`.
                match ret.map(|r| self.ty(r)) {
                    Some(r) if r != "()" => format!("fn({}) -> {r}", params.join(", ")),
                    _ => format!("fn({})", params.join(", ")),
                }
            }
        }
    }

    pub(crate) fn block(&mut self, depth: usize, id: BlockId) {
        let block = self.ast.block(id);
        self.mark(block.span);
        self.line(depth, "Block");
        for stmt in &block.stmts {
            self.stmt(depth + 1, stmt);
        }
    }

    pub(crate) fn stmt(&mut self, depth: usize, stmt: &Stmt) {
        self.mark(stmt.span);
        match &stmt.kind {
            StmtKind::Let {
                mutable,
                name,
                ty,
                value,
            } => {
                let kw = if *mutable { "Var" } else { "Let" };
                let ty = ty.map(|t| format!(": {}", self.ty(t))).unwrap_or_default();
                self.line(depth, &format!("{kw} {}{ty}", name.text));
                self.expr(depth + 1, *value);
            }
            StmtKind::Assign { target, op, value } => {
                self.line(depth, &format!("Assign {}", op.as_str()));
                self.expr(depth + 1, *target);
                self.expr(depth + 1, *value);
            }
            StmtKind::Expr(e) => self.expr(depth, *e),
            StmtKind::Return(e) => {
                self.line(depth, "Return");
                if let Some(e) = e {
                    self.expr(depth + 1, *e);
                }
            }
            StmtKind::Break => self.line(depth, "Break"),
            StmtKind::Continue => self.line(depth, "Continue"),
            StmtKind::Assert(e) => {
                self.line(depth, "Assert");
                self.expr(depth + 1, *e);
            }
            StmtKind::Contract(kind, e) => {
                // Only the words: `<=` belongs to the way it is written.
                let name = kind.as_str().trim_end_matches(" <=");
                let mut cap = name[..1].to_uppercase();
                cap.push_str(&name[1..]);
                self.line(depth, &cap);
                self.expr(depth + 1, *e);
            }
            StmtKind::Examples(b) => {
                self.line(depth, "Examples");
                self.block(depth + 1, *b);
            }
            StmtKind::Scope(b) => {
                self.line(depth, "Scope");
                self.block(depth + 1, *b);
            }
            StmtKind::Spawn(b) => {
                self.line(depth, "Spawn");
                self.block(depth + 1, *b);
            }
            StmtKind::Comment(c) => self.comment(depth, c),
        }
    }

    pub(crate) fn expr(&mut self, depth: usize, id: ExprId) {
        let e = self.ast.expr(id);
        self.mark(e.span);
        match &e.kind {
            ExprKind::Int(v) => self.line(depth, &format!("Int {v}")),
            ExprKind::Float(_, text) => self.line(depth, &format!("Float {text}")),
            ExprKind::Bool(b) => self.line(depth, &format!("Bool {b}")),
            ExprKind::Unit => self.line(depth, "Unit"),
            ExprKind::Name(n) => self.line(depth, &format!("Name {n}")),
            ExprKind::Str(pieces) => {
                self.line(depth, "Str");
                for p in pieces {
                    match p {
                        StrPiece::Text(t) => self.line(depth + 1, &format!("Text {}", quoted(t))),
                        StrPiece::Expr(e) => self.expr(depth + 1, *e),
                    }
                }
            }
            ExprKind::Borrow { mutable, inner } => {
                self.line(depth, if *mutable { "Borrow mut" } else { "Borrow" });
                self.expr(depth + 1, *inner);
            }
            ExprKind::Unary(op, inner) => {
                let name = match op {
                    UnaryOp::Neg => "Neg",
                    UnaryOp::Not => "Not",
                };
                self.line(depth, name);
                self.expr(depth + 1, *inner);
            }
            ExprKind::Binary(op, l, r) => {
                self.line(depth, &format!("Binary {}", op.as_str()));
                self.expr(depth + 1, *l);
                self.expr(depth + 1, *r);
            }
            ExprKind::Chain(first, rest) => {
                let ops: Vec<&str> = rest.iter().map(|(op, _)| op.as_str()).collect();
                self.line(depth, &format!("Chain {}", ops.join(" ")));
                self.expr(depth + 1, *first);
                for (_, e) in rest {
                    self.expr(depth + 1, *e);
                }
            }
            ExprKind::Measure { base, unit, arg } => {
                self.line(
                    depth,
                    &format!("Measure {}[{}]", base.text, unit.canonical()),
                );
                self.expr(depth + 1, *arg);
            }
            ExprKind::MacroCall { name, args } => {
                self.line(depth, &format!("MacroCall {}", name.text));
                for a in args {
                    self.expr(depth + 1, *a);
                }
            }
            ExprKind::Call { callee, args } => {
                self.line(depth, &format!("Call {}", callee.text));
                for a in args {
                    if let Some(n) = &a.name {
                        self.line(depth + 1, &format!("Arg {}", n.text));
                        self.expr(depth + 2, a.value);
                    } else {
                        self.expr(depth + 1, a.value);
                    }
                }
            }
            ExprKind::MethodCall {
                recv,
                name,
                type_args,
                args,
            } => {
                let targs: Vec<String> = type_args.iter().map(|t| self.ty(*t)).collect();
                let targs = if targs.is_empty() {
                    String::new()
                } else {
                    format!("[{}]", targs.join(", "))
                };
                self.line(depth, &format!("MethodCall {}{targs}", name.text));
                self.expr(depth + 1, *recv);
                for a in args {
                    self.expr(depth + 1, *a);
                }
            }
            ExprKind::Field(base, name) => {
                self.line(depth, &format!("Field {}", name.text));
                self.expr(depth + 1, *base);
            }
            ExprKind::Index(base, index) => {
                self.line(depth, "Index");
                self.expr(depth + 1, *base);
                self.expr(depth + 1, *index);
            }
            ExprKind::Slice(base, lo, hi) => {
                let has = |b: &Option<ExprId>| if b.is_some() { "lo" } else { "_" };
                self.line(
                    depth,
                    &format!(
                        "Slice {}..{}",
                        has(lo),
                        if hi.is_some() { "hi" } else { "_" }
                    ),
                );
                self.expr(depth + 1, *base);
                for b in [lo, hi].into_iter().flatten() {
                    self.expr(depth + 1, *b);
                }
            }
            ExprKind::Is(inner, name) => {
                self.line(depth, &format!("Is {}", name.text));
                self.expr(depth + 1, *inner);
            }
            ExprKind::Array(items) => {
                self.line(depth, "Array");
                for i in items {
                    self.expr(depth + 1, *i);
                }
            }
            ExprKind::If {
                branches,
                else_block,
            } => {
                self.line(depth, "If");
                for (cond, block) in branches {
                    self.line(depth + 1, "Cond");
                    self.expr(depth + 2, *cond);
                    self.block(depth + 1, *block);
                }
                if let Some(b) = else_block {
                    self.line(depth + 1, "Else");
                    self.block(depth + 2, *b);
                }
            }
            ExprKind::Match {
                scrutinee, arms, ..
            } => {
                self.line(depth, "Match");
                self.expr(depth + 1, *scrutinee);
                for m in arms {
                    match m {
                        Member::Item { item, .. } => {
                            let pat = pattern_text(&item.pattern);
                            self.line(depth + 1, &format!("Arm {pat}"));
                            self.block(depth + 2, item.body);
                        }
                        Member::Comment { comment, .. } => self.comment(depth + 1, comment),
                    }
                }
            }
            ExprKind::For { kind, body } => {
                match kind {
                    ForKind::Forever => self.line(depth, "For forever"),
                    ForKind::While(c) => {
                        self.line(depth, "For while");
                        self.expr(depth + 1, *c);
                    }
                    ForKind::Each { var, iter } => {
                        self.line(depth, &format!("For each {}", var.text));
                        self.expr(depth + 1, *iter);
                    }
                    ForKind::Range { var, lo, hi } => {
                        self.line(depth, &format!("For range {}", var.text));
                        self.expr(depth + 1, *lo);
                        self.expr(depth + 1, *hi);
                    }
                }
                self.block(depth + 1, *body);
            }
            ExprKind::Unsafe(body) => {
                self.line(depth, "Unsafe");
                self.block(depth + 1, *body);
            }
            ExprKind::Quote(body) => {
                self.line(depth, "Quote");
                self.block(depth + 1, *body);
            }
            ExprKind::Splice(inner) => {
                self.line(depth, "Splice");
                self.expr(depth + 1, *inner);
            }
            ExprKind::Lambda { params, ret, body } => {
                let params: Vec<String> = params
                    .iter()
                    .map(|p| match p.ty {
                        Some(t) => format!("{}: {}", p.name.text, self.ty(t)),
                        None => p.name.text.clone(),
                    })
                    .collect();
                let ret = ret.map(|t| self.ty(t)).unwrap_or_else(|| "()".into());
                self.line(depth, &format!("Lambda ({}) -> {ret}", params.join(", ")));
                self.expr(depth + 1, *body);
            }
            ExprKind::Quantified {
                q,
                var,
                lo,
                hi,
                body,
            } => {
                let q = match q {
                    Quantifier::Forall => "Forall",
                    Quantifier::Exists => "Exists",
                };
                self.line(depth, &format!("{q} {}", var.text));
                self.expr(depth + 1, *lo);
                self.expr(depth + 1, *hi);
                self.expr(depth + 1, *body);
            }
        }
    }
}

/// A pattern as it appears in source.
pub fn pattern_text(p: &Pattern) -> String {
    match p {
        Pattern::Wildcard(_) => "_".into(),
        Pattern::Variant { name, bindings } => match bindings {
            None => name.text.clone(),
            Some(bs) => {
                let parts: Vec<String> = bs
                    .iter()
                    .map(|b| match &b.rename {
                        Some(r) => format!("{}: {}", b.field.text, r.text),
                        None => b.field.text.clone(),
                    })
                    .collect();
                format!("{}({})", name.text, parts.join(", "))
            }
        },
    }
}

/// `[A, B]`, or nothing when there are no type parameters.
/// `[A, S: Closed or Open]`: type parameters with their states.
pub fn state_params(params: &[Name], states: &[Vec<Name>]) -> String {
    if params.is_empty() {
        return String::new();
    }
    let parts: Vec<String> = params
        .iter()
        .zip(states)
        .map(|(p, s)| {
            if s.is_empty() {
                p.text.clone()
            } else {
                let names: Vec<&str> = s.iter().map(|n| n.text.as_str()).collect();
                format!("{}: {}", p.text, names.join(" or "))
            }
        })
        .collect();
    format!("[{}]", parts.join(", "))
}

pub fn type_params(params: &[Name]) -> String {
    if params.is_empty() {
        return String::new();
    }
    let names: Vec<&str> = params.iter().map(|p| p.text.as_str()).collect();
    format!("[{}]", names.join(", "))
}
