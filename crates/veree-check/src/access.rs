//! Fields, indexing, array literals, quantifiers and ranges.

use crate::Checker;
use veree_ast::tast::*;
use veree_ast::{ExprId, Quantifier};
use veree_diagnostics::{Span, codes};

impl Checker<'_> {
    pub(crate) fn field(&mut self, base: ExprId, name: &veree_ast::Name, span: Span) -> TExprId {
        let b = self.expr(base, None);
        let bty = self.ty_of(b).clone();
        match (&bty, name.text.as_str()) {
            (Ty::Error, _) => self.error_expr(span),
            (Ty::Array(_) | Ty::Str, "len") => self.add(TExprKind::Len(b), Ty::I64, span),
            (Ty::Secret(inner) | Ty::Untrusted(inner), "len")
                if matches!(**inner, Ty::Array(_) | Ty::Str) =>
            {
                self.add(TExprKind::Len(b), Ty::I64, span)
            }
            (Ty::Measure(base, _), "raw") => {
                let base = (**base).clone();
                self.add(TExprKind::Unwrap(b), base, span)
            }
            (Ty::Distinct(id), "raw") => {
                let TypeDef::Distinct { base, .. } = self.prog.type_def(*id) else {
                    unreachable!("distinct type id")
                };
                // Escaped for one place, a safe type's text is not for others.
                let base = match self.safe_name(&bty) {
                    Some(_) => Ty::Untrusted(Box::new(Ty::Str)),
                    None => base.clone(),
                };
                self.add(TExprKind::Unwrap(b), base, span)
            }
            (Ty::Struct(id), _) if self.opaque_inside(*id, span) => self.error_expr(span),
            (Ty::Struct(id), field) => {
                let TypeDef::Struct { fields, .. } = self.prog.type_def(*id) else {
                    unreachable!("struct type id")
                };
                match fields.iter().position(|f| f.name == field) {
                    Some(i) => {
                        let ty = fields[i].ty.clone();
                        self.add(TExprKind::Field(b, i as u32), ty, span)
                    }
                    None => {
                        let names: Vec<String> =
                            fields.iter().map(|f| format!("`{}`", f.name)).collect();
                        let hint = format!("its fields are {}", names.join(", "));
                        let msg = format!("{} has no field `{field}`", self.name(&bty));
                        self.error_hint(codes::UNKNOWN_FIELD, name.span, msg, hint);
                        self.error_expr(span)
                    }
                }
            }
            _ => {
                let hint = match bty {
                    Ty::Array(_) => "arrays have one field, `.len`",
                    Ty::Str => "strings have one field, `.len` (in bytes)",
                    Ty::Distinct(_) => "a distinct value has one field, `.raw`",
                    Ty::Sum(_) | Ty::Option(_) | Ty::Result(..) => {
                        "use `match` to read the fields of a variant"
                    }
                    _ => "only structs have fields",
                };
                let msg = format!("{} has no field `{}`", self.name(&bty), name.text);
                self.error_hint(codes::UNKNOWN_FIELD, name.span, msg, hint);
                self.error_expr(span)
            }
        }
    }

    pub(crate) fn index(&mut self, base: ExprId, index: ExprId, span: Span) -> TExprId {
        let b = self.expr(base, None);
        let i = self.expr(index, Some(&Ty::I64));
        let ity = self.ty_of(i).clone();
        if matches!(ity, Ty::Secret(_)) {
            let ispan = self.ast.expr(index).span;
            let msg = "a secret cannot be an index: which memory is read would reveal it";
            let hint = "index with a plain value; to look a secret up, compare it with each entry using `ct_eq`";
            self.error_hint(codes::SECRET_LEAK, ispan, msg, hint);
        } else if !ity.is_int() && !ity.is_bottom() {
            let ispan = self.ast.expr(index).span;
            let msg = format!("an index must be i32 or i64, found {}", self.name(&ity));
            self.error(codes::TYPE_MISMATCH, ispan, msg);
        }
        match self.ty_of(b).clone() {
            Ty::Array(elem) => self.add(TExprKind::Index(b, i), *elem, span),
            Ty::Secret(inner) if matches!(*inner, Ty::Array(_)) => {
                let Ty::Array(elem) = *inner else {
                    unreachable!("matched an array")
                };
                self.add(TExprKind::Index(b, i), Ty::Secret(elem), span)
            }
            Ty::Error => self.error_expr(span),
            other => {
                let msg = format!("cannot index a value of type {}", self.name(&other));
                self.error(codes::BAD_OPERAND, self.ast.expr(base).span, msg);
                self.error_expr(span)
            }
        }
    }

    pub(crate) fn array(&mut self, items: &[ExprId], hint: Option<&Ty>, span: Span) -> TExprId {
        let mut elem = match hint {
            Some(Ty::Array(t)) => Some((**t).clone()),
            _ => None,
        };
        if items.is_empty() && elem.is_none() {
            self.error_hint(
                codes::CANNOT_INFER,
                span,
                "cannot tell the element type of `[]`",
                "add a type annotation, like `let xs: [i32] = []`, or call a function that returns the empty array",
            );
            return self.error_expr(span);
        }
        let mut out = Vec::new();
        for item in items {
            let mut v = self.expr(*item, elem.as_ref());
            // Safe text where a list of text is wanted: the list is of the
            // safe type, for `Str.join` and a program's arguments.
            if out.is_empty() && elem == Some(Ty::Str) && self.safe_name(self.ty_of(v)).is_some() {
                elem = Some(self.ty_of(v).clone());
            }
            match &elem {
                Some(t) => {
                    let t = t.clone();
                    v = self.coerce(v, &t, "an array element");
                }
                None => elem = Some(self.ty_of(v).clone()),
            }
            out.push(v);
        }
        let elem = elem.unwrap_or(Ty::Error);
        self.add(TExprKind::Array(out), Ty::Array(Box::new(elem)), span)
    }

    pub(crate) fn quantified(
        &mut self,
        q: Quantifier,
        var: &veree_ast::Name,
        lo: ExprId,
        hi: ExprId,
        body: ExprId,
        span: Span,
    ) -> TExprId {
        let word = match q {
            Quantifier::Forall => "forall",
            Quantifier::Exists => "exists",
        };
        if !self.f.in_contract {
            self.error_hint(
                codes::CONTRACT_ONLY,
                span,
                format!("`{word}` is only allowed in contracts and `assert`"),
                "use a `for` loop to compute the value in ordinary code",
            );
        }
        let (l, h) = self.range_bounds(lo, hi);
        let ty = self.ty_of(l).clone();
        self.push_scope();
        let local = self.declare(&var.text, ty, false, var.span);
        let b = self.expr(body, Some(&Ty::Bool));
        self.require(b, &Ty::Bool, "a quantifier's condition");
        self.pop_scope();
        let kind = TExprKind::Quantified {
            forall: q == Quantifier::Forall,
            var: local,
            lo: l,
            hi: h,
            body: b,
        };
        self.add(kind, Ty::Bool, span)
    }

    /// The two ends of `a..b`: integers of the same type.
    pub(crate) fn range_bounds(&mut self, lo: ExprId, hi: ExprId) -> (TExprId, TExprId) {
        let (l, h) = self.operands(lo, hi, None);
        let lty = self.ty_of(l).clone();
        let hty = self.ty_of(h).clone();
        if !lty.is_bottom() && !lty.is_int() {
            let msg = format!("a range needs integers, found {}", self.name(&lty));
            self.error(codes::TYPE_MISMATCH, self.ast.expr(lo).span, msg);
        } else {
            self.require(h, &lty, "the end of the range");
        }
        if lty.is_bottom() && !hty.is_bottom() && !hty.is_int() {
            let msg = format!("a range needs integers, found {}", self.name(&hty));
            self.error(codes::TYPE_MISMATCH, self.ast.expr(hi).span, msg);
        }
        (l, h)
    }
}
