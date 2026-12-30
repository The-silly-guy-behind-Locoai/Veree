//! Type mismatches: the check that a value has the expected type, and
//! hints that name the one way to convert.

use crate::Checker;
use veree_ast::tast::*;

impl Checker<'_> {
    /// Check that `id` has type `want`, reporting a mismatch at its span.
    /// Bottom types (`!` and errors) fit anywhere.
    pub fn require(&mut self, id: TExprId, want: &Ty, context: &str) {
        let got = self.ty_of(id).clone();
        if got == *want || got.unknown() || want.unknown() {
            return;
        }
        let span = self.value_span(id);
        let msg = format!(
            "{context}: expected {}, found {}",
            self.name(want),
            self.name(&got)
        );
        let hint = self.literal_hint(id).or_else(|| {
            if self.is_lock(&got) && self.is_lock(want) {
                Some(LOCK_HINT.into())
            } else if let Some(name) = self.safe_name(&got) {
                Some(format!(
                    "text with a value of `{name}` in it, like `\"{{x}} ...\"`, is `{name}` already; `x.raw` gives its text, which is untrusted"
                ))
            } else if self.prog.refinement(want).is_some() {
                // A refinement type takes a value of its base type.
                conversion_hint(&got, &self.prog.base(want))
            } else {
                conversion_hint(&got, want)
            }
        });
        match hint {
            Some(h) => self.error_hint(veree_diagnostics::codes::TYPE_MISMATCH, span, msg, h),
            None => self.error(veree_diagnostics::codes::TYPE_MISMATCH, span, msg),
        }
    }

    /// If `id` reads a local that got type i64 only because it was
    /// initialized from a literal, suggest annotating it.
    pub fn literal_hint(&self, id: TExprId) -> Option<String> {
        let local = match &self.prog.expr(id).kind {
            TExprKind::Local(local) => *local,
            TExprKind::Block(items) => {
                return items.last().and_then(|last| self.literal_hint(*last));
            }
            _ => return None,
        };
        let (_, init) = self.f.literal_locals.iter().find(|(l, _)| *l == local)?;
        let name = &self.f.locals[local.0 as usize].name;
        Some(format!(
            "`{name}` is i64 because integer literals default to i64; give it a type, like `var {name}: i32 = {init}`"
        ))
    }
}

const LOCK_HINT: &str = "a lock's level is part of its type, and each lock has one: make the lock with the level written here, like `let guard: Lock[1] = Lock.new()`";

/// A hint for a mismatch between two types that have an explicit conversion.
fn conversion_hint(got: &Ty, want: &Ty) -> Option<String> {
    match (got, want) {
        (Ty::I32, Ty::I64) => Some("convert explicitly with `i64(x)`".into()),
        (Ty::I32, Ty::F64) => Some("convert explicitly with `f64(x)`".into()),
        (Ty::I64, Ty::I32) => {
            Some("narrow with `x.try_into[i32]()`, which returns an Option".into())
        }
        (Ty::Measure(b, _), Ty::Measure(c, _)) if b == c => {
            Some("the units differ: check the formula's units".into())
        }
        (Ty::Measure(..), _) => Some("take the unit away with `.raw`".into()),
        (_, Ty::Measure(..)) => Some("give a plain number a unit, like `f64[m](x)`".into()),
        (Ty::Untrusted(_), _) => Some(crate::untrusted::UNTRUSTED_HINT.into()),
        (_, Ty::Untrusted(_)) => Some("mark text as coming from outside with `Untrusted(s)`".into()),
        (Ty::Secret(_), Ty::Secret(_)) => None,
        (Ty::Secret(_), _) => Some(
            "a secret never turns back into a plain value, so it cannot decide a branch, a loop or an index; compare it with `a.ct_eq(b)`".into(),
        ),
        (_, Ty::Secret(_)) => Some("make a secret with `Secret(x)`".into()),
        (Ty::Distinct(_), _) => Some("unwrap a distinct value with `.raw`".into()),
        (_, Ty::Distinct(_)) => {
            Some("wrap the value with the distinct type's name, like `UserId(n)`".into())
        }
        _ => None,
    }
}
