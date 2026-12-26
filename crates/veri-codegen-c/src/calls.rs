//! Calls of Veri functions: the wrapper `v_NAME` with the call's place,
//! `&mut` arguments as pointers to their places, new values lent to the
//! call freed after it, and places a contract gives to an owning
//! parameter passed as copies (drops.rs).

use crate::FnGen;
use veri_ast::tast::*;
use veri_diagnostics::Span;

impl FnGen<'_> {
    pub(crate) fn call(&mut self, f: FnId, args: &[TExprId], ty: &Ty, span: Span) -> String {
        let mut values = vec![self.loc(span)];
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
                let v = self.expr(*a);
                let aty = self.prog.expr(*a).ty.clone();
                if mode == ParamMode::Shared
                    && self.dropped(&aty)
                    && crate::drops::fresh(self.prog, *a)
                {
                    // A new value lent to the call: freed after it.
                    let v = self.bind(&aty, &v);
                    lent.push((aty, v.clone()));
                    values.push(v);
                } else if mode == ParamMode::Owned
                    && !self.prog.owned.is_empty()
                    && crate::drops::needs_drop(self.prog, &aty)
                    && (self.predicate || crate::drops::kept_place(self.prog, *a))
                {
                    let clone = crate::clone::clone_fn(self.prog, &aty);
                    values.push(format!("{clone}({v})"));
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
        let out = self.bind(ty, &call);
        for (aty, v) in lent {
            self.drop_value(&aty, &v);
        }
        out
    }
}
