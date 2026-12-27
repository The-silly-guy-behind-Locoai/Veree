//! Secret values. A `Secret[T]` holds an integer, a Str or an array of
//! integers that must not leak through timing or output. It is its own
//! type, so it never fits where a bool, an index, a loop bound or a
//! printable value is expected. What a secret allows:
//!
//! - `Secret(x)` makes one;
//! - `+`, `-` and `*` with another secret or a plain value give a secret
//!   (`/` and `%` take time that depends on their operands);
//! - `s[i]` with a plain index, and `for x in s`, give secret elements;
//!   `s.len` is plain, because lengths are public;
//! - `a.ct_eq(b)` compares in constant time and gives a plain bool, the
//!   one fact the program means to learn.
//!
//! Secrets are checked here and erased to `T` before the backends run.

use crate::Checker;
use veri_ast::tast::*;
use veri_ast::{Arg, ExprId};
use veri_diagnostics::{Span, codes};

/// What a secret may hold.
fn secret_inner(ty: &Ty) -> bool {
    match ty {
        Ty::I32 | Ty::I64 | Ty::Str => true,
        Ty::Array(e) => e.is_int(),
        _ => false,
    }
}

impl Checker<'_> {
    /// `Secret[T]` in a type.
    pub(crate) fn secret_type(&mut self, inner: Ty, span: Span) -> Ty {
        if inner.is_bottom() {
            return Ty::Error;
        }
        if !secret_inner(&inner) {
            let msg = format!(
                "a Secret holds an integer, a Str or an array of integers, not {}",
                self.name(&inner)
            );
            let hint = match inner {
                Ty::Bool => {
                    "a secret bool could only decide a branch; keep the secret as an integer"
                }
                Ty::Secret(_) => "a value is secret once; remove the inner `Secret`",
                _ => "make each secret field of a struct a `Secret` of its own",
            };
            self.error_hint(codes::SECRET_LEAK, span, msg, hint);
            return Ty::Error;
        }
        Ty::Secret(Box::new(inner))
    }

    /// `Secret(x)`.
    pub(crate) fn secret_new(&mut self, args: &[Arg], hint: Option<&Ty>, span: Span) -> TExprId {
        let Some([a]) = self.positional::<1>(args, "Secret", span) else {
            return self.error_expr(span);
        };
        let inner_hint = match hint {
            Some(Ty::Secret(t)) => Some((**t).clone()),
            _ => None,
        };
        let v = self.expr(a, inner_hint.as_ref());
        let ty = self.ty_of(v).clone();
        if matches!(ty, Ty::Secret(_)) {
            let hint = "it is secret already; remove `Secret(...)`";
            self.error_hint(
                codes::SECRET_LEAK,
                span,
                "this value is secret already",
                hint,
            );
            return self.error_expr(span);
        }
        let ty = self.secret_type(ty, self.ast.expr(a).span);
        if ty.is_bottom() {
            return self.error_expr(span);
        }
        self.add(TExprKind::Wrap(v), ty, span)
    }

    /// The type of `l op r` (`+`, `-`, `*`) when either side is secret.
    pub(crate) fn secret_arith(&mut self, sym: &str, lv: TExprId, rv: TExprId, span: Span) -> Ty {
        let (lty, rty) = (self.ty_of(lv).clone(), self.ty_of(rv).clone());
        if lty.is_bottom() || rty.is_bottom() {
            return Ty::Error;
        }
        let base = |t: &Ty| match t {
            Ty::Secret(b) => (**b).clone(),
            t => t.clone(),
        };
        let (lb, rb) = (base(&lty), base(&rty));
        if matches!(sym, "/" | "%") {
            let msg = format!("`{sym}` on a secret takes time that depends on its value");
            let hint = "secrets allow `+`, `-` and `*`, which take the same time for any value";
            self.error_hint(codes::SECRET_LEAK, span, msg, hint);
            return Ty::Error;
        }
        if lb != rb || !lb.is_int() {
            let msg = format!(
                "`{sym}` needs two integers of the same type, found {} and {}",
                self.name(&lty),
                self.name(&rty)
            );
            self.error(codes::BAD_OPERAND, span, msg);
            return Ty::Error;
        }
        Ty::Secret(Box::new(lb))
    }

    /// `s += v`, `s -= v` or `s *= v` on a secret `s` (typed `t`).
    pub(crate) fn secret_assign(
        &mut self,
        t: TExprId,
        op: ArithOp,
        value: ExprId,
        span: Span,
    ) -> TExprId {
        let tty = self.ty_of(t).clone();
        let v = self.expr(value, Some(&tty));
        let sym = match op {
            ArithOp::Add => "+=",
            ArithOp::Sub => "-=",
            _ => "*=",
        };
        self.secret_arith(sym, t, v, span);
        self.add(TExprKind::Assign(t, Some(op), v), Ty::Unit, span)
    }

    /// The operands of a comparison, which may hold secrets. Outside a
    /// contract a secret is reported, and this returns false. A contract
    /// may compare secrets: it holds on every run that does not trap, so
    /// its check always goes the same way and reveals nothing. There a
    /// secret operand is unwrapped to its plain value.
    pub(crate) fn secret_operands(&mut self, sym: &str, ids: &mut [TExprId]) -> bool {
        // Comparing untrusted text is safe: compare it as plain text.
        for id in ids.iter_mut() {
            *id = self.plain_text(*id);
        }
        let secret = |t: &Ty| matches!(t, Ty::Secret(_));
        let tys: Vec<Ty> = ids.iter().map(|i| self.ty_of(*i).clone()).collect();
        if !tys.iter().any(|t| self.holds(t, secret)) {
            return true;
        }
        if self.f.in_contract {
            for id in ids.iter_mut() {
                if let Ty::Secret(base) = self.ty_of(*id).clone() {
                    let span = self.prog.expr(*id).span;
                    *id = self.add(TExprKind::Unwrap(*id), *base, span);
                }
            }
            return true;
        }
        let span = self
            .prog
            .expr(ids[0])
            .span
            .to(self.prog.expr(ids[ids.len() - 1]).span);
        let msg = format!("`{sym}` on a secret gives a bool that leaks it, and may stop early");
        let hint = if matches!(sym, "==" | "!=") && tys.iter().any(secret) {
            "compare secrets with `a.ct_eq(b)`, which takes the same time whatever the values"
        } else if matches!(sym, "==" | "!=") {
            "this type holds a secret; compare the secret fields with `a.ct_eq(b)`"
        } else {
            "a secret cannot be ordered outside a contract; only `a.ct_eq(b)` compares secrets"
        };
        self.error_hint(codes::SECRET_LEAK, span, msg, hint);
        false
    }

    /// `a.ct_eq(b)`.
    pub(crate) fn ct_eq_call(&mut self, r: TExprId, args: &[ExprId], span: Span) -> TExprId {
        let rty = self.ty_of(r).clone();
        let Ty::Secret(inner) = &rty else {
            if !rty.is_bottom() {
                let msg = format!("`ct_eq` compares secrets, not {}", self.name(&rty));
                self.error_hint(codes::BAD_CALL, span, msg, "compare plain values with `==`");
            }
            for a in args {
                self.expr(*a, None);
            }
            return self.error_expr(span);
        };
        let [b] = args else {
            let msg = format!("`ct_eq` takes 1 argument, found {}", args.len());
            self.error(codes::BAD_CALL, span, msg);
            return self.error_expr(span);
        };
        // What someone typed is compared as the text it is.
        let bv = self.expr(*b, Some(inner));
        let bv = if **inner == Ty::Str {
            self.plain_text(bv)
        } else {
            bv
        };
        let bty = self.ty_of(bv).clone();
        let fits = bty == rty || bty == **inner || bty.is_bottom();
        if !fits {
            let msg = format!(
                "`ct_eq` compares a {} with a {} or a plain {}, not {}",
                self.name(&rty),
                self.name(&rty),
                self.name(inner),
                self.name(&bty)
            );
            self.error(codes::TYPE_MISMATCH, self.prog.expr(bv).span, msg);
        }
        self.add(TExprKind::CtEq(r, bv), Ty::Bool, span)
    }
}
