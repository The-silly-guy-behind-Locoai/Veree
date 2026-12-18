//! Proof erasure: the runtime checks `veri prove` showed can never fail
//! are left out of the C code (veri-ast src/erase.rs decides which).

use crate::FnGen;
pub use veri_ast::erase::erasable;
use veri_ast::tast::*;

impl FnGen<'_> {
    /// Whether check `c` stays in the C code.
    pub fn keeps(&self, c: Check) -> bool {
        !self.erased.contains(&c)
    }
}
