//! A walk over one function body that finds locals nobody reads and the
//! functions and methods the body calls.
//!
//! Names resolve through a stack of scopes, as in the checker. Veree has no
//! shadowing, so a name always means the innermost local of that name, or
//! something outside the function.

use std::collections::BTreeSet;
use veree_ast::ast::*;
use veree_ast::expr::*;
use veree_diagnostics::Span;

/// What declared a local.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Param,
    Let,
    /// A pattern binding: `field` or `field: name` inside a `match` arm.
    Binding,
    Quantifier,
    /// A `for` variable. Never reported: a loop may run for its count.
    Loop,
}

#[derive(Debug)]
pub struct Local {
    pub name: String,
    pub span: Span,
    pub kind: Kind,
    pub read: bool,
    /// Assigned after its declaration.
    pub written: bool,
}

/// What a walk found.
#[derive(Default)]
pub struct Found {
    pub locals: Vec<Local>,
    /// Names of functions called: `f(x)`.
    pub calls: BTreeSet<String>,
    /// Names of methods and associated functions called: `x.f()`, `T.f()`.
    pub methods: BTreeSet<String>,
    /// Where `todo()` is called.
    pub todos: Vec<Span>,
    /// How many times each function is called: `f(x)`.
    pub call_count: std::collections::BTreeMap<String, usize>,
}

pub struct Walk<'a> {
    ast: &'a Ast,
    scopes: Vec<Vec<usize>>,
    pub found: Found,
    /// Whether the code a `quote:` writes is walked too, as in a macro.
    pub quoted: bool,
}

impl<'a> Walk<'a> {
    pub fn new(ast: &'a Ast) -> Walk<'a> {
        Walk {
            ast,
            scopes: vec![Vec::new()],
            found: Found::default(),
            quoted: false,
        }
    }

    pub fn declare(&mut self, name: &Name, kind: Kind) {
        self.found.locals.push(Local {
            name: name.text.clone(),
            span: name.span,
            kind,
            read: false,
            written: false,
        });
        let i = self.found.locals.len() - 1;
        self.scopes.last_mut().expect("a scope").push(i);
    }

    fn resolve(&self, name: &str) -> Option<usize> {
        self.scopes
            .iter()
            .rev()
            .flat_map(|s| s.iter().rev())
            .copied()
            .find(|&i| self.found.locals[i].name == name)
    }

    pub fn ast(&self) -> &'a Ast {
        self.ast
    }

    /// Mark the local `name` as read.
    pub fn read_name(&mut self, name: &str) {
        if let Some(i) = self.resolve(name) {
            self.found.locals[i].read = true;
        }
    }

    pub fn scoped(&mut self, f: impl FnOnce(&mut Self)) {
        self.scopes.push(Vec::new());
        f(self);
        self.scopes.pop();
    }

    pub fn block(&mut self, id: BlockId) {
        let ast = self.ast;
        self.scoped(|w| {
            for stmt in &ast.block(id).stmts {
                w.stmt(stmt);
            }
        });
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            StmtKind::Let { name, value, .. } => {
                self.expr(*value);
                self.declare(name, Kind::Let);
            }
            StmtKind::Assign { target, value, .. } => {
                // Writing a local is not reading it.
                match &self.ast.expr(*target).kind {
                    ExprKind::Name(n) => {
                        if let Some(i) = self.resolve(n) {
                            self.found.locals[i].written = true;
                        }
                    }
                    _ => self.expr(*target),
                }
                self.expr(*value);
            }
            StmtKind::Expr(e) | StmtKind::Assert(e) | StmtKind::Contract(_, e) => self.expr(*e),
            StmtKind::Return(e) => {
                if let Some(e) = e {
                    self.expr(*e);
                }
            }
            StmtKind::Examples(b) | StmtKind::Scope(b) | StmtKind::Spawn(b) => self.block(*b),
            StmtKind::Break | StmtKind::Continue | StmtKind::Comment(_) => {}
        }
    }

    pub fn expr(&mut self, id: ExprId) {
        let ast = self.ast;
        match &ast.expr(id).kind {
            ExprKind::Int(_) | ExprKind::Float(..) | ExprKind::Bool(_) | ExprKind::Unit => {}
            ExprKind::Name(n) => {
                if let Some(i) = self.resolve(n) {
                    self.found.locals[i].read = true;
                } else {
                    // A function used as a value.
                    self.found.calls.insert(n.clone());
                }
            }
            ExprKind::Str(pieces) => {
                for p in pieces {
                    if let StrPiece::Expr(e) = p {
                        self.expr(*e);
                    }
                }
            }
            ExprKind::Unary(_, e)
            | ExprKind::Borrow { inner: e, .. }
            | ExprKind::Field(e, _)
            | ExprKind::Is(e, _)
            | ExprKind::Measure { arg: e, .. } => self.expr(*e),
            ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => {
                self.expr(*a);
                self.expr(*b);
            }
            ExprKind::Chain(first, rest) => {
                self.expr(*first);
                for (_, e) in rest {
                    self.expr(*e);
                }
            }
            ExprKind::MacroCall { args, .. } => {
                for a in args {
                    self.expr(*a);
                }
            }
            ExprKind::Call { callee, args } => {
                if callee.text == "todo" && args.is_empty() {
                    self.found.todos.push(self.ast.expr(id).span);
                }
                if let Some(i) = self.resolve(&callee.text) {
                    self.found.locals[i].read = true;
                }
                self.found.calls.insert(callee.text.clone());
                *self
                    .found
                    .call_count
                    .entry(callee.text.clone())
                    .or_default() += 1;
                for a in args {
                    self.expr(a.value);
                }
            }
            ExprKind::MethodCall {
                recv, name, args, ..
            } => {
                self.found.methods.insert(name.text.clone());
                self.expr(*recv);
                for a in args {
                    self.expr(*a);
                }
            }
            ExprKind::Slice(e, lo, hi) => {
                self.expr(*e);
                for b in [lo, hi].into_iter().flatten() {
                    self.expr(*b);
                }
            }
            ExprKind::Array(items) => {
                for e in items {
                    self.expr(*e);
                }
            }
            ExprKind::If {
                branches,
                else_block,
            } => {
                for (cond, body) in branches {
                    self.expr(*cond);
                    self.block(*body);
                }
                if let Some(b) = else_block {
                    self.block(*b);
                }
            }
            ExprKind::Match {
                scrutinee, arms, ..
            } => {
                self.expr(*scrutinee);
                for arm in arms {
                    if let Member::Item { item, .. } = arm {
                        self.arm(item);
                    }
                }
            }
            ExprKind::Unsafe(body) => self.block(*body),
            // The code a `quote:` writes is not code of this function:
            // only what it splices in is.
            ExprKind::Quote(body) if self.quoted => self.block(*body),
            ExprKind::Quote(body) => {
                for e in veree_ast::parts::splices(self.ast, *body) {
                    self.expr(e);
                }
            }
            ExprKind::Splice(inner) => self.expr(*inner),
            ExprKind::For { kind, body } => {
                let var = match kind {
                    ForKind::Forever => None,
                    ForKind::While(c) => {
                        self.expr(*c);
                        None
                    }
                    ForKind::Each { var, iter } => {
                        self.expr(*iter);
                        Some(var)
                    }
                    ForKind::Range { var, lo, hi } => {
                        self.expr(*lo);
                        self.expr(*hi);
                        Some(var)
                    }
                };
                self.scoped(|w| {
                    if let Some(v) = var {
                        w.declare(v, Kind::Loop);
                    }
                    w.block(*body);
                });
            }
            ExprKind::Quantified {
                var, lo, hi, body, ..
            } => {
                self.expr(*lo);
                self.expr(*hi);
                self.scoped(|w| {
                    w.declare(var, Kind::Quantifier);
                    w.expr(*body);
                });
            }
            ExprKind::Lambda { params, body, .. } => self.scoped(|w| {
                for p in params {
                    w.declare(&p.name, Kind::Param);
                }
                w.expr(*body);
            }),
        }
    }

    fn arm(&mut self, arm: &Arm) {
        self.scoped(|w| {
            if let Pattern::Variant {
                bindings: Some(bs), ..
            } = &arm.pattern
            {
                for b in bs {
                    w.declare(b.rename.as_ref().unwrap_or(&b.field), Kind::Binding);
                }
            }
            w.block(arm.body);
        });
    }
}
