//! Arrays and strings beyond literals and indexing: slices, `push`, `pop`
//! and `Str.join`; and the `is` test on variants.

use crate::Checker;
use veri_ast::tast::*;
use veri_ast::{ExprId, ExprKind, Name};
use veri_diagnostics::{Span, codes};

impl Checker<'_> {
    /// `base[lo..hi]` on an array or a string.
    pub(crate) fn slice(
        &mut self,
        base: ExprId,
        lo: Option<ExprId>,
        hi: Option<ExprId>,
        span: Span,
    ) -> TExprId {
        let b = self.expr(base, None);
        let bound = |c: &mut Self, e: Option<ExprId>| {
            e.map(|e| {
                let v = c.expr(e, Some(&Ty::I64));
                c.require(v, &Ty::I64, "a slice bound");
                v
            })
        };
        let l = bound(self, lo);
        let h = bound(self, hi);
        let ty = self.ty_of(b).clone();
        match ty {
            Ty::Array(_) | Ty::Str => self.add(TExprKind::Slice(b, l, h), ty, span),
            // A piece of untrusted text is untrusted too.
            Ty::Untrusted(ref inner) if **inner == Ty::Str => {
                let p = self.plain_text(b);
                self.add(TExprKind::Slice(p, l, h), ty, span)
            }
            Ty::Error => self.error_expr(span),
            other => {
                let msg = format!("cannot slice a value of type {}", self.name(&other));
                self.error(codes::BAD_OPERAND, self.ast.expr(base).span, msg);
                self.error_expr(span)
            }
        }
    }

    /// `e is Variant`.
    pub(crate) fn is_variant(&mut self, inner: ExprId, name: &Name, span: Span) -> TExprId {
        let v = self.expr(inner, None);
        let ty = self.ty_of(v).clone();
        let names: Vec<String> = match &ty {
            Ty::Error => return self.error_expr(span),
            Ty::Option(_) => vec!["None".into(), "Some".into()],
            Ty::Result(..) => vec!["Ok".into(), "Err".into()],
            Ty::Sum(id) => match self.prog.type_def(*id) {
                TypeDef::Sum { variants, .. } => variants.iter().map(|v| v.name.clone()).collect(),
                _ => unreachable!("sum type id"),
            },
            other => {
                let msg = format!("`is` tests a variant, but this is {}", self.name(other));
                self.error_hint(
                    codes::BAD_OPERAND,
                    self.ast.expr(inner).span,
                    msg,
                    "`is` works on sum types, Option and Result",
                );
                return self.error_expr(span);
            }
        };
        match names.iter().position(|n| *n == name.text) {
            Some(tag) => self.add(TExprKind::Is(v, tag as u32), Ty::Bool, span),
            None => {
                let msg = format!("{} has no variant `{}`", self.name(&ty), name.text);
                let hint = format!("its variants are {}", names.join(", "));
                self.error_hint(codes::BAD_PATTERN, name.span, msg, hint);
                self.error_expr(span)
            }
        }
    }

    /// `Str.join(parts, sep)` and `Str.from_bytes(bytes)`, the functions
    /// called on the type's name.
    /// Returns `None` if `recv` is not the name `Str`.
    pub(crate) fn str_function(
        &mut self,
        recv: ExprId,
        name: &Name,
        args: &[ExprId],
        span: Span,
    ) -> Option<TExprId> {
        if !matches!(&self.ast.expr(recv).kind, ExprKind::Name(n) if n == "Str") {
            return None;
        }
        if name.text == "from_bytes" && args.len() == 1 {
            let want = Ty::Array(Box::new(Ty::I64));
            let bytes = self.expr(args[0], Some(&want));
            self.require(bytes, &want, "the bytes of `Str.from_bytes`");
            let ty = Ty::Option(Box::new(Ty::Untrusted(Box::new(Ty::Str))));
            return Some(self.add(TExprKind::Text(TextOp::FromBytes, bytes), ty, span));
        }
        if name.text != "join" || args.len() != 2 {
            self.error_hint(
                codes::BAD_CALL,
                span,
                format!("`Str` has no function `{}` with these arguments", name.text),
                "write `Str.join(parts, separator)` or `Str.from_bytes(bytes)`",
            );
            self.check_args(args.iter().copied());
            return Some(self.error_expr(span));
        }
        // Parts from outside give text from outside, as interpolation does.
        let strs = Ty::Array(Box::new(Ty::Str));
        let parts = self.expr(args[0], Some(&strs));
        let outside = Ty::Untrusted(Box::new(Ty::Str));
        let (want, result) = match self.ty_of(parts) {
            Ty::Array(e) if **e == outside => (Ty::Array(Box::new(outside.clone())), outside),
            _ => (strs, Ty::Str),
        };
        self.require(parts, &want, "the parts of `Str.join`");
        let sep = self.expr(args[1], Some(&Ty::Str));
        self.require(sep, &Ty::Str, "the separator of `Str.join`");
        Some(self.add(TExprKind::Join(parts, sep), result, span))
    }

    /// `xs.push(v)` and `xs.pop()`. The array must be a `var` place.
    pub(crate) fn array_method(
        &mut self,
        recv: ExprId,
        arr: TExprId,
        elem: &Ty,
        name: &Name,
        args: &[ExprId],
        span: Span,
    ) -> TExprId {
        match (name.text.as_str(), args) {
            ("push", [value]) => {
                self.check_whole(arr);
                self.check_mutable(recv, "push to");
                let v = self.expr(*value, Some(elem));
                let v = self.coerce(v, elem, "the pushed value");
                self.add(TExprKind::Push(arr, v), Ty::Unit, span)
            }
            ("pop", []) => {
                self.check_whole(arr);
                self.check_mutable(recv, "pop from");
                let ty = Ty::Option(Box::new(elem.clone()));
                self.add(TExprKind::Pop(arr), ty, span)
            }
            _ => {
                let msg = format!("arrays have no method `{}` with these arguments", name.text);
                let hint = if name.text == "join" {
                    "join text with `Str.join(parts, separator)`"
                } else {
                    "array methods are `xs.push(value)` and `xs.pop()`"
                };
                self.error_hint(codes::BAD_CALL, span, msg, hint);
                self.check_args(args.iter().copied());
                self.error_expr(span)
            }
        }
    }
}
