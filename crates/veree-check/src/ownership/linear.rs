//! Linear values in the ownership pass. A local that holds a linear value
//! is *live* until the value is moved. A live local at a `return`, at the
//! end of the function, or at the end of a loop iteration (if declared in
//! the loop) would drop its value: that is V0138. Functions in the linear
//! type's own `impl` block may drop values of that type; they are how a
//! value is finally used up (`Tx.commit(t)`).

use super::{Pass, State};
use veree_ast::tast::*;
use veree_diagnostics::{Span, codes};

impl Pass<'_> {
    /// Whether a local of type `ty` must be used up here.
    fn tracked(&self, ty: &Ty) -> bool {
        if !self.prog.is_linear(ty) {
            return false;
        }
        // `Tx.commit` may drop a `Tx`.
        let owner = match ty {
            Ty::Struct(id) | Ty::Sum(id) => self.prog.type_def(*id).name(),
            _ => return true,
        };
        let owner = owner.split('[').next().unwrap_or(owner);
        let f = self.f.name.split('[').next().unwrap_or(&self.f.name);
        f.rsplit_once('.').is_none_or(|(o, _)| o != owner)
    }

    /// Local `l` gets a value at `span`.
    pub(super) fn hold(&mut self, l: LocalId, span: Span) {
        let ty = self.f.locals[l.0 as usize].ty.clone();
        if !self.tracked(&ty) {
            return;
        }
        if self.state.live.contains_key(&l) && !self.state.dead {
            let name = self.name(l).to_string();
            self.error(
                codes::LINEAR,
                span,
                format!("assigning to `{name}` drops the linear value it holds"),
                format!("use up `{name}` first, by passing it to a function that takes it"),
            );
        }
        self.state.live.insert(l, span);
    }

    /// Report each live local in `which` as dropped.
    fn dropped(&mut self, which: Vec<(LocalId, Span)>, when: &str) {
        for (l, span) in which {
            let name = self.name(l).to_string();
            let ty = self.prog.ty_name(&self.f.locals[l.0 as usize].ty);
            self.error(
                codes::LINEAR,
                span,
                format!("`{name}` holds a linear {ty}, which is dropped {when}"),
                format!("use it up exactly once: pass `{name}` to a function that takes it, or return it"),
            );
            self.state.live.remove(&l);
        }
    }

    /// At a `return` or the end of the function (`at`): nothing may stay
    /// live.
    pub(super) fn leave_function(&mut self, at: Span) {
        if self.state.dead {
            return;
        }
        let live: Vec<(LocalId, Span)> = self.state.live.keys().map(|l| (*l, at)).collect();
        self.dropped(live, "when the function ends here");
    }

    /// Where the function ends when it runs off its body: its last line.
    pub(super) fn body_end(&self) -> Span {
        match &self.prog.expr(self.f.body).kind {
            TExprKind::Block(items) if !items.is_empty() => {
                self.prog.expr(items[items.len() - 1]).span
            }
            _ => self.prog.expr(self.f.body).span,
        }
    }

    /// At the end of a loop iteration: locals declared inside the loop may
    /// not stay live.
    pub(super) fn leave_iteration(&mut self, outer: &[LocalId]) {
        let live: Vec<(LocalId, Span)> = self
            .state
            .live
            .iter()
            .filter(|(l, _)| !outer.contains(l))
            .map(|(l, s)| (*l, *s))
            .collect();
        self.dropped(live, "at the end of each loop iteration");
    }

    /// An array of linear values anywhere among the locals.
    pub(super) fn check_linear_arrays(&mut self) {
        for (i, local) in self.f.locals.iter().enumerate() {
            if crate::linear::linear_in_array(self.prog, &local.ty) {
                let msg = format!("`{}` is an array of linear values", local.name);
                let _ = i;
                self.diags.push(
                    veree_diagnostics::Diagnostic::new(codes::LINEAR, self.f.span, msg).with_hint(
                        "an array can drop its elements; keep linear values in their own variables",
                    ),
                );
            }
        }
    }
}

/// Live locals after two paths meet: live on either.
pub(super) fn join_live(a: &mut State, b: &State) {
    for (l, s) in &b.live {
        a.live.entry(*l).or_insert(*s);
    }
}
