//! `if` and `for`. `match` is in `matches`.

use crate::{Checker, Mode};
use veree_ast::tast::*;
use veree_ast::{BlockId, ContractKind, ExprId, ExprKind, ForKind, StmtKind};
use veree_diagnostics::{Span, codes};

impl Checker<'_> {
    pub(crate) fn if_expr(&mut self, id: ExprId, mode: Mode, tail: bool) -> TExprId {
        let e = self.ast.expr(id);
        let span = e.span;
        let ExprKind::If {
            branches,
            else_block,
        } = &e.kind
        else {
            unreachable!("if_expr on an if")
        };
        let hint = match &mode {
            Mode::Value(h) => h.clone(),
            Mode::Discard => None,
        };
        let wants_value = matches!(mode, Mode::Value(_));
        let mut missing_else = false;
        if wants_value
            && else_block.is_none()
            && let Some(h) = &hint
            && *h != Ty::Unit
            && !h.is_bottom()
        {
            self.error_hint(
                codes::TYPE_MISMATCH,
                span,
                format!(
                    "this `if` has no `else`, so it has no {} value",
                    self.name(h)
                ),
                "add an `else:` branch",
            );
            missing_else = true;
        }
        let has_value = wants_value && else_block.is_some();
        let mut joined = Joined::new(if has_value { hint } else { None });
        let mut out = Vec::new();
        for (cond, block) in branches {
            let c = self.expr(*cond, Some(&Ty::Bool));
            self.require(c, &Ty::Bool, "an `if` condition");
            let b = self.branch(*block, has_value, &joined, tail);
            joined.add(self, b);
            out.push((c, b));
        }
        let else_id = else_block.map(|block| {
            let b = self.branch(block, has_value, &joined, tail);
            joined.add(self, b);
            b
        });
        if missing_else {
            return self.error_expr(span);
        }
        let ty = match (has_value, joined.all_never && else_id.is_some()) {
            (_, true) => Ty::Never,
            (true, false) => joined.ty.unwrap_or(Ty::Unit),
            (false, false) => Ty::Unit,
        };
        self.add(TExprKind::If(out, else_id), ty, span)
    }

    pub(crate) fn branch(
        &mut self,
        block: BlockId,
        has_value: bool,
        joined: &Joined,
        tail: bool,
    ) -> TExprId {
        let mode = if has_value {
            Mode::Value(joined.ty.clone())
        } else {
            Mode::Discard
        };
        self.block(block, mode, tail)
    }

    pub(crate) fn for_expr(&mut self, id: ExprId) -> TExprId {
        let e = self.ast.expr(id);
        let span = e.span;
        let ExprKind::For { kind, body } = &e.kind else {
            unreachable!("for_expr on a for")
        };
        self.f.loops.push(false);
        self.push_scope();
        let tkind = match kind {
            ForKind::Forever => TLoop::Forever,
            ForKind::While(c) => {
                let c = self.expr(*c, Some(&Ty::Bool));
                self.require(c, &Ty::Bool, "a loop condition");
                TLoop::While(c)
            }
            ForKind::Each { var, iter } => {
                let a = self.expr(*iter, None);
                let elem = match self.ty_of(a).clone() {
                    Ty::Array(t) => *t,
                    Ty::Secret(inner) if matches!(*inner, Ty::Array(_)) => match *inner {
                        Ty::Array(t) => Ty::Secret(t),
                        _ => unreachable!("matched an array"),
                    },
                    Ty::Error => Ty::Error,
                    other => {
                        let msg =
                            format!("`for x in ...` needs an array, found {}", self.name(&other));
                        let hint = "to count, write `for i in 0..n:`";
                        self.error_hint(codes::TYPE_MISMATCH, self.ast.expr(*iter).span, msg, hint);
                        Ty::Error
                    }
                };
                let var = self.declare(&var.text, elem, false, var.span);
                TLoop::Each { var, array: a }
            }
            ForKind::Range { var, lo, hi } => {
                let (l, h) = self.range_bounds(*lo, *hi);
                let ty = self.ty_of(l).clone();
                let var = self.declare(&var.text, ty, false, var.span);
                TLoop::Range { var, lo: l, hi: h }
            }
        };
        let block = self.ast.block(*body);
        let mut invariants = Vec::new();
        let mut decreases = None;
        let mut start = 0;
        for (i, stmt) in block.stmts.iter().enumerate() {
            match &stmt.kind {
                StmtKind::Comment(_) => {}
                StmtKind::Contract(ContractKind::Invariant, e) => {
                    invariants.push(self.contract(*e, stmt.span, false));
                }
                StmtKind::Contract(ContractKind::Decreases, e) => {
                    self.one_measure(decreases.is_some(), "a loop", stmt.span);
                    decreases = Some(self.measure(*e, stmt.span));
                }
                _ => break,
            }
            start = i + 1;
        }
        let body = self.stmts(&block.stmts[start..], Mode::Discard, false, block.span);
        self.pop_scope();
        let has_break = self.f.loops.pop().unwrap_or(false);
        let ty = if matches!(tkind, TLoop::Forever) && !has_break {
            Ty::Never
        } else {
            Ty::Unit
        };
        let kind = TExprKind::Loop {
            kind: tkind,
            invariants,
            decreases,
            body,
        };
        self.add(kind, ty, span)
    }

    /// A loop or a function has one measure; `seen` says it has one already.
    pub(crate) fn one_measure(&mut self, seen: bool, what: &str, span: Span) {
        if seen {
            let msg = format!("{what} has one `decreases` line");
            let hint = "keep the measure that shrinks every time";
            self.error_hint(codes::MISPLACED_CONTRACT, span, msg, hint);
        }
    }

    /// A `decreases` measure: an integer that must shrink every iteration
    /// and never go below zero.
    pub(crate) fn measure(&mut self, e: ExprId, span: Span) -> TContract {
        let saved = (self.f.in_contract, self.f.no_steps);
        (self.f.in_contract, self.f.no_steps) = (true, true);
        let v = self.expr(e, None);
        (self.f.in_contract, self.f.no_steps) = saved;
        let ty = self.ty_of(v).clone();
        if !ty.is_int() && !ty.is_bottom() {
            let msg = format!("`decreases` needs an integer, found {}", self.name(&ty));
            self.error(codes::TYPE_MISMATCH, self.ast.expr(e).span, msg);
        }
        TContract {
            cond: v,
            text: self.text(self.ast.expr(e).span),
            span,
            trusted: false,
            recursion: None,
        }
    }
}

/// The common type of the branches of an `if` or `match`.
pub(crate) struct Joined {
    pub ty: Option<Ty>,
    pub all_never: bool,
}

impl Joined {
    pub fn new(hint: Option<Ty>) -> Joined {
        Joined {
            ty: hint.filter(|t| !t.is_bottom()),
            all_never: true,
        }
    }

    pub fn add(&mut self, c: &mut Checker, branch: TExprId) {
        let ty = c.ty_of(branch).clone();
        if ty != Ty::Never {
            self.all_never = false;
        }
        if ty.is_bottom() {
            return;
        }
        match &self.ty {
            None => self.ty = Some(ty),
            Some(t) if *t == ty => {}
            Some(t) => {
                let t = t.clone();
                c.require(branch, &t, "every branch must have the same type");
            }
        }
    }
}
