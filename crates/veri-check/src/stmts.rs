//! Blocks and statements.

use crate::{Checker, Mode};
use veri_ast::tast::*;
use veri_ast::{AssignOp, BlockId, ExprId, ExprKind, Stmt, StmtKind};
use veri_diagnostics::{Span, codes};

impl Checker<'_> {
    pub(crate) fn block(&mut self, id: BlockId, mode: Mode, tail: bool) -> TExprId {
        let b = self.ast.block(id);
        self.stmts(&b.stmts, mode, tail, b.span)
    }

    /// Check a list of statements as a block with its own scope. In
    /// `Mode::Value` the last statement gives the block's value. `tail` is
    /// true when that value is the function's result.
    pub(crate) fn stmts(&mut self, stmts: &[Stmt], mode: Mode, tail: bool, span: Span) -> TExprId {
        self.push_scope();
        let real: Vec<&Stmt> = stmts
            .iter()
            .filter(|s| !matches!(s.kind, StmtKind::Comment(_)))
            .collect();
        let mut items = Vec::new();
        let holds = self.probe_enter(&real);
        for (i, s) in real.iter().enumerate() {
            self.probe_stmt(&real, i, holds);
            let last = i + 1 == real.len();
            let id = if last {
                self.stmt(s, mode.clone(), tail)
            } else {
                self.stmt(s, Mode::Discard, false)
            };
            self.probe_stmt_done();
            items.push(id);
        }
        self.probe_leave(&real, holds);
        self.pop_scope();
        let last_ty = items
            .last()
            .map(|id| self.ty_of(*id).clone())
            .unwrap_or(Ty::Unit);
        let ty = match (&mode, last_ty) {
            (_, Ty::Never) => Ty::Never,
            (Mode::Discard, _) => Ty::Unit,
            (Mode::Value(_), t) => t,
        };
        self.add(TExprKind::Block(items), ty, span)
    }

    fn stmt(&mut self, s: &Stmt, mode: Mode, tail: bool) -> TExprId {
        let span = s.span;
        match &s.kind {
            StmtKind::Expr(e) => match mode {
                Mode::Value(_) => self.expr_mode(*e, mode, tail),
                Mode::Discard => self.discarded(*e, tail),
            },
            StmtKind::Let {
                mutable,
                name,
                ty,
                value,
            } => {
                let declared = ty.map(|t| self.resolve(t));
                let mut v = self.expr_mode(*value, Mode::Value(declared.clone()), false);
                if let Some(d) = &declared {
                    v = self.coerce(v, d, "the declared type");
                }
                let annotated = declared.is_some();
                let ty = declared.unwrap_or_else(|| self.ty_of(v).clone());
                let local = self.declare(&name.text, ty, *mutable, name.span);
                if !annotated && self.is_int_literal(*value) {
                    let init = self.text(self.ast.expr(*value).span);
                    self.f.literal_locals.push((local, init));
                }
                self.add(TExprKind::Let(local, v), Ty::Unit, span)
            }
            StmtKind::Assign { target, op, value } => self.assign(*target, *op, *value, span),
            StmtKind::Return(value) => {
                self.check_return_in_unsafe(span);
                if self.task_start().is_some() {
                    self.error_hint(
                        codes::TASK_ESCAPE,
                        span,
                        "`return` cannot leave a task",
                        "a task ends at the end of its block; pass a result out through a `Shared` cell",
                    );
                }
                if tail {
                    self.error_hint(
                        codes::FINAL_RETURN,
                        span,
                        "`return` on the last line is not needed",
                        "remove `return`: the last expression of a block is its value",
                    );
                }
                let ret = self.f.ret.clone().unwrap_or(Ty::Unit);
                let v = match value {
                    Some(e) => {
                        let v = self.expr_mode(*e, Mode::Value(Some(ret.clone())), false);
                        Some(self.coerce(v, &ret, "the returned value"))
                    }
                    None => {
                        if ret != Ty::Unit && !ret.is_bottom() {
                            let msg = format!(
                                "this function must return a value of type {}",
                                self.name(&ret)
                            );
                            self.error(codes::TYPE_MISMATCH, span, msg);
                        }
                        None
                    }
                };
                self.add(TExprKind::Return(v), Ty::Never, span)
            }
            StmtKind::Break | StmtKind::Continue => {
                let is_break = matches!(s.kind, StmtKind::Break);
                match self.f.loops.last_mut() {
                    Some(has_break) => *has_break |= is_break,
                    None => {
                        let word = if is_break { "break" } else { "continue" };
                        if self.f.unsafe_depth > 0 {
                            let msg = format!("`{word}` cannot leave an `unsafe:` block");
                            let hint = "its `trusted ensures` lines are checked where it ends; put the loop inside the block, or leave the loop after it";
                            self.error_hint(codes::BAD_UNSAFE, span, msg, hint);
                        } else if self.task_start().is_some() {
                            let msg = format!("`{word}` cannot leave a task");
                            let hint =
                                "a task ends at the end of its block; put the loop inside the task";
                            self.error_hint(codes::TASK_ESCAPE, span, msg, hint);
                        } else {
                            self.error(codes::LOOP_ONLY, span, format!("`{word}` outside a loop"));
                        }
                    }
                }
                let kind = if is_break {
                    TExprKind::Break
                } else {
                    TExprKind::Continue
                };
                self.add(kind, Ty::Never, span)
            }
            StmtKind::Assert(e) => {
                let c = self.contract(*e, span, false);
                self.add(TExprKind::Assert(c), Ty::Unit, span)
            }
            StmtKind::Contract(kind, _) => {
                let msg = format!("`{}` is not allowed here", kind.as_str());
                self.error(codes::MISPLACED_CONTRACT, span, msg);
                self.error_expr(span)
            }
            StmtKind::Scope(b) => self.scope_stmt(*b, span),
            StmtKind::Spawn(b) => self.spawn_stmt(*b, span),
            StmtKind::Examples(_) => {
                let msg = "`examples:` is not allowed here".to_string();
                self.error(codes::MISPLACED_CONTRACT, span, msg);
                self.error_expr(span)
            }
            StmtKind::Comment(_) => self.add(TExprKind::Unit, Ty::Unit, span),
        }
    }

    /// An expression whose value is thrown away. An ignored `Option` or
    /// `Result` is an error.
    pub(crate) fn discarded(&mut self, e: ExprId, tail: bool) -> TExprId {
        let id = self.expr_mode(e, Mode::Discard, tail);
        let ty = self.ty_of(id).clone();
        if matches!(ty, Ty::Option(_) | Ty::Result(..)) {
            let span = self.ast.expr(e).span;
            let kind = if matches!(ty, Ty::Option(_)) {
                "Option"
            } else {
                "Result"
            };
            self.error_hint(
                codes::UNUSED_RESULT,
                span,
                format!("this {kind} is ignored"),
                "handle it with `match`, or bind it with `let` and use it; Option and Result values must not be dropped",
            );
        } else if self.prog.is_linear(&ty) || self.is_must_use(&ty) {
            let span = self.ast.expr(e).span;
            let what = if self.prog.is_linear(&ty) {
                "linear"
            } else {
                "must-use"
            };
            let msg = format!(
                "this {} is ignored, and {what} values must not be dropped",
                self.name(&ty)
            );
            self.error_hint(
                codes::UNUSED_RESULT,
                span,
                msg,
                "bind it with `let` and use it",
            );
        }
        id
    }

    fn assign(&mut self, target: ExprId, op: AssignOp, value: ExprId, span: Span) -> TExprId {
        let mut t = self.expr(target, None);
        // A place of a refinement type is assigned as itself, not read.
        if let TExprKind::Unwrap(inner) = self.prog.expr(t).kind
            && self.prog.refinement(self.ty_of(inner)).is_some()
        {
            t = inner;
        }
        self.check_not_lent(t);
        let tty = self.ty_of(t).clone();
        // `p += 1` computes in the base type; the backends check the new
        // value against the refinement.
        let tty = if op == AssignOp::Set {
            tty
        } else {
            self.unrefined(&tty)
        };
        match &self.prog.expr(t).kind {
            TExprKind::Local(_)
            | TExprKind::Field(..)
            | TExprKind::Index(..)
            | TExprKind::Error => {}
            _ => {
                let tspan = self.ast.expr(target).span;
                self.error(
                    codes::BAD_ASSIGN_TARGET,
                    tspan,
                    "cannot assign to this expression",
                );
            }
        }
        self.check_mutable(target, "assign to");
        let arith = match op {
            AssignOp::Set => None,
            AssignOp::Add => Some(ArithOp::Add),
            AssignOp::Sub => Some(ArithOp::Sub),
            AssignOp::Mul => Some(ArithOp::Mul),
        };
        if let (Some(a), Ty::Secret(_)) = (arith, &tty) {
            return self.secret_assign(t, a, value, span);
        }
        if arith.is_some() && !tty.is_numeric() && !tty.is_bottom() {
            let tspan = self.ast.expr(target).span;
            if tty == Ty::Str {
                self.error_hint(
                    codes::STRING_PLUS,
                    tspan,
                    format!("`{}` does not work on strings", op.as_str()),
                    "build strings with interpolation: `s = \"{s}more\"`",
                );
            } else {
                let msg = format!(
                    "`{}` needs a number, found {}",
                    op.as_str(),
                    self.name(&tty)
                );
                self.error(codes::BAD_OPERAND, tspan, msg);
            }
        }
        // `d *= 2.0` scales a measure by a plain number.
        let want = if arith == Some(ArithOp::Mul) {
            tty.plain().clone()
        } else {
            tty.clone()
        };
        let mut v = self.expr_mode(value, Mode::Value(Some(want.clone())), false);
        let vty = self.ty_of(v).clone();
        match self.literal_hint(t) {
            Some(hint) if vty != want && !vty.is_bottom() && !want.is_bottom() => {
                let msg = format!(
                    "the assigned value: expected {}, found {}",
                    self.name(&want),
                    self.name(&vty)
                );
                let vspan = self.prog.expr(v).span;
                self.error_hint(codes::TYPE_MISMATCH, vspan, msg, hint);
            }
            _ => v = self.coerce(v, &want, "the assigned value"),
        }
        self.add(TExprKind::Assign(t, arith, v), Ty::Unit, span)
    }

    /// The variable at the root of an assignment target must be `var`.
    /// Report `target` if its root variable is not `var`. `what` is the
    /// change, such as "assign to".
    pub(crate) fn check_mutable(&mut self, target: ExprId, what: &str) {
        let mut e = target;
        loop {
            match &self.ast.expr(e).kind {
                ExprKind::Field(base, _) | ExprKind::Index(base, _) => e = *base,
                ExprKind::Name(name) => {
                    let Some(local) = self.lookup(name) else {
                        return;
                    };
                    if self
                        .task_start()
                        .is_some_and(|start| (local.0 as usize) < start)
                    {
                        let span = self.ast.expr(target).span;
                        self.error_hint(
                            codes::TASK_ESCAPE,
                            span,
                            format!("a task cannot {what} `{name}`, a variable of the code that spawns it"),
                            "tasks change shared values through a cell: `let total = Shared.new(0)` before `scope:`, then `total.set(...)` in the task",
                        );
                        return;
                    }
                    let l = &self.f.locals[local.0 as usize];
                    if l.mutable {
                        return;
                    }
                    // Parameters are the first locals, in the outermost scope.
                    let params = self.f.scopes.first().map_or(0, |s| s.len());
                    let hint = if (local.0 as usize) < params {
                        format!(
                            "parameters cannot be changed: take it as `&mut` to change the caller's value, or copy it first: `var {name}_copy = {name}`"
                        )
                    } else {
                        "only variables declared with `var` can be changed".to_string()
                    };
                    let span = self.ast.expr(target).span;
                    self.error_hint(
                        codes::IMMUTABLE,
                        span,
                        format!("cannot {what} `{name}`: it is not `var`"),
                        hint,
                    );
                    return;
                }
                _ => return,
            }
        }
    }
}
