//! Places in calls: which local an argument belongs to, and the rule
//! that a value lent with `&mut`, or moved, reaches a call through one
//! argument only.

use super::{Pass, Path, is_copy};
use veri_ast::tast::*;
use veri_diagnostics::codes;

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
                // Two places overlap unless they differ in a field at some
                // step; any two elements may be the same one.
                let apart = pa
                    .iter()
                    .zip(pb)
                    .any(|(x, y)| matches!((x, y), (Some(x), Some(y)) if x != y));
                if a == b && !apart && holds[i].max(holds[j]) == 2 && holds[i].min(holds[j]) >= 1 {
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
