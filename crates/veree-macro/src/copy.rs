//! Copying a macro's body into the file that calls it. Every copied node
//! gets the call's span, so an error in expanded code points at the call;
//! each parameter becomes the argument written at the call, which keeps
//! its own span; names the body declares are renamed (`renames`), so they
//! cannot capture or clash with the caller's.

use std::collections::HashMap;
use veree_ast::*;
use veree_diagnostics::Span;

pub(crate) struct Copier<'a> {
    pub from: &'a Ast,
    pub span: Span,
    /// Each parameter and its argument, already in the target tree.
    pub params: &'a HashMap<String, ExprId>,
    pub renames: &'a HashMap<String, String>,
}

impl Copier<'_> {
    fn name(&self, n: &Name) -> Name {
        Name {
            text: self.renames.get(&n.text).cloned().unwrap_or(n.text.clone()),
            span: self.span,
        }
    }

    fn opt(&self, to: &mut Ast, e: Option<ExprId>) -> Option<ExprId> {
        e.map(|e| self.expr(to, e))
    }

    pub fn expr(&self, to: &mut Ast, id: ExprId) -> ExprId {
        let kind = match &self.from.expr(id).kind {
            ExprKind::Name(n) => {
                if let Some(arg) = self.params.get(n) {
                    return *arg;
                }
                ExprKind::Name(self.renames.get(n).cloned().unwrap_or(n.clone()))
            }
            k @ (ExprKind::Int(_) | ExprKind::Float(..) | ExprKind::Bool(_) | ExprKind::Unit) => {
                k.clone()
            }
            ExprKind::Str(pieces) => ExprKind::Str(
                pieces
                    .iter()
                    .map(|p| match p {
                        StrPiece::Text(t) => StrPiece::Text(t.clone()),
                        StrPiece::Expr(e) => StrPiece::Expr(self.expr(to, *e)),
                    })
                    .collect(),
            ),
            ExprKind::Unary(op, e) => ExprKind::Unary(*op, self.expr(to, *e)),
            ExprKind::Borrow { mutable, inner } => ExprKind::Borrow {
                mutable: *mutable,
                inner: self.expr(to, *inner),
            },
            ExprKind::Binary(op, l, r) => {
                let l = self.expr(to, *l);
                ExprKind::Binary(*op, l, self.expr(to, *r))
            }
            ExprKind::Chain(first, rest) => {
                let first = self.expr(to, *first);
                let rest = rest
                    .iter()
                    .map(|(op, e)| (*op, self.expr(to, *e)))
                    .collect();
                ExprKind::Chain(first, rest)
            }
            ExprKind::Call { callee, args } => ExprKind::Call {
                // A function value the macro declares is renamed too.
                callee: self.name(callee),
                args: args
                    .iter()
                    .map(|a| Arg {
                        name: a.name.as_ref().map(|n| Name {
                            text: n.text.clone(),
                            span: self.span,
                        }),
                        value: self.expr(to, a.value),
                    })
                    .collect(),
            },
            ExprKind::MacroCall { name, args } => ExprKind::MacroCall {
                name: Name {
                    text: name.text.clone(),
                    span: self.span,
                },
                args: args.iter().map(|a| self.expr(to, *a)).collect(),
            },
            ExprKind::Measure { base, unit, arg } => ExprKind::Measure {
                base: Name {
                    text: base.text.clone(),
                    span: self.span,
                },
                unit: self.unit(unit),
                arg: self.expr(to, *arg),
            },
            ExprKind::MethodCall {
                recv,
                name,
                type_args,
                args,
            } => ExprKind::MethodCall {
                recv: self.expr(to, *recv),
                name: Name {
                    text: name.text.clone(),
                    span: self.span,
                },
                type_args: type_args.iter().map(|t| self.ty(to, *t)).collect(),
                args: args.iter().map(|a| self.expr(to, *a)).collect(),
            },
            ExprKind::Field(e, n) => ExprKind::Field(
                self.expr(to, *e),
                Name {
                    text: n.text.clone(),
                    span: self.span,
                },
            ),
            ExprKind::Index(a, i) => {
                let a = self.expr(to, *a);
                ExprKind::Index(a, self.expr(to, *i))
            }
            ExprKind::Slice(a, lo, hi) => {
                let a = self.expr(to, *a);
                let lo = self.opt(to, *lo);
                ExprKind::Slice(a, lo, self.opt(to, *hi))
            }
            ExprKind::Is(e, n) => ExprKind::Is(
                self.expr(to, *e),
                Name {
                    text: n.text.clone(),
                    span: self.span,
                },
            ),
            ExprKind::Array(items) => {
                ExprKind::Array(items.iter().map(|e| self.expr(to, *e)).collect())
            }
            ExprKind::If {
                branches,
                else_block,
            } => ExprKind::If {
                branches: branches
                    .iter()
                    .map(|(c, b)| (self.expr(to, *c), self.block(to, *b)))
                    .collect(),
                else_block: else_block.map(|b| self.block(to, b)),
            },
            ExprKind::Match {
                scrutinee,
                comment,
                arms,
            } => ExprKind::Match {
                scrutinee: self.expr(to, *scrutinee),
                comment: comment.clone(),
                arms: arms
                    .iter()
                    .map(|m| match m {
                        Member::Item {
                            item,
                            blank_before,
                            comment,
                        } => Member::Item {
                            item: Arm {
                                pattern: self.pattern(&item.pattern),
                                body: self.block(to, item.body),
                            },
                            blank_before: *blank_before,
                            comment: comment.clone(),
                        },
                        Member::Comment {
                            comment,
                            blank_before,
                        } => Member::Comment {
                            comment: comment.clone(),
                            blank_before: *blank_before,
                        },
                    })
                    .collect(),
            },
            ExprKind::For { kind, body } => {
                let kind = match kind {
                    ForKind::Forever => ForKind::Forever,
                    ForKind::While(c) => ForKind::While(self.expr(to, *c)),
                    ForKind::Each { var, iter } => ForKind::Each {
                        var: self.name(var),
                        iter: self.expr(to, *iter),
                    },
                    ForKind::Range { var, lo, hi } => {
                        let lo = self.expr(to, *lo);
                        ForKind::Range {
                            var: self.name(var),
                            lo,
                            hi: self.expr(to, *hi),
                        }
                    }
                };
                ExprKind::For {
                    kind,
                    body: self.block(to, *body),
                }
            }
            ExprKind::Unsafe(b) => ExprKind::Unsafe(self.block(to, *b)),
            ExprKind::Quote(b) => ExprKind::Quote(self.block(to, *b)),
            ExprKind::Splice(e) => ExprKind::Splice(self.expr(to, *e)),
            ExprKind::Lambda { params, ret, body } => ExprKind::Lambda {
                params: params
                    .iter()
                    .map(|p| Param {
                        name: self.name(&p.name),
                        mut_self: false,
                        ty: p.ty.map(|t| self.ty(to, t)),
                    })
                    .collect(),
                ret: ret.map(|t| self.ty(to, t)),
                body: self.expr(to, *body),
            },
            ExprKind::Quantified {
                q,
                var,
                lo,
                hi,
                body,
            } => {
                let lo = self.expr(to, *lo);
                let hi = self.expr(to, *hi);
                ExprKind::Quantified {
                    q: *q,
                    var: self.name(var),
                    lo,
                    hi,
                    body: self.expr(to, *body),
                }
            }
        };
        to.exprs.push(Expr {
            kind,
            span: self.span,
        });
        ExprId(to.exprs.len() as u32 - 1)
    }

    fn pattern(&self, p: &Pattern) -> Pattern {
        match p {
            Pattern::Wildcard(_) => Pattern::Wildcard(self.span),
            Pattern::Variant { name, bindings } => Pattern::Variant {
                name: Name {
                    text: name.text.clone(),
                    span: self.span,
                },
                bindings: bindings.as_ref().map(|bs| {
                    // `Some(x)`, `Ok(x)` and `Err(x)` bind by position:
                    // their one name is the local, renamed in place.
                    let positional = matches!(name.text.as_str(), "Some" | "Ok" | "Err");
                    bs.iter()
                        .map(|b| {
                            // The local a binding declares is its rename,
                            // or the field's name.
                            let local = b.rename.as_ref().unwrap_or(&b.field);
                            let renamed = self.renames.get(&local.text);
                            if positional
                                && b.rename.is_none()
                                && let Some(r) = renamed
                            {
                                return Binding {
                                    field: Name {
                                        text: r.clone(),
                                        span: self.span,
                                    },
                                    rename: None,
                                };
                            }
                            Binding {
                                field: Name {
                                    text: b.field.text.clone(),
                                    span: self.span,
                                },
                                rename: match (renamed, &b.rename) {
                                    (Some(r), _) => Some(Name {
                                        text: r.clone(),
                                        span: self.span,
                                    }),
                                    (None, Some(r)) => Some(self.name(r)),
                                    (None, None) => None,
                                },
                            }
                        })
                        .collect()
                }),
            },
        }
    }

    fn unit(&self, u: &UnitExpr) -> UnitExpr {
        UnitExpr {
            factors: u
                .factors
                .iter()
                .map(|(n, p)| {
                    let n = Name {
                        text: n.text.clone(),
                        span: self.span,
                    };
                    (n, *p)
                })
                .collect(),
            span: self.span,
        }
    }

    pub fn ty(&self, to: &mut Ast, id: TypeExprId) -> TypeExprId {
        let kind = match &self.from.ty(id).kind {
            TypeExprKind::Named { name, args } => TypeExprKind::Named {
                name: Name {
                    text: name.text.clone(),
                    span: self.span,
                },
                args: args.iter().map(|a| self.ty(to, *a)).collect(),
            },
            TypeExprKind::Array(t) => TypeExprKind::Array(self.ty(to, *t)),
            TypeExprKind::Ref { mutable, inner } => TypeExprKind::Ref {
                mutable: *mutable,
                inner: self.ty(to, *inner),
            },
            TypeExprKind::Measure { base, unit } => TypeExprKind::Measure {
                base: Name {
                    text: base.text.clone(),
                    span: self.span,
                },
                unit: self.unit(unit),
            },
            TypeExprKind::Number(n) => TypeExprKind::Number(*n),
            TypeExprKind::Unit => TypeExprKind::Unit,
            TypeExprKind::Fn { params, ret } => TypeExprKind::Fn {
                params: params.iter().map(|t| self.ty(to, *t)).collect(),
                ret: ret.map(|t| self.ty(to, t)),
            },
        };
        to.types.push(TypeExpr {
            kind,
            span: self.span,
        });
        TypeExprId(to.types.len() as u32 - 1)
    }

    pub fn block(&self, to: &mut Ast, id: BlockId) -> BlockId {
        let stmts = self.stmts(to, id);
        let header_comment = self.from.block(id).header_comment.clone();
        to.blocks.push(Block {
            stmts,
            span: self.span,
            header_comment,
        });
        BlockId(to.blocks.len() as u32 - 1)
    }

    /// The statements of block `id`, copied.
    pub fn stmts(&self, to: &mut Ast, id: BlockId) -> Vec<Stmt> {
        let from = self.from.block(id).stmts.clone();
        from.iter().map(|s| self.stmt(to, s)).collect()
    }

    fn stmt(&self, to: &mut Ast, s: &Stmt) -> Stmt {
        let kind = match &s.kind {
            StmtKind::Let {
                mutable,
                name,
                ty,
                value,
            } => {
                let ty = ty.map(|t| self.ty(to, t));
                StmtKind::Let {
                    mutable: *mutable,
                    name: self.name(name),
                    ty,
                    value: self.expr(to, *value),
                }
            }
            StmtKind::Assign { target, op, value } => {
                let target = self.expr(to, *target);
                StmtKind::Assign {
                    target,
                    op: *op,
                    value: self.expr(to, *value),
                }
            }
            StmtKind::Expr(e) => StmtKind::Expr(self.expr(to, *e)),
            StmtKind::Return(e) => StmtKind::Return(self.opt(to, *e)),
            StmtKind::Break => StmtKind::Break,
            StmtKind::Continue => StmtKind::Continue,
            StmtKind::Assert(e) => StmtKind::Assert(self.expr(to, *e)),
            StmtKind::Contract(k, e) => StmtKind::Contract(*k, self.expr(to, *e)),
            StmtKind::Examples(b) => StmtKind::Examples(self.block(to, *b)),
            StmtKind::Scope(b) => StmtKind::Scope(self.block(to, *b)),
            StmtKind::Spawn(b) => StmtKind::Spawn(self.block(to, *b)),
            StmtKind::Comment(c) => StmtKind::Comment(c.clone()),
        };
        Stmt {
            kind,
            span: self.span,
            blank_before: s.blank_before,
            comment: s.comment.clone(),
        }
    }
}
