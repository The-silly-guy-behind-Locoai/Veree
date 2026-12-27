//! Text in the solver: a sort of its own, known by its length and its
//! bytes. Interpolated text is its pieces joined from the left with
//! `str_cat`, so that text made of the same pieces is the same text; a
//! number's text is a function of the number.

use crate::exec::Exec;
use crate::sorts;
use veri_ast::tast::*;

/// The functions text is written with, for the declarations.
pub const DECLARATIONS: [&str; 6] = [
    "(declare-sort Str 0)",
    "(declare-fun str_len (Str) Int)",
    "(declare-fun str_byte (Str Int) Int)",
    "(declare-fun str_cat (Str Str) Str)",
    "(declare-fun int_text (Int) Str)",
    "(declare-fun float_text (Float64) Str)",
];

/// Whether the program looks into text: only then are facts about the
/// bytes of new text worth what they cost the solver.
pub fn reads_text(prog: &TProgram) -> bool {
    prog.exprs.iter().any(|e| match &e.kind {
        TExprKind::Byte(..) => true,
        TExprKind::Slice(base, ..) => prog.expr(*base).ty == Ty::Str,
        _ => false,
    })
}

impl Exec<'_> {
    /// The constant for a string literal, declared on first use with its
    /// length, its first 64 bytes, and that it differs from the others.
    pub fn str_literal(&mut self, s: &str) -> String {
        if let Some(name) = self.strings.get(s) {
            return name.clone();
        }
        let name = format!("strlit_{}", self.strings.len());
        self.smt.tell(&format!("(declare-const {name} Str)"));
        self.smt
            .tell(&format!("(assert (= (str_len {name}) {}))", s.len()));
        for (k, b) in s.bytes().enumerate().take(64) {
            self.smt
                .tell(&format!("(assert (= (str_byte {name} {k}) {b}))"));
        }
        for other in self.strings.values() {
            self.smt.tell(&format!("(assert (not (= {name} {other})))"));
        }
        self.strings.insert(s.to_string(), name.clone());
        name
    }

    /// Interpolated text.
    pub fn interpolated(&mut self, parts: &[TInterp]) -> Option<String> {
        let mut whole: Option<String> = None;
        for p in parts {
            let piece = match p {
                TInterp::Text(t) if t.is_empty() => continue,
                TInterp::Text(t) => self.str_literal(t),
                TInterp::Value(v) => {
                    let x = self.exec(*v)?;
                    let ty = self.ty(*v).clone();
                    self.shown(&x, &ty)
                }
            };
            whole = Some(match whole {
                None => piece,
                Some(start) => self.joined(&start, &piece),
            });
        }
        Some(whole.unwrap_or_else(|| self.str_literal("")))
    }

    /// The text interpolation writes for the value `x`.
    fn shown(&mut self, x: &str, ty: &Ty) -> String {
        match sorts::resolve_distinct(self.prog, ty) {
            Ty::Str => x.to_string(),
            Ty::Bool => {
                let (yes, no) = (self.str_literal("true"), self.str_literal("false"));
                format!("(ite {x} {yes} {no})")
            }
            Ty::I32 | Ty::I64 => {
                // A sign and up to 19 digits.
                let t = format!("(int_text {x})");
                self.assume(format!("(<= 1 (str_len {t}) 20)"));
                self.plain(&t, "(or (= b 45) (<= 48 b 57))");
                t
            }
            Ty::F64 => {
                // From `1.0` or `NaN` to `-2.2250738585072014e-308`.
                let t = format!("(float_text {x})");
                self.assume(format!("(<= 3 (str_len {t}) 24)"));
                self.plain(&t, "(<= 45 b 122)");
                t
            }
            _ => self.fresh("Str", "str"),
        }
    }

    /// Every byte `b` of the text `t` is as `rule` says.
    fn plain(&mut self, t: &str, rule: &str) {
        if self.reads_text {
            self.assume(format!(
                "(forall ((k Int)) (! (=> (and (<= 0 k) (< k (str_len {t}))) (let ((b (str_byte {t} k))) {rule})) :pattern ((str_byte {t} k))))"
            ));
        }
    }

    /// The text `a`, then the text `b`.
    fn joined(&mut self, a: &str, b: &str) -> String {
        let s = format!("(str_cat {a} {b})");
        self.assume(format!("(= (str_len {s}) (+ (str_len {a}) (str_len {b})))"));
        if self.reads_text {
            self.assume(format!(
                "(forall ((k Int)) (! (=> (and (<= 0 k) (< k (str_len {s}))) (= (str_byte {s} k) (ite (< k (str_len {a})) (str_byte {a} k) (str_byte {b} (- k (str_len {a})))))) :pattern ((str_byte {s} k))))"
            ));
            // A character starts where a text starts.
            self.assume(format!(
                "(=> (< 0 (str_len {b})) (or (< (str_byte {b} 0) 128) (<= 192 (str_byte {b} 0))))"
            ));
        }
        s
    }
}
