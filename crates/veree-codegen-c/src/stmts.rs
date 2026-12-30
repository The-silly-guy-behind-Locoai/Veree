//! Statements and block expressions. [`FnGen::emit_into`] emits an
//! expression as statements, storing its value in `dest` when given.

use crate::counts::{How, MARK};
use crate::exprs::{arith_symbol, int_suffix};
use crate::{FnGen, bare, c_string};
use veree_ast::tast::*;

impl FnGen<'_> {
    pub fn emit_into(&mut self, id: TExprId, dest: Option<&str>) {
        let e = self.prog.expr(id);
        let span = e.span;
        // A `()` or `!` value is never stored.
        let dest = if matches!(e.ty, Ty::Unit | Ty::Never) {
            None
        } else {
            dest
        };
        match &e.kind {
            TExprKind::Block(items) => {
                self.line("{");
                self.indent += 1;
                self.open_scope(false);
                for (i, item) in items.iter().enumerate() {
                    let to = if i + 1 == items.len() { dest } else { None };
                    let pooled = self.pooled;
                    self.emit_into(*item, to);
                    self.flush_zeros();
                    let ends = self.prog.expr(*item).ty == Ty::Never;
                    if to.is_none() && !ends && self.pooled != pooled {
                        self.drain();
                    }
                }
                let mut kept = Vec::new();
                if dest.is_some() {
                    self.tail_locals(id, &mut kept);
                }
                self.hold_dest(id, dest);
                self.close_scope(&kept);
                self.indent -= 1;
                self.line("}");
            }
            TExprKind::If(branches, else_block) => self.if_chain(branches, *else_block, dest),
            TExprKind::Unsafe { lowered, .. } => self.emit_into(*lowered, dest),
            TExprKind::Match(scrutinee, arms) => self.match_arms(*scrutinee, arms, dest),
            TExprKind::Loop {
                kind,
                invariants,
                decreases,
                body,
            } => {
                self.loop_depth(1);
                self.loop_stmt(kind, invariants, decreases.as_ref(), *body);
                self.loop_depth(-1);
            }
            TExprKind::Let(local, v) => {
                self.watch(&[*v]);
                let value = self.expr(*v);
                let ty = self.f.locals[local.0 as usize].ty.clone();
                let name = self.local(*local);
                let line = if self.erased.is_empty() {
                    format!("{} {name} = {value};", self.cty(&ty))
                } else {
                    // Erased checks can leave a local only they read.
                    format!("{} {name} = {value}; (void){name};", self.cty(&ty))
                };
                self.line(&line);
                self.count(&ty, &name, How::Keep);
                self.flush_zeros();
                self.own(*local);
            }
            TExprKind::Assign(target, op, v) => self.assign(id, *target, *op, *v),
            TExprKind::Return(v) => self.return_stmt(*v, span),
            TExprKind::Scope(body) if self.threads.is_some() => self.scope_thread(*body, span),
            TExprKind::Scope(body) => self.emit_into(*body, None),
            TExprKind::Spawn(body) if self.threads.is_some() => self.spawn_thread(id, *body, span),
            TExprKind::Spawn(body) => self.spawn(*body, span),
            TExprKind::Break => {
                self.free_leaving(false);
                self.leave_scopes(false, span);
                self.line("break;");
            }
            TExprKind::Todo => {
                let line = format!(
                    "veree_trap({}, {});",
                    self.loc(span),
                    c_string(TODO_REACHED)
                );
                self.line(&line);
            }
            TExprKind::Continue => {
                self.free_leaving(false);
                self.leave_scopes(false, span);
                self.line("continue;");
            }
            TExprKind::Assert(c) if !self.keeps(Check::Contract(c.cond)) => {}
            TExprKind::Assert(c) => {
                self.watch(&[c.cond]);
                self.spec_begin();
                let cond = self.expr(c.cond);
                let msg = c_string(&c.failure());
                let line = format!("veree_check({cond}, {}, {msg});", self.loc(span));
                self.line(&line);
                self.spec_end();
            }
            _ => {
                self.watch(&[id]);
                let value = self.expr(id);
                if let Some(d) = dest {
                    self.line(&format!("{d} = {value};"));
                } else if self.dropped(&e.ty) && crate::drops::fresh(self.prog, id) {
                    // A new value nothing takes.
                    let ty = e.ty.clone();
                    self.drop_value(&ty, &value);
                }
            }
        }
    }

    /// `return`: the value is read, and its strings counted, before what
    /// it may read is freed.
    fn return_stmt(&mut self, v: Option<TExprId>, span: veree_diagnostics::Span) {
        let mut value = "0".to_string();
        let ty = v.map_or(Ty::Unit, |v| self.prog.expr(v).ty.clone());
        if let Some(v) = v {
            self.watch(&[v]);
            value = self.expr(v);
            if self.frees || self.counts(&ty) {
                value = self.bind(&ty, &value);
            }
            self.count(&ty, &value, How::Keep);
        }
        self.free_leaving(true);
        self.leave_scopes(true, span);
        if self.pooled > 0 {
            self.drain_to(MARK);
        }
        self.count(&ty, &value, How::Give);
        self.line(&format!("return {value};"));
    }

    fn if_chain(
        &mut self,
        branches: &[(TExprId, TExprId)],
        else_block: Option<TExprId>,
        dest: Option<&str>,
    ) {
        let Some(((cond, block), rest)) = branches.split_first() else {
            if let Some(b) = else_block {
                self.emit_into(b, dest);
            }
            return;
        };
        self.watch(&[*cond]);
        let c = self.expr(*cond);
        self.line(&format!("if ({}) {{", bare(&c)));
        self.indent += 1;
        self.emit_into(*block, dest);
        self.indent -= 1;
        if rest.is_empty() && else_block.is_none() {
            self.line("}");
            return;
        }
        self.line("} else {");
        self.indent += 1;
        self.if_chain(rest, else_block, dest);
        self.indent -= 1;
        self.line("}");
    }

    /// `target op= value`: the target's indices first, then the value, then
    /// the bounds checks, then the store.
    fn assign(&mut self, id: TExprId, target: TExprId, op: Option<ArithOp>, value: TExprId) {
        self.watch(&[target, value]);
        let mut checks = Vec::new();
        let lvalue = self.place(target, &mut checks);
        let mut v = self.expr(value);
        for (index, base, loc) in checks {
            self.line(&format!("veree_index({index}, {base}->len, {loc});"));
        }
        let full = self.prog.expr(target).ty.clone();
        if op.is_none() && (self.dropped(&full) || self.counts(&full)) {
            // The value it replaces has no other owner.
            v = self.bind(&full, &v);
            self.count(&full, &v, How::Keep);
            self.flush_zeros();
            self.drop_value(&full, &lvalue);
        }
        let ty = self.prog.base(&full);
        let span = self.prog.expr(target).span;
        let new_value = match op {
            None => v,
            Some(op) if ty == Ty::F64 => match op {
                ArithOp::Rem => format!("fmod({lvalue}, {v})"),
                _ => format!("{lvalue} {} {v}", arith_symbol(op)),
            },
            Some(op) if !self.keeps(Check::Op(id)) => {
                let cty = self.cty(&ty);
                format!("({cty})({lvalue} {} {v})", arith_symbol(op))
            }
            Some(op) => {
                let name = match op {
                    ArithOp::Add => "add",
                    ArithOp::Sub => "sub",
                    ArithOp::Mul => "mul",
                    ArithOp::Div => "div",
                    ArithOp::Rem => "rem",
                };
                format!(
                    "veree_{name}_{}({lvalue}, {v}, {})",
                    int_suffix(&ty),
                    self.loc(span)
                )
            }
        };
        self.line(&format!("{lvalue} = {new_value};"));
        // `p += 1` on a refinement type: check the new value.
        if op.is_some() && self.keeps(Check::Refine(id)) {
            let at = self.prog.expr(id).span;
            self.refine_check(&full, &lvalue, at);
        }
    }

    /// Check `value` against the predicate of refinement type `ty`, with
    /// the interpreter's message.
    pub fn refine_check(&mut self, ty: &Ty, value: &str, span: veree_diagnostics::Span) {
        if let Some(r) = self.prog.refinement(ty) {
            let loc = self.loc(span);
            let msg = format!(
                "refinement of `{}` failed: {}",
                self.prog.ty_name(ty),
                r.text
            );
            let call = format!(
                "v_{}({loc}, veree_depth, {value})",
                crate::fn_c_name(self.prog, r.pred)
            );
            self.line(&format!("veree_check({call}, {loc}, {});", c_string(&msg)));
        }
    }

    /// The C lvalue of a place, evaluating its indices into temporaries and
    /// recording the bounds checks (index, array, location) to perform.
    pub(crate) fn place(
        &mut self,
        id: TExprId,
        checks: &mut Vec<(String, String, String)>,
    ) -> String {
        let e = self.prog.expr(id);
        let span = e.span;
        match &e.kind {
            TExprKind::Local(l) => self.local(*l),
            TExprKind::Field(base, i) => {
                let base_ty = self.prog.expr(*base).ty.clone();
                let b = self.place(*base, checks);
                format!("{b}.f_{}", self.field_name(&base_ty, *i))
            }
            TExprKind::Index(base, index) => {
                let b = self.place(*base, checks);
                let i = self.expr(*index);
                let i = self.bind(&Ty::I64, &i);
                if self.keeps(Check::Op(id)) {
                    checks.push((i.clone(), b.clone(), self.loc(span)));
                }
                format!("{b}->ptr[{i}]")
            }
            _ => unreachable!("checked program: assignment to a place"),
        }
    }
}
