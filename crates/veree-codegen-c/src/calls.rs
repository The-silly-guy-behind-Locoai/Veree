//! Calls of Veree functions: the wrapper `v_NAME` with the call's place,
//! `&mut` arguments as pointers to their places, new values lent to the
//! call freed after it, and places a contract gives to an owning
//! parameter passed as copies (drops.rs).

use crate::FnGen;
use veree_ast::tast::*;
use veree_diagnostics::Span;

impl FnGen<'_> {
    pub(crate) fn call(&mut self, f: FnId, args: &[TExprId], ty: &Ty, span: Span) -> String {
        let mut values = vec![self.loc(span), "veree_depth".into()];
        let mut lent = Vec::new();
        let modes = self.prog.func(f).modes.clone();
        for (a, mode) in args.iter().zip(modes) {
            if mode == ParamMode::Mut {
                // A local or a field of one: no checks to run.
                let place = match self.prog.expr(*a).kind {
                    TExprKind::Unwrap(inner) => inner,
                    _ => *a,
                };
                let lvalue = self.place(place, &mut Vec::new());
                values.push(format!("&{lvalue}"));
            } else {
                if mode == ParamMode::Owned {
                    let v = self.given(*a);
                    values.push(v);
                    continue;
                }
                let v = self.expr(*a);
                let aty = self.prog.expr(*a).ty.clone();
                if mode == ParamMode::Shared
                    && self.dropped(&aty)
                    && let Some(whole) = self.new_of(*a)
                {
                    // A new value lent to the call: freed after it.
                    lent.push(whole);
                    values.push(v);
                } else {
                    values.push(v);
                }
            }
        }
        let call = format!(
            "v_{}({})",
            crate::fn_c_name(self.prog, f),
            values.join(", ")
        );
        let out = self.made(ty, &call);
        for (aty, v) in lent {
            self.drop_value(&aty, &v);
        }
        out
    }

    /// `e` as a value someone else will own: an argument, or a part of a
    /// new value. A place that is only read, as in a contract, is copied:
    /// both would free it otherwise.
    pub(crate) fn given(&mut self, e: TExprId) -> String {
        let v = self.expr(e);
        let ty = self.prog.expr(e).ty.clone();
        if !self.prog.owned.is_empty()
            && crate::drops::needs_drop(self.prog, &ty)
            && (self.predicate || crate::drops::kept_place(self.prog, e))
        {
            let copy = format!("{}({v})", crate::clone::clone_fn(self.prog, &ty));
            let copy = self.bind(&ty, &copy);
            self.after_copy(e);
            return copy;
        }
        v
    }
}
