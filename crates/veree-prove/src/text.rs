//! Text in the solver: a sort of its own, known by its length and its
//! bytes. Interpolated text is its pieces joined from the left with
//! `str_cat`, so that text made of the same pieces is the same text; a
//! number's text is a function of the number. Text with the same bytes is
//! the same text: each `==` on text comes with that fact about its two
//! sides (`same_bytes`).

use crate::exec::Exec;
use crate::sorts;
use veree_ast::tast::*;
use veree_ast::walk::children;

/// The functions text is written with, for the declarations.
pub const DECLARATIONS: [&str; 6] = [
    "(declare-sort Str 0)",
    "(declare-fun str_len (Str) Int)",
    "(declare-fun str_byte (Str Int) Int)",
    "(declare-fun str_cat (Str Str) Str)",
    "(declare-fun int_text (Int) Str)",
    "(declare-fun float_text (Float64) Str)",
];

/// How many bytes of a literal the solver is told.
const KNOWN: usize = 64;
/// How many structs, options and results deep text is looked for in the
/// values that `==` compares.
const DEPTH: u32 = 3;

/// Whether the program looks into text: only then are facts about the
/// bytes of new text worth what they cost the solver.
pub fn reads_text(prog: &TProgram) -> bool {
    prog.exprs.iter().any(|e| match &e.kind {
        TExprKind::Byte(..) => true,
        TExprKind::Slice(base, ..) => prog.expr(*base).ty == Ty::Str,
        _ => false,
    })
}

/// What proving a function does with text.
#[derive(Clone, Copy, Default)]
pub struct Uses {
    /// It compares text: then it needs the facts about bytes too.
    pub compares: bool,
    /// It slices text: then it needs to know where characters end.
    pub slices: bool,
    /// It writes integers as text, and measures some text or looks into it.
    pub measures: bool,
    /// It reads numbers from text, or writes integers as text that it
    /// compares: then it needs to know that the two are inverse.
    pub numbers: bool,
    /// It joins text and looks at some: then it needs to know what the
    /// joined text is.
    pub joins: bool,
}

/// What proving `f` does with text: in its body or contracts, in the
/// contracts of what it calls, in a body that runs in place, or in the
/// predicate of a refinement type; `more` is run in place first.
pub fn uses(prog: &TProgram, f: &TFn, inlinable: &[bool], more: Vec<TExprId>) -> Uses {
    let contracts = |f: &TFn| -> Vec<TExprId> {
        let lines = f.requires.iter().chain(&f.ensures).map(|c| c.cond);
        lines.chain(f.olds.iter().map(|o| o.1)).collect()
    };
    let mut stack = contracts(f);
    stack.push(f.body);
    stack.extend(more);
    for t in &prog.types {
        if let TypeDef::Distinct {
            refine: Some(r), ..
        } = t
        {
            stack.push(prog.func(r.pred).body);
        }
    }
    let mut seen = vec![false; prog.fns.len()];
    let mut uses = Uses::default();
    let (mut joins, mut looks, mut shows, mut reads) = (false, false, false, false);
    while let Some(e) = stack.pop() {
        match &prog.expr(e).kind {
            TExprKind::Compare(CmpOp::Eq | CmpOp::Ne, a, _) | TExprKind::CtEq(a, _) => {
                uses.compares |= compared(prog, &prog.expr(*a).ty);
            }
            TExprKind::Chain(items, _) => {
                uses.compares |= compared(prog, &prog.expr(items[0]).ty);
            }
            TExprKind::Interp(parts) => {
                shows |= parts.iter().any(|p| match p {
                    TInterp::Value(v) => matches!(
                        sorts::resolve_distinct(prog, &prog.expr(*v).ty),
                        Ty::I32 | Ty::I64
                    ),
                    TInterp::Text(_) => false,
                });
            }
            TExprKind::Text(TextOp::ParseInt, _) => reads = true,
            TExprKind::Slice(base, ..) => uses.slices |= prog.expr(*base).ty == Ty::Str,
            TExprKind::Len(v) => looks |= prog.expr(*v).ty == Ty::Str,
            TExprKind::Byte(..) => looks = true,
            TExprKind::Join(..) => joins = true,
            TExprKind::Call(callee, _) => {
                let i = callee.0 as usize;
                if !std::mem::replace(&mut seen[i], true) {
                    stack.extend(contracts(&prog.fns[i]));
                    if inlinable[i] {
                        stack.push(prog.fns[i].body);
                    }
                }
            }
            _ => {}
        }
        stack.extend(children(prog, e));
    }
    uses.numbers = reads || shows && uses.compares;
    uses.compares |= uses.numbers;
    let looks = looks || uses.compares || uses.slices;
    uses.joins = joins && looks;
    uses.measures = shows && looks;
    uses
}

/// A character starts at byte `at` of the text `x`: that byte continues
/// none (128 to 191 do).
fn starts(x: &str, at: &str) -> String {
    format!("(or (< (str_byte {x} {at}) 128) (<= 192 (str_byte {x} {at})))")
}

/// A character ends just before byte `at` of `x`: the first byte of a
/// character says how many it has.
fn ends(x: &str, at: &str) -> String {
    let before = |n: u8| format!("(str_byte {x} (- {at} {n}))");
    format!(
        "(or (< {} 128) (and (<= 2 {at}) (<= 192 {} 223)) (and (<= 3 {at}) (<= 224 {} 239)) (and (<= 4 {at}) (<= 240 {})))",
        before(1),
        before(2),
        before(3),
        before(4)
    )
}

/// Whether `==` on values of `ty` compares text that the prover follows.
fn compared(prog: &TProgram, ty: &Ty) -> bool {
    match sorts::resolve_distinct(prog, ty) {
        Ty::Array(elem) => sorts::resolve_distinct(prog, &elem) == Ty::Str,
        ty => holds_text(prog, &ty, DEPTH),
    }
}

/// The texts `x` and `y` are the same, or differ in length or in the byte
/// at `at`.
pub fn same_text(x: &str, y: &str, at: &str) -> String {
    format!(
        "(or (= {x} {y}) (not (= (str_len {x}) (str_len {y}))) (and (<= 0 {at}) (< {at} (str_len {x})) (not (= (str_byte {x} {at}) (str_byte {y} {at})))))"
    )
}

/// Whether text is in a value of `ty`, at most `depth` types deep.
fn holds_text(prog: &TProgram, ty: &Ty, depth: u32) -> bool {
    match sorts::resolve_distinct(prog, ty) {
        Ty::Str => true,
        ty => {
            depth > 0
                && sorts::is_datatype(&ty)
                && (0..sorts::tags(prog, &ty)).any(|tag| {
                    sorts::field_types(prog, &ty, tag)
                        .iter()
                        .any(|t| holds_text(prog, t, depth - 1))
                })
        }
    }
}

impl Exec<'_> {
    /// Before `x == y` on values of type `ty`: what makes the text in them
    /// the same.
    pub fn compared_text(&mut self, x: &str, y: &str, ty: &Ty) {
        if self.text_uses.compares && x != y {
            self.text_inside(x, y, ty, DEPTH);
        }
    }

    fn text_inside(&mut self, x: &str, y: &str, ty: &Ty, depth: u32) {
        let ty = sorts::resolve_distinct(self.prog, ty);
        if ty == Ty::Str {
            self.same_bytes(x, y);
        } else if holds_text(self.prog, &ty, depth) {
            for tag in 0..sorts::tags(self.prog, &ty) {
                let (_, names) = sorts::ctor(self.prog, &ty, tag);
                let types = sorts::field_types(self.prog, &ty, tag);
                for (name, t) in names.iter().zip(&types) {
                    if depth > 0 {
                        let (a, b) = (format!("({name} {x})"), format!("({name} {y})"));
                        self.text_inside(&a, &b, t, depth - 1);
                    }
                }
            }
        }
    }

    /// The texts `x` and `y` are the same, or differ in length or in a
    /// byte: one of the bytes of a literal, or some one.
    pub fn same_bytes(&mut self, x: &str, y: &str) {
        for (text, name) in [(y, x), (x, y)] {
            let literal = self.strings.iter().find(|(_, n)| *n == name);
            let Some(bytes) = literal.map(|(s, _)| s.as_bytes().to_vec()) else {
                continue;
            };
            if bytes.len() <= KNOWN {
                let mut ways = format!("(= {x} {y}) (not (= (str_len {text}) {}))", bytes.len());
                for (k, b) in bytes.iter().enumerate() {
                    ways += &format!(" (not (= (str_byte {text} {k}) {b}))");
                }
                self.assume(format!("(or {ways})"));
                return;
            }
        }
        let at = self.fresh("Int", "differ");
        self.assume(same_text(x, y, &at));
    }

    /// The constant for a string literal, declared on first use with its
    /// length, its first [`KNOWN`] bytes, and that it differs from the others.
    pub fn str_literal(&mut self, s: &str) -> String {
        if let Some(name) = self.strings.get(s) {
            return name.clone();
        }
        let name = format!("strlit!{}", self.strings.len());
        self.smt.tell(&format!("(declare-const {name} Str)"));
        self.smt
            .tell(&format!("(assert (= (str_len {name}) {}))", s.len()));
        for (k, b) in s.bytes().enumerate().take(KNOWN) {
            self.smt
                .tell(&format!("(assert (= (str_byte {name} {k}) {b}))"));
        }
        for other in self.strings.values() {
            self.smt.tell(&format!("(assert (not (= {name} {other})))"));
        }
        self.strings.insert(s.to_string(), name.clone());
        self.number_literal(&name, s);
        name
    }

    /// The text `x` is whole characters, from its start to its end.
    pub fn whole(&mut self, x: &str) {
        if self.text_uses.slices {
            let len = format!("(str_len {x})");
            let (first, last) = (starts(x, "0"), ends(x, &len));
            self.assume(format!("(=> (< 0 {len}) (and {first} {last}))"));
        }
    }

    /// At byte `at` of `x` a character starts if one ends just before it.
    /// Gives the condition that one starts there.
    pub fn after_whole(&mut self, x: &str, at: &str) -> String {
        let (starts, ends) = (starts(x, at), ends(x, at));
        self.assume(format!(
            "(=> (and (< 0 {at}) (< {at} (str_len {x})) {ends}) {starts})"
        ));
        starts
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
            Ty::I32 | Ty::I64 => self.number_text(x),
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
    pub fn plain(&mut self, t: &str, rule: &str) {
        if self.reads_text {
            self.assume(format!(
                "(forall ((k Int)) (! (=> (and (<= 0 k) (< k (str_len {t}))) (let ((b (str_byte {t} k))) {rule})) :pattern ((str_byte {t} k))))"
            ));
        }
    }

    /// The text `a`, then the text `b`.
    pub fn joined(&mut self, a: &str, b: &str) -> String {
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
        if self.text_uses.compares {
            // The same from the pieces to the whole: texts are compared by
            // the bytes of their pieces too.
            self.assume(format!(
                "(forall ((k Int)) (! (=> (and (<= 0 k) (< k (str_len {a}))) (= (str_byte {s} k) (str_byte {a} k))) :pattern ((str_byte {a} k))))"
            ));
            self.assume(format!(
                "(forall ((k Int)) (! (=> (and (<= 0 k) (< k (str_len {b}))) (= (str_byte {s} (+ (str_len {a}) k)) (str_byte {b} k))) :pattern ((str_byte {b} k))))"
            ));
        }
        s
    }
}
