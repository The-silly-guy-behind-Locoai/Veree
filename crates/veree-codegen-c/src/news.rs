//! New values that own arrays and are only read: `made().len`,
//! `made().names[0]`, `f(&made().names)`. Nothing else frees one, so the
//! code that reads it does, once the part it wants is read.

use crate::FnGen;
use crate::counts::How;
use crate::drops::{fresh, needs_drop};
use veree_ast::tast::*;

impl FnGen<'_> {
    /// The new value, freed by this function, that `e` is or is a part of.
    fn new_whole(&self, e: TExprId) -> Option<TExprId> {
        let x = self.prog.expr(e);
        if fresh(self.prog, e) {
            return self.dropped(&x.ty).then_some(e);
        }
        match &x.kind {
            TExprKind::Field(b, _)
            | TExprKind::Index(b, _)
            | TExprKind::Wrap(b)
            | TExprKind::Unwrap(b)
            | TExprKind::Refine(b) => self.new_whole(*b),
            _ => None,
        }
    }

    /// Remember the C name of a new value that a reader may have to free.
    pub(crate) fn note_new(&mut self, e: TExprId, value: &str) {
        if fresh(self.prog, e) && self.dropped(&self.prog.expr(e).ty) {
            self.news.insert(e, value.to_string());
        }
    }

    /// The type and C name of the new value `e` is or is a part of. One
    /// that owns no array was read already, and the new value freed then.
    pub(crate) fn new_of(&self, e: TExprId) -> Option<(Ty, String)> {
        if !needs_drop(self.prog, &self.prog.expr(e).ty) {
            return None;
        }
        let whole = self.new_whole(e)?;
        let name = self.news.get(&whole)?.clone();
        Some((self.prog.expr(whole).ty.clone(), name))
    }

    /// After `read`, of type `ty`, was read from `from`: free the new
    /// value that is part of, unless what was read owns arrays of it.
    pub(crate) fn after_read(&mut self, from: TExprId, ty: &Ty, read: String) -> String {
        let Some((whole, name)) = self.new_of(from) else {
            return read;
        };
        if needs_drop(self.prog, ty) {
            return read;
        }
        let t = self.bind(ty, &read);
        self.count(ty, &t, How::Hold);
        self.drop_value(&whole, &name);
        t
    }

    /// After a copy of `from` was made: free the new value it is part of.
    pub(crate) fn after_copy(&mut self, from: TExprId) {
        if let Some((whole, name)) = self.new_of(from) {
            self.drop_value(&whole, &name);
        }
    }

    /// A string in `part` of a new value of type `whole` that owns arrays
    /// is kept by it; one that does not is only copied (counts.rs).
    pub(crate) fn keep_part(&mut self, whole: &Ty, ty: &Ty, part: &str) {
        if crate::drops::needs_drop(self.prog, whole) {
            self.count(ty, part, How::Keep);
        }
    }
}
