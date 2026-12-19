//! The canonical formatter. `veri fmt` has no options: for any program there
//! is exactly one accepted layout.
//!
//! Besides layout, the formatter rewrites spellings that mean the same thing
//! into the one canonical form:
//! - `x = x + e` becomes `x += e` (also `-` and `*`).
//! - `return e` in the function's final position becomes `e`.
//! - `-> ()` on a function is removed.
//! - Redundant parentheses are removed.

mod expr;
mod printer;
mod rewrite;
mod wrap;

use veri_ast::Ast;
use veri_diagnostics::Diagnostic;

/// Lines longer than this are not joined onto a block's header line.
pub const MAX_WIDTH: usize = 80;

/// Format a parsed file.
pub fn format_ast(ast: &Ast) -> String {
    printer::Printer::new(ast).file()
}

/// One expression of a parsed file, as `veri fmt` prints it.
pub fn expr_text(ast: &Ast, id: veri_ast::ExprId) -> String {
    printer::Printer::new(ast).expr(id)
}

/// Parse and format source text.
pub fn format_source(src: &str) -> Result<String, Vec<Diagnostic>> {
    let ast = veri_parser::parse(src)?;
    Ok(format_ast(&ast))
}

#[cfg(test)]
mod tests;
