//! Proof erasure: the runtime checks `veree prove` showed can never fail
//! are left out of the C code (veree-ast src/erase.rs decides which).

use crate::FnGen;
pub use veree_ast::erase::erasable;
use veree_ast::tast::*;

impl FnGen<'_> {
    /// Whether check `c` stays in the C code.
    pub fn keeps(&self, c: Check) -> bool {
        !self.erased.contains(&c)
    }
}
