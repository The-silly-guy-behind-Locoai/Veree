//! Text with a value of a safe type in it is of that type:
//! `"<li>{Html.escape(name)}</li>"` is `Html`, since the rest is the
//! program's own text. So a page or a query is put together from safe
//! pieces, and nothing gets from one kind of text into another: text from
//! outside and other kinds are errors there, and `.raw` of a safe type is
//! untrusted text again.

use crate::Checker;
use crate::untrusted::SAFE_TYPES;
use veree_ast::tast::*;
use veree_diagnostics::codes;

impl Checker<'_> {
    /// The name of the safe type `ty` is.
    pub(crate) fn safe_name(&self, ty: &Ty) -> Option<&'static str> {
        let Ty::Distinct(id) = ty else { return None };
        SAFE_TYPES
            .into_iter()
            .find(|n| self.type_names.get(*n) == Some(id))
    }

    /// The type of text made of `parts`: a safe type if a value of one is
    /// among them, untrusted if one of them is, else `Str`. Safe values
    /// are then read as the text they are.
    pub(crate) fn text_type(&mut self, parts: &mut [TInterp]) -> Ty {
        let mut kind: Option<(&'static str, Ty)> = None;
        let mut untrusted = false;
        for p in parts.iter() {
            if let TInterp::Value(v) = p {
                let ty = self.ty_of(*v).clone();
                untrusted |= matches!(ty, Ty::Untrusted(_));
                if kind.is_none() {
                    kind = self.safe_name(&ty).map(|n| (n, ty));
                }
            }
        }
        let Some((name, safe)) = kind else {
            return if untrusted {
                Ty::Untrusted(Box::new(Ty::Str))
            } else {
                Ty::Str
            };
        };
        self.check_pieces(parts, name, &safe);
        for p in parts {
            if let TInterp::Value(v) = p
                && *self.ty_of(*v) == safe
            {
                let span = self.prog.expr(*v).span;
                *v = self.add(TExprKind::Unwrap(*v), Ty::Str, span);
            }
        }
        safe
    }

    /// Every part of a text of the safe type `name` fits into it.
    fn check_pieces(&mut self, parts: &[TInterp], name: &str, safe: &Ty) {
        // The quote the program's text has opened so far.
        let mut open = None;
        for (i, p) in parts.iter().enumerate() {
            let v = match p {
                TInterp::Text(t) => {
                    open = open_quote(name, t, open);
                    continue;
                }
                TInterp::Value(v) => *v,
            };
            let (ty, span) = (self.ty_of(v).clone(), self.prog.expr(v).span);
            let is_safe = ty == *safe;
            if matches!(ty, Ty::Untrusted(_)) || !is_safe && self.safe_name(&ty).is_some() {
                let msg = format!("{} does not fit into `{name}` text", self.name(&ty));
                self.error_hint(codes::TYPE_MISMATCH, span, msg, made_for(name));
            } else if is_safe && let Some(q) = open {
                let msg = format!("a `{name}` value inside `{q}` quotes");
                let hint = "remove the quotes around it: `quote` writes its own";
                self.error_hint(codes::TYPE_MISMATCH, span, msg, hint);
            } else if name == "SafePath" && matches!(parts.get(i + 1), Some(TInterp::Value(_))) {
                let msg = "two parts of a path without text between them";
                let hint = "write the `/` between them, like `\"{folder}/{name}\"`: two safe parts can make `..` together";
                self.error_hint(codes::TYPE_MISMATCH, span, msg, hint);
            }
        }
    }

    /// The type of the parts `Str.join` takes, given that of its argument,
    /// and the type of the joined text.
    pub(crate) fn join_types(&self, parts: &Ty) -> (Ty, Ty) {
        if let Ty::Array(e) = parts
            && (matches!(**e, Ty::Untrusted(_))
                || self.safe_name(e).is_some_and(|n| n != "SafePath"))
        {
            return (parts.clone(), (**e).clone());
        }
        (Ty::Array(Box::new(Ty::Str)), Ty::Str)
    }
}

/// How to make a piece of `name` text from other text.
fn made_for(name: &str) -> &'static str {
    match name {
        "Html" => "escape it for where it goes: `Html.escape(x)`",
        "Sql" => "quote it for where it goes: `Sql.quote(x)`",
        "ShellArg" => "quote it for where it goes: `ShellArg.quote(x)`",
        _ => "check it first: `SafePath.check(x)`",
    }
}

/// The quote that is open after `text`, given the one open before it. HTML
/// has escaped both quotes, so a value may stand between them there.
fn open_quote(name: &str, text: &str, mut open: Option<char>) -> Option<char> {
    if name != "Sql" && name != "ShellArg" {
        return None;
    }
    for c in text.chars() {
        match open {
            Some(q) if q == c => open = None,
            None if matches!(c, '\'' | '"' | '`') => open = Some(c),
            _ => {}
        }
    }
    open
}
