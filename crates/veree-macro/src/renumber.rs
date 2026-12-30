//! Copies are numbered by where their names first appear in the expanded
//! file: the first copy whose renamed names show up is `__1`, the next
//! `__2`, and so on. The order expansion took (statement calls before
//! value calls, calls in copies after the rest) does not show, and the
//! compiler in Veree, which expands on trees, numbers copies the same way.

use std::collections::HashMap;
use veree_ast::*;

/// Rename the names in `made` (each fresh name with the name it was
/// made from and the number of its copy) by the copies' order of first
/// appearance in `ast` as formatted.
pub(crate) fn renumber(ast: &mut Ast, made: &HashMap<String, (String, usize)>) {
    if made.is_empty() {
        return;
    }
    let text = veree_fmt::format_ast(ast);
    let mut order: HashMap<usize, usize> = HashMap::new();
    for word in words(&text) {
        if let Some((_, copy)) = made.get(word) {
            let next = order.len() + 1;
            order.entry(*copy).or_insert(next);
        }
    }
    let names: HashMap<String, String> = made
        .iter()
        .filter_map(|(fresh, (base, copy))| {
            order
                .get(copy)
                .map(|n| (fresh.clone(), format!("{base}__{n}")))
        })
        .collect();
    let new = |s: &mut String| {
        if let Some(n) = names.get(s.as_str()) {
            *s = n.clone();
        }
    };
    for e in &mut ast.exprs {
        match &mut e.kind {
            ExprKind::Name(s) => new(s),
            ExprKind::For { kind, .. } => match kind {
                ForKind::Each { var, .. } | ForKind::Range { var, .. } => new(&mut var.text),
                ForKind::Forever | ForKind::While(_) => {}
            },
            ExprKind::Quantified { var, .. } => new(&mut var.text),
            ExprKind::Call { callee, .. } => new(&mut callee.text),
            ExprKind::Lambda { params, .. } => {
                params.iter_mut().for_each(|p| new(&mut p.name.text));
            }
            ExprKind::Match { arms, .. } => {
                for m in arms {
                    if let Member::Item { item, .. } = m
                        && let Pattern::Variant {
                            bindings: Some(bs), ..
                        } = &mut item.pattern
                    {
                        for b in bs {
                            match &mut b.rename {
                                Some(r) => new(&mut r.text),
                                // `Some(x)`: the field is the local.
                                None => new(&mut b.field.text),
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    for b in &mut ast.blocks {
        for s in &mut b.stmts {
            if let StmtKind::Let { name, .. } = &mut s.kind {
                new(&mut name.text);
            }
        }
    }
}

/// The words of a text: runs of letters, digits and `_`.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
}
