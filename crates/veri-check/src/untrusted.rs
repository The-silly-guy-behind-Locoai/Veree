//! Text from outside the program. `read_line()` gives an
//! `Option[Untrusted[Str]]`, and an `Untrusted[Str]` never fits where a
//! `Str` is expected. It may be printed, compared, measured (`.len`) and
//! interpolated (which gives untrusted text again). The only ways to use
//! it as something else are the escaping and validating functions:
//!
//! - `Html.escape(x)`, `Sql.quote(x)`, `ShellArg.quote(x)` give the safe
//!   string types, which a program's sinks take instead of `Str`;
//! - `SafePath.check(x)` gives `Option[SafePath]`;
//! - `x.to_i64()` gives `Option[i64]`.
//!
//! The safe types are distinct types over `Str`, made on first use. `Html`,
//! `Sql` and `ShellArg` may also be made from a trusted `Str` (text the
//! program wrote); a `SafePath` only by `SafePath.check`. Like `Secret`,
//! `Untrusted` is erased before the backends.

use crate::Checker;
use veri_ast::tast::*;
use veri_ast::{Arg, ExprId, ExprKind, Name};
use veri_diagnostics::{Span, codes};

/// The safe string types.
pub(crate) const SAFE_TYPES: [&str; 4] = ["Html", "Sql", "ShellArg", "SafePath"];

/// What to write instead of using untrusted text as plain text.
pub(crate) const UNTRUSTED_HINT: &str = "text from outside cannot be used as plain text; escape it for where it goes (`Html.escape(x)`, `Sql.quote(x)`, `ShellArg.quote(x)`), check it (`SafePath.check(x)`), or read a number (`x.to_i64()`)";

impl Checker<'_> {
    /// The safe string type `name`, made the first time it is used.
    pub(crate) fn safe_type(&mut self, name: &str) -> TypeId {
        if let Some(&id) = self.type_names.get(name) {
            return id;
        }
        let id = TypeId(self.prog.types.len() as u32);
        self.prog.types.push(TypeDef::Distinct {
            name: name.to_string(),
            base: Ty::Str,
            refine: None,
        });
        self.type_names.insert(name.to_string(), id);
        id
    }

    /// `Untrusted[T]` in a type.
    pub(crate) fn untrusted_type(&mut self, inner: Ty, span: Span) -> Ty {
        if inner.is_bottom() {
            return Ty::Error;
        }
        if inner != Ty::Str {
            let msg = format!("`Untrusted` holds a Str, not {}", self.name(&inner));
            let hint = "text from outside is a Str; read a number from it with `x.to_i64()`";
            self.error_hint(codes::TYPE_MISMATCH, span, msg, hint);
            return Ty::Error;
        }
        Ty::Untrusted(Box::new(inner))
    }

    /// `read_line()`.
    pub(crate) fn read_line(&mut self, args: &[Arg], span: Span) -> TExprId {
        if !args.is_empty() {
            let msg = format!("`read_line` takes no arguments, found {}", args.len());
            self.error(codes::BAD_CALL, span, msg);
            return self.error_expr(span);
        }
        let ty = Ty::Option(Box::new(Ty::Untrusted(Box::new(Ty::Str))));
        self.add(TExprKind::ReadLine, ty, span)
    }

    /// `Untrusted(s)`: marks text as coming from outside (for tests).
    pub(crate) fn untrusted_new(&mut self, args: &[Arg], span: Span) -> TExprId {
        let Some([a]) = self.positional::<1>(args, "Untrusted", span) else {
            return self.error_expr(span);
        };
        let v = self.expr(a, Some(&Ty::Str));
        self.require(v, &Ty::Str, "the text of `Untrusted(...)`");
        let ty = Ty::Untrusted(Box::new(Ty::Str));
        self.add(TExprKind::Wrap(v), ty, span)
    }

    /// `Html(s)`, `Sql(s)` or `ShellArg(s)` from trusted text.
    pub(crate) fn safe_new(&mut self, name: &str, args: &[Arg], span: Span) -> TExprId {
        if name == "SafePath" {
            let msg = "a SafePath is made only by `SafePath.check(s)`";
            let hint =
                "write `SafePath.check(s)`, which gives `None` for a path that leaves its folder";
            self.error_hint(codes::BAD_CALL, span, msg, hint);
            for a in args {
                self.expr(a.value, None);
            }
            return self.error_expr(span);
        }
        let id = self.safe_type(name);
        self.construct(id, args, span)
    }

    /// `Html.escape(x)`, `Sql.quote(x)`, `ShellArg.quote(x)` and
    /// `SafePath.check(x)`; `None` if `recv` is not a safe type's name.
    pub(crate) fn safe_call(
        &mut self,
        recv: ExprId,
        name: &Name,
        args: &[ExprId],
        span: Span,
    ) -> Option<TExprId> {
        let ExprKind::Name(t) = &self.ast.expr(recv).kind else {
            return None;
        };
        if !SAFE_TYPES.contains(&t.as_str()) || self.lookup(t).is_some() {
            return None;
        }
        let t = t.clone();
        let op = match (t.as_str(), name.text.as_str()) {
            ("Html", "escape") => TextOp::EscapeHtml,
            ("Sql", "quote") => TextOp::QuoteSql,
            ("ShellArg", "quote") => TextOp::QuoteShell,
            ("SafePath", "check") => TextOp::CheckPath,
            _ => {
                let right = match t.as_str() {
                    "Html" => "escape",
                    "SafePath" => "check",
                    _ => "quote",
                };
                let msg = format!("`{t}` has no function `{}`", name.text);
                self.error_hint(
                    codes::BAD_CALL,
                    name.span,
                    msg,
                    format!("write `{t}.{right}(x)`"),
                );
                return Some(self.error_expr(span));
            }
        };
        let Some(arg) = self.text_arg(op, args, span) else {
            return Some(self.error_expr(span));
        };
        let safe = Ty::Distinct(self.safe_type(&t));
        let ty = if op == TextOp::CheckPath {
            Ty::Option(Box::new(safe))
        } else {
            safe
        };
        Some(self.add(TExprKind::Text(op, arg), ty, span))
    }

    /// `x.to_i64()` on a Str or untrusted text.
    pub(crate) fn parse_int_call(&mut self, r: TExprId, args: &[ExprId], span: Span) -> TExprId {
        let rty = self.ty_of(r).clone();
        if !args.is_empty() || !matches!(rty, Ty::Str | Ty::Untrusted(_)) {
            if !rty.is_bottom() {
                let msg = format!(
                    "`to_i64()` reads a number from a Str, not {}",
                    self.name(&rty)
                );
                self.error(codes::BAD_CALL, span, msg);
            }
            return self.error_expr(span);
        }
        let v = self.plain_text(r);
        let ty = Ty::Option(Box::new(Ty::I64));
        self.add(TExprKind::Text(TextOp::ParseInt, v), ty, span)
    }

    /// The one argument of a text function: a Str or untrusted text.
    fn text_arg(&mut self, op: TextOp, args: &[ExprId], span: Span) -> Option<TExprId> {
        let [a] = args else {
            let msg = format!("`{}` takes 1 argument, found {}", op.as_str(), args.len());
            self.error(codes::BAD_CALL, span, msg);
            return None;
        };
        let v = self.expr(*a, Some(&Ty::Str));
        let ty = self.ty_of(v).clone();
        if !matches!(ty, Ty::Str | Ty::Untrusted(_)) && !ty.is_bottom() {
            let msg = format!("`{}` takes a Str, found {}", op.as_str(), self.name(&ty));
            self.error(codes::TYPE_MISMATCH, self.ast.expr(*a).span, msg);
            return None;
        }
        Some(self.plain_text(v))
    }

    /// Untrusted text read as a plain Str, where that is safe.
    pub(crate) fn plain_text(&mut self, v: TExprId) -> TExprId {
        match self.ty_of(v).clone() {
            Ty::Untrusted(inner) => {
                let span = self.prog.expr(v).span;
                self.add(TExprKind::Unwrap(v), *inner, span)
            }
            _ => v,
        }
    }
}
