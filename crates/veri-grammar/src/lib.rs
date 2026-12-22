//! `veri grammar`: Veri's grammar as GBNF, for inference engines that
//! constrain decoding so a model cannot write code that fails to parse.
//! See veri.rs for what the grammar covers.

mod earley;
mod exprs;
mod grammar;
mod schema;
mod veri;
mod views;

pub use schema::json_schema;
pub use veri::MAX_DEPTH;

/// The grammar of a canonical Veri file, as GBNF; its start rule is
/// `root`.
pub fn gbnf() -> String {
    format!(
        "# The grammar of Veri source in canonical layout (`veri fmt`), as GBNF.\n\
         # Statements may be nested {MAX_DEPTH} deep.\n{}",
        veri::veri().gbnf()
    )
}

/// Check `text` against the grammar: `Ok`, or the byte offset of the first
/// character it cannot get past.
pub fn check(text: &str) -> Result<(), usize> {
    earley::Recognizer::new(&veri::veri()).check(text)
}
