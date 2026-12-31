//! `veree context`: the specs a task needs, without function bodies.
//!
//! For a whole file, every declaration with each function cut down to
//! its signature and contracts. For a symbol (`f`, `Type` or
//! `Type.method`), that declaration, the declarations of every function
//! it calls (again only signatures and contracts), and every type and
//! trait those mention, transitively. The output is printed by the
//! canonical formatter, so it reads like the source.

mod headers;

use std::collections::BTreeSet;
use veree_ast::{Ast, ExternItem, FnDecl, ItemKind, Member};
use veree_diagnostics::Span;
use veree_lexer::{StrPart, TokenKind};

/// One file of a program: its module path (empty for the main file), its
/// syntax tree, its source text and the offset its spans start at.
pub struct File<'a> {
    pub module: &'a str,
    pub ast: &'a Ast,
    pub src: &'a str,
    pub base: u32,
}

/// The context for `symbol` in `files` (the main file first), or for the
/// whole main file. An unknown symbol is an error message.
pub fn context(files: &[File], symbol: Option<&str>) -> Result<String, String> {
    let Some(symbol) = symbol else {
        let all: Vec<Pick> = (0..files[0].ast.items.len()).map(Pick::Whole).collect();
        return Ok(headers::render(&files[0], &all));
    };
    let (owner, name) = match symbol.split_once('.') {
        Some((t, m)) => (Some(t), m),
        None => (None, symbol),
    };
    let mut picks: Vec<Vec<Pick>> = vec![Vec::new(); files.len()];
    let mut found = false;
    for (f, file) in files.iter().enumerate() {
        for (i, item) in file.ast.items.iter().enumerate() {
            let hit = match (&item.kind, owner) {
                (ItemKind::Impl { target, fns, .. }, Some(t)) if target.text == t => fns
                    .iter()
                    .position(|m| method(m).is_some_and(|d| d.name.text == name))
                    .map(|k| Pick::Method(i, k)),
                (_, None) if item_name(&item.kind) == Some(name) => Some(Pick::Whole(i)),
                (ItemKind::Extern { members, .. }, None)
                    if members
                        .iter()
                        .filter_map(extern_name)
                        .any(|(n, _)| n == name) =>
                {
                    Some(Pick::Whole(i))
                }
                _ => None,
            };
            if let Some(p) = hit {
                // The names the declaration uses, body included.
                let text = span_text(file, item_span(file, &p));
                picks[f].push(p);
                found = true;
                let used = idents(&text);
                add_used(files, &mut picks, &used, true);
                if owner.is_none() && !matches!(item.kind, ItemKind::Fn(_)) {
                    add_impls(files, &mut picks, name);
                }
            }
        }
    }
    if !found {
        return Err(format!("no declaration named `{symbol}`"));
    }
    // Types and traits the chosen headers mention, until nothing changes.
    loop {
        let before: usize = picks.iter().map(Vec::len).sum();
        let mut used = BTreeSet::new();
        for (f, file) in files.iter().enumerate() {
            used.extend(idents(&headers::render(file, &picks[f])));
        }
        add_used(files, &mut picks, &used, false);
        if picks.iter().map(Vec::len).sum::<usize>() == before {
            break;
        }
    }
    let mut out = Vec::new();
    for (f, file) in files.iter().enumerate() {
        if picks[f].is_empty() {
            continue;
        }
        let mut text = headers::render(file, &picks[f]);
        if !file.module.is_empty() && !text.lines().any(|l| l.starts_with("module ")) {
            text = format!("# module {}\n{text}", file.module);
        }
        out.push(text);
    }
    Ok(out.join("\n"))
}

/// A declaration to show: a whole item, or one method of an `impl` (by
/// item index and method index).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pick {
    Whole(usize),
    Method(usize, usize),
}

/// Add the declarations of `used` names: types and traits always, and
/// with `calls`, functions and methods too.
fn add_used(files: &[File], picks: &mut [Vec<Pick>], used: &BTreeSet<String>, calls: bool) {
    for (f, file) in files.iter().enumerate() {
        for (i, item) in file.ast.items.iter().enumerate() {
            let mut add = |p: Pick| {
                if !picks[f].contains(&p) {
                    picks[f].push(p);
                }
            };
            match &item.kind {
                ItemKind::Fn(d) if calls && used.contains(&d.name.text) => add(Pick::Whole(i)),
                ItemKind::Impl { fns, .. } if calls => {
                    for (k, m) in fns.iter().enumerate() {
                        if method(m).is_some_and(|d| used.contains(&d.name.text)) {
                            add(Pick::Method(i, k));
                        }
                    }
                }
                // A block is shown whole when one of its names is used.
                ItemKind::Extern { members, .. }
                    if members
                        .iter()
                        .filter_map(extern_name)
                        .any(|(n, is_type)| (calls || is_type) && used.contains(n)) =>
                {
                    add(Pick::Whole(i))
                }
                ItemKind::Struct { name, .. }
                | ItemKind::Sum { name, .. }
                | ItemKind::Distinct { name, .. }
                | ItemKind::Unit { name }
                | ItemKind::Trait { name, .. }
                    if used.contains(&name.text) =>
                {
                    add(Pick::Whole(i))
                }
                _ => {}
            }
        }
    }
}

/// The function on a line of an `impl`, unless the line is a comment.
pub(crate) fn method(m: &Member<FnDecl>) -> Option<&FnDecl> {
    match m {
        Member::Item { item, .. } => Some(item),
        Member::Comment { .. } => None,
    }
}

/// Every `impl` block for type `name`, with all its methods.
fn add_impls(files: &[File], picks: &mut [Vec<Pick>], name: &str) {
    for (f, file) in files.iter().enumerate() {
        for (i, item) in file.ast.items.iter().enumerate() {
            if let ItemKind::Impl { target, .. } = &item.kind
                && target.text == name
                && !picks[f].contains(&Pick::Whole(i))
            {
                picks[f].push(Pick::Whole(i));
            }
        }
    }
}

/// The name an `extern` block's line declares, and whether it is a type.
fn extern_name(m: &Member<ExternItem>) -> Option<(&str, bool)> {
    match m {
        Member::Item { item, .. } => Some(match item {
            ExternItem::Type { name, .. } => (name.text.as_str(), true),
            ExternItem::Fn { decl, .. } => (decl.name.text.as_str(), false),
        }),
        Member::Comment { .. } => None,
    }
}

fn item_name(kind: &ItemKind) -> Option<&str> {
    match kind {
        ItemKind::Fn(d) => Some(&d.name.text),
        ItemKind::Struct { name, .. }
        | ItemKind::Sum { name, .. }
        | ItemKind::Distinct { name, .. }
        | ItemKind::Unit { name }
        | ItemKind::Trait { name, .. } => Some(&name.text),
        _ => None,
    }
}

fn item_span(file: &File, p: &Pick) -> Span {
    match *p {
        Pick::Whole(i) => file.ast.items[i].span,
        Pick::Method(i, k) => match &file.ast.items[i].kind {
            ItemKind::Impl { fns, .. } => {
                let m = method(&fns[k]).expect("a picked method is a function");
                let body = file.ast.block(m.body).span;
                Span::new(m.name.span.start as usize, body.end as usize)
            }
            _ => unreachable!("a method is in an impl"),
        },
    }
}

fn span_text(file: &File, span: Span) -> String {
    let lo = (span.start - file.base) as usize;
    let hi = ((span.end - file.base) as usize).min(file.src.len());
    file.src[lo.min(hi)..hi].to_string()
}

/// The identifiers in some source text, also inside interpolations.
fn idents(text: &str) -> BTreeSet<String> {
    fn walk(tokens: &[veree_lexer::Token], out: &mut BTreeSet<String>) {
        for t in tokens {
            match &t.kind {
                TokenKind::Ident(s) => {
                    out.insert(s.clone());
                }
                TokenKind::Str(parts) => {
                    for p in parts {
                        if let StrPart::Code(inner, _) = p {
                            walk(inner, out);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(&veree_lexer::lex(text).0, &mut out);
    out
}
