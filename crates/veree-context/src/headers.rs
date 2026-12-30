//! Declarations as spec headers: each function cut down to its signature
//! and the contracts at the top of its body, printed by the formatter.

use crate::{File, Pick, method};
use veree_ast::{Ast, BlockId, ItemKind, Member, StmtKind};

/// The chosen declarations of `file`, in source order, as headers. A
/// file's `@level` and `module` lines come along, and so does a comment
/// directly above a chosen declaration.
pub fn render(file: &File, picks: &[Pick]) -> String {
    let mut ast: Ast = file.ast.clone();
    let mut items = Vec::new();
    for (i, item) in file.ast.items.iter().enumerate() {
        let whole = picks.contains(&Pick::Whole(i));
        let methods: Vec<usize> = picks
            .iter()
            .filter_map(|p| match p {
                Pick::Method(j, k) if *j == i => Some(*k),
                _ => None,
            })
            .collect();
        let mut item = item.clone();
        match &mut item.kind {
            ItemKind::Level(_) | ItemKind::Module { .. } if !picks.is_empty() => {}
            ItemKind::Comment(_) => {
                let next = file.ast.items.get(i + 1);
                let above = next.is_some_and(|n| {
                    !n.blank_before
                        && (picks.contains(&Pick::Whole(i + 1))
                            || picks
                                .iter()
                                .any(|p| matches!(p, Pick::Method(j, _) if *j == i + 1)))
                });
                if !whole && !above {
                    continue;
                }
            }
            // Tests are code, not specs.
            ItemKind::Test { .. } => continue,
            ItemKind::Fn(d) if whole => strip(&mut ast, d.body),
            ItemKind::Impl { fns, .. } if whole || !methods.is_empty() => {
                let kept: Vec<Member<_>> = fns
                    .iter()
                    .enumerate()
                    .filter(|(k, m)| method(m).is_some() && (whole || methods.contains(k)))
                    .map(|(_, m)| m.clone())
                    .collect();
                for m in &kept {
                    if let Some(d) = method(m) {
                        strip(&mut ast, d.body);
                    }
                }
                *fns = kept;
            }
            _ if whole => {}
            _ => continue,
        }
        items.push(item);
    }
    ast.items = items;
    without_empty_blocks(&veree_fmt::format_ast(&ast))
}

/// A header whose block is now empty ends in a bare `:`; drop it, so that
/// `fn area(s: Shape) -> f64` reads as the signature it is.
fn without_empty_blocks(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let indent = |l: &str| l.len() - l.trim_start().len();
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        let opens = lines
            .get(i + 1)
            .is_some_and(|next| !next.trim().is_empty() && indent(next) > indent(line));
        let code = !line.trim_start().starts_with('#');
        match line.strip_suffix(':') {
            Some(header) if code && !opens => out.push_str(header),
            _ => out.push_str(line),
        }
        out.push('\n');
    }
    out
}

/// Keep only the contracts and examples at the top of a function's body.
fn strip(ast: &mut Ast, body: BlockId) {
    let block = &mut ast.blocks[body.0 as usize];
    block
        .stmts
        .retain(|s| matches!(s.kind, StmtKind::Contract(..) | StmtKind::Examples(_)));
}
