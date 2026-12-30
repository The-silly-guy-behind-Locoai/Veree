//! Text in memory: constant-time comparison of secrets, text from outside
//! (`Untrusted`) and its operations, and interpolation.

use crate::calls::PTR;
use crate::encode::Val;
use crate::encode::op::*;
use crate::func::FnGen;
use crate::host;
use veree_ast::tast::*;

impl FnGen<'_, '_> {
    /// `a.ct_eq(b)`: every byte compared, with no early exit. Lengths
    /// are public.
    pub(crate) fn ct_eq(&mut self, a: TExprId, b: TExprId) {
        let ty = self.prog.base(&self.ty(a));
        let v = self.slot(&ty);
        self.expr(a);
        let x = self.stash(v);
        self.expr(b);
        let y = self.stash(v);
        match &ty {
            Ty::Str | Ty::Array(_) => {
                let f = self.cx.rt.ct_eq;
                let is_str = ty == Ty::Str;
                for t in [x, y] {
                    // Bytes from: a string's bytes, or an array's slots.
                    self.c().local_get(t);
                    if is_str {
                        self.c().i32_const(4);
                        self.c().op(I32_ADD);
                    } else {
                        self.c().load(PTR, 8);
                    }
                    self.c().local_get(t);
                    self.c().load(PTR, 0);
                    if !is_str {
                        self.c().i32_const(3);
                        self.c().op(I32_SHL);
                    }
                }
                self.c().call(f);
            }
            _ => {
                self.c().local_get(x);
                self.c().local_get(y);
                self.c().op(if v == Val::I64 { I64_EQ } else { I32_EQ });
            }
        }
    }

    /// The functions on text from outside.
    pub(crate) fn text_op(&mut self, op: TextOp, v: TExprId) {
        self.expr(v);
        if op == TextOp::FromBytes {
            // The new string, or 0.
            let from_bytes = self.cx.rt.from_bytes;
            self.c().call(from_bytes);
            let s = self.stash(PTR);
            self.c().local_get(s);
            self.c().i32_const(0);
            self.c().op(I32_NE);
            let some = self.stash(Val::I32);
            return self.option(some, s, &Ty::Str);
        }
        let s = self.stash(PTR);
        self.c().local_get(s);
        match op {
            TextOp::EscapeHtml => self.c().call(host::ESCAPE_HTML),
            TextOp::QuoteSql | TextOp::QuoteShell => {
                self.c().i32_const(i32::from(op == TextOp::QuoteShell));
                self.c().call(host::QUOTE);
            }
            TextOp::CheckPath => {
                self.c().call(host::CHECK_PATH);
                let ok = self.stash(Val::I32);
                self.option(ok, s, &Ty::Str);
            }
            TextOp::ParseInt => {
                let cell = self.alloc(8);
                self.c().local_get(cell);
                self.c().call(host::PARSE_I64);
                let ok = self.stash(Val::I32);
                self.c().local_get(cell);
                self.c().load(Val::I64, 0);
                let n = self.stash(Val::I64);
                self.option(ok, n, &Ty::I64);
            }
            TextOp::FromBytes => unreachable!("made of an array, above"),
        }
    }

    /// Push the text `print` and interpolation show for value `v`.
    pub fn text_of(&mut self, v: TExprId) {
        let ty = self.prog.base(&self.ty(v));
        self.expr(v);
        match ty {
            Ty::Str => {}
            Ty::F64 => self.c().call(host::F64_TEXT),
            Ty::Bool => {
                let (t, f) = (self.cx.str("true"), self.cx.str("false"));
                self.if_(Some(PTR));
                self.c().i32_const(t);
                self.c().else_();
                self.c().i32_const(f);
                self.end();
            }
            _ => {
                if self.slot(&ty) == Val::I32 {
                    self.c().op(I64_EXTEND_I32_S);
                }
                let f = self.cx.rt.i64_text;
                self.c().call(f);
            }
        }
    }

    /// String interpolation: the parts' texts joined.
    pub fn interp(&mut self, parts: &[TInterp]) {
        let cat = self.cx.rt.cat;
        if parts.is_empty() {
            let empty = self.cx.str("");
            self.c().i32_const(empty);
            return;
        }
        for (i, p) in parts.iter().enumerate() {
            match p {
                TInterp::Text(t) => {
                    let a = self.cx.str(t);
                    self.c().i32_const(a);
                }
                TInterp::Value(v) => self.text_of(*v),
            }
            if i > 0 {
                self.c().call(cat);
            }
        }
    }
}
