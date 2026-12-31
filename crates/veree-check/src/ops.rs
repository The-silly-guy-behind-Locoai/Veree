//! Operators. No implicit conversions: both sides of an operator have the
//! same type, and `+` does not work on strings.

use crate::Checker;
use veree_ast::tast::*;
use veree_ast::{BinOp, ExprId, ExprKind, UnaryOp};
use veree_diagnostics::{Span, codes};

impl Checker<'_> {
    /// An integer literal, possibly negated.
    pub(crate) fn is_int_literal(&self, e: ExprId) -> bool {
        match &self.ast.expr(e).kind {
            ExprKind::Int(_) => true,
            ExprKind::Unary(UnaryOp::Neg, inner) => {
                matches!(self.ast.expr(*inner).kind, ExprKind::Int(_))
            }
            _ => false,
        }
    }

    /// An expression whose type comes from context: a number literal
    /// (possibly negated), `None`, `Some(...)`, `Ok(...)`, `Err(...)` or
    /// `[]`.
    fn is_untyped_literal(&self, e: ExprId) -> bool {
        match &self.ast.expr(e).kind {
            ExprKind::Int(_) | ExprKind::Float(..) => true,
            ExprKind::Name(n) => n == "None",
            ExprKind::Call { callee, .. } => matches!(callee.text.as_str(), "Some" | "Ok" | "Err"),
            ExprKind::Array(items) => items.is_empty(),
            ExprKind::Unary(UnaryOp::Neg, inner) => {
                matches!(
                    self.ast.expr(*inner).kind,
                    ExprKind::Int(_) | ExprKind::Float(..)
                )
            }
            _ => false,
        }
    }

    /// Check two operands so that a literal on either side takes the type of
    /// the other side.
    pub(crate) fn operands(
        &mut self,
        l: ExprId,
        r: ExprId,
        hint: Option<&Ty>,
    ) -> (TExprId, TExprId) {
        self.operands_as(l, r, hint, false)
    }

    /// `operands`; with `plain`, a literal takes the other side's number
    /// type without its unit, as in `d * 2.0`.
    fn operands_as(
        &mut self,
        l: ExprId,
        r: ExprId,
        hint: Option<&Ty>,
        plain: bool,
    ) -> (TExprId, TExprId) {
        let stripped = hint.map(|h| h.plain().clone());
        let hint = if plain { stripped.as_ref() } else { hint };
        let side = |t: Ty| if plain { t.plain().clone() } else { t };
        if self.is_untyped_literal(l) && !self.is_untyped_literal(r) {
            let rv = self.expr(r, hint);
            let rty = self.ty_of(rv).clone();
            let lhint = if rty.is_bottom() {
                hint.cloned()
            } else {
                Some(side(rty))
            };
            let lv = self.expr(l, lhint.as_ref());
            (lv, rv)
        } else {
            let lv = self.expr(l, hint);
            let lty = self.ty_of(lv).clone();
            let rhint = if lty.is_bottom() {
                hint.cloned()
            } else {
                Some(side(lty))
            };
            let rv = self.expr(r, rhint.as_ref());
            (lv, rv)
        }
    }

    pub(crate) fn binary(
        &mut self,
        op: BinOp,
        l: ExprId,
        r: ExprId,
        hint: Option<&Ty>,
        span: Span,
    ) -> TExprId {
        match op {
            BinOp::Implies => {
                if !self.f.in_contract {
                    self.error_hint(
                        codes::CONTRACT_ONLY,
                        span,
                        "`implies` is only allowed in contracts and `assert`",
                        "in ordinary code write `not a or b`",
                    );
                }
                let lv = self.expr(l, Some(&Ty::Bool));
                self.require(lv, &Ty::Bool, "`implies` needs bools");
                let rv = self.expr(r, Some(&Ty::Bool));
                self.require(rv, &Ty::Bool, "`implies` needs bools");
                self.add(TExprKind::Implies(lv, rv), Ty::Bool, span)
            }
            BinOp::And | BinOp::Or => {
                let lv = self.expr(l, Some(&Ty::Bool));
                self.require(lv, &Ty::Bool, &format!("`{}` needs bools", op.as_str()));
                let rv = self.expr(r, Some(&Ty::Bool));
                self.require(rv, &Ty::Bool, &format!("`{}` needs bools", op.as_str()));
                let kind = if op == BinOp::And {
                    TExprKind::And(lv, rv)
                } else {
                    TExprKind::Or(lv, rv)
                };
                self.add(kind, Ty::Bool, span)
            }
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                let scales = matches!(op, BinOp::Mul | BinOp::Div);
                let (lv, rv) = self.operands_as(l, r, hint, scales);
                let arith = match op {
                    BinOp::Add => ArithOp::Add,
                    BinOp::Sub => ArithOp::Sub,
                    BinOp::Mul => ArithOp::Mul,
                    BinOp::Div => ArithOp::Div,
                    _ => ArithOp::Rem,
                };
                let (lty, rty) = (self.ty_of(lv).clone(), self.ty_of(rv).clone());
                let ty = if matches!(lty, Ty::Secret(_)) || matches!(rty, Ty::Secret(_)) {
                    self.secret_arith(op.as_str(), lv, rv, span)
                } else if (matches!(lty, Ty::Measure(..)) || matches!(rty, Ty::Measure(..)))
                    && !lty.is_bottom()
                    && !rty.is_bottom()
                    && lty.plain().is_numeric()
                    && rty.plain().is_numeric()
                {
                    self.measure_arith(arith, &lty, &rty, span)
                } else {
                    self.arith_type(op, lv, rv, span)
                };
                self.add(TExprKind::Arith(arith, lv, rv), ty, span)
            }
            _ => {
                let (lv, rv) = self.operands(l, r, None);
                let mut ids = [lv, rv];
                if self.secret_operands(op.as_str(), &mut ids) {
                    self.comparable(op, ids[0], ids[1]);
                }
                let [lv, rv] = ids;
                self.add(TExprKind::Compare(cmp_op(op), lv, rv), Ty::Bool, span)
            }
        }
    }

    fn arith_type(&mut self, op: BinOp, lv: TExprId, rv: TExprId, span: Span) -> Ty {
        let lty = self.ty_of(lv).clone();
        let rty = self.ty_of(rv).clone();
        let sym = op.as_str();
        if lty.is_bottom() || rty.is_bottom() {
            // A product's unit is not known from one side alone.
            let scales = matches!(op, BinOp::Mul | BinOp::Div);
            let measured = matches!(lty, Ty::Measure(..)) || matches!(rty, Ty::Measure(..));
            return if scales && measured {
                Ty::Error
            } else if lty.is_numeric() {
                lty
            } else if rty.is_numeric() {
                rty
            } else {
                Ty::Error
            };
        }
        if lty == rty && lty.is_numeric() {
            return lty;
        }
        if lty == Ty::Str && rty == Ty::Str && op == BinOp::Add {
            self.error_hint(
                codes::STRING_PLUS,
                span,
                "`+` does not join strings",
                "build strings with interpolation: \"{a}{b}\"",
            );
        } else if lty.is_numeric() && rty.is_numeric() {
            self.mixed_numbers(sym, lv, rv, span);
        } else {
            let msg = format!(
                "`{sym}` needs two numbers of the same type, found {} and {}",
                self.name(&lty),
                self.name(&rty)
            );
            let hint = if matches!(lty, Ty::Distinct(_)) || matches!(rty, Ty::Distinct(_)) {
                "distinct types have no arithmetic; unwrap with `.raw`, compute, then wrap again"
            } else {
                "arithmetic works on i32, i64 and f64"
            };
            self.error_hint(codes::BAD_OPERAND, span, msg, hint);
        }
        Ty::Error
    }

    fn mixed_numbers(&mut self, sym: &str, lv: TExprId, rv: TExprId, span: Span) {
        let lty = &self.ty_of(lv).clone();
        let rty = &self.ty_of(rv).clone();
        let msg = format!(
            "cannot mix {} and {} in `{sym}`: Veree has no implicit conversions",
            self.name(lty),
            self.name(rty)
        );
        let has = |t: Ty| *lty == t || *rty == t;
        let measured = matches!(lty, Ty::Measure(..)) || matches!(rty, Ty::Measure(..));
        let hint = if measured && lty.plain() == rty.plain() {
            "both sides need the same unit"
        } else if has(Ty::I32) && has(Ty::I64) {
            "widen the i32 side with `i64(x)`, or narrow the i64 side with `x.try_into[i32]()`"
        } else if has(Ty::I32) && has(Ty::F64) {
            "convert the i32 side with `f64(x)`"
        } else {
            "i64 to f64 can lose precision, so there is no conversion; keep both sides the same type"
        };
        let hint = self
            .literal_hint(lv)
            .or_else(|| self.literal_hint(rv))
            .unwrap_or_else(|| hint.to_string());
        self.error_hint(codes::MIXED_NUMERIC, span, msg, hint);
    }

    /// Both sides of a comparison must have the same comparable type.
    fn comparable(&mut self, op: BinOp, lv: TExprId, rv: TExprId) {
        let lty = self.ty_of(lv).clone();
        let rty = self.ty_of(rv).clone();
        let span = self.prog.expr(lv).span.to(self.prog.expr(rv).span);
        if lty.is_bottom() || rty.is_bottom() {
            return;
        }
        let sym = op.as_str();
        if lty != rty {
            if lty.is_numeric() && rty.is_numeric() {
                self.mixed_numbers(sym, lv, rv, span);
            } else {
                let msg = format!(
                    "cannot compare {} with {}",
                    self.name(&lty),
                    self.name(&rty)
                );
                self.error(codes::TYPE_MISMATCH, span, msg);
            }
            return;
        }
        let base = match &lty {
            Ty::Distinct(id) => match self.prog.type_def(*id) {
                TypeDef::Distinct { base, .. } => base.clone(),
                _ => Ty::Error,
            },
            t => t.clone(),
        };
        // `==` and `!=` compare any two values of the same type, field by
        // field and element by element, except floats.
        if matches!(op, BinOp::Eq | BinOp::Ne) {
            self.check_float_equality(&lty, sym, span);
            self.check_shared_equality(&lty, sym, span);
            self.compared(&lty, span);
        }
        let ok = matches!(op, BinOp::Eq | BinOp::Ne) || base.is_numeric();
        if !ok {
            let msg = format!("`{sym}` is not available for {}", self.name(&lty));
            self.error_hint(
                codes::BAD_OPERAND,
                span,
                msg,
                "ordering comparisons work on numbers",
            );
        }
    }

    pub(crate) fn chain(&mut self, first: ExprId, rest: &[(BinOp, ExprId)], span: Span) -> TExprId {
        let mut operands: Vec<ExprId> = vec![first];
        operands.extend(rest.iter().map(|(_, e)| *e));
        // Check a non-literal operand first so literals take its type.
        let anchor = operands
            .iter()
            .position(|e| !self.is_untyped_literal(*e))
            .unwrap_or(0);
        let mut checked: Vec<Option<TExprId>> = vec![None; operands.len()];
        let a = self.expr(operands[anchor], None);
        checked[anchor] = Some(a);
        let aty = self.ty_of(a).clone();
        let hint = (!aty.is_bottom()).then_some(aty);
        for (i, e) in operands.iter().enumerate() {
            if checked[i].is_none() {
                checked[i] = Some(self.expr(*e, hint.as_ref()));
            }
        }
        let mut ids: Vec<TExprId> = checked
            .into_iter()
            .map(|c| c.expect("every operand checked"))
            .collect();
        if self.secret_operands(rest[0].0.as_str(), &mut ids) {
            for (i, (op, _)) in rest.iter().enumerate() {
                self.comparable(*op, ids[i], ids[i + 1]);
            }
            let ty = self.ty_of(ids[0]).clone();
            self.no_gapped_chain(&ty, span);
        }
        let ops = rest.iter().map(|(op, _)| cmp_op(*op)).collect();
        self.add(TExprKind::Chain(ids, ops), Ty::Bool, span)
    }

    pub(crate) fn negate(&mut self, inner: ExprId, hint: Option<&Ty>, span: Span) -> TExprId {
        let v = self.expr(inner, hint);
        let ty = self.ty_of(v).clone();
        if !ty.is_numeric() && !ty.is_bottom() {
            let msg = format!("`-` needs a number, found {}", self.name(&ty));
            self.error(codes::BAD_OPERAND, span, msg);
            return self.error_expr(span);
        }
        self.add(TExprKind::Neg(v), ty, span)
    }
}

fn cmp_op(op: BinOp) -> CmpOp {
    match op {
        BinOp::Eq => CmpOp::Eq,
        BinOp::Ne => CmpOp::Ne,
        BinOp::Lt => CmpOp::Lt,
        BinOp::Le => CmpOp::Le,
        BinOp::Gt => CmpOp::Gt,
        _ => CmpOp::Ge,
    }
}
