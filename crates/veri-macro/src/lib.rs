//! Macros, expanded on the syntax tree before checking.
//!
//! `macro name(a, b) = expr` stands for an expression and may be called
//! anywhere one is; `macro name(a, b):` with a block stands for its
//! statements and is called as a statement. A call `name!(x, y)` (or
//! `alias.name!(x, y)` for a `pub macro` of a module the file uses) is
//! replaced by a copy of the body in which each parameter is the
//! argument's syntax tree, so precedence is the tree's, never the text's.
//! Names the body declares are renamed in each copy, so they neither
//! capture nor clash with the caller's; other names mean what they mean
//! where the macro is called. Copied code has the call's span, so the
//! checker's errors in it point at the call. Expansion happens before
//! checking, so expanded code is checked, run and proved like any other.

mod copy;
mod names;

use std::collections::HashMap;
use veri_ast::*;
use veri_diagnostics::{Diagnostic, Span, codes};

/// How deeply macros may expand inside each other.
pub const MAX_DEPTH: usize = 32;

/// A macro: the module it is in and its declaration.
#[derive(Clone)]
struct Macro {
    home: usize,
    decl: MacroDecl,
    public: bool,
}

/// Expand every macro call in each file of a program. `uses[m]` lists the
/// modules file `m` names: alias and index. Returns the files without
/// macros or macro calls, or every error.
pub fn expand(asts: &[Ast], uses: &[Vec<(String, usize)>]) -> Result<Vec<Ast>, Vec<Diagnostic>> {
    let mut diags = Vec::new();
    let mut macros: Vec<HashMap<String, Macro>> = Vec::new();
    for (m, ast) in asts.iter().enumerate() {
        let mut own: HashMap<String, Macro> = HashMap::new();
        for item in &ast.items {
            if let ItemKind::Macro(decl) = &item.kind {
                if own.contains_key(&decl.name.text) {
                    let msg = format!("the macro `{}` is defined more than once", decl.name.text);
                    diags.push(Diagnostic::new(codes::DUPLICATE, decl.name.span, msg));
                    continue;
                }
                let found = Macro {
                    home: m,
                    decl: decl.clone(),
                    public: item.public,
                };
                own.insert(decl.name.text.clone(), found);
            }
        }
        macros.push(own);
    }
    let mut out = Vec::new();
    for (m, ast) in asts.iter().enumerate() {
        let mut e = Expander {
            asts,
            macros: &macros,
            uses: uses.get(m).map_or(&[][..], |u| &u[..]),
            module: m,
            out: ast.clone(),
            depth: HashMap::new(),
            diags: Vec::new(),
            copies: 0,
        };
        e.run();
        e.out
            .items
            .retain(|i| !matches!(i.kind, ItemKind::Macro(_)));
        diags.extend(e.diags);
        out.push(e.out);
    }
    if diags.is_empty() {
        Ok(out)
    } else {
        diags.sort_by_key(|d| (d.span.start, d.span.end));
        Err(diags)
    }
}

struct Expander<'a> {
    asts: &'a [Ast],
    macros: &'a [HashMap<String, Macro>],
    uses: &'a [(String, usize)],
    module: usize,
    out: Ast,
    /// How many expansions deep each expression made by one is.
    depth: HashMap<u32, usize>,
    diags: Vec<Diagnostic>,
    copies: usize,
}

impl Expander<'_> {
    /// Replace calls until none is left: statement calls of block macros
    /// in every block, then expression calls in the arena, as long as
    /// either makes new code.
    fn run(&mut self) {
        loop {
            let mut changed = false;
            let mut b = 0;
            while b < self.out.blocks.len() {
                changed |= self.splice(BlockId(b as u32));
                b += 1;
            }
            let mut i = 0;
            while i < self.out.exprs.len() {
                changed |= self.replace(ExprId(i as u32));
                i += 1;
            }
            if !changed {
                break;
            }
        }
        // A block macro still called is in an expression's place.
        for i in 0..self.out.exprs.len() {
            if let ExprKind::MacroCall { name, .. } = &self.out.exprs[i].kind {
                let msg = format!(
                    "`{}!` stands for statements, so it is called on a line of its own",
                    name.text
                );
                let span = self.out.exprs[i].span;
                self.diags
                    .push(Diagnostic::new(codes::BAD_MACRO, span, msg).with_hint(
                        "write `macro name(...) = expr` for a macro that gives a value",
                    ));
            }
        }
    }

    /// The macro a call names, or the error is reported.
    fn find(&mut self, name: &Name) -> Option<Macro> {
        let (table, key) = match name.text.split_once('.') {
            Some((alias, rest)) => match self.uses.iter().find(|(a, _)| a == alias) {
                Some((_, m)) => (*m, rest),
                None => {
                    let msg = format!("unknown module `{alias}`");
                    self.diags
                        .push(Diagnostic::new(codes::UNKNOWN_MACRO, name.span, msg));
                    return None;
                }
            },
            None => (self.module, name.text.as_str()),
        };
        match self.macros[table].get(key) {
            Some(m) if m.home != self.module && !m.public => {
                let msg = format!("the macro `{key}` is not `pub`");
                self.diags.push(
                    Diagnostic::new(codes::PRIVATE, name.span, msg)
                        .with_hint("write `pub macro` to use it from other modules"),
                );
                None
            }
            Some(m) => Some(m.clone()),
            None => {
                let msg = format!("unknown macro `{}!`", name.text);
                self.diags.push(
                    Diagnostic::new(codes::UNKNOWN_MACRO, name.span, msg)
                        .with_hint("declare it with `macro name(params) = expr`"),
                );
                None
            }
        }
    }

    /// The macro a call at `id` names, its arguments, and the expansion
    /// depth its copy would have; `None` (with the error reported, and
    /// the call made `()`) if it cannot be expanded.
    fn prepare(&mut self, id: ExprId) -> Option<(Macro, Vec<ExprId>, usize)> {
        let ExprKind::MacroCall { name, args } = self.out.expr(id).kind.clone() else {
            return None;
        };
        let span = self.out.expr(id).span;
        let found = self.find(&name);
        let depth = self.depth.get(&id.0).copied().unwrap_or(0) + 1;
        let fail = match &found {
            None => true,
            Some(m) if m.decl.params.len() != args.len() => {
                let msg = format!(
                    "`{}!` takes {} argument(s), found {}",
                    name.text,
                    m.decl.params.len(),
                    args.len()
                );
                self.diags
                    .push(Diagnostic::new(codes::BAD_MACRO, span, msg));
                true
            }
            Some(_) if depth > MAX_DEPTH => {
                let msg = format!("macros expand more than {MAX_DEPTH} deep here");
                self.diags.push(
                    Diagnostic::new(codes::BAD_MACRO, span, msg)
                        .with_hint("a macro probably calls itself"),
                );
                true
            }
            Some(_) => false,
        };
        if fail {
            self.out.exprs[id.0 as usize].kind = ExprKind::Unit;
            return None;
        }
        found.map(|m| (m, args, depth))
    }

    /// Expand an expression macro called at `id` in place.
    fn replace(&mut self, id: ExprId) -> bool {
        let ExprKind::MacroCall { name, .. } = &self.out.expr(id).kind else {
            return false;
        };
        // Block macros wait for their statement to be spliced.
        if let Some(m) = self.peek(name)
            && matches!(m.decl.body, MacroBody::Block(_))
        {
            return false;
        }
        let Some((m, args, depth)) = self.prepare(id) else {
            return true;
        };
        let span = self.out.expr(id).span;
        let MacroBody::Expr(body) = m.decl.body else {
            return false;
        };
        let start = self.out.exprs.len();
        let root = self.copier(&m, &args, span, |c, to| c.expr(to, body));
        self.mark(start, depth);
        let mut node = self.out.exprs[root.0 as usize].clone();
        // The call's node now holds the copy's root (or, for a body that
        // is one parameter, the argument): it is as deep as that.
        let root_depth = self.depth.get(&root.0).copied().unwrap_or(0);
        if root.0 as usize >= start {
            node.span = span;
        }
        self.depth.insert(id.0, root_depth);
        self.out.exprs[id.0 as usize] = node;
        // The copied root now lives at `id`; the arena's copy of it must
        // not be expanded a second time.
        if root.0 as usize >= start {
            self.out.exprs[root.0 as usize].kind = ExprKind::Unit;
        }
        true
    }

    /// Splice the statements of block macros called on lines of block `b`.
    fn splice(&mut self, b: BlockId) -> bool {
        let stmts = self.out.block(b).stmts.clone();
        let mut out = Vec::new();
        let mut changed = false;
        for s in stmts {
            let StmtKind::Expr(id) = s.kind else {
                out.push(s);
                continue;
            };
            let is_block = match &self.out.expr(id).kind {
                ExprKind::MacroCall { name, .. } => self
                    .peek(name)
                    .is_some_and(|m| matches!(m.decl.body, MacroBody::Block(_))),
                _ => false,
            };
            if !is_block {
                out.push(s);
                continue;
            }
            changed = true;
            let Some((m, args, depth)) = self.prepare(id) else {
                continue;
            };
            let MacroBody::Block(body) = m.decl.body else {
                continue;
            };
            let span = self.out.expr(id).span;
            let start = self.out.exprs.len();
            let copied = self.copier(&m, &args, span, |c, to| c.stmts(to, body));
            self.mark(start, depth);
            // The call is gone; its node stays in the arena, unused.
            self.out.exprs[id.0 as usize].kind = ExprKind::Unit;
            out.extend(copied);
        }
        if changed {
            self.out.blocks[b.0 as usize].stmts = out;
        }
        changed
    }

    /// The macro a name means, without reporting anything.
    fn peek(&self, name: &Name) -> Option<&Macro> {
        match name.text.split_once('.') {
            Some((alias, rest)) => {
                let (_, m) = self.uses.iter().find(|(a, _)| a == alias)?;
                self.macros[*m].get(rest)
            }
            None => self.macros[self.module].get(&name.text),
        }
    }

    /// Run `f` with a copier for one expansion of `m` with `args`.
    fn copier<T>(
        &mut self,
        m: &Macro,
        args: &[ExprId],
        span: Span,
        f: impl FnOnce(&copy::Copier, &mut Ast) -> T,
    ) -> T {
        self.copies += 1;
        let mut declared = Vec::new();
        names::declared(&self.asts[m.home], &m.decl.body, &mut declared);
        let params: HashMap<String, ExprId> = m
            .decl
            .params
            .iter()
            .map(|p| p.text.clone())
            .zip(args.iter().copied())
            .collect();
        let renames: HashMap<String, String> = declared
            .into_iter()
            .filter(|n| !params.contains_key(n))
            .map(|n| {
                let fresh = format!("{n}__{}", self.copies);
                (n, fresh)
            })
            .collect();
        let c = copy::Copier {
            from: &self.asts[m.home],
            span,
            params: &params,
            renames: &renames,
        };
        f(&c, &mut self.out)
    }

    /// Expressions from `start` on were made by an expansion `depth` deep.
    fn mark(&mut self, start: usize, depth: usize) {
        for i in start..self.out.exprs.len() {
            self.depth.insert(i as u32, depth);
        }
    }
}

#[cfg(test)]
mod tests;
