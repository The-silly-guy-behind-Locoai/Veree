//! Whether a function can be called at all. When no arguments satisfy its
//! `requires`, or the refinement types of its parameters, everything in it
//! holds "whenever it runs", which is never: each check would count as
//! proved. That is a mistake in the promises, and it is reported as one.

use crate::exec::Exec;
use crate::smt::Answer;
use crate::{Goal, Status};
use veree_ast::tast::*;
use veree_diagnostics::Span;

/// What a function takes for granted, to ask about after its own goals:
/// a question changes which counterexamples Z3 finds for the next ones.
pub(crate) struct Promise {
    /// Holds when no arguments keep it.
    never: String,
    check: Check,
    span: Span,
    /// The reason that the function can then never be `done`.
    why: &'static str,
    done: &'static str,
}

impl Exec<'_> {
    /// What the function being proved asks of its arguments, once they and
    /// its `requires` are assumed.
    pub(crate) fn promise(&self) -> Option<Promise> {
        let f = self.top;
        let refined = |p: &LocalId| {
            let ty = &f.locals[p.0 as usize].ty;
            self.prog.refinement(ty).is_some()
        };
        let (check, span, why) = if let Some(line) = f.requires.first() {
            let why = "no arguments satisfy its `requires`";
            (Check::Contract(line.cond), line.span, why)
        } else if f.params.iter().any(refined) {
            let why = "no value has the type of one of its parameters";
            (Check::Contract(f.body), self.prog.expr(f.body).span, why)
        } else {
            return None;
        };
        Some(Promise {
            never: self.wrap("false"),
            check,
            span,
            why,
            done: "called",
        })
    }

    /// The same for the view whose last `requires` line is being proved,
    /// once all of them are assumed.
    pub(crate) fn view_promise(&self) -> Promise {
        Promise {
            never: self.wrap("false"),
            check: Check::Contract(self.top.body),
            span: self.top.span,
            why: "no arguments satisfy its `requires`",
            done: "shown",
        }
    }

    /// Goal: some arguments keep the promise.
    pub(crate) fn can_be_kept(&mut self, p: Promise) {
        match self.smt.check(&format!("(not {})", p.never)) {
            Answer::Unsat => {}
            Answer::Sat => return self.smt.pop(),
            Answer::Unknown => return,
        }
        let shown = self.prog.shown_name(self.top_id());
        self.goals.push(Goal {
            function: self.top.name.clone(),
            message: format!("`{shown}` can never be {}: {}", p.done, p.why),
            shown,
            span: p.span,
            status: Status::Impossible,
            check: p.check,
            also: Vec::new(),
        });
    }
}
