//! Freeing arrays, by the ownership the checker found
//! (`TProgram.moved`): a value holding an array has one owner, a local
//! or the value it is in, so it is freed (`vdrop_T`) when its owner ends:
//! a local at the end of its block (or at `return`, `break` or `continue`
//! out of it), a field or element when it is replaced, a temporary after
//! the call that borrows it. A read that moves a local takes its value and
//! leaves zero behind, which `vdrop_T` skips, so a local moved on one path
//! is freed only on the others.
//!
//! Where the owner of a value is not clear here, the value is kept (a
//! leak, never a second free): the value of a block in a place that does
//! not take it, temporaries other than borrowed arguments and ignored
//! results, the parts of a matched value that no binding names, values
//! in functions the checker made after the ownership pass (dispatch
//! functions of function values), and cells that hold each other.

use crate::FnGen;
use crate::counts::counted;
use crate::types::{c_type, mangle, used_types};
use std::collections::BTreeSet;
use std::fmt::Write;
use veree_ast::tast::*;

/// Whether values of `ty` hold an array that they own.
pub(crate) fn needs_drop(prog: &TProgram, ty: &Ty) -> bool {
    fn go(prog: &TProgram, ty: &Ty, depth: usize) -> bool {
        if depth > 32 {
            return false;
        }
        match ty {
            Ty::Array(_) => true,
            Ty::Option(t) | Ty::Secret(t) | Ty::Untrusted(t) | Ty::Measure(t, _) => {
                go(prog, t, depth + 1)
            }
            Ty::Result(t, e) => go(prog, t, depth + 1) || go(prog, e, depth + 1),
            Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => match prog.type_def(*id) {
                TypeDef::Struct { fields, .. } => fields.iter().any(|f| go(prog, &f.ty, depth + 1)),
                // A function value's sum type (veree-check closures/lower.rs)
                // is copied freely, so the arrays of one it holds are shared.
                TypeDef::Sum { name, .. } if name.starts_with("fn(") => false,
                TypeDef::Sum { variants, .. } => variants
                    .iter()
                    .any(|v| v.fields.iter().any(|f| go(prog, &f.ty, depth + 1))),
                TypeDef::Distinct { base, .. } => go(prog, base, depth + 1),
            },
            _ => false,
        }
    }
    go(prog, ty, 0)
}

pub(crate) fn drop_fn(prog: &TProgram, ty: &Ty) -> String {
    format!("vdrop_{}", mangle(prog, ty))
}

/// Whether a place holding a `ty` has something to let go of.
pub(crate) fn droppable(prog: &TProgram, ty: &Ty) -> bool {
    needs_drop(prog, ty) || counted(prog, ty)
}

/// `vdrop_T` for every type the program uses that holds an array or a
/// string (the runtime has `vdrop_str`):
/// prototypes, then definitions (a type may hold itself through an array).
pub(crate) fn emit_drops(prog: &TProgram, out: &mut String) {
    let mut seen = BTreeSet::from(["vdrop_str".to_string()]);
    let types: Vec<Ty> = used_types(prog)
        .into_iter()
        .filter(|t| droppable(prog, t))
        .filter(|t| seen.insert(drop_fn(prog, t)))
        .collect();
    for ty in &types {
        let (f, t) = (drop_fn(prog, ty), c_type(prog, ty));
        let _ = writeln!(out, "VEREE_RT void {f}({t} a);");
    }
    out.push('\n');
    for ty in &types {
        if let Ty::Shared(held) = ty {
            cell_end(prog, ty, held, out);
        }
        let (f, t) = (drop_fn(prog, ty), c_type(prog, ty));
        let _ = writeln!(
            out,
            "VEREE_RT void {f}({t} a) {{\n{}}}\n",
            drop_body(prog, ty)
        );
    }
}

/// `vend_T(cell)`: the last place that kept a cell is gone, so what it
/// holds goes, and the cell. A thread may still have a lock it took and
/// lost on its list of held ones, so that one stays.
fn cell_end(prog: &TProgram, ty: &Ty, held: &Ty, out: &mut String) {
    let (m, t) = (mangle(prog, ty), c_type(prog, ty));
    let _ = writeln!(
        out,
        "VEREE_RT void vend_{m}(void *cell) {{\n    {t} a = cell;"
    );
    if *held == Ty::Bool {
        out.push_str("#ifdef VEREE_THREADS\n    if (a->value) return;\n#endif\n");
    }
    if droppable(prog, held) {
        let _ = writeln!(out, "    {}(a->value);", drop_fn(prog, held));
    }
    out.push_str("    veree_free(a);\n}\n\n");
}

fn drop_body(prog: &TProgram, ty: &Ty) -> String {
    // The arrays in a counted type (a function value's) are shared.
    let owns = needs_drop(prog, ty);
    let free = |t: &Ty, v: &str| {
        (counted(prog, t) || owns && needs_drop(prog, t))
            .then(|| format!("{}({v});", drop_fn(prog, t)))
    };
    if matches!(ty, Ty::Shared(_)) {
        return "    vdrop_cell(a);\n".into();
    }
    let Ty::Array(elem) = ty else {
        return parts(prog, ty, &free);
    };
    let mut s = String::from("    if (a == NULL) return;\n");
    if let Some(each) = free(elem, "a->ptr[i]") {
        let _ = writeln!(s, "    for (int64_t i = 0; i < a->len; i++) {each}");
    }
    s.push_str("    if (a->ptr != (void *)(a + 1)) veree_free(a->ptr);\n    veree_free(a);\n");
    s
}

/// The code `act` gives for each part (field, or payload when its tag is
/// set) of `a`, a value of type `ty` that is not an array.
pub(crate) fn parts(prog: &TProgram, ty: &Ty, act: &dyn Fn(&Ty, &str) -> Option<String>) -> String {
    let free = |t: &Ty, v: &str| act(t, v).unwrap_or_default();
    let mut s = String::new();
    match ty {
        Ty::Secret(t) | Ty::Untrusted(t) | Ty::Measure(t, _) => {
            let _ = writeln!(s, "    {}", free(t, "a"));
        }
        Ty::Option(t) => {
            let some = free(t, "a.value");
            if !some.is_empty() {
                let _ = writeln!(s, "    if (a.tag == 1) {some}");
            }
        }
        Ty::Result(t, e) => {
            let (ok, err) = (free(t, "a.ok"), free(e, "a.err"));
            if !ok.is_empty() {
                let _ = writeln!(s, "    if (a.tag == 0) {ok}");
            }
            if !err.is_empty() {
                let _ = writeln!(s, "    if (a.tag == 1) {err}");
            }
        }
        Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => match prog.type_def(*id) {
            TypeDef::Struct { fields, .. } => {
                for f in fields {
                    let line = free(&f.ty, &format!("a.f_{}", f.name));
                    if !line.is_empty() {
                        let _ = writeln!(s, "    {line}");
                    }
                }
            }
            TypeDef::Sum { variants, .. } => {
                for (i, v) in variants.iter().enumerate() {
                    for f in &v.fields {
                        let line = free(&f.ty, &format!("a.u.v{i}.f_{}", f.name));
                        if !line.is_empty() {
                            let _ = writeln!(s, "    if (a.tag == {i}) {line}");
                        }
                    }
                }
            }
            TypeDef::Distinct { base, .. } => {
                let _ = writeln!(s, "    {}", free(base, "a"));
            }
        },
        _ => {}
    }
    s
}

/// The locals one block of the function owns, freed when it ends.
#[derive(Default)]
pub(crate) struct Scope {
    pub locals: Vec<LocalId>,
    /// The scope of a loop's body: `break` and `continue` leave it.
    pub is_loop: bool,
    /// Frees wait while it runs (aliases.rs).
    pub defers: bool,
}

impl FnGen<'_> {
    /// Whether values of `ty` own arrays that are freed here.
    pub(crate) fn dropped(&self, ty: &Ty) -> bool {
        self.frees && needs_drop(self.prog, ty)
    }

    /// `vdrop_T(value);` for a value of `ty` that holds an array or a
    /// string.
    pub(crate) fn drop_value(&mut self, ty: &Ty, value: &str) {
        if droppable(self.prog, ty) {
            let line = format!("{}({value});", drop_fn(self.prog, ty));
            self.line(&line);
        }
    }

    pub(crate) fn open_scope(&mut self, is_loop: bool) {
        self.scopes.push(Scope {
            locals: Vec::new(),
            is_loop,
            defers: false,
        });
    }

    /// Free the locals of the innermost scope, except `kept`, and leave it.
    pub(crate) fn close_scope(&mut self, kept: &[LocalId]) {
        self.flush_zeros();
        let Some(scope) = self.scopes.pop() else {
            return;
        };
        self.free_locals(&scope.locals, kept);
        if scope.defers {
            self.line("veree_defer_end();");
        }
    }

    /// Record that the innermost scope owns `local`.
    pub(crate) fn own(&mut self, local: LocalId) {
        let ty = self.f.locals[local.0 as usize].ty.clone();
        if !self.dropped(&ty) && !self.counts(&ty) {
            return;
        }
        if let Some(scope) = self.scopes.last_mut() {
            scope.locals.push(local);
        }
    }

    /// Free what the scopes being left own: all of them for `return`,
    /// those inside the innermost loop for `break` and `continue`.
    pub(crate) fn free_leaving(&mut self, all: bool) {
        // Not taken off the list: the path that does not jump zeroes
        // them where they belong.
        let pending = self.zeros.clone();
        self.flush_all_zeros();
        self.zeros = pending;
        let mut leaving = Vec::new();
        for s in self.scopes.iter().rev() {
            leaving.push((s.locals.clone(), s.defers));
            if s.is_loop && !all {
                break;
            }
        }
        for (locals, defers) in leaving {
            self.free_locals(&locals, &[]);
            if defers {
                self.line("veree_defer_end();");
            }
        }
    }

    fn free_locals(&mut self, locals: &[LocalId], kept: &[LocalId]) {
        for &l in locals.iter().rev() {
            let ty = self.f.locals[l.0 as usize].ty.clone();
            if kept.contains(&l) && !self.counts(&ty) {
                continue;
            }
            let name = self.local(l);
            self.drop_value(&ty, &name);
        }
    }

    /// A read of local `l` that moves it (`TProgram.moved`): its value,
    /// with zero left behind, in the local it is part of too.
    pub(crate) fn take(&mut self, id: TExprId, l: LocalId) -> Option<String> {
        if !self.frees {
            return None;
        }
        let owner = *self.prog.moved.get(&id)?;
        let ty = self.f.locals[l.0 as usize].ty.clone();
        if !needs_drop(self.prog, &ty) {
            return None;
        }
        let name = self.local(l);
        if self.shared.contains(&l) {
            let copy = crate::clone::clone_fn(self.prog, &ty);
            return Some(self.bind(&ty, &format!("{copy}({name})")));
        }
        let t = self.bind(&ty, &name);
        // Zeroed when the statement ends: what the statement has read of
        // the local so far may still be in the text of a later operand
        // (`made(v.ty, [v])`), which C runs after this point.
        // Each at the depth of C blocks it was moved at: a move in a
        // loop's head must not be zeroed only inside the loop's body.
        let zero = format!("{name} = ({}){{0}};", self.cty(&ty));
        self.zeros.push((self.indent, zero));
        if let Some(o) = owner {
            let oty = self.f.locals[o.0 as usize].ty.clone();
            let oname = self.local(o);
            let zero = format!("{oname} = ({}){{0}};", self.cty(&oty));
            self.zeros.push((self.indent, zero));
        }
        Some(t)
    }

    /// Zero the locals moved at this depth of C blocks or inside it: at
    /// the end of each statement, and before anything that may free them.
    pub(crate) fn flush_zeros(&mut self) {
        let depth = self.indent;
        let (now, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.zeros)
            .into_iter()
            .partition(|(d, _)| *d >= depth);
        self.zeros = later;
        for (_, z) in now {
            self.line(&z);
        }
    }

    /// Zero every local moved so far, on a path that leaves the blocks.
    fn flush_all_zeros(&mut self) {
        for (_, z) in std::mem::take(&mut self.zeros) {
            self.line(&z);
        }
    }

    /// The locals a block in a place that does not take its value gives
    /// as that value: they must outlive the block, so they are not freed
    /// at its end.
    pub(crate) fn tail_locals(&self, id: TExprId, out: &mut Vec<LocalId>) {
        match &self.prog.expr(id).kind {
            TExprKind::Local(l) if !self.prog.moved.contains_key(&id) => out.push(*l),
            TExprKind::Wrap(v) | TExprKind::Unwrap(v) | TExprKind::Refine(v) => {
                self.tail_locals(*v, out)
            }
            TExprKind::Block(items) => {
                if let Some(last) = items.last() {
                    self.tail_locals(*last, out);
                }
            }
            TExprKind::If(branches, els) => {
                for (_, b) in branches {
                    self.tail_locals(*b, out);
                }
                if let Some(b) = els {
                    self.tail_locals(*b, out);
                }
            }
            TExprKind::Match(_, arms) => {
                for a in arms {
                    self.tail_locals(a.body, out);
                }
            }
            TExprKind::Unsafe { lowered, .. } => self.tail_locals(*lowered, out),
            _ => {}
        }
    }
}

/// Whether `e` makes a new value, which it owns until something takes it.
pub(crate) fn fresh(prog: &TProgram, e: TExprId) -> bool {
    match &prog.expr(e).kind {
        TExprKind::Wrap(v) | TExprKind::Unwrap(v) | TExprKind::Refine(v) => fresh(prog, *v),
        TExprKind::Call(..)
        | TExprKind::Closure(Closure::Call(..))
        | TExprKind::Array(_)
        | TExprKind::Struct(_)
        | TExprKind::Variant(..)
        | TExprKind::Clone(_)
        | TExprKind::Slice(..)
        | TExprKind::System(..)
        | TExprKind::Task(TaskOp::Receive, _)
        | TExprKind::Pop(_) => true,
        _ => false,
    }
}

/// Whether `f` is the predicate of a refinement type, which the checks
/// of the backends call on values they keep.
pub(crate) fn is_predicate(prog: &TProgram, f: FnId) -> bool {
    prog.types
        .iter()
        .any(|t| matches!(t, TypeDef::Distinct { refine: Some(r), .. } if r.pred.0 == f.0))
}

/// Whether `e` is a place (a local, or a field or element of one) read
/// without moving it: given to a parameter that owns its value, as only a
/// contract does (the checker does not follow moves in contracts), it is
/// passed as a copy.
pub(crate) fn kept_place(prog: &TProgram, e: TExprId) -> bool {
    match &prog.expr(e).kind {
        TExprKind::Wrap(v) | TExprKind::Unwrap(v) | TExprKind::Refine(v) => kept_place(prog, *v),
        TExprKind::Local(_) => !prog.moved.contains_key(&e),
        TExprKind::Field(..) | TExprKind::Index(..) => true,
        _ => false,
    }
}
