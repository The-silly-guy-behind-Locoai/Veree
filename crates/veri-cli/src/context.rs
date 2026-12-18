//! `veri context` (crates/veri-context), which needs only a parsed
//! program, so it works on files that do not check yet; and `veri grammar
//! --check` (crates/veri-grammar), which needs only the text.

use crate::{Outcome, failure, load};
use veri_diagnostics::SourceFile;

/// `veri context <file> [symbol]`.
pub fn context(file: &SourceFile, symbol: Option<&str>) -> Outcome {
    let program = match load::load(file) {
        Ok(p) => p,
        Err((sources, diags)) => return Outcome::errors(&diags, &sources, false),
    };
    let files: Vec<veri_context::File> = (0..program.asts.len())
        .map(|i| veri_context::File {
            module: &program.names[i],
            ast: &program.asts[i],
            src: &program.sources.files[i].text,
            base: program.sources.files[i].base,
        })
        .collect();
    match veri_context::context(&files, symbol) {
        Ok(text) => Outcome::ok(text),
        Err(message) => failure(message),
    }
}

/// `veri grammar --check <file>`: whether the file matches the grammar
/// `veri grammar` prints, or where it stops matching.
pub fn grammar_check(file: &SourceFile) -> Outcome {
    match veri_grammar::check(&file.text) {
        Ok(()) => Outcome::ok(format!("{} matches the grammar\n", file.name)),
        Err(at) => {
            let loc = veri_diagnostics::Sources::one(file.clone()).location(at as u32);
            failure(format!("{loc}: the text leaves the grammar here"))
        }
    }
}
