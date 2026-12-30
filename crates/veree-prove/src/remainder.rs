//! `%` for the solver. Z3 does not find by itself what makes Euclid's
//! algorithm right: what divides `b` and `a % b` divides `a`. The fact is
//! stated wherever the remainder of a remainder is read; Lean checks its
//! proof (`veree_mod_step` in veree-export's prelude.lean).

use crate::exec::{Exec, Scope};

/// Terms longer than this are left without the fact.
const LONGEST: usize = 2000;

/// The truncating quotient of `x` by `y`, as in C and Rust.
pub(crate) fn quotient(x: &str, y: &str) -> String {
    format!("(ite (= (< {x} 0) (< {y} 0)) (div (abs {x}) (abs {y})) (- (div (abs {x}) (abs {y}))))")
}

/// The remainder that goes with [`quotient`].
fn remainder(x: &str, y: &str) -> String {
    format!("(- {x} (* {y} {}))", quotient(x, y))
}

impl Exec<'_> {
    /// The term `x % d`. If `x` is `a % b`, the solver is told that `d`
    /// divides `a` when it divides `b` and `x`, once for each such term.
    /// Not under a binder, whose variable the fact could not name.
    pub(crate) fn remainder_term(&mut self, x: &str, d: &str) -> String {
        let r = remainder(x, d);
        let free = !self.scopes.iter().any(|s| matches!(s, Scope::Bind { .. }));
        if !free || r.len() > LONGEST || self.rems.contains_key(&r) {
            return r;
        }
        if let Some((a, b)) = self.rems.get(x) {
            let (whole, by) = (remainder(a, d), remainder(b, d));
            self.smt.tell(&format!(
                "(assert (=> (and (not (= {b} 0)) (not (= {d} 0)) (= {by} 0) (= {r} 0)) (= {whole} 0)))"
            ));
        }
        self.rems.insert(r.clone(), (x.to_string(), d.to_string()));
        r
    }
}
