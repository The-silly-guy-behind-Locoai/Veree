//! Syntax trees for Veri.
//!
//! - [`ast`]: the parsed AST, exactly as written.
//! - [`tast`]: the typed AST produced by the checker, with names resolved and
//!   a type on every node. The backends read only the typed AST.

pub mod ast;
mod dump;
mod dump_items;
mod dump_traits;
pub mod erase;
pub mod expr;
pub mod tast;
pub mod walk;

pub use ast::*;
pub use dump::{dump_ast, pattern_text, state_params, type_params};
pub use dump_traits::bounded;
pub use expr::*;
