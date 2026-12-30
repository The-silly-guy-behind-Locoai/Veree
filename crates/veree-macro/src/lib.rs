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
//!
//! `macro fn name(a: Str) -> Str:` is a code macro: a function run at
//! compile time on the source text of the arguments, whose result is
//! parsed and put in place of the call (see code.rs).

mod code;
mod copy;
mod lookup;
mod names;
pub mod quote;
mod renumber;

pub use code::STEPS;
use std::collections::{HashMap, HashSet};
use veree_ast::*;
use veree_diagnostics::{Diagnostic, Sources, Span, codes};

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
/// modules file `m` names: alias and index; `names` are the files' module
/// paths and `sources` their text, for checking and running code macros.
/// Returns the files without macros or macro calls, or every error.
pub fn expand(
    asts: &[Ast],
    uses: &[Vec<(String, usize)>],
    names: &[String],
    sources: &Sources,
) -> Result<Vec<Ast>, Vec<Diagnostic>> {
    let quoting = |a: &Ast| a.exprs.iter().any(|e| matches!(e.kind, ExprKind::Quote(_)));
    let lowered: Vec<Ast>;
    let asts = if asts.iter().any(quoting) {
        lowered = asts
            .iter()
            .map(|a| {
                let mut a = a.clone();
                quote::lower(&mut a);
                a
            })
            .collect();
        &lowered[..]
    } else {
        asts
    };
    let files = code::Files {
        asts,
        uses,
        names,
        sources,
    };
    let (programs, mut diags) = code::check_all(&files);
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
            programs: &programs,
            sources,
            out: ast.clone(),
            depth: HashMap::new(),
            lines: HashSet::new(),
            fresh: 0,
            diags: Vec::new(),
            copies: 0,
            made: HashMap::new(),
        };
        e.run();
        renumber::renumber(&mut e.out, &e.made);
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
    programs: &'a code::Programs,
    sources: &'a Sources,
    out: Ast,
    /// How many expansions deep each expression made by one is.
    depth: HashMap<u32, usize>,
    /// The expressions that are statements of a block, and the arena's
    /// length, when the current pass over expressions started: a code
    /// macro called on a line, or in code made during the pass, waits.
    lines: HashSet<u32>,
    fresh: usize,
    diags: Vec<Diagnostic>,
    copies: usize,
    /// Each fresh name made, with its name in the body and its copy.
    made: HashMap<String, (String, usize)>,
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
            self.lines = self
                .out
                .blocks
                .iter()
                .flat_map(|b| b.stmts.iter())
                .filter_map(|s| match s.kind {
                    StmtKind::Expr(e) => Some(e.0),
                    _ => None,
                })
                .collect();
            self.fresh = self.out.exprs.len();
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

    /// Expand an expression macro called at `id` in place.
    fn replace(&mut self, id: ExprId) -> bool {
        let ExprKind::MacroCall { name, .. } = &self.out.expr(id).kind else {
            return false;
        };
        // Block macros wait for their statement to be spliced.
        let waits = match self.peek(name).map(|m| &m.decl.body) {
            Some(MacroBody::Block(_)) => true,
            Some(MacroBody::Code(_)) => self.lines.contains(&id.0) || id.0 as usize >= self.fresh,
            _ => false,
        };
        if waits {
            return false;
        }
        let Some((m, args, depth)) = self.prepare(id) else {
            return true;
        };
        let span = self.out.expr(id).span;
        let start = self.out.exprs.len();
        let root = match m.decl.body {
            MacroBody::Expr(body) => self.copier(&m, &args, span, |c, to| c.expr(to, body)),
            MacroBody::Code(_) => {
                let made = self.generated(&m, &args, span);
                let one = made.and_then(|(ast, b)| match code::single(&ast, b) {
                    Some(e) => Some((ast, b, e)),
                    None => {
                        let msg = format!(
                            "`{}!` gave statements where a value is wanted",
                            m.decl.name.text
                        );
                        self.diags.push(
                            Diagnostic::new(codes::BAD_MACRO, span, msg)
                                .with_hint("call it on a line of its own"),
                        );
                        None
                    }
                });
                let Some((ast, b, e)) = one else {
                    self.out.exprs[id.0 as usize].kind = ExprKind::Unit;
                    return true;
                };
                let body = MacroBody::Block(b);
                self.copy_with(&ast, &body, HashMap::new(), span, |c, to| c.expr(to, e))
            }
            MacroBody::Block(_) => return false,
        };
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
                    .is_some_and(|m| !matches!(m.decl.body, MacroBody::Expr(_))),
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
            let span = self.out.expr(id).span;
            let start = self.out.exprs.len();
            let copied = match m.decl.body {
                MacroBody::Block(body) => self.copier(&m, &args, span, |c, to| c.stmts(to, body)),
                MacroBody::Code(_) => match self.generated(&m, &args, span) {
                    Some((ast, b)) => {
                        let body = MacroBody::Block(b);
                        self.copy_with(&ast, &body, HashMap::new(), span, |c, to| c.stmts(to, b))
                    }
                    None => Vec::new(),
                },
                MacroBody::Expr(_) => continue,
            };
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

    /// Run code macro `m` on the text of `args` and parse what it gives;
    /// `None` when it cannot (with the error reported, unless its own
    /// check failed, which was reported already).
    fn generated(&mut self, m: &Macro, args: &[ExprId], span: Span) -> Option<(Ast, BlockId)> {
        let codes: Vec<code::Arg> = args
            .iter()
            .map(|a| code::Arg {
                text: veree_fmt::expr_text(&self.out, *a),
                tree: syntax::Tree::from_dump(&dump_expr(&self.out, *a)),
            })
            .collect();
        let prog = self.programs.get(&m.home)?;
        match code::generate(prog, self.sources, &m.decl.name.text, &codes, span) {
            Ok(made) => Some(made),
            Err(d) => {
                self.diags.push(d);
                None
            }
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
        let params: HashMap<String, ExprId> = m
            .decl
            .params
            .iter()
            .map(|p| p.text.clone())
            .zip(args.iter().copied())
            .collect();
        let asts = self.asts;
        self.copy_with(&asts[m.home], &m.decl.body, params, span, f)
    }

    /// Run `f` with a copier from `from`, whose code is `body`: names the
    /// body declares (other than parameters) get a fresh suffix.
    fn copy_with<T>(
        &mut self,
        from: &Ast,
        body: &MacroBody,
        params: HashMap<String, ExprId>,
        span: Span,
        f: impl FnOnce(&copy::Copier, &mut Ast) -> T,
    ) -> T {
        self.copies += 1;
        let mut declared = Vec::new();
        names::declared(from, body, &mut declared);
        let renames: HashMap<String, String> = declared
            .into_iter()
            .filter(|n| !params.contains_key(n))
            .map(|n| {
                let fresh = format!("{n}__{}", self.copies);
                self.made.insert(fresh.clone(), (n.clone(), self.copies));
                (n, fresh)
            })
            .collect();
        let c = copy::Copier {
            from,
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
