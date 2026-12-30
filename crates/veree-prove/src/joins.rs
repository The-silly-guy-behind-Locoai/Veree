//! `Str.join(parts, sep)` in the solver: `str_join` of the array's
//! contents, their number and the separator. Each join comes with its last
//! steps written out: of no parts it is empty, of one it is that part, and
//! of more it is the join of all but the last, the separator and the last,
//! joined from the left as interpolated text is. Joins of arrays with the
//! same parts are the same text: each join is compared with those before
//! it, also without its last part, so that a loop that pushes can be
//! followed.

use crate::exec::Exec;
use veree_ast::tast::*;

/// How many of its last steps a join is written out for; one of a list
/// written in place for all its parts, up to [`LISTED`].
const STEPS: usize = 2;
const LISTED: usize = 16;

/// A join: the array's contents, how many parts, and the separator.
#[derive(Clone)]
pub struct Joined {
    parts: String,
    count: String,
    sep: String,
}

impl Joined {
    /// The text of all parts but the last `less`.
    fn text(&self, less: usize) -> String {
        let (parts, sep) = (&self.parts, &self.sep);
        format!("(str_join {parts} {} {sep})", self.count(less))
    }

    fn count(&self, less: usize) -> String {
        match less {
            0 => self.count.clone(),
            _ => format!("(- {} {less})", self.count),
        }
    }
}

impl Exec<'_> {
    /// `Str.join(array, sep)`, where `array` has the value `r`.
    pub fn join_text(&mut self, array: TExprId, r: &str, sep: &str) -> String {
        if !self.text_uses.joins {
            return self.fresh("Str", "str");
        }
        if !self.join_declared {
            self.join_declared = true;
            self.smt
                .tell("(declare-fun str_join ((Array Int Str) Int Str) Str)");
        }
        let (contents, len) = self.contents(&Ty::Str, r);
        let parts = self.fresh("(Array Int Str)", "parts");
        self.assume(format!("(= {parts} {contents})"));
        let count = self.fresh("Int", "count");
        self.assume(format!("(= {count} {len})"));
        let sep = sep.to_string();
        let new = Joined { parts, count, sep };
        let steps = match &self.prog.expr(array).kind {
            TExprKind::Array(items) => items.len().clamp(1, LISTED),
            _ => STEPS,
        };
        for less in 0..steps {
            self.join_step(&new, less);
        }
        for old in self.joins.clone() {
            self.same_parts(&new, 0, &old, 0);
            self.same_parts(&new, 1, &old, 0);
            self.same_parts(&new, 0, &old, 1);
        }
        let text = new.text(0);
        // Under a binder the join is one for each value of the variable,
        // which facts stated later could not name.
        if self.free() {
            self.joins.push(new);
        }
        text
    }

    /// The join without its last `less` parts: nothing, its one part, or
    /// what comes before its last part, the separator and that part.
    fn join_step(&mut self, j: &Joined, less: usize) {
        let (text, n) = (j.text(less), j.count(less));
        self.assume(format!("(=> (= {n} 0) (= (str_len {text}) 0))"));
        self.assume(format!("(=> (= {n} 1) (= {text} (select {} 0)))", j.parts));
        let more = format!("(< 1 {n})");
        let depth = self.scopes.len();
        self.assume(more.clone());
        let start = self.joined(&j.text(less + 1), &j.sep);
        let last = format!("(select {} {})", j.parts, j.count(less + 1));
        let whole = self.joined(&start, &last);
        self.assume(format!("(= {text} {whole})"));
        let facts = self.facts_since(depth);
        self.scopes.truncate(depth);
        self.assume(format!("(=> {more} {facts})"));
    }

    /// The joins `a` and `b`, without their last parts, are the same text,
    /// or differ in the number of parts, the separator or some part.
    fn same_parts(&mut self, a: &Joined, a_less: usize, b: &Joined, b_less: usize) {
        let at = self.fresh("Int", "differ");
        let n = a.count(a_less);
        self.assume(format!(
            "(or (= {} {}) (not (= {n} {})) (not (= {} {})) (and (<= 0 {at}) (< {at} {n}) (not (= (select {} {at}) (select {} {at})))))",
            a.text(a_less),
            b.text(b_less),
            b.count(b_less),
            a.sep,
            b.sep,
            a.parts,
            b.parts
        ));
    }
}
