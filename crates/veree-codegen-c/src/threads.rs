//! Tasks on threads (`veree build --target c --threads`). Each `spawn:`
//! body becomes a C function of its own, `veree_task_F_K(env)`, which
//! gets copies of the locals it reads (deep copies of those that hold
//! arrays, so the spawning code may go on changing its own), and runs on
//! a thread of its own while there are processors to spare, inline
//! otherwise; a `scope:` waits for its tasks at its end, and before any
//! `return`, `break` or `continue` that leaves it. Cells, locks and
//! channels are behind one mutex in the runtime (runtime_threads.c).
//!
//! A run is then one of the orders `veree check --explore` tries, so a
//! program it finds no difference in prints what it prints run inline.

use crate::counts::{How, MARK};
use crate::{FnGen, c_string, local_name};
use veree_ast::tast::task::{END_HOLDING, SPAWN_HOLDING};
use veree_ast::tast::*;
use veree_diagnostics::Span;

/// The threaded state of one generated function.
#[derive(Default)]
pub(crate) struct Threads {
    /// The function's C name, for its tasks' names.
    label: String,
    /// Tasks lifted so far.
    count: u32,
    /// Their environments and functions, put before the function.
    pub lifted: String,
    /// The `scope:` blocks open, innermost last, with the loop depth at
    /// each.
    scopes: Vec<(String, usize)>,
    loops: usize,
}

impl Threads {
    pub(crate) fn new(label: &str) -> Threads {
        Threads {
            label: label.to_string(),
            ..Threads::default()
        }
    }
}

impl FnGen<'_> {
    fn holding_check(&mut self, span: Span, msg: &str) {
        let loc = self.loc(span);
        self.line(&format!(
            "veree_check(*veree_held_count() == 0, {loc}, {});",
            c_string(msg)
        ));
    }

    /// `spawn:` with `body`, the expression `id`.
    pub(crate) fn spawn_thread(&mut self, id: TExprId, body: TExprId, span: Span) {
        let t = self.threads.as_mut().expect("threaded");
        let name = format!("veree_task_{}_{}", t.label, t.count);
        t.count += 1;
        let captured = self.prog.captures.get(&id).cloned().unwrap_or_default();
        let f = self.f;
        let ty = |l: &LocalId| f.locals[l.0 as usize].ty.clone();
        let mut env = format!("struct {name}_env {{\n    char unused;\n");
        for l in &captured {
            env.push_str(&format!("    {} c{};\n", self.cty(&ty(l)), l.0));
        }
        env.push_str("};\n\n");
        let mut g = FnGen::new(self.prog, self.file, self.f, self.erased);
        let mut inner = Threads::new(&self.threads.as_ref().expect("threaded").label);
        inner.count = self.threads.as_ref().expect("threaded").count;
        g.threads = Some(inner);
        g.temps = self.temps;
        // The task owns its copies of what it captures (drops.rs).
        g.frees = self.frees;
        g.line(&format!("struct {name}_env *e = p;"));
        for l in &captured {
            let (cty, n) = (self.cty(&ty(l)), local_name(f, *l));
            let lent = f
                .params
                .iter()
                .zip(&f.modes)
                .any(|(p, m)| p == l && *m == ParamMode::Mut);
            if lent {
                g.line(&format!("{cty} {n}_v = e->c{}; {cty} *{n} = &{n}_v;", l.0));
            } else {
                g.line(&format!("{cty} {n} = e->c{}; (void){n};", l.0));
            }
            g.own(*l);
        }
        g.line("veree_dispose(e);");
        if g.steps {
            g.line("int64_t veree_start = veree_steps; (void)veree_start;");
        }
        g.emit_into(body, None);
        g.close_scope(&[]);
        if g.pooled > 0 {
            g.drain_to(MARK);
        }
        g.holding_check(span, END_HOLDING);
        g.place_mark(MARK, 0);
        let done = g.threads.take().expect("threaded");
        let t = self.threads.as_mut().expect("threaded");
        t.count = done.count;
        t.lifted.push_str(&done.lifted);
        t.lifted.push_str(&env);
        t.lifted.push_str(&format!(
            "static void {name}(void *p, int64_t veree_depth) {{\n{}}}\n\n",
            g.out
        ));
        self.holding_check(span, SPAWN_HOLDING);
        let e = self.temp();
        self.line(&format!(
            "struct {name}_env *{e} = veree_alloc((int64_t)sizeof(struct {name}_env));"
        ));
        for l in &captured {
            let value = self.local(*l);
            let value = if self.prog.is_copy(&ty(l)) {
                value
            } else {
                format!("{}({value})", crate::clone::clone_fn(self.prog, &ty(l)))
            };
            self.line(&format!("{e}->c{} = {value};", l.0));
            if self.prog.is_copy(&ty(l)) {
                self.count(&ty(l), &format!("{e}->c{}", l.0), How::Keep);
            }
        }
        self.line(&format!("veree_spawn({name}, {e}, veree_depth);"));
    }

    /// `scope:` with `body`: its tasks are waited for at the end.
    pub(crate) fn scope_thread(&mut self, body: TExprId, span: Span) {
        let sc = self.temp();
        self.line(&format!("veree_scope {sc}; veree_scope_begin(&{sc});"));
        let t = self.threads.as_mut().expect("threaded");
        t.scopes.push((sc.clone(), t.loops));
        self.emit_into(body, None);
        self.threads.as_mut().expect("threaded").scopes.pop();
        let loc = self.loc(span);
        self.line(&format!("veree_scope_end(&{sc}, {loc});"));
    }

    /// Before a jump: wait for the tasks of the scopes it leaves, all of
    /// them for a `return`, those inside the innermost loop otherwise.
    pub(crate) fn leave_scopes(&mut self, all: bool, span: Span) {
        let Some(t) = &self.threads else {
            return;
        };
        let leaving: Vec<String> = t
            .scopes
            .iter()
            .rev()
            .filter(|(_, depth)| all || *depth == t.loops)
            .map(|(sc, _)| sc.clone())
            .collect();
        let loc = self.loc(span);
        for sc in leaving {
            self.line(&format!("veree_scope_end(&{sc}, {loc});"));
        }
    }

    /// Around a loop's code, for [`FnGen::leave_scopes`].
    pub(crate) fn loop_depth(&mut self, change: isize) {
        if let Some(t) = &mut self.threads {
            t.loops = t.loops.wrapping_add_signed(change);
        }
    }

    /// The operations of the C runtime that take the mutex shared state
    /// is behind, when tasks run on threads.
    pub(crate) fn guard(&mut self, lock: bool) {
        if self.threads.is_some() {
            self.line(if lock {
                "VEREE_LOCK();"
            } else {
                "VEREE_UNLOCK();"
            });
        }
    }
}
