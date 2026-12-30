//! Questions for the prover. Whether a contract got weaker or stronger is
//! an implication between the old and the new contract; each is asked as
//! a small function whose `ensures result` holds exactly when the
//! implication does:
//!
//! ```text
//! fn veree_diff_1(x: i64, veree_result: i64) -> bool:
//!     requires <what is assumed>
//!     ensures result
//!     <what must follow>
//! ```
//!
//! `self` becomes the parameter `veree_self` and `result` the parameter
//! `veree_result`. Calls in the contracts mean the new file's functions.

use crate::spec::FnSpec;
use veree_lexer::TokenKind;

/// What a question asks about one function's contracts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Old requires imply new requires: if not, the new is stronger.
    RequiresNotStronger,
    /// New requires imply old requires: if not, the new is weaker.
    RequiresNotWeaker,
    /// Under both requires, new ensures imply old ensures: if not, the
    /// new is weaker.
    EnsuresNotWeaker,
    /// Under both requires, old ensures imply new ensures: if not, the
    /// new is stronger.
    EnsuresNotStronger,
}

#[derive(Clone, Debug)]
pub struct Question {
    pub function: String,
    pub ask: Ask,
    /// The name of the function that asks it, and its source.
    pub name: String,
    pub source: String,
}

/// Why the questions about a function cannot be asked, if they cannot.
pub fn unaskable(old: &FnSpec, new: &FnSpec) -> Option<&'static str> {
    if old.generic || new.generic {
        return Some("generic functions are not compared");
    }
    if old.signature() != new.signature() {
        return Some("the signature changed");
    }
    if new.params.iter().any(|p| p.lent) {
        return Some("`&mut` parameters are not compared");
    }
    let all = old
        .requires
        .iter()
        .chain(&old.ensures)
        .chain(&new.requires)
        .chain(&new.ensures);
    for c in all {
        let words = idents(c);
        if words.iter().any(|w| w == "old") {
            return Some("contracts with `old(...)` are not compared");
        }
        if words.iter().any(|w| w == "steps") {
            return Some("contracts about `steps` are not compared");
        }
    }
    None
}

/// The question `ask` about a function present in both files (call
/// [`unaskable`] first), named `veree_diff_<n>`.
pub fn question(old: &FnSpec, new: &FnSpec, ask: Ask, n: usize) -> Question {
    let (assume, follow): (Vec<&String>, Vec<&String>) = match ask {
        Ask::RequiresNotStronger => (old.requires.iter().collect(), new.requires.iter().collect()),
        Ask::RequiresNotWeaker => (new.requires.iter().collect(), old.requires.iter().collect()),
        Ask::EnsuresNotWeaker => (
            old.requires
                .iter()
                .chain(&new.requires)
                .chain(&new.ensures)
                .collect(),
            old.ensures.iter().collect(),
        ),
        Ask::EnsuresNotStronger => (
            old.requires
                .iter()
                .chain(&new.requires)
                .chain(&old.ensures)
                .collect(),
            new.ensures.iter().collect(),
        ),
    };
    let mut params: Vec<String> = new
        .params
        .iter()
        .map(|p| match &p.ty {
            Some(t) => format!("{}: {}", p.name, t.trim_start_matches('&')),
            None => format!("veree_self: {}", new.self_ty.as_deref().unwrap_or("()")),
        })
        .collect();
    let about_result = matches!(ask, Ask::EnsuresNotWeaker | Ask::EnsuresNotStronger);
    if about_result && let Some(r) = &new.ret {
        params.push(format!("veree_result: {r}"));
    }
    let name = format!("veree_diff_{n}");
    let mut source = format!("fn {name}({}) -> bool:\n", params.join(", "));
    for a in assume {
        source.push_str(&format!("    requires {}\n", rename(a)));
    }
    source.push_str("    ensures result\n");
    let body: Vec<String> = follow.iter().map(|f| format!("({})", rename(f))).collect();
    let body = if body.is_empty() {
        "true".to_string()
    } else {
        body.join(" and ")
    };
    source.push_str(&format!("    {body}\n"));
    Question {
        function: new.name.clone(),
        ask,
        name,
        source,
    }
}

/// A contract with `self` and `result` renamed for a question.
fn rename(text: &str) -> String {
    let (tokens, _) = veree_lexer::lex(text);
    let mut out = String::new();
    let mut at = 0;
    for t in tokens {
        let TokenKind::Ident(word) = &t.kind else {
            continue;
        };
        let new = match word.as_str() {
            "self" => "veree_self",
            "result" => "veree_result",
            _ => continue,
        };
        let (lo, hi) = (t.span.start as usize, t.span.end as usize);
        out.push_str(&text[at..lo]);
        out.push_str(new);
        at = hi;
    }
    out.push_str(&text[at..]);
    out
}

fn idents(text: &str) -> Vec<String> {
    veree_lexer::lex(text)
        .0
        .into_iter()
        .filter_map(|t| match t.kind {
            TokenKind::Ident(s) => Some(s),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::rename;

    #[test]
    fn renames_self_and_result_only() {
        assert_eq!(
            rename("self.len <= result and results > 0"),
            "veree_self.len <= veree_result and results > 0"
        );
    }
}
