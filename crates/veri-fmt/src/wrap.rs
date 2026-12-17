//! Breaking long lines. A statement whose line is wider than
//! [`MAX_WIDTH`] and whose value ends in a bracketed list (an array literal
//! or the arguments of a call) puts each item on its own line, with a
//! trailing comma, one level deeper. Items that are still too wide are
//! broken the same way. Other long lines are left as they are.

use crate::MAX_WIDTH;
use crate::printer::Printer;
use veri_ast::*;

const INDENT: &str = "    ";

impl Printer<'_> {
    /// The text of `id` starting at column `start` on a line indented
    /// `indent` levels: on one line if it fits within `MAX_WIDTH` after
    /// `suffix`, otherwise broken over several lines where possible.
    pub(crate) fn wrapped(&self, id: ExprId, start: usize, indent: usize, suffix: usize) -> String {
        let flat = self.expr(id);
        if start + flat.chars().count() + suffix <= MAX_WIDTH {
            return flat;
        }
        let Some((open, items, close)) = self.bracketed(id) else {
            return flat;
        };
        // A single unnamed item that is itself bracketed stays on the
        // opening line: `print(describe(` ... `))`.
        if let [item] = items.as_slice()
            && item.label.is_empty()
            && self.bracketed(item.value).is_some()
        {
            let start = start + open.chars().count();
            let inner = self.wrapped(item.value, start, indent, suffix + close.len());
            return format!("{open}{inner}{close}");
        }
        let pad = INDENT.repeat(indent + 1);
        let mut s = open;
        s.push('\n');
        for item in items {
            s.push_str(&pad);
            let start = pad.len() + item.label.chars().count();
            s.push_str(&item.label);
            s.push_str(&self.wrapped(item.value, start, indent + 1, 1));
            s.push_str(",\n");
        }
        s.push_str(&INDENT.repeat(indent));
        s.push_str(close);
        s
    }

    /// The opening text, the items and the closing bracket of an expression
    /// that ends in a bracketed list.
    fn bracketed(&self, id: ExprId) -> Option<(String, Vec<Item>, &'static str)> {
        match &self.ast.expr(id).kind {
            ExprKind::Array(items) if !items.is_empty() => Some((
                "[".into(),
                items.iter().map(|i| Item::plain(*i)).collect(),
                "]",
            )),
            ExprKind::Call { callee, args } if !args.is_empty() => {
                let items = args
                    .iter()
                    .map(|a| Item {
                        label: a
                            .name
                            .as_ref()
                            .map(|n| format!("{}: ", n.text))
                            .unwrap_or_default(),
                        value: a.value,
                    })
                    .collect();
                Some((format!("{}(", callee.text), items, ")"))
            }
            ExprKind::MethodCall {
                recv,
                name,
                type_args,
                args,
            } if !args.is_empty() => {
                let targs = if type_args.is_empty() {
                    String::new()
                } else {
                    let ts: Vec<String> = type_args.iter().map(|t| self.ty(*t)).collect();
                    format!("[{}]", ts.join(", "))
                };
                let open = format!(
                    "{}.{}{targs}(",
                    self.expr_prec(*recv, prec::POSTFIX),
                    name.text
                );
                Some((open, args.iter().map(|a| Item::plain(*a)).collect(), ")"))
            }
            _ => None,
        }
    }
}

/// One element of a bracketed list: `label` is `name: ` for a named
/// argument and empty otherwise.
struct Item {
    label: String,
    value: ExprId,
}

impl Item {
    fn plain(value: ExprId) -> Item {
        Item {
            label: String::new(),
            value,
        }
    }
}
