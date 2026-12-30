//! `veree names`: the local names in scope at a place in a function, as
//! the checker sees them there, with their types.
//!
//! The place is a byte offset and a column. It belongs to the innermost
//! block whose first statement starts at or before it and whose code
//! reaches it (up to the next statement of the block around it). The
//! names are those in scope before the first statement of that block
//! that ends at or after the place; past its last statement, those at
//! its end, if the column is at least the block's own (a line indented
//! less belongs to a block around it).

use crate::{Checker, Module};
use veree_ast::Stmt;
use veree_diagnostics::Diagnostic;

/// The names found, and the function they are in.
#[derive(Clone, Debug, PartialEq)]
pub struct NamesAt {
    pub function: String,
    pub names: Vec<Named>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    pub name: String,
    pub ty: String,
    /// `parameter`, `var` or `let` (a binding that does not change).
    pub kind: &'static str,
}

/// What the checker looks for while it checks.
#[derive(Default)]
pub(crate) struct Probe {
    at: u32,
    col: u32,
    /// The function being checked.
    function: String,
    /// Where the code of each enclosing statement ends: the start of the
    /// statement after it.
    limits: Vec<u32>,
    /// Blocks open, and how deep the best block found so far was.
    depth: usize,
    best: usize,
    found: Option<NamesAt>,
}

/// The names in scope at byte `at`, column `col` (both counted from 1 in
/// the line, the column in bytes), of the first module's code. Errors
/// elsewhere in the program do not stop the search.
pub fn names_at(modules: &[Module], at: u32, col: u32) -> Result<Option<NamesAt>, Vec<Diagnostic>> {
    let mut c = Checker::new(modules);
    c.probe = Some(Probe {
        at,
        col,
        ..Probe::default()
    });
    c.read_levels();
    c.declare_units();
    c.declare_types();
    c.declare_traits();
    c.declare_fns();
    c.check_impls();
    c.check_fns();
    c.check_tests();
    let found = c.probe.take().and_then(|p| p.found);
    if found.is_none() && !c.diags.is_empty() {
        c.diags.sort_by_key(|d| (d.span.start, d.span.end));
        return Err(c.diags);
    }
    Ok(found)
}

impl Checker<'_> {
    /// At the start of a function's or test's body, which reaches to its
    /// last statement and the blank space after it (an example line, with
    /// no body, holds no place).
    pub(crate) fn probe_function(&mut self, name: &str, body: Option<veree_ast::BlockId>) {
        self.home = name.to_string();
        if self.probe.is_none() {
            return;
        }
        let limit = body.map_or(0, |b| {
            let end = self.ast.block(b).span.end;
            let local = end.saturating_sub(self.base) as usize;
            let rest = self.src.get(local..).unwrap_or("");
            end + (rest.len() - rest.trim_start().len()) as u32
        });
        let p = self.probe.as_mut().expect("probing");
        p.function = name.to_string();
        p.limits = vec![limit];
    }

    /// On a contract line at the top of a body: the parameters.
    pub(crate) fn probe_contracts(&mut self, lines: &[Stmt]) {
        let Some(p) = &self.probe else {
            return;
        };
        let on = |s: &Stmt| {
            matches!(s.kind, veree_ast::StmtKind::Contract(..))
                && s.span.start <= p.at
                && p.at <= s.span.end
        };
        if self.module == 0 && lines.iter().any(on) {
            self.take_names();
        }
    }

    /// Whether a block with these statements may hold the place, and its
    /// column; called before the block is checked.
    pub(crate) fn probe_enter(&mut self, stmts: &[&Stmt]) -> Option<u32> {
        let p = self.probe.as_mut()?;
        p.depth += 1;
        let first = stmts.first()?;
        let limit = p.limits.last().copied().unwrap_or(0);
        let main = self.module == 0;
        (main && first.span.start <= p.at && p.at <= limit).then(|| self.column(first.span.start))
    }

    /// Before statement `i` of a block that may hold the place: take the
    /// names if the place is at or before its end; and where the code of
    /// the statements inside it may reach.
    pub(crate) fn probe_stmt(&mut self, stmts: &[&Stmt], i: usize, holds: Option<u32>) {
        let Some(p) = &mut self.probe else {
            return;
        };
        let limit = match stmts.get(i + 1) {
            Some(next) => next.span.start,
            None => p.limits.last().copied().unwrap_or(0),
        };
        p.limits.push(limit);
        if holds.is_some() && p.at <= stmts[i].span.end {
            let taken = i == 0 || p.at > stmts[i - 1].span.end;
            if taken {
                self.take_names();
            }
        }
    }

    pub(crate) fn probe_stmt_done(&mut self) {
        if let Some(p) = &mut self.probe {
            p.limits.pop();
        }
    }

    /// At the end of a block that may hold the place, before its scope
    /// closes.
    pub(crate) fn probe_leave(&mut self, stmts: &[&Stmt], holds: Option<u32>) {
        let Some(p) = &mut self.probe else {
            return;
        };
        let past = stmts.last().is_some_and(|s| p.at > s.span.end);
        if let Some(col) = holds
            && past
            && p.col >= col
        {
            self.take_names();
        }
        if let Some(p) = &mut self.probe {
            p.depth -= 1;
        }
    }

    /// The names in scope now, if this block is deeper than the best so
    /// far.
    fn take_names(&mut self) {
        let Some(p) = &self.probe else {
            return;
        };
        if p.found.is_some() && p.depth <= p.best {
            return;
        }
        let mut names: Vec<Named> = Vec::new();
        for (k, scope) in self.f.scopes.iter().enumerate() {
            for (name, id) in scope {
                // Names a macro or the checker made up are not the user's.
                if name.contains("__") {
                    continue;
                }
                names.retain(|n| n.name != *name);
                let local = &self.f.locals[id.0 as usize];
                let kind = if k == 0 {
                    "parameter"
                } else if local.mutable {
                    "var"
                } else {
                    "let"
                };
                names.push(Named {
                    name: name.clone(),
                    ty: self.prog.ty_name(&local.ty),
                    kind,
                });
            }
        }
        let p = self.probe.as_mut().expect("probing");
        p.best = p.depth;
        p.found = Some(NamesAt {
            function: p.function.clone(),
            names,
        });
    }

    /// The column (from 1, in bytes) of global offset `at` in this module.
    fn column(&self, at: u32) -> u32 {
        let local = (at - self.base) as usize;
        let line_start = self.src[..local].rfind('\n').map_or(0, |i| i + 1);
        (local - line_start) as u32 + 1
    }
}
