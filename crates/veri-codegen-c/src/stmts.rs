//! Statements and block expressions. [`FnGen::emit_into`] emits an
//! expression as statements, storing its value in `dest` when given.

use crate::exprs::{arith_symbol, int_suffix};
use crate::{FnGen, bare, c_string};
use veri_ast::tast::*;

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
                for (i, item) in items.iter().enumerate() {
                    let last = i + 1 == items.len();
                    self.emit_into(*item, if last { dest } else { None });
                }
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
            }
            TExprKind::Assign(target, op, v) => self.assign(id, *target, *op, *v),
            TExprKind::Return(v) => match v {
                Some(v) => {
                    let value = self.expr(*v);
                    self.leave_scopes(true, span);
                    self.line(&format!("return {value};"));
                }
                None => {
                    self.leave_scopes(true, span);
                    self.line("return 0;");
                }
            },
            TExprKind::Scope(body) if self.threads.is_some() => self.scope_thread(*body, span),
            TExprKind::Scope(body) => self.emit_into(*body, None),
            TExprKind::Spawn(body) if self.threads.is_some() => self.spawn_thread(id, *body, span),
            TExprKind::Spawn(body) => self.spawn(*body, span),
            TExprKind::Break => {
                self.leave_scopes(false, span);
                self.line("break;");
            }
            TExprKind::Todo => {
                let line = format!("veri_trap({}, {});", self.loc(span), c_string(TODO_REACHED));
                self.line(&line);
            }
            TExprKind::Continue => {
                self.leave_scopes(false, span);
                self.line("continue;");
            }
            TExprKind::Assert(c) if !self.keeps(Check::Contract(c.cond)) => {}
            TExprKind::Assert(c) => {
                self.spec_begin();
                let cond = self.expr(c.cond);
                let msg = c_string(&c.failure());
                let line = format!("veri_check({cond}, {}, {msg});", self.loc(span));
                self.line(&line);
                self.spec_end();
            }
            _ => {
                let value = self.expr(id);
                if let Some(d) = dest {
                    self.line(&format!("{d} = {value};"));
                }
            }
        }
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

    fn match_arms(&mut self, scrutinee: TExprId, arms: &[TArm], dest: Option<&str>) {
        let sty = self.prog.expr(scrutinee).ty.clone();
        let value = self.expr(scrutinee);
        let s = self.bind(&sty, &value);
        for (i, arm) in arms.iter().enumerate() {
            let last = i + 1 == arms.len();
            let opener = match (&arm.pattern, i, last) {
                (_, 0, true) | (TPattern::Wildcard, _, _) => {
                    if i == 0 {
                        "{".to_string()
                    } else {
                        "} else {".to_string()
                    }
                }
                (TPattern::Tag { tag, .. }, 0, false) => format!("if ({s}.tag == {tag}) {{"),
                (TPattern::Tag { tag, .. }, _, false) => {
                    format!("}} else if ({s}.tag == {tag}) {{")
                }
                (TPattern::Tag { .. }, _, true) => "} else {".to_string(),
            };
            self.line(&opener);
            self.indent += 1;
            if let TPattern::Tag { tag, bindings } = &arm.pattern {
                for (field, local) in bindings {
                    let source = self.variant_field(&sty, &s, *tag, *field);
                    let ty = self.f.locals[local.0 as usize].ty.clone();
                    let name = self.local(*local);
                    let line = format!("{} {name} = {source}; (void){name};", self.cty(&ty));
                    self.line(&line);
                }
            }
            self.emit_into(arm.body, dest);
            self.indent -= 1;
        }
        self.line("}");
    }

    /// The C expression for field `field` of variant `tag` of `s`.
    fn variant_field(&self, sty: &Ty, s: &str, tag: u32, field: u32) -> String {
        match sty {
            Ty::Option(_) => format!("{s}.value"),
            Ty::Result(..) if tag == 0 => format!("{s}.ok"),
            Ty::Result(..) => format!("{s}.err"),
            Ty::Sum(id) => {
                let TypeDef::Sum { variants, .. } = self.prog.type_def(*id) else {
                    unreachable!("sum id")
                };
                let name = &variants[tag as usize].fields[field as usize].name;
                format!("{s}.u.v{tag}.f_{name}")
            }
            _ => unreachable!("match on a variant type"),
        }
    }

    fn loop_stmt(
        &mut self,
        kind: &TLoop,
        invariants: &[TContract],
        decreases: Option<&TContract>,
        body: TExprId,
    ) {
        self.line("{");
        self.indent += 1;
        let decreases = decreases.filter(|c| self.keeps(Check::Contract(c.cond)));
        let measure = decreases.map(|_| {
            let (has, prev) = (self.temp(), self.temp());
            self.line(&format!("bool {has} = false;"));
            self.line(&format!("int64_t {prev} = 0;"));
            (has, prev)
        });
        match kind {
            TLoop::Forever | TLoop::While(_) => self.line("for (;;) {"),
            TLoop::Range { var, lo, hi } => {
                let ty = self.prog.expr(*lo).ty.clone();
                let lo = self.expr(*lo);
                let lo = self.bind(&ty, &lo);
                let hi = self.expr(*hi);
                let hi = self.bind(&ty, &hi);
                let v = self.local(*var);
                let cty = self.cty(&ty);
                self.line(&format!("for ({cty} {v} = {lo}; {v} < {hi}; {v}++) {{"));
            }
            TLoop::Each { array, .. } => {
                let ty = self.prog.expr(*array).ty.clone();
                let a = self.expr(*array);
                let a = self.bind(&ty, &a);
                // The length is read once; each element is read (and
                // bounds-checked) when its turn comes.
                let (k, n) = (self.temp(), self.temp());
                let loc = self.loc(self.prog.expr(*array).span);
                self.line(&format!("int64_t {n} = {a}->len;"));
                self.line(&format!("for (int64_t {k} = 0; {k} < {n}; {k}++) {{"));
                if let TLoop::Each { var, .. } = kind {
                    let Ty::Array(elem) = &ty else {
                        unreachable!("for-each over an array")
                    };
                    let read = if self.keeps(Check::Element(*array)) {
                        format!("{a}->ptr[veri_index({k}, {a}->len, {loc})]")
                    } else {
                        format!("{a}->ptr[{k}]")
                    };
                    let line = format!("{} {} = {read};", self.cty(elem), self.local(*var));
                    self.indent += 1;
                    self.line(&line);
                    self.indent -= 1;
                }
            }
        }
        self.indent += 1;
        if let TLoop::While(cond) = kind {
            let c = self.expr(*cond);
            self.line(&format!("if (!{c}) break;"));
        }
        let erased = self.erased;
        self.spec_begin();
        for c in invariants
            .iter()
            .filter(|c| !erased.contains(&Check::Contract(c.cond)))
        {
            let cond = self.expr(c.cond);
            let msg = c_string(&format!("invariant failed: {}", c.text));
            let line = format!("veri_check({cond}, {}, {msg});", self.loc(c.span));
            self.line(&line);
        }
        if let (Some(c), Some((has, prev))) = (decreases, &measure) {
            let m = self.expr(c.cond);
            let text = c_string(&c.text);
            let line = format!(
                "veri_decreases({m}, &{has}, &{prev}, {}, {text});",
                self.loc(c.span)
            );
            self.line(&line);
        }
        self.spec_end();
        self.count_step();
        self.emit_into(body, None);
        self.indent -= 1;
        self.line("}");
        self.indent -= 1;
        self.line("}");
    }

    /// `target op= value`: the target's indices first, then the value, then
    /// the bounds checks, then the store.
    fn assign(&mut self, id: TExprId, target: TExprId, op: Option<ArithOp>, value: TExprId) {
        let mut checks = Vec::new();
        let lvalue = self.place(target, &mut checks);
        let v = self.expr(value);
        for (index, base, loc) in checks {
            self.line(&format!("veri_index({index}, {base}->len, {loc});"));
        }
        let full = self.prog.expr(target).ty.clone();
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
                    "veri_{name}_{}({lvalue}, {v}, {})",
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
    pub fn refine_check(&mut self, ty: &Ty, value: &str, span: veri_diagnostics::Span) {
        if let Some(r) = self.prog.refinement(ty) {
            let loc = self.loc(span);
            let msg = format!(
                "refinement of `{}` failed: {}",
                self.prog.ty_name(ty),
                r.text
            );
            let call = format!("v_{}({loc}, {value})", crate::fn_c_name(self.prog, r.pred));
            self.line(&format!("veri_check({call}, {loc}, {});", c_string(&msg)));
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

    pub fn quantified(&mut self, id: TExprId) -> String {
        let TExprKind::Quantified {
            forall,
            var,
            lo,
            hi,
            body,
        } = &self.prog.expr(id).kind
        else {
            unreachable!("quantified expression")
        };
        let result = self.temp();
        self.line(&format!("bool {result} = {forall};"));
        let ty = self.prog.expr(*lo).ty.clone();
        let l = self.expr(*lo);
        let l = self.bind(&ty, &l);
        let h = self.expr(*hi);
        let h = self.bind(&ty, &h);
        let v = self.local(*var);
        let cty = self.cty(&ty);
        self.line(&format!("for ({cty} {v} = {l}; {v} < {h}; {v}++) {{"));
        self.indent += 1;
        let b = self.expr(*body);
        let test = if *forall { format!("!{b}") } else { b };
        self.line(&format!("if ({}) {{", bare(&test)));
        self.indent += 1;
        self.line(&format!("{result} = {};", !forall));
        self.line("break;");
        self.indent -= 1;
        self.line("}");
        self.indent -= 1;
        self.line("}");
        result
    }
}
