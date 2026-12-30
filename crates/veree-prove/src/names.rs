//! Names for long terms. A value is the text of an SMT term, and
//! `b.n += 1` writes the old `b` into the new one more than once: after
//! twenty such lines the text would fill the memory. So a term that is
//! long gets a name, which Z3 replaces by the term again: what is asked
//! stays the same formula.

use crate::exec::Exec;
use crate::sorts;
use veree_ast::tast::*;

/// The longest text written out where it is used.
const LONGEST: usize = 200;

impl Exec<'_> {
    /// The value of expression `id`, or `None` if no path gets past it
    /// (it returned, broke out of a loop, or cannot be reached).
    pub fn exec(&mut self, id: TExprId) -> Option<String> {
        let value = self.exec_kind(id)?;
        self.name_state();
        if value.len() <= LONGEST {
            return Some(value);
        }
        let sort = sorts::sort(self.prog, self.ty(id));
        Some(self.named(value, &sort))
    }

    /// `term`, of `sort`, or its name if it is long. A term that may name
    /// the variable of a `forall` stays as it is.
    fn named(&mut self, term: String, sort: &str) -> String {
        if term.len() <= LONGEST || !self.free() {
            return term;
        }
        if let Some(name) = self.names.get(&term) {
            return name.clone();
        }
        *self.counter += 1;
        let name = format!("v_{}", self.counter);
        self.smt
            .tell(&format!("(define-fun {name} () {sort} {term})"));
        self.names.insert(term, name.clone());
        name
    }

    /// Name what has become long in the state.
    fn name_state(&mut self) {
        for i in 0..self.state.locals.len() {
            if self.state.locals[i]
                .as_ref()
                .is_some_and(|v| v.len() > LONGEST)
            {
                let sort = sorts::sort(self.prog, &self.f.locals[i].ty);
                let v = self.state.locals[i].take().unwrap_or_default();
                self.state.locals[i] = Some(self.named(v, &sort));
            }
        }
        let long = |v: &String| v.len() > LONGEST;
        if self.state.heap.values().any(long) {
            for (h, v) in self.state.heap.clone() {
                let sort = self.heap_sort(&h);
                let v = self.named(v, &sort);
                self.state.heap.insert(h, v);
            }
        }
        let lens = std::mem::take(&mut self.state.lens);
        self.state.lens = self.named(lens, "(Array Int Int)");
        let alloc = std::mem::take(&mut self.state.alloc);
        self.state.alloc = self.named(alloc, "(Array Int Bool)");
        let steps = std::mem::take(&mut self.state.steps);
        self.state.steps = self.named(steps, "Int");
    }
}
