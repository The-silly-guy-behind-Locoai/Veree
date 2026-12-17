use crate::{Diagnostic, SourceFile};
use ariadne::{Config, IndexType, Label, Report, ReportKind, Source};
use serde::Serialize;

/// Render diagnostics as readable text, without color, one report per error.
pub fn render_text(diags: &[Diagnostic], file: &SourceFile) -> String {
    let mut out = Vec::new();
    let source = Source::from(file.text.as_str());
    let name = file.name.as_str();
    for d in diags {
        let config = Config::default()
            .with_color(false)
            .with_index_type(IndexType::Byte);
        let range = clamp(d.span.range(), file.text.len());
        let mut report = Report::build(ReportKind::Error, (name, range.clone()))
            .with_config(config)
            .with_code(d.code.id)
            .with_message(&d.message)
            .with_label(Label::new((name, range)).with_message(d.code.kind));
        if let Some(hint) = &d.hint {
            report = report.with_help(hint);
        }
        report
            .finish()
            .write((name, &source), &mut out)
            .expect("writing to a Vec cannot fail");
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn clamp(range: std::ops::Range<usize>, len: usize) -> std::ops::Range<usize> {
    let start = range.start.min(len);
    let end = range.end.clamp(start, len);
    start..end
}

#[derive(Serialize)]
struct JsonDiagnostic<'a> {
    code: &'a str,
    kind: &'a str,
    message: &'a str,
    at: String,
    span: JsonSpan,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<&'a str>,
}

#[derive(Serialize)]
struct JsonSpan {
    start: u32,
    end: u32,
    line: usize,
    column: usize,
}

/// Render diagnostics as a JSON array, one object per error.
pub fn render_json(diags: &[Diagnostic], file: &SourceFile) -> String {
    let items: Vec<JsonDiagnostic> = diags
        .iter()
        .map(|d| {
            let (line, column) = file.line_col(d.span.start);
            JsonDiagnostic {
                code: d.code.id,
                kind: d.code.kind,
                message: &d.message,
                at: file.location(d.span.start),
                span: JsonSpan {
                    start: d.span.start,
                    end: d.span.end,
                    line,
                    column,
                },
                hint: d.hint.as_deref(),
            }
        })
        .collect();
    serde_json::to_string_pretty(&items).expect("diagnostics always serialize")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Span, codes};

    #[test]
    fn json_has_code_and_location() {
        let file = SourceFile::new("t.vr", "fn main():\n\tx\n");
        let d = Diagnostic::new(codes::TAB, Span::new(11, 12), "tab").with_hint("use spaces");
        let json = render_json(&[d], &file);
        assert!(json.contains("\"code\": \"V0001\""));
        assert!(json.contains("\"at\": \"t.vr:2:1\""));
        assert!(json.contains("\"hint\": \"use spaces\""));
    }

    #[test]
    fn text_mentions_code_and_hint() {
        let file = SourceFile::new("t.vr", "fn main():\n\tx\n");
        let d = Diagnostic::new(codes::TAB, Span::new(11, 12), "tab").with_hint("use spaces");
        let text = render_text(&[d], &file);
        assert!(text.contains("V0001"));
        assert!(text.contains("use spaces"));
    }
}
