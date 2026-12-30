//! `veree grammar`: Veree's grammar as GBNF, for inference engines that
//! constrain decoding so a model cannot write code that fails to parse.
//! See veree.rs for what the grammar covers.

mod earley;
mod exprs;
mod grammar;
mod schema;
mod veree;
mod views;

pub use schema::json_schema;
pub use veree::MAX_DEPTH;

/// The grammar of a canonical Veree file, as GBNF; its start rule is
/// `root`.
pub fn gbnf() -> String {
    format!(
        "# The grammar of Veree source in canonical layout (`veree fmt`), as GBNF.\n\
         # Statements may be nested {MAX_DEPTH} deep.\n{}",
        veree::veree().gbnf()
    )
}

/// Check `text` against the grammar: `Ok`, or the byte offset of the first
/// character it cannot get past.
pub fn check(text: &str) -> Result<(), usize> {
    earley::Recognizer::new(&veree::veree()).check(text)
}
