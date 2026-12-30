//! The page's elements, as the stand-in DOM of driver.mjs holds them,
//! and how it prints them.

use crate::value::Value;
use veree_ast::tast::FnId;

pub(super) enum Child {
    Text(String),
    El(Box<El>),
}

pub(super) struct El {
    pub(super) tag: &'static str,
    pub(super) attrs: Vec<(&'static str, String)>,
    pub(super) text: Option<String>,
    /// A text field's value.
    pub(super) value: Option<String>,
    pub(super) children: Vec<Child>,
    pub(super) key: Option<String>,
    pub(super) act: Option<Act>,
}

#[derive(Clone)]
pub(super) enum Act {
    /// A button: its handler, the names in scope, and where the states
    /// among them are (the view's key, their first index and count).
    Click {
        handler: FnId,
        decl: usize,
        scope: Vec<Value>,
        view: String,
        base: usize,
        count: usize,
        key: String,
    },
    Link(String),
    /// A text field for state `state` of the view at `view`.
    Field {
        decl: usize,
        view: String,
        state: usize,
        value: String,
        key: String,
    },
}

impl El {
    pub(super) fn new(tag: &'static str, class: Option<String>) -> El {
        El {
            tag,
            attrs: class.map(|c| ("class", c)).into_iter().collect(),
            text: None,
            value: None,
            children: Vec::new(),
            key: None,
            act: None,
        }
    }

    pub(super) fn clickable(&self) -> bool {
        self.tag == "button" || self.tag == "a"
    }

    pub(super) fn text_content(&self) -> String {
        match &self.text {
            Some(t) => t.clone(),
            None => self
                .children
                .iter()
                .map(|c| match c {
                    Child::Text(t) => t.clone(),
                    Child::El(e) => e.text_content(),
                })
                .collect(),
        }
    }

    /// A label whose text is `label`, around a field.
    pub(super) fn labels(&self, label: &str) -> bool {
        self.tag == "label" && matches!(self.children.first(), Some(Child::Text(t)) if t == label)
    }
}

/// The action of the first element (in document order) that `pick`
/// accepts: its own, or for a label the field's inside it.
pub(super) fn find(list: &[Child], pick: &dyn Fn(&El) -> bool) -> Option<Act> {
    for c in list {
        let Child::El(e) = c else {
            continue;
        };
        if pick(e) {
            return e.act.clone().or_else(|| match e.children.get(1) {
                Some(Child::El(field)) => field.act.clone(),
                _ => None,
            });
        }
        if let Some(hit) = find(&e.children, pick) {
            return Some(hit);
        }
    }
    None
}

/// An element and those inside it as driver.mjs prints them; the one
/// with key `focus` is focused.
pub(super) fn show(c: &Child, depth: usize, focus: &Option<String>, out: &mut String) {
    let pad = "  ".repeat(depth);
    let e = match c {
        Child::Text(t) => {
            out.push_str(&format!("{pad}{}\n", json_string(t)));
            return;
        }
        Child::El(e) => e,
    };
    let mut line = format!("{pad}{}", e.tag);
    for (k, v) in &e.attrs {
        line.push_str(&format!(" {k}={}", json_string(v)));
    }
    if let Some(v) = &e.value {
        line.push_str(&format!(" value={}", json_string(v)));
    } else if let Some(t) = &e.text {
        line.push_str(&format!(" {}", json_string(t)));
    }
    if e.key.is_some() && e.key == *focus {
        line.push_str(" (focused)");
    }
    out.push_str(&line);
    out.push('\n');
    for c in &e.children {
        show(c, depth + 1, focus, out);
    }
}

/// A string as JavaScript's `JSON.stringify` writes it.
fn json_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
