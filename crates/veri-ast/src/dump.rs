//! A readable tree dump of the parsed AST, for `veri ast` and golden tests.

use crate::ast::*;
use crate::expr::*;
use std::fmt::Write;

pub fn dump_ast(ast: &Ast) -> String {
    let mut d = Dumper {
        ast,
        out: String::new(),
    };
    for item in &ast.items {
        d.item(item);
    }
    d.out
}

pub(crate) struct Dumper<'a> {
    pub ast: &'a Ast,
    pub out: String,
}

impl Dumper<'_> {
    pub(crate) fn line(&mut self, depth: usize, text: &str) {
        let _ = writeln!(self.out, "{}{}", "  ".repeat(depth), text);
    }

    fn fn_decl(&mut self, depth: usize, f: &FnDecl) {
        let params: Vec<String> = f
            .params
            .iter()
            .map(|p| match p.ty {
                Some(t) => format!("{}: {}", p.name.text, self.ty(t)),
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

    fn item(&mut self, item: &Item) {
        if item.public {
            self.line(0, "Pub");
        }
        match &item.kind {
            ItemKind::Module { path, .. } => self.line(0, &format!("Module {}", path.text)),
            ItemKind::Use { path, .. } => self.line(0, &format!("Use {}", path.text)),
            ItemKind::Fn(f) => self.fn_decl(0, f),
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
                fields,
                ..
            } => {
                self.line(0, &format!("Struct {}{}", name.text, type_params(params)));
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
            ItemKind::Comment(c) => self.comment(0, c),
        }
    }

    pub(crate) fn comment(&mut self, depth: usize, c: &Comment) {
        let kind = if c.doc { "DocComment" } else { "Comment" };
        self.line(depth, &format!("{kind} {:?}", c.text));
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

    pub(crate) fn block(&mut self, depth: usize, id: BlockId) {
        let block = self.ast.block(id);
        self.line(depth, "Block");
        for stmt in &block.stmts {
            self.stmt(depth + 1, stmt);
        }
    }

    fn stmt(&mut self, depth: usize, stmt: &Stmt) {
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
                let name = kind.as_str();
                let mut cap = name[..1].to_uppercase();
                cap.push_str(&name[1..]);
                self.line(depth, &cap);
                self.expr(depth + 1, *e);
            }
            StmtKind::Comment(c) => self.comment(depth, c),
        }
    }

    fn expr(&mut self, depth: usize, id: ExprId) {
        let e = self.ast.expr(id);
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
                        StrPiece::Text(t) => self.line(depth + 1, &format!("Text {t:?}")),
                        StrPiece::Expr(e) => self.expr(depth + 1, *e),
                    }
                }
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
pub fn type_params(params: &[Name]) -> String {
    if params.is_empty() {
        return String::new();
    }
    let names: Vec<&str> = params.iter().map(|p| p.text.as_str()).collect();
    format!("[{}]", names.join(", "))
}
