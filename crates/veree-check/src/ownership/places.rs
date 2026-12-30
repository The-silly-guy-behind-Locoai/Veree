//! Places in calls: which local an argument belongs to, and the rule
//! that a value lent with `&mut`, or moved, reaches a call through one
//! argument only.

use super::{Pass, Path, is_copy};
use veree_ast::tast::*;
use veree_ast::walk::children;
use veree_diagnostics::codes;

/// Two places overlap unless they differ in a field at some step; any two
/// elements may be the same one.
fn overlap((a, pa): (LocalId, &[Option<u32>]), (b, pb): (LocalId, &[Option<u32>])) -> bool {
    let mut steps = pa.iter().zip(pb);
    a == b && !steps.any(|(x, y)| matches!((x, y), (Some(x), Some(y)) if x != y))
}

impl Pass<'_> {
    /// In one call, a value lent with `&mut`, or moved, is not also lent
    /// or moved through another argument: then no two parameters share an
    /// array, except two `&` ones.
    pub(super) fn exclusive(&mut self, args: &[TExprId], modes: &[ParamMode]) {
        let paths: Vec<Option<Path>> = args.iter().map(|a| self.path(*a)).collect();
        // How each argument holds its root: lent mutably, moved, lent, or
        // only read (a copied value, computed before the call).
        let holds: Vec<u8> = args
            .iter()
            .zip(modes)
            .map(|(a, m)| match m {
                ParamMode::Mut => 2,
                ParamMode::Owned if !is_copy(self.prog, &self.prog.expr(*a).ty) => 2,
                ParamMode::Shared => 1,
                ParamMode::Owned => 0,
            })
            .collect();
        for i in 0..args.len() {
            for j in 0..i {
                let (Some((a, pa)), Some((b, pb))) = (&paths[i], &paths[j]) else {
                    continue;
                };
                if overlap((*a, pa), (*b, pb))
                    && holds[i].max(holds[j]) == 2
                    && holds[i].min(holds[j]) >= 1
                {
                    let name = self.name(*a).to_string();
                    let span = self.prog.expr(args[i]).span;
                    self.error(
                        codes::BAD_BORROW,
                        span,
                        format!("`{name}` is passed twice in the same call, and one of them changes or takes it"),
                        "while a call may change or own a value, nothing else can see it; pass a copy with `.clone()`".into(),
                    );
                }
            }
        }
    }

    /// The operands of `id` are looked at together, once all are
    /// evaluated. So where one is a place with an array in it, or one lent
    /// with `&mut`, none after it changes or takes that place on the way:
    /// `show(&b.xs, change(&mut b))` has no one meaning.
    pub(super) fn steady(&mut self, id: TExprId) {
        let parts: Vec<(TExprId, bool)> = match &self.prog.expr(id).kind {
            TExprKind::Call(f, args) => {
                let modes = &self.prog.func(*f).modes;
                let lent = modes.iter().map(|m| *m == ParamMode::Mut);
                args.iter().copied().zip(lent).collect()
            }
            TExprKind::Push(..)
            | TExprKind::Index(..)
            | TExprKind::Slice(..)
            | TExprKind::Join(..)
            | TExprKind::Compare(..)
            | TExprKind::Chain(..)
            | TExprKind::Closure(_)
            | TExprKind::Task(..) => {
                let parts = children(self.prog, id).into_iter();
                parts.map(|c| (c, false)).collect()
            }
            _ => return,
        };
        for i in 1..parts.len() {
            let later = parts[i].0;
            let held = parts[..i].iter().find_map(|(e, lent)| {
                let keeps = *lent || !is_copy(self.prog, &self.prog.expr(*e).ty);
                let place = self.path(*e).filter(|_| keeps)?;
                self.changes(later, &place).then_some(place.0)
            });
            if let Some(l) = held {
                let name = self.name(l).to_string();
                self.error(
                    codes::BAD_BORROW,
                    self.prog.expr(later).span,
                    format!("this changes or takes `{name}`, which is already in use to its left"),
                    "do this first, with `let`, and use its result here".into(),
                );
            }
        }
    }

    /// Whether running `e` changes, lends with `&mut` or takes a place
    /// that overlaps `held`.
    fn changes(&self, e: TExprId, held: &Path) -> bool {
        let hits = |p: TExprId| {
            self.path(p)
                .is_some_and(|(l, steps)| overlap((l, &steps), (held.0, &held.1)))
        };
        let itself = match &self.prog.expr(e).kind {
            TExprKind::Local(_) => self.moved.iter().any(|(id, _)| *id == e) && hits(e),
            TExprKind::Pop(place) | TExprKind::Push(place, _) | TExprKind::Assign(place, _, _) => {
                hits(*place)
            }
            TExprKind::Call(f, args) => args
                .iter()
                .zip(&self.prog.func(*f).modes)
                .any(|(a, m)| *m == ParamMode::Mut && hits(*a)),
            _ => false,
        };
        // An argument that is itself a place is `exclusive`'s to check.
        itself
            || children(self.prog, e)
                .into_iter()
                .any(|c| self.changes(c, held))
    }

    /// A place as its root local and the steps from it: a field number,
    /// or `None` for an element.
    fn path(&self, id: TExprId) -> Option<Path> {
        match &self.prog.expr(id).kind {
            TExprKind::Field(base, k) => {
                let (l, mut steps) = self.path(*base)?;
                steps.push(Some(*k));
                Some((l, steps))
            }
            TExprKind::Index(base, _) => {
                let (l, mut steps) = self.path(*base)?;
                steps.push(None);
                Some((l, steps))
            }
            TExprKind::Unwrap(base) => self.path(*base),
            // A loop variable or `match` binding stands for part of its
            // root, which part is not known.
            _ => Some((self.root(id)?, Vec::new())),
        }
    }

    /// The local a place (`x`, `x.f`, `x[i]`) belongs to, following loop
    /// variables and `match` bindings to what they are part of.
    pub(super) fn root(&self, id: TExprId) -> Option<LocalId> {
        let mut l = match &self.prog.expr(id).kind {
            TExprKind::Local(l) => *l,
            TExprKind::Field(base, _) | TExprKind::Index(base, _) | TExprKind::Unwrap(base) => {
                return self.root(*base);
            }
            _ => return None,
        };
        while let Some(p) = self.parent[l.0 as usize] {
            l = p;
        }
        Some(l)
    }
}
