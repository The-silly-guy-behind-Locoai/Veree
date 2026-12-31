//! Arrays and strings: allocation, slices, `push`; `implies`; input and
//! the functions on text from outside.

use crate::FnGen;
use crate::counts::How;
use veree_ast::tast::*;
use veree_diagnostics::Span;

impl FnGen<'_> {
    /// A new array of `n` elements (not yet set), in a temporary.
    pub fn new_array(&mut self, ty: &Ty, elem: &Ty, n: &str) -> String {
        let ecty = self.cty(elem);
        let cty = self.cty(ty);
        let header = crate::types::struct_name(self.prog, ty);
        let a = self.temp();
        self.line(&format!(
            "{cty} {a} = veree_alloc(veree_block(sizeof(struct {header}), {n} * (int64_t)sizeof({ecty})));"
        ));
        self.line(&format!("{a}->len = {n};"));
        self.line(&format!("{a}->cap = {n};"));
        self.line(&format!(
            "{a}->ptr = veree_elements({a} + 1, {n} * (int64_t)sizeof({ecty}));"
        ));
        a
    }

    /// `base[lo..hi]`: a copy of part of an array, or a view of a string
    /// (strings are never changed in place, so sharing bytes is safe).
    pub fn slice(
        &mut self,
        id: TExprId,
        base: TExprId,
        lo: Option<TExprId>,
        hi: Option<TExprId>,
        ty: &Ty,
        span: Span,
    ) -> String {
        let b = self.expr(base);
        let lo = match lo {
            Some(e) => self.expr(e),
            None => "INT64_C(0)".into(),
        };
        let lo = self.bind(&Ty::I64, &lo);
        let len = if *ty == Ty::Str {
            format!("{b}.len")
        } else {
            format!("{b}->len")
        };
        let hi = match hi {
            Some(e) => self.expr(e),
            None => len.clone(),
        };
        let hi = self.bind(&Ty::I64, &hi);
        let loc = self.loc(span);
        let Ty::Array(elem) = ty else {
            return self.bind(ty, &format!("veree_str_slice({b}, {lo}, {hi}, {loc})"));
        };
        if self.keeps(Check::Op(id)) {
            self.line(&format!(
                "veree_slice_check({lo}, {hi}, {len}, \"an array\", {loc});"
            ));
        }
        let n = format!("({hi} - {lo})");
        let a = self.new_array(ty, elem, &n);
        let ecty = self.cty(elem);
        if self.prog.is_copy(elem) {
            self.line(&format!(
                "if ({n} > 0) memcpy({a}->ptr, {b}->ptr + {lo}, (size_t){n} * sizeof({ecty}));"
            ));
            if self.counts(elem) {
                let keep = format!("vkeep_{}", crate::types::mangle(self.prog, elem));
                self.line(&format!(
                    "for (int64_t k = 0; k < {n}; k++) {keep}({a}->ptr[k], VEREE_KEEP);"
                ));
            }
        } else {
            // Elements that hold arrays are copied: each has one owner.
            let copy = crate::clone::clone_fn(self.prog, elem);
            self.line(&format!(
                "for (int64_t k = 0; k < {n}; k++) {a}->ptr[k] = {copy}({b}->ptr[{lo} + k]);"
            ));
        }
        self.after_copy(base);
        a
    }

    /// Make sure there is room for one more element, of C type `ecty`, in
    /// the array `a`.
    pub fn room(&mut self, a: &str, ecty: &str) {
        let size = format!("(int64_t)sizeof({ecty})");
        self.line(&format!("if ({a}->len == {a}->cap) {{"));
        self.line(&format!("    {a}->cap = {a}->cap * 2 + 4;"));
        self.line(&format!(
            "    {a}->ptr = veree_grow({a} + 1, {a}->ptr, {a}->len * {size}, {a}->cap * {size});"
        ));
        self.line("}");
    }

    /// `xs.push(v)`: grow the buffer when it is full, then append.
    pub fn push(&mut self, arr: TExprId, value: TExprId) -> String {
        let a = self.expr(arr);
        let v = self.expr(value);
        let Ty::Array(elem) = &self.prog.expr(arr).ty else {
            unreachable!("push to an array")
        };
        let ecty = self.cty(elem);
        self.room(&a, &ecty);
        // Two statements: `v` may read the length, as `xs.push(xs.len)` does.
        self.line(&format!("{a}->ptr[{a}->len] = {v};"));
        self.line(&format!("{a}->len++;"));
        self.count(elem, &format!("{a}->ptr[{a}->len - 1]"), How::Keep);
        "0".into()
    }

    /// `a implies b`: `b` is evaluated only when `a` holds.
    pub fn implies(&mut self, l: TExprId, r: TExprId) -> String {
        let ls = self.expr(l);
        let t = self.bind(&Ty::Bool, &format!("!{ls}"));
        self.line(&format!("if (!{t}) {{"));
        self.indent += 1;
        let rs = self.expr(r);
        self.line(&format!("{t} = {rs};"));
        self.indent -= 1;
        self.line("}");
        t
    }
}

impl FnGen<'_> {
    /// `read_line()` and the functions on text from outside.
    pub fn text(&mut self, id: TExprId) -> String {
        let e = self.prog.expr(id);
        let ty = e.ty.clone();
        let oty = self.cty(&ty);
        match &e.kind {
            TExprKind::ReadLine => {
                let line = self.temp();
                self.line(&format!("veree_str {line};"));
                let value = format!(
                    "veree_read_line(&{line}) ? ({oty}){{.tag = 1, .value = {line}}} : ({oty}){{.tag = 0}}"
                );
                self.made(&ty, &value)
            }
            TExprKind::Text(TextOp::FromBytes, v) => {
                let xs = self.expr(*v);
                let text = self.temp();
                self.line(&format!("veree_str {text};"));
                let value = format!(
                    "veree_from_bytes({xs}->ptr, {xs}->len, &{text}) ? ({oty}){{.tag = 1, .value = {text}}} : ({oty}){{.tag = 0}}"
                );
                let made = self.made(&ty, &value);
                self.after_read(*v, &ty, made)
            }
            TExprKind::Text(op, v) => {
                let s = self.expr(*v);
                let s = self.bind(&Ty::Str, &s);
                let value = match op {
                    TextOp::EscapeHtml => format!("veree_escape_html({s})"),
                    TextOp::QuoteSql => format!("veree_quote({s}, \"''\", 2)"),
                    TextOp::QuoteShell => format!("veree_quote({s}, \"'\\\\''\", 4)"),
                    TextOp::CheckPath => format!(
                        "veree_check_path({s}) ? ({oty}){{.tag = 1, .value = {s}}} : ({oty}){{.tag = 0}}"
                    ),
                    TextOp::ParseInt => {
                        let n = self.temp();
                        self.line(&format!("int64_t {n} = 0;"));
                        format!(
                            "veree_parse_i64({s}, &{n}) ? ({oty}){{.tag = 1, .value = {n}}} : ({oty}){{.tag = 0}}"
                        )
                    }
                    TextOp::FromBytes => unreachable!("made of an array, above"),
                };
                self.made(&ty, &value)
            }
            _ => unreachable!("a text expression"),
        }
    }
}
