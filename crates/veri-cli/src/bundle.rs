//! A program's files as the stages written in Veri read them (see
//! selfhost/checker.vr), for crates/veri-cli/tests/selfhost.rs.

use crate::load;
use veri_diagnostics::SourceFile;

/// The files of the program `file` starts, as one text: a line `FILES
/// n`, then for each file a line `PATH BASE LINES NAME ALIAS:INDEX...`
/// (PATH is the module path, `-` for the file given) and its lines. With
/// it, what veri-check reports first, as the checker in Veri prints it:
/// `ok`, or the code and the span within its file, and ` in NAME` for a
/// file other than the first. `None` if the program does not load or a
/// file does not end with a line break.
pub fn program_bundle(file: &SourceFile) -> Option<(String, String)> {
    let program = load::load(file).ok()?;
    // The manifests of packages come after the modules.
    let files = &program.sources.files[..program.asts.len()];
    let mut text = format!("FILES {}\n", files.len());
    for (i, f) in files.iter().enumerate() {
        if !f.text.ends_with('\n') {
            return None;
        }
        let path = match program.names[i].as_str() {
            "" => "-",
            name => name,
        };
        let lines = f.text.matches('\n').count();
        let uses: String = program.uses[i]
            .iter()
            .map(|(alias, m)| format!(" {alias}:{m}"))
            .collect();
        text.push_str(&format!("{path} {} {lines} {}{uses}\n", f.base, f.name));
        text.push_str(&f.text);
    }
    let expected = match veri_check::check_modules(&program.modules()) {
        Ok(_) => "ok".to_string(),
        Err(diags) => {
            let d = diags.first()?;
            let (i, f) = files
                .iter()
                .enumerate()
                .rfind(|(_, f)| f.base <= d.span.start)?;
            let (start, end) = (d.span.start - f.base, d.span.end - f.base);
            let place = if i == 0 {
                String::new()
            } else {
                format!(" in {}", f.name)
            };
            format!("{} {start}..{end}{place}", d.code.id)
        }
    };
    Some((text, expected + "\n"))
}
