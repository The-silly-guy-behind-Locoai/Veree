//! `veree context` (crates/veree-context), which needs only a parsed
//! program, so it works on files that do not check yet; and `veree grammar
//! --check` (crates/veree-grammar), which needs only the text.

use crate::{Outcome, failure, load};
use veree_diagnostics::SourceFile;

/// `veree context <file> [symbol]`.
pub fn context(file: &SourceFile, symbol: Option<&str>) -> Outcome {
    let program = match load::load(file) {
        Ok(p) => p,
        Err((sources, diags)) => return Outcome::errors(&diags, &sources, false),
    };
    let files: Vec<veree_context::File> = (0..program.asts.len())
        .map(|i| veree_context::File {
            module: &program.names[i],
            ast: &program.asts[i],
            src: &program.sources.files[i].text,
            base: program.sources.files[i].base,
        })
        .collect();
    match veree_context::context(&files, symbol) {
        Ok(text) => Outcome::ok(text),
        Err(message) => failure(message),
    }
}

/// `veree grammar --check <file>`: whether the file matches the grammar
/// `veree grammar` prints, or where it stops matching.
pub fn grammar_check(file: &SourceFile) -> Outcome {
    match veree_grammar::check(&file.text) {
        Ok(()) => Outcome::ok(format!("{} matches the grammar\n", file.name)),
        Err(at) => {
            let loc = veree_diagnostics::Sources::one(file.clone()).location(at as u32);
            failure(format!("{loc}: the text leaves the grammar here"))
        }
    }
}

/// `veree names <file> LINE:COLUMN [--json]`: the local names in scope at
/// that place of the file (both counted from 1), with their types.
pub fn names(file: &SourceFile, place: Option<&str>, json: bool) -> Outcome {
    let Some((line, col)) = place.and_then(parse_place) else {
        return failure("names needs a place `LINE:COLUMN` after the file, both from 1".into());
    };
    let program = match load::load(file) {
        Ok(p) => p,
        Err((sources, diags)) => return Outcome::errors(&diags, &sources, false),
    };
    let main = &program.sources.files[0];
    let Some(at) = offset(&main.text, line, col) else {
        return failure(format!("{} has no line {line}", file.name));
    };
    match veree_check::names_at(&program.modules(), main.base + at, col) {
        Err(diags) => Outcome::errors(&diags, &program.sources, false),
        Ok(found) if json => Outcome::ok(names_json(found.as_ref())),
        Ok(None) => Outcome::ok(format!("{line}:{col} is not inside a function body\n")),
        Ok(Some(found)) => {
            let mut out = format!("in `{}` at {line}:{col}:\n", found.function);
            for n in &found.names {
                out.push_str(&format!("  {}: {} ({})\n", n.name, n.ty, n.kind));
            }
            Outcome::ok(out)
        }
    }
}

fn parse_place(text: &str) -> Option<(u32, u32)> {
    let (line, col) = text.split_once(':')?;
    let line: u32 = line.parse().ok()?;
    let col: u32 = col.parse().ok()?;
    (line > 0 && col > 0).then_some((line, col))
}

/// The byte offset of a line and column; a column past the end of the
/// line is its end.
fn offset(text: &str, line: u32, col: u32) -> Option<u32> {
    let mut start = 0;
    for _ in 1..line {
        start += text[start..].find('\n')? + 1;
    }
    let len = text[start..].find('\n').unwrap_or(text.len() - start);
    Some((start + len.min(col as usize - 1)) as u32)
}

fn names_json(found: Option<&veree_check::NamesAt>) -> String {
    let value = match found {
        None => serde_json::json!({ "function": null, "names": [] }),
        Some(f) => serde_json::json!({
            "function": f.function,
            "names": f.names.iter().map(|n| serde_json::json!({
                "name": n.name, "type": n.ty, "kind": n.kind,
            })).collect::<Vec<_>>(),
        }),
    };
    format!("{}\n", serde_json::to_string_pretty(&value).expect("json"))
}
