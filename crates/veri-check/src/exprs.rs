//! Expressions: literals, names, fields, indexing, arrays, strings and
//! quantifiers. Operators are in `ops`, calls in `calls`, and `if`,
//! `match` and `for` in `control`.

use crate::{Checker, Mode};
use veri_ast::tast::*;
use veri_ast::{ExprId, ExprKind, Quantifier, StrPiece, UnaryOp};
use veri_diagnostics::{Span, codes};

impl Checker<'_> {
    /// Check an expression whose value is used. `hint` guides the type of
    /// literals and of `None`, `[]`, `Ok` and `Err`.
    pub(crate) fn expr(&mut self, id: ExprId, hint: Option<&Ty>) -> TExprId {
        self.expr_mode(id, Mode::Value(hint.cloned()), false)
    }

    /// Check an expression; block expressions get `mode` and `tail`. A
    /// value of a refinement type is read as its base type, and a
    /// refinement type as the hint stands for its base (the caller then
    /// checks the value against the refinement with `coerce`).
    pub(crate) fn expr_mode(&mut self, id: ExprId, mode: Mode, tail: bool) -> TExprId {
        let mode = match mode {
            Mode::Value(Some(h)) => Mode::Value(Some(self.unrefined(&h))),
            m => m,
        };
        let v = self.expr_inner(id, mode, tail);
        self.read_refined(v)
    }

    fn expr_inner(&mut self, id: ExprId, mode: Mode, tail: bool) -> TExprId {
        let e = self.ast.expr(id);
        let span = e.span;
        let hint = match &mode {
            Mode::Value(h) => h.clone(),
            Mode::Discard => None,
        };
        match &e.kind {
            ExprKind::Int(v) => self.int_literal(*v, false, hint.as_ref(), span),
            ExprKind::Float(v, _) => self.add(TExprKind::Float(*v), Ty::F64, span),
            ExprKind::Bool(b) => self.add(TExprKind::Bool(*b), Ty::Bool, span),
            ExprKind::Unit => self.add(TExprKind::Unit, Ty::Unit, span),
            ExprKind::Str(pieces) => self.string(pieces, span),
            ExprKind::Name(name) => self.name_expr(name, hint.as_ref(), span),
            ExprKind::Unary(UnaryOp::Neg, inner) => {
                if let ExprKind::Int(v) = self.ast.expr(*inner).kind {
                    return self.int_literal(v, true, hint.as_ref(), span);
                }
                self.negate(*inner, hint.as_ref(), span)
            }
            ExprKind::Unary(UnaryOp::Not, inner) => {
                let v = self.expr(*inner, Some(&Ty::Bool));
                self.require(v, &Ty::Bool, "`not` needs a bool");
                self.add(TExprKind::Not(v), Ty::Bool, span)
            }
            ExprKind::Binary(op, l, r) => self.binary(*op, *l, *r, hint.as_ref(), span),
            ExprKind::Chain(first, rest) => self.chain(*first, rest, span),
            ExprKind::Call { callee, args } => self.call(callee, args, hint.as_ref(), span),
            ExprKind::MethodCall {
                recv,
                name,
                type_args,
                args,
            } => self.method_call(*recv, name, type_args, args, hint.as_ref(), span),
            ExprKind::Field(base, name) => self.field(*base, name, span),
            ExprKind::Index(base, index) => self.index(*base, *index, span),
            ExprKind::Slice(base, lo, hi) => self.slice(*base, *lo, *hi, span),
            ExprKind::Is(inner, name) => self.is_variant(*inner, name, span),
            ExprKind::Array(items) => self.array(items, hint.as_ref(), span),
            ExprKind::If { .. } => self.if_expr(id, mode, tail),
            ExprKind::Match { .. } => self.match_expr(id, mode, tail),
            ExprKind::For { .. } => self.for_expr(id),
            ExprKind::Quantified {
                q,
                var,
                lo,
                hi,
                body,
            } => self.quantified(*q, var, *lo, *hi, *body, span),
        }
    }

    pub(crate) fn int_literal(
        &mut self,
        v: u64,
        negative: bool,
        hint: Option<&Ty>,
        span: Span,
    ) -> TExprId {
        if hint == Some(&Ty::F64) {
            self.error_hint(
                codes::TYPE_MISMATCH,
                span,
                "expected f64, found an integer literal",
                "write it as a float, like `2.0`",
            );
            return self.error_expr(span);
        }
        let ty = match hint {
            Some(Ty::I32) => Ty::I32,
            _ => Ty::I64,
        };
        let value = if negative { -(v as i128) } else { v as i128 };
        let (min, max) = match ty {
            Ty::I32 => (i32::MIN as i128, i32::MAX as i128),
            _ => (i64::MIN as i128, i64::MAX as i128),
        };
        if value < min || value > max {
            let msg = format!("integer literal {value} does not fit in {}", self.name(&ty));
            self.error(codes::INT_RANGE, span, msg);
            return self.error_expr(span);
        }
        self.add(TExprKind::Int(value as i64), ty, span)
    }

    fn string(&mut self, pieces: &[StrPiece], span: Span) -> TExprId {
        if let [StrPiece::Text(t)] = pieces {
            return self.add(TExprKind::Str(t.clone()), Ty::Str, span);
        }
        let mut parts = Vec::new();
        for p in pieces {
            match p {
                StrPiece::Text(t) => parts.push(TInterp::Text(t.clone())),
                StrPiece::Expr(e) => {
                    let v = self.expr(*e, None);
                    self.require_printable(v, "interpolation");
                    parts.push(TInterp::Value(v));
                }
            }
        }
        self.add(TExprKind::Interp(parts), Ty::Str, span)
    }

    /// `print` and string interpolation accept numbers, bool and Str.
    pub(crate) fn require_printable(&mut self, v: TExprId, what: &str) {
        let ty = self.ty_of(v).clone();
        if matches!(ty, Ty::I32 | Ty::I64 | Ty::F64 | Ty::Bool | Ty::Str) || ty.is_bottom() {
            return;
        }
        let span = self.prog.expr(v).span;
        let msg = format!(
            "{what} works on i32, i64, f64, bool and Str, not {}",
            self.name(&ty)
        );
        let hint = match ty {
            Ty::Distinct(_) => "unwrap a distinct value with `.raw` first",
            _ => "print the fields you need, like `\"{p.x}\"`",
        };
        self.error_hint(codes::TYPE_MISMATCH, span, msg, hint);
    }

    fn name_expr(&mut self, name: &str, hint: Option<&Ty>, span: Span) -> TExprId {
        if name == "result" && self.f.in_ensures {
            let id = self.f.result.expect("result slot exists in ensures");
            let ty = self.f.locals[id.0 as usize].ty.clone();
            return self.add(TExprKind::Local(id), ty, span);
        }
        if let Some(id) = self.lookup(name) {
            let ty = self.f.locals[id.0 as usize].ty.clone();
            return self.add(TExprKind::Local(id), ty, span);
        }
        if name == "None" {
            return match hint {
                Some(t @ Ty::Option(_)) => self.add(TExprKind::Variant(0, vec![]), t.clone(), span),
                _ => {
                    self.error_hint(
                        codes::CANNOT_INFER,
                        span,
                        "cannot tell which Option type this `None` has",
                        "add a type annotation, like `let x: Option[i32] = None`",
                    );
                    self.error_expr(span)
                }
            };
        }
        let Some(key) = self.resolve_key(name, span) else {
            return self.error_expr(span);
        };
        let mut found = self.variants.get(&key).copied();
        if let Some((template, tag)) = self.generic_variants.get(&key).cloned() {
            // A variant of a generic sum type gets its type arguments from
            // the expected type.
            match hint {
                Some(Ty::Sum(id))
                    if self
                        .instance_of
                        .get(id)
                        .is_some_and(|(n, _)| *n == template) =>
                {
                    found = Some((*id, tag));
                }
                _ => {
                    let params = self.generic_types[&template].2.clone();
                    let open = params.iter().cloned().map(Ty::Param).collect();
                    let id = self.instantiate_type(&template, open, false);
                    let has_fields = matches!(self.prog.type_def(id),
                        TypeDef::Sum { variants, .. } if !variants[tag as usize].fields.is_empty());
                    if !has_fields {
                        let msg = format!("cannot tell which `{template}` type this `{name}` has");
                        let hint = format!(
                            "add a type annotation, like `let x: {template}[{}] = {name}`",
                            params.join(", ")
                        );
                        self.error_hint(codes::CANNOT_INFER, span, msg, hint);
                        return self.error_expr(span);
                    }
                    found = Some((id, tag));
                }
            }
        }
        if let Some((tid, tag)) = found {
            if let TypeDef::Sum { variants, .. } = self.prog.type_def(tid)
                && !variants[tag as usize].fields.is_empty()
            {
                let fields: Vec<String> = variants[tag as usize]
                    .fields
                    .iter()
                    .map(|f| format!("{}: ...", f.name))
                    .collect();
                let hint = format!("write `{name}({})`", fields.join(", "));
                self.error_hint(
                    codes::BAD_FIELDS,
                    span,
                    format!("variant `{name}` needs its fields"),
                    hint,
                );
                return self.error_expr(span);
            }
            return self.add(TExprKind::Variant(tag, vec![]), Ty::Sum(tid), span);
        }
        let (msg, hint) = if self.fn_sources.contains_key(&key) {
            (
                format!("`{name}` is a function, not a value"),
                format!("call it: `{name}(...)`"),
            )
        } else if self.type_names.contains_key(&key) || self.generic_types.contains_key(&key) {
            (
                format!("`{name}` is a type, not a value"),
                format!("create a value with `{name}(...)`"),
            )
        } else if name == "result" || name == "old" {
            (
                format!("`{name}` is only available in `ensures`"),
                "`result` and `old(x)` describe a function's return value in its `ensures` lines"
                    .into(),
            )
        } else {
            let hint = match name {
                "True" | "False" => format!("booleans are written `{}`", name.to_lowercase()),
                "null" | "nil" | "None" | "NULL" | "undefined" => {
                    "Veri has no null; a missing value is `None` of an `Option[T]`, so give the type: `let x: Option[i64] = None`".into()
                }
                "self" | "this" => {
                    "`self` is the first parameter of a method, declared in an `impl` block".into()
                }
                _ => "declare it with `let` or `var` first".into(),
            };
            (format!("unknown name `{name}`"), hint)
        };
        self.error_hint(codes::UNKNOWN_NAME, span, msg, hint);
        self.error_expr(span)
    }

    fn field(&mut self, base: ExprId, name: &veri_ast::Name, span: Span) -> TExprId {
        let b = self.expr(base, None);
        let bty = self.ty_of(b).clone();
        match (&bty, name.text.as_str()) {
            (Ty::Error, _) => self.error_expr(span),
            (Ty::Array(_) | Ty::Str, "len") => self.add(TExprKind::Len(b), Ty::I64, span),
            (Ty::Distinct(id), "raw") => {
                let TypeDef::Distinct { base, .. } = self.prog.type_def(*id) else {
                    unreachable!("distinct type id")
                };
                let base = base.clone();
                self.add(TExprKind::Unwrap(b), base, span)
            }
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

    fn index(&mut self, base: ExprId, index: ExprId, span: Span) -> TExprId {
        let b = self.expr(base, None);
        let i = self.expr(index, Some(&Ty::I64));
        let ity = self.ty_of(i).clone();
        if !ity.is_int() && !ity.is_bottom() {
            let ispan = self.ast.expr(index).span;
            let msg = format!("an index must be i32 or i64, found {}", self.name(&ity));
            self.error(codes::TYPE_MISMATCH, ispan, msg);
        }
        match self.ty_of(b).clone() {
            Ty::Array(elem) => self.add(TExprKind::Index(b, i), *elem, span),
            Ty::Error => self.error_expr(span),
            other => {
                let msg = format!("cannot index a value of type {}", self.name(&other));
                self.error(codes::BAD_OPERAND, self.ast.expr(base).span, msg);
                self.error_expr(span)
            }
        }
    }

    fn array(&mut self, items: &[ExprId], hint: Option<&Ty>, span: Span) -> TExprId {
        let mut elem = match hint {
            Some(Ty::Array(t)) => Some((**t).clone()),
            _ => None,
        };
        if items.is_empty() && elem.is_none() {
            self.error_hint(
                codes::CANNOT_INFER,
                span,
                "cannot tell the element type of `[]`",
                "add a type annotation, like `let xs: [i32] = []`",
            );
            return self.error_expr(span);
        }
        let mut out = Vec::new();
        for item in items {
            let mut v = self.expr(*item, elem.as_ref());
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

    fn quantified(
        &mut self,
        q: Quantifier,
        var: &veri_ast::Name,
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
