//! Syntax trees for Veree.
//!
//! - [`ast`]: the parsed AST, exactly as written.
//! - [`tast`]: the typed AST produced by the checker, with names resolved and
//!   a type on every node. The backends read only the typed AST.

pub mod aliases;
pub mod ast;
mod dump;
mod dump_items;
mod dump_traits;
mod dump_views;
pub mod erase;
pub mod expr;
pub mod json;
pub mod parts;
pub mod reach;
pub mod syntax;
pub mod tast;
mod types;
mod unparse;
pub mod view;
pub mod walk;

pub use ast::*;
pub use dump::{
    dump_ast, dump_ast_spans, dump_block, dump_expr, pattern_text, state_params, type_params,
};
pub use dump_traits::bounded;
pub use expr::*;
pub use unparse::{UnparseError, unparse};
pub use view::*;
