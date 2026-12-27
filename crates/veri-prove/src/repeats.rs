//! A function without effects gives the same result for the same arguments.
//! Its calls are proved one by one, each with a result of its own; from
//! the second call on, the solver is told that each result is what one
//! function of the solver, `call_K`, gives for the arguments.

use crate::exec::{Exec, Scope};
use crate::sorts;
use veri_ast::tast::*;

/// What the solver knows of the calls of one function.
pub enum Made {
    /// One call, with these arguments and this result: nothing yet.
    Once(Vec<String>, String),
    /// `call_K` is declared, and each call so far is stated with it.
    Stated,
}

/// Whether the solver knows a value of `ty` by the value alone: it holds
/// no array and no cell, which are references.
fn known(prog: &TProgram, ty: &Ty) -> bool {
    match sorts::resolve_distinct(prog, ty) {
        Ty::I32 | Ty::I64 | Ty::F64 | Ty::Bool | Ty::Str | Ty::Unit => true,
        ty => {
            sorts::is_datatype(&ty)
                && !sorts::reaches_array(prog, &ty)
                && (0..sorts::tags(prog, &ty)).all(|tag| {
                    let fields = sorts::field_types(prog, &ty, tag);
                    fields.iter().all(|t| known(prog, t))
                })
        }
    }
}

impl Exec<'_> {
    /// The call of `fid` with `args` gave `result`.
    pub fn repeated(&mut self, fid: FnId, args: &[String], result: &str) {
        let callee = self.prog.func(fid);
        let params = callee.params.iter();
        let types: Vec<&Ty> = params.map(|p| &callee.locals[p.0 as usize].ty).collect();
        let plain = callee.effects.is_empty()
            && !callee.modes.contains(&ParamMode::Mut)
            && !types.is_empty()
            && types.iter().all(|t| known(self.prog, t))
            && known(self.prog, &callee.ret);
        if !plain {
            return;
        }
        // Under a binder the call is one for each value of the variable,
        // which facts stated later could not name.
        let free = !self.scopes.iter().any(|s| matches!(s, Scope::Bind { .. }));
        if free && !self.made.contains_key(&fid.0) {
            let once = Made::Once(args.to_vec(), result.to_string());
            self.made.insert(fid.0, once);
            return;
        }
        let name = format!("call_{}", fid.0);
        let fact = |args: &[String], r: &str| format!("(= {r} ({name} {}))", args.join(" "));
        let before = self.made.insert(fid.0, Made::Stated);
        if !matches!(before, Some(Made::Stated)) {
            let sorts: Vec<String> = types.iter().map(|t| sorts::sort(self.prog, t)).collect();
            let ret = sorts::sort(self.prog, &callee.ret);
            let sorts = sorts.join(" ");
            self.smt
                .tell(&format!("(declare-fun {name} ({sorts}) {ret})"));
        }
        if let Some(Made::Once(args, r)) = before {
            self.smt.tell(&format!("(assert {})", fact(&args, &r)));
        }
        let fact = fact(args, result);
        if free {
            self.smt.tell(&format!("(assert {fact})"));
        } else {
            self.assume(fact);
        }
    }
}
