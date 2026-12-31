//! Expressions: literals, names and strings. Fields, indexing, arrays
//! and quantifiers are in `access`, operators in `ops`, calls in
//! `calls`, and `if`, `match` and `for` in `control`.

use crate::{Checker, Mode};
use veree_ast::tast::*;
use veree_ast::{ExprId, ExprKind, StrPiece, UnaryOp};
use veree_diagnostics::{Span, codes};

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
            ExprKind::MacroCall { name, .. } => {
                // veree-macro expands every call before checking, but not
                // those in the body of a `macro fn`.
                let msg = format!("the macro call `{}!` was not expanded", name.text);
                let hint =
                    "a `macro fn` runs before macro calls are expanded; call a function instead";
                self.error_hint(codes::BAD_MACRO, span, msg, hint);
                self.error_expr(span)
            }
            ExprKind::Quote(_) | ExprKind::Splice(_) => {
                // veree-macro turns each `quote:` into `Syntax` values.
                self.error(codes::BAD_MACRO, span, "this `quote:` was not expanded");
                self.error_expr(span)
            }
            ExprKind::Int(v) => self.int_literal(*v, false, hint.as_ref(), span),
            ExprKind::Float(v, _) => {
                let ty = match &hint {
                    Some(m @ Ty::Measure(base, _)) if **base == Ty::F64 => m.clone(),
                    _ => Ty::F64,
                };
                self.add(TExprKind::Float(*v), ty, span)
            }
            ExprKind::Measure { base, unit, arg } => self.measure_expr(base, unit, *arg, span),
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
            ExprKind::Borrow { inner, .. } => {
                self.error_hint(
                    codes::BAD_BORROW,
                    span,
                    "a borrow can only be an argument of a call",
                    "`&x` lends `x` to one call; elsewhere use `x`, or `x.clone()` for a copy",
                );
                self.expr(*inner, hint.as_ref())
            }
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
            ExprKind::Unsafe(body) => self.unsafe_expr(*body, mode, span),
            ExprKind::Lambda { params, ret, body } => self.lambda(params, *ret, *body, span),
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
        if hint.map(Ty::plain) == Some(&Ty::F64) {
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
            Some(m @ Ty::Measure(base, _)) if base.is_int() => m.clone(),
            // A literal next to a secret is a plain value: `s * 31`.
            Some(Ty::Secret(base)) if **base == Ty::I32 => Ty::I32,
            _ => Ty::I64,
        };
        let value = if negative { -(v as i128) } else { v as i128 };
        let (min, max) = match ty.plain() {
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
                    if self.safe_name(&self.ty_of(v).clone()).is_none() {
                        self.require_printable(v, "interpolation");
                    }
                    parts.push(TInterp::Value(v));
                    if let Ty::Measure(_, units) = self.ty_of(v) {
                        parts.push(TInterp::Text(format!(
                            " {}",
                            veree_ast::unit_text(units.clone())
                        )));
                    }
                }
            }
        }
        let ty = self.text_type(&mut parts);
        self.add(TExprKind::Interp(parts), ty, span)
    }

    /// `print` and string interpolation accept numbers, bool and Str.
    pub(crate) fn require_printable(&mut self, v: TExprId, what: &str) {
        let ty = self.ty_of(v).clone();
        if matches!(
            ty,
            Ty::I32 | Ty::I64 | Ty::F64 | Ty::Bool | Ty::Str | Ty::Measure(..) | Ty::Untrusted(_)
        ) || ty.is_bottom()
        {
            return;
        }
        let span = self.prog.expr(v).span;
        if self.holds(&ty, |t| matches!(t, Ty::Secret(_))) {
            let msg = format!("{what} would reveal a secret");
            let hint = "a secret is never printed; print a plain value computed without it, like the result of `a.ct_eq(b)`";
            self.error_hint(codes::SECRET_LEAK, span, msg, hint);
            return;
        }
        if self.holds_opaque(&ty) {
            self.opaque_use(span, &format!("cannot print {}", self.name(&ty)));
            return;
        }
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
        if name == "steps" && self.f.in_contract {
            return self.steps(span);
        }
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
        if let Some(&fid) = self.fn_names.get(&key) {
            return self.fn_value(fid, name, span);
        }
        let (msg, hint) = if self.fn_sources.contains_key(&key) {
            (
                format!("`{name}` is a generic function, so it cannot be a value"),
                format!(
                    "call it, or wrap a call in a function value: `fn(x: i64) -> i64: {name}(x)`"
                ),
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
                    "Veree has no null; a missing value is `None` of an `Option[T]`, so give the type: `let x: Option[i64] = None`".into()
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
}
