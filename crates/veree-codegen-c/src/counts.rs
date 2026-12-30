//! Freeing strings and cells (decisions 286 and 293). Copies of a string share its buffer,
//! which counts the places that keep it: locals, and the fields, elements
//! and cells of values that own arrays. A cell counts the places that keep
//! it in the same way. A type that holds a string or a cell but no array is `counted`: copied freely, each kept copy counting in the
//! buffers of its strings (`vkeep_T`) until its place ends or changes
//! (`vdrop_T`).
//!
//! Between places a value counts nowhere. What a statement makes, or a
//! call gives, is held by the runtime's pool until the statement ends
//! (`veree_drain` back to the length the pool had, the mark). A value read
//! from a place is safe while the place keeps it, so it is held only when
//! the statement may change that place before it uses the value.

use crate::FnGen;
use crate::drops::{needs_drop, parts};
use crate::types::{c_type, mangle, used_types};
use std::collections::BTreeSet;
use std::fmt::Write;
use veree_ast::tast::*;

/// What `vkeep_T` does (runtime.c).
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum How {
    /// Count for a place that keeps the value.
    Keep,
    /// Count for the pool.
    Hold,
    /// Leave the count of a place that ends to the pool.
    Give,
}

/// The pool's length when a function started.
pub(crate) const MARK: &str = "veree_mark";

/// Whether values of `ty` hold a string or a cell and own no array.
pub(crate) fn counted(prog: &TProgram, ty: &Ty) -> bool {
    fn go(prog: &TProgram, ty: &Ty, depth: usize) -> bool {
        if depth > 32 {
            return false;
        }
        let any = |t: &Ty| go(prog, t, depth + 1);
        match ty {
            Ty::Str | Ty::Shared(_) => true,
            Ty::Option(t) | Ty::Secret(t) | Ty::Untrusted(t) | Ty::Measure(t, _) => any(t),
            Ty::Result(t, e) => any(t) || any(e),
            Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => match prog.type_def(*id) {
                TypeDef::Struct { fields, .. } => fields.iter().any(|f| any(&f.ty)),
                TypeDef::Sum { variants, .. } => {
                    variants.iter().any(|v| v.fields.iter().any(|f| any(&f.ty)))
                }
                TypeDef::Distinct { base, .. } => any(base),
            },
            _ => false,
        }
    }
    go(prog, ty, 0) && !needs_drop(prog, ty)
}

/// `vkeep_T` for every counted type the program uses.
pub(crate) fn emit_keeps(prog: &TProgram, out: &mut String) {
    // The runtime has the one for strings.
    let mut seen = BTreeSet::from(["str".to_string()]);
    let types: Vec<Ty> = used_types(prog)
        .into_iter()
        .filter(|t| counted(prog, t))
        .filter(|t| seen.insert(mangle(prog, t)))
        .collect();
    let head = |ty: &Ty| {
        let (m, t) = (mangle(prog, ty), c_type(prog, ty));
        format!("VEREE_RT void vkeep_{m}({t} a, int how)")
    };
    for ty in &types {
        let _ = writeln!(out, "{};", head(ty));
    }
    out.push('\n');
    for ty in &types {
        let mut body = parts(prog, ty, &|t, v| {
            counted(prog, t).then(|| format!("vkeep_{}({v}, how);", mangle(prog, t)))
        });
        if matches!(ty, Ty::Shared(_)) {
            body = "    vkeep_cell(a, how);\n".into();
        }
        let _ = writeln!(out, "{} {{\n{body}}}\n", head(ty));
    }
}

/// The locals whose values running `e` may change or let go of.
fn disturbed(prog: &TProgram, e: TExprId, out: &mut Vec<LocalId>) {
    out.extend(veree_ast::aliases::touched(prog, e));
    for c in veree_ast::walk::children(prog, e) {
        disturbed(prog, c, out);
    }
}

impl FnGen<'_> {
    pub(crate) fn counts(&self, ty: &Ty) -> bool {
        counted(self.prog, ty)
    }

    /// Count each string and cell of `value`, if its type is counted.
    pub(crate) fn count(&mut self, ty: &Ty, value: &str, how: How) {
        if !self.counts(ty) {
            return;
        }
        let what = match how {
            How::Keep => "VEREE_KEEP",
            How::Hold => "VEREE_HOLD",
            How::Give => "VEREE_GIVE",
        };
        let line = format!("vkeep_{}({value}, {what});", mangle(self.prog, ty));
        self.line(&line);
        if how != How::Keep {
            self.pooled += 1;
        }
    }

    /// A new value of type `ty` that the runtime or a call has left to
    /// the pool.
    pub(crate) fn made(&mut self, ty: &Ty, value: &str) -> String {
        if self.counts(ty) {
            self.pooled += 1;
        }
        self.bind(ty, value)
    }

    /// Before the code of a statement's own expressions `ids`: note the
    /// locals it may change.
    pub(crate) fn watch(&mut self, ids: &[TExprId]) {
        self.disturbed.clone_from(&self.outer);
        for id in ids {
            disturbed(self.prog, *id, &mut self.disturbed);
        }
    }

    /// The value `s` read by `id`: held if `id` reads a place that the
    /// statement may change before it uses the value.
    pub(crate) fn held_read(&mut self, id: TExprId, s: String) -> String {
        let e = self.prog.expr(id);
        let is_place = matches!(
            e.kind,
            TExprKind::Local(_) | TExprKind::Field(..) | TExprKind::Index(..)
        );
        if !is_place || self.disturbed.is_empty() || !self.counts(&e.ty) {
            return s;
        }
        let from = veree_ast::aliases::root(self.prog, id);
        if !from.is_some_and(|l| self.disturbed.contains(&l)) {
            return s;
        }
        let t = self.bind(&e.ty, &s);
        self.count(&e.ty, &t, How::Hold);
        t
    }

    /// Let go of what the pool has held since the current mark.
    pub(crate) fn drain(&mut self) {
        let mark = self.mark.clone();
        self.drain_to(&mark);
    }

    pub(crate) fn drain_to(&mut self, mark: &str) {
        self.drained.insert(mark.to_string());
        self.line(&format!("veree_drain({mark});"));
    }

    /// If something was drained to `mark`, declare it at `at` in the code
    /// written so far.
    pub(crate) fn place_mark(&mut self, mark: &str, at: usize) {
        if self.drained.remove(mark) {
            let pad = "    ".repeat(self.indent);
            self.out
                .insert_str(at, &format!("{pad}int64_t {mark} = veree_pool_len;\n"));
        }
    }

    /// Run `code` with a mark of its own: statements inside an expression
    /// must not let go of what the expression holds so far.
    pub(crate) fn with_mark<T>(&mut self, code: impl FnOnce(&mut Self) -> T) -> T {
        self.marks += 1;
        let mark = format!("m{}", self.marks);
        let at = self.out.len();
        let (outer, seen) = (self.outer.clone(), self.disturbed.clone());
        self.outer.clone_from(&seen);
        let before = std::mem::replace(&mut self.mark, mark.clone());
        let r = code(self);
        self.mark = before;
        self.outer = outer;
        self.disturbed = seen;
        self.place_mark(&mark, at);
        r
    }

    /// Statements and block expressions where a value is needed.
    pub(crate) fn nested(&mut self, id: TExprId) -> String {
        let ty = self.prog.expr(id).ty.clone();
        self.with_mark(|g| {
            if matches!(ty, Ty::Unit | Ty::Never) {
                g.emit_into(id, None);
                return "0".into();
            }
            let t = g.temp();
            let cty = g.cty(&ty);
            g.line(&format!("{cty} {t};"));
            g.emit_into(id, Some(&t));
            t
        })
    }

    /// Before the innermost scope ends: the value of `body` in `dest` may
    /// be kept only by what the scope owns, so the pool holds it.
    pub(crate) fn hold_dest(&mut self, body: TExprId, dest: Option<&str>) {
        let ty = &self.prog.expr(body).ty;
        let owns = self.scopes.last().is_some_and(|s| !s.locals.is_empty());
        if let Some(d) = dest
            && owns
            && !matches!(ty, Ty::Never)
        {
            self.count(ty, d, How::Hold);
        }
    }

    /// The end of a function's body: `r`, its value, outlives what the
    /// body owns and has made.
    pub(crate) fn give_result(&mut self, body: TExprId, r: &str) {
        let f = self.f;
        let counts = self.counts(&f.ret);
        if counts {
            self.count(&f.ret, r, How::Keep);
        }
        let mut kept = Vec::new();
        self.tail_locals(body, &mut kept);
        self.close_scope(&kept);
        if self.pooled > 0 {
            self.drain_to(MARK);
        }
        if counts {
            self.count(&f.ret, r, How::Give);
        }
    }
}
