//! Changes to a manifest's text that keep the rest of the file as it was:
//! `veree approve`, `add`, `remove` and `update`.

use crate::manifest::{self, Manifest};

fn read(text: &str) -> Result<Manifest, String> {
    manifest::parse(text).map_err(|(_, msg)| format!("veree.toml: {msg}"))
}

/// The manifest text with `effect` allowed for dependency `dep`: `veree
/// approve`.
pub fn approve(text: &str, dep: &str, effect: &str) -> Result<String, String> {
    let manifest = manifest::parse(text).map_err(|(_, msg)| format!("veree.toml: {msg}"))?;
    let Some(d) = manifest.deps.iter().find(|d| d.name == dep) else {
        return Err(format!("veree.toml has no dependency `{dep}`"));
    };
    if d.effects.iter().any(|e| e == effect) {
        return Err(format!("`{dep}` may already use `{effect}`"));
    }
    let mut effects = d.effects.clone();
    effects.push(effect.to_string());
    effects.sort();
    let list: Vec<String> = effects.iter().map(|e| format!("\"{e}\"")).collect();
    let list = format!("effects = [{}]", list.join(", "));
    let mut out = text.to_string();
    match &d.effects_span {
        Some(at) => out.replace_range(at.clone(), &list),
        None => {
            let line = &text[d.span.clone()];
            let close = d.span.start + line.rfind('}').expect("a dependency is a table");
            let before = text[..close].trim_end().len();
            out.replace_range(before..close, &format!(", {list} "));
        }
    }
    Ok(out)
}

/// The manifest text with dependency line `line` added at the end of
/// `[deps]`, which is made if it is not there.
pub fn add(text: &str, line: &str) -> String {
    let mut insert = None;
    let mut in_deps = false;
    let mut offset = 0;
    for raw in text.split_inclusive('\n') {
        offset += raw.len();
        let code = raw.split('#').next().unwrap_or("").trim_end();
        if code.starts_with('[') {
            in_deps = code == "[deps]";
        }
        if in_deps && !raw.trim().is_empty() {
            insert = Some(offset);
        }
    }
    let mut out = text.to_string();
    let end = if text.is_empty() || text.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    match insert {
        Some(at) if at < text.len() || end.is_empty() => out.insert_str(at, &format!("{line}\n")),
        Some(_) => out.push_str(&format!("\n{line}\n")),
        None => out.push_str(&format!("{end}\n[deps]\n{line}\n")),
    }
    out
}

/// The manifest text without the line of dependency `dep`.
pub fn remove(text: &str, dep: &str) -> Result<String, String> {
    let manifest = read(text)?;
    let Some(d) = manifest.deps.iter().find(|d| d.name == dep) else {
        return Err(format!("veree.toml has no dependency `{dep}`"));
    };
    let end = text[d.span.start..]
        .find('\n')
        .map_or(text.len(), |n| d.span.start + n + 1);
    let mut out = text.to_string();
    out.replace_range(d.span.start..end, "");
    Ok(out)
}

/// The manifest text with dependency `dep` asking for tag `tag`.
pub fn set_tag(text: &str, dep: &str, tag: &str) -> Result<String, String> {
    let manifest = read(text)?;
    let Some(d) = manifest.deps.iter().find(|d| d.name == dep) else {
        return Err(format!("veree.toml has no dependency `{dep}`"));
    };
    let field = format!("tag = \"{tag}\"");
    let mut out = text.to_string();
    match &d.ask_span {
        Some(at) => out.replace_range(at.clone(), &field),
        None => {
            let line = &text[d.span.clone()];
            let close = d.span.start + line.rfind('}').expect("a dependency is a table");
            let before = text[..close].trim_end().len();
            out.replace_range(before..close, &format!(", {field} "));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "[package]\nname = \"app\"\nversion = \"1.0.0\"\n\n[deps]\nlog = { path = \"../log\" }  # logging\nnet = { path = \"../net\", effects = [\"io\"] }\n";

    #[test]
    fn approve_adds_an_effect() {
        let once = approve(TEXT, "log", "io").expect("approved");
        assert!(once.contains("log = { path = \"../log\", effects = [\"io\"] }  # logging\n"));
        let twice = approve(&once, "log", "diverge").expect("approved");
        assert!(twice.contains("effects = [\"diverge\", \"io\"] }"));
        assert!(approve(&twice, "log", "io").is_err());
        assert!(approve(TEXT, "nope", "io").is_err());
    }

    #[test]
    fn keeps_the_rest_of_the_file() {
        let line = "web = { git = \"https://h/web\" }";
        let more = add(TEXT, line);
        assert_eq!(more, format!("{TEXT}{line}\n"));
        assert_eq!(remove(&more, "web").expect("removed"), TEXT);
        let none = "[package]\nname = \"a\"";
        assert_eq!(add(none, line), format!("{none}\n\n[deps]\n{line}\n"));
        let tagged = set_tag(&more, "web", "v2.0.0").expect("tagged");
        assert!(tagged.contains("web = { git = \"https://h/web\", tag = \"v2.0.0\" }"));
    }
}
