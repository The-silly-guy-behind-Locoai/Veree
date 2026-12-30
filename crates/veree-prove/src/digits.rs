//! Numbers as text in the solver, and what is read from text. The text of
//! a number, `(int_text n)`, gives the number back: `(text_int (int_text
//! n))` is `n`, so different numbers have different text, and `to_i64` of
//! a number's text is that number. The functions on text (`to_i64`,
//! `Html.escape` and the others) give the same result for the same text.

use crate::exec::Exec;
use crate::sorts;
use crate::text::same_text;
use std::collections::BTreeSet;
use veree_ast::tast::*;

/// How many of the last numbers written, and of the last texts read, a new
/// one is compared with.
const RECENT: usize = 8;

/// What the solver was told about numbers in text so far.
#[derive(Default)]
pub struct Digits {
    /// The texts of numbers, and the texts read as numbers.
    written: Vec<String>,
    read: Vec<String>,
    /// The functions on text declared so far.
    declared: BTreeSet<&'static str>,
}

/// The number whose text is `s`, if it is one's exact text.
fn number_of(s: &str) -> Option<i64> {
    s.parse().ok().filter(|n: &i64| n.to_string() == s)
}

impl Exec<'_> {
    fn declare_text(&mut self, name: &'static str, ret: &str) {
        if self.digits.declared.insert(name) {
            self.smt.tell(&format!("(declare-fun {name} (Str) {ret})"));
        }
    }

    /// The text of the integer `x`.
    pub fn number_text(&mut self, x: &str) -> String {
        let t = format!("(int_text {x})");
        // A sign and up to 19 digits.
        self.assume(format!("(<= 1 (str_len {t}) 20)"));
        if self.text_uses.measures {
            self.assume(format!("(= (str_len {t}) {})", length(x)));
        }
        if !self.text_uses.numbers {
            self.plain(&t, "(or (= b 45) (<= 48 b 57))");
            return t;
        }
        self.plain(&t, "(or (<= 48 b 57) (and (= k 0) (= b 45)))");
        self.assume(format!("(= (< {x} 0) (= (str_byte {t} 0) 45))"));
        self.declare_text("text_int", "Int");
        self.assume(format!("(= (text_int {t}) {x})"));
        if self.free() && !self.digits.written.contains(&t) {
            let digits = &self.digits;
            let others = recent(&digits.written).chain(recent(&digits.read));
            for other in others.cloned().collect::<Vec<_>>() {
                self.same_bytes(&t, &other);
            }
            self.digits.written.push(t.clone());
        }
        t
    }

    /// A literal that is a number's text is the text of that number.
    pub fn number_literal(&mut self, name: &str, s: &str) {
        if !self.text_uses.numbers {
            return;
        }
        if let Some(n) = number_of(s) {
            self.declare_text("text_int", "Int");
            let n = sorts::int_literal(n);
            self.smt
                .tell(&format!("(assert (= {name} (int_text {n})))"));
            self.smt
                .tell(&format!("(assert (= (text_int {name}) {n}))"));
        }
    }

    /// The function `op` of the text `s`, a value of type `ty`.
    pub fn text_function(&mut self, op: TextOp, s: &str, ty: &Ty) -> String {
        let name = match op {
            TextOp::EscapeHtml => "escape_html",
            TextOp::QuoteSql => "quote_sql",
            TextOp::QuoteShell => "quote_shell",
            TextOp::CheckPath => "check_path",
            TextOp::ParseInt => "parse_int",
            TextOp::FromBytes => return self.text_of_bytes(s, ty),
        };
        self.declare_text(name, &sorts::sort(self.prog, ty));
        let v = format!("({name} {s})");
        self.typed(&v, ty);
        if op == TextOp::ParseInt && self.text_uses.numbers {
            self.number_read(s, &v, ty);
        }
        v
    }

    /// `Str.from_bytes` of the array `xs`: a text of these bytes, or none.
    fn text_of_bytes(&mut self, xs: &str, ty: &Ty) -> String {
        let v = self.fresh_ty(ty, "text");
        let (contents, len) = self.contents(&Ty::I64, xs);
        let (some, value) = sorts::ctor(self.prog, ty, 1);
        let text = format!("({} {v})", value[0]);
        self.assume(format!(
            "(=> ((_ is {some}) {v}) (and (= (str_len {text}) {len}) (forall ((k Int)) (! (=> (and (<= 0 k) (< k {len})) (= (str_byte {text} k) (select {contents} k))) :pattern ((str_byte {text} k))))))"
        ));
        v
    }

    /// `v` is what `to_i64` gives for the text `s`: its number, if `s` is
    /// the text of one.
    fn number_read(&mut self, s: &str, v: &str, ty: &Ty) {
        self.declare_text("text_int", "Int");
        if self.free() && !self.digits.read.iter().any(|r| r == s) {
            let written = recent(&self.digits.written).cloned();
            for other in written.collect::<Vec<_>>() {
                self.same_bytes(s, &other);
            }
            self.digits.read.push(s.to_string());
        }
        let n = format!("(text_int {s})");
        let (lo, hi) = sorts::int_range(&Ty::I64);
        let (some, _) = sorts::ctor(self.prog, ty, 1);
        self.assume(format!(
            "(=> (and (= {s} (int_text {n})) (<= {} {n} {})) (= {v} ({some} {n})))",
            sorts::int_literal(lo),
            sorts::int_literal(hi)
        ));
    }

    /// The arrays of text `x` and `y`, whose elements are given by `at_x`
    /// and `at_y`, are equal as `equal` says, or differ in length or in a
    /// byte of some element.
    pub fn same_texts(&mut self, equal: &str, lens: [&str; 2], at: impl Fn(&str) -> [String; 2]) {
        let k = self.fresh("Int", "differ");
        let byte = self.fresh("Int", "differ");
        let [a, b] = at(&k);
        let [x, y] = lens;
        self.assume(format!(
            "(or {equal} (not (= {x} {y})) (and (<= 0 {k}) (< {k} {x}) (not (= {a} {b})) {}))",
            same_text(&a, &b, &byte)
        ));
    }
}

fn recent(texts: &[String]) -> impl Iterator<Item = &String> {
    texts[texts.len().saturating_sub(RECENT)..].iter()
}

/// How long the text of the integer `x` is: its digits, and a sign.
fn length(x: &str) -> String {
    let digits = |size: &str| {
        let mut out = "19".to_string();
        for n in (1..19).rev() {
            out = format!("(ite (< {size} 1{}) {n} {out})", "0".repeat(n));
        }
        out
    };
    let (plus, minus) = (digits(x), digits(&format!("(- {x})")));
    format!("(ite (<= 0 {x}) {plus} (+ 1 {minus}))")
}

#[cfg(test)]
mod tests {
    use super::number_of;

    #[test]
    fn only_exact_texts_are_numbers() {
        assert_eq!(number_of("-12"), Some(-12));
        for s in ["", "-", "+1", "01", "-0", "1 ", "9223372036854775808"] {
            assert_eq!(number_of(s), None, "{s}");
        }
    }
}
