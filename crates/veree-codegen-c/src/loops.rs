//! Loops, and `forall`/`exists` as loops that stop at the first value
//! that decides them. A pass of a loop checks the invariants and the
//! measure of `decreases` before its body, and first lets go of the
//! strings the pass before it left (counts.rs).

use crate::counts::How;
use crate::{FnGen, bare, c_string};
use veree_ast::tast::*;

impl FnGen<'_> {
    pub(crate) fn loop_stmt(
        &mut self,
        kind: &TLoop,
        invariants: &[TContract],
        decreases: Option<&TContract>,
        body: TExprId,
    ) {
        self.line("{");
        self.indent += 1;
        let decreases = decreases.filter(|c| self.keeps(Check::Contract(c.cond)));
        let pooled = self.pooled;
        // The locals the loop's own expressions may change: any of them.
        let heads = match kind {
            TLoop::Forever => Vec::new(),
            TLoop::While(c) => vec![*c],
            TLoop::Range { lo, hi, .. } => vec![*lo, *hi],
            TLoop::Each { array, .. } => vec![*array],
        };
        self.watch(&heads);
        let mut defers = false;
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
                defers = self.alias_defers(*array, &[body]);
                if defers {
                    self.open_deferring();
                }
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
                        format!("{a}->ptr[veree_index({k}, {a}->len, {loc})]")
                    } else {
                        format!("{a}->ptr[{k}]")
                    };
                    let line = format!("{} {} = {read};", self.cty(elem), self.local(*var));
                    self.indent += 1;
                    self.line(&line);
                    let name = self.local(*var);
                    self.count(elem, &name, How::Keep);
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
            let line = format!("veree_check({cond}, {}, {msg});", self.loc(c.span));
            self.line(&line);
        }
        if let (Some(c), Some((has, prev))) = (decreases, &measure) {
            let m = self.expr(c.cond);
            let text = c_string(&c.text);
            let line = format!(
                "veree_decreases({m}, &{has}, &{prev}, {}, {text});",
                self.loc(c.span)
            );
            self.line(&line);
        }
        self.spec_end();
        self.count_step();
        let start = self.out.len();
        self.open_scope(true);
        if let TLoop::Each { var, .. } = kind
            && self.counts(&self.f.locals[var.0 as usize].ty)
        {
            self.own(*var);
        }
        self.emit_into(body, None);
        self.close_scope(&[]);
        if self.pooled != pooled {
            // What the last pass and this one's conditions left.
            self.drained.insert(self.mark.clone());
            let line = format!(
                "{}veree_drain({});\n",
                "    ".repeat(self.indent),
                self.mark
            );
            self.out.insert_str(start, &line);
        }
        self.indent -= 1;
        self.line("}");
        if let TLoop::Each { array, .. } = kind
            && let Some((ty, whole)) = self.new_of(*array)
        {
            // A new array the loop goes over is freed after it.
            self.drop_value(&ty, &whole);
        }
        if defers {
            self.close_scope(&[]);
        }
        self.indent -= 1;
        self.line("}");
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
        let b = self.with_mark(|g| {
            let pooled = g.pooled;
            let b = g.expr(*body);
            if g.pooled == pooled {
                return b;
            }
            let b = g.bind(&Ty::Bool, &b);
            g.drain();
            b
        });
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
