//! Values in memory: structs, variants, arrays, strings, and input.

use crate::calls::PTR;
use crate::encode::Val;
use crate::encode::op::*;
use crate::func::FnGen;
use crate::{Derived, host, layout};
use veri_ast::tast::*;

impl FnGen<'_, '_> {
    /// Expressions that build or read values in memory.
    pub fn value(&mut self, id: TExprId) {
        let e = self.prog.expr(id);
        let ty = e.ty.clone();
        let span = e.span;
        match &e.kind {
            TExprKind::Array(items) => {
                let elem = layout::elem(self.prog, &ty);
                let v = self.slot(&elem);
                let new_array = self.cx.rt.new_array;
                self.c().i32_const(items.len() as i32);
                self.c().call(new_array);
                let a = self.stash(PTR);
                self.c().local_get(a);
                self.c().load(PTR, 8);
                let data = self.stash(PTR);
                for (i, item) in items.iter().enumerate() {
                    self.c().local_get(data);
                    self.expr(*item);
                    self.c().store(v, 8 * i as u32);
                }
                self.c().local_get(a);
            }
            TExprKind::Index(base, index) => {
                self.expr(*base);
                let a = self.stash(PTR);
                self.index_value(*index);
                let i = self.stash(Val::I64);
                if self.keeps(Check::Op(id)) {
                    self.bounds(i, a, span);
                }
                self.c().local_get(a);
                self.element(i, &ty);
            }
            TExprKind::Slice(base, lo, hi) => self.slice(id, *base, *lo, *hi, &ty),
            TExprKind::Push(arr, v) => {
                let elem = layout::elem(self.prog, &self.ty(*arr));
                let sv = self.slot(&elem);
                self.expr(*arr);
                let a = self.stash(PTR);
                self.expr(*v);
                let x = self.stash(sv);
                let push = self.cx.rt.push_slot;
                self.c().local_get(a);
                self.c().call(push);
                self.c().local_get(x);
                self.c().store(sv, 0);
                self.c().i32_const(0);
            }
            TExprKind::Pop(arr) => {
                let elem = layout::elem(self.prog, &self.ty(*arr));
                let sv = self.slot(&elem);
                self.expr(*arr);
                let pop = self.cx.rt.pop_slot;
                self.c().call(pop);
                let at = self.stash(PTR);
                let p = self.alloc(16);
                self.c().local_get(p);
                self.c().local_get(at);
                self.c().i32_const(0);
                self.c().op(I32_NE);
                self.c().store(Val::I32, 0);
                self.c().local_get(at);
                self.if_(None);
                self.c().local_get(p);
                self.c().local_get(at);
                self.c().load(sv, 0);
                self.c().store(sv, 8);
                self.end();
                self.c().local_get(p);
            }
            TExprKind::Join(parts, sep) => {
                self.expr(*parts);
                self.expr(*sep);
                let join = self.cx.rt.join;
                self.c().call(join);
            }
            TExprKind::Struct(fields) => {
                let defs = layout::struct_fields(self.prog, &ty).to_vec();
                let p = self.alloc(layout::struct_size(self.prog, &ty));
                for (i, (f, def)) in fields.iter().zip(&defs).enumerate() {
                    let v = self.slot(&def.ty);
                    self.c().local_get(p);
                    self.expr(*f);
                    self.c().store(v, 8 * i as u32);
                }
                self.c().local_get(p);
            }
            TExprKind::Variant(tag, fields) => {
                let types = layout::variant_fields(self.prog, &ty, *tag);
                let p = self.alloc(8 + 8 * fields.len() as i32);
                self.store_const(p, 0, *tag as i32);
                for (j, (f, fty)) in fields.iter().zip(&types).enumerate() {
                    let v = self.slot(fty);
                    self.c().local_get(p);
                    self.expr(*f);
                    self.c().store(v, 8 + 8 * j as u32);
                }
                self.c().local_get(p);
            }
            TExprKind::CtEq(a, b) => self.ct_eq(*a, *b),
            TExprKind::ReadLine => {
                self.c().call(host::READ_LINE);
                let s = self.stash(PTR);
                self.c().local_get(s);
                self.c().i32_const(0);
                self.c().op(I32_NE);
                let some = self.stash(Val::I32);
                self.option(some, s, &Ty::Str);
            }
            TExprKind::Text(op, v) => self.text_op(*op, *v),
            TExprKind::Random(lo, hi) => {
                self.expr(*lo);
                let lo = self.stash(Val::I64);
                self.expr(*hi);
                let hi = self.stash(Val::I64);
                self.c().local_get(lo);
                self.c().local_get(hi);
                self.c().op(I64_LT_S);
                self.check(span, veri_ast::tast::outside::RANDOM_EMPTY);
                self.c().local_get(lo);
                self.c().local_get(hi);
                self.c().call(host::RANDOM);
            }
            TExprKind::Now => self.c().call(host::NOW),
            TExprKind::System(SysOp::Eprint, args) => {
                self.expr(args[0]);
                self.c().call(host::EPRINT);
                self.c().i32_const(0);
            }
            TExprKind::System(SysOp::Exit, args) => {
                self.expr(args[0]);
                let loc = self.cx.loc(span);
                self.c().i32_const(loc);
                self.c().call(host::EXIT);
                self.c().op(UNREACHABLE);
            }
            TExprKind::System(op, args) => {
                for a in args {
                    self.expr(*a);
                }
                self.c().call(match op {
                    SysOp::Args => host::PROGRAM_ARGS,
                    SysOp::ReadFile => host::READ_FILE,
                    SysOp::WriteFile => host::WRITE_FILE,
                    SysOp::RunProgram => host::RUN_PROGRAM,
                    SysOp::Eprint | SysOp::Exit => unreachable!("handled above"),
                });
            }
            TExprKind::Byte(s, i) => {
                // A string is a 4-byte length, then its bytes.
                self.expr(*s);
                let s = self.stash(PTR);
                self.expr(*i);
                let i = self.stash(Val::I64);
                if self.keeps(Check::Op(id)) {
                    let (loc, check) = (self.cx.loc(span), self.cx.rt.byte_index);
                    self.c().local_get(i);
                    self.c().local_get(s);
                    self.c().load(PTR, 0);
                    self.c().op(I64_EXTEND_I32_U);
                    self.c().i32_const(loc);
                    self.c().call(check);
                    self.c().op(DROP);
                }
                self.c().local_get(s);
                self.c().local_get(i);
                self.c().op(I32_WRAP_I64);
                self.c().op(I32_ADD);
                self.c().load8_u(4);
                self.c().op(I64_EXTEND_I32_U);
            }
            _ => unreachable!("a value expression"),
        }
    }

    /// Push an index or slice bound as an i64 (an `i32` is widened).
    pub fn index_value(&mut self, e: TExprId) {
        self.expr(e);
        if self.val(&self.ty(e)) == Some(Val::I32) {
            self.c().op(I64_EXTEND_I32_S);
        }
    }

    /// Trap at `span` unless i64 temporary `i` indexes array temporary `a`.
    pub fn bounds(&mut self, i: u32, a: u32, span: veri_diagnostics::Span) {
        let (loc, index) = (self.cx.loc(span), self.cx.rt.index);
        self.c().local_get(i);
        self.c().local_get(a);
        self.c().load(PTR, 0);
        self.c().op(I64_EXTEND_I32_U);
        self.c().i32_const(loc);
        self.c().call(index);
        self.c().op(DROP);
    }

    /// With an array on the stack, push its element at i64 temporary `i`,
    /// of type `elem`.
    pub fn element(&mut self, i: u32, elem: &Ty) {
        let v = self.slot(elem);
        let c = self.c();
        c.load(PTR, 8);
        c.local_get(i);
        c.op(I32_WRAP_I64);
        c.i32_const(3);
        c.op(I32_SHL);
        c.op(I32_ADD);
        c.load(v, 0);
    }

    /// `base[lo..hi]`: a new string, or a copy of part of an array (with
    /// elements that hold arrays copied too: each has one owner).
    fn slice(
        &mut self,
        id: TExprId,
        base: TExprId,
        lo: Option<TExprId>,
        hi: Option<TExprId>,
        ty: &Ty,
    ) {
        let span = self.prog.expr(id).span;
        let loc = self.cx.loc(span);
        self.expr(base);
        let b = self.stash(PTR);
        match lo {
            Some(e) => self.index_value(e),
            None => self.c().i64_const(0),
        }
        let l = self.stash(Val::I64);
        match hi {
            Some(e) => self.index_value(e),
            None => {
                self.c().local_get(b);
                self.c().load(PTR, 0);
                self.c().op(I64_EXTEND_I32_U);
            }
        }
        let h = self.stash(Val::I64);
        if self.prog.base(ty) == Ty::Str {
            let f = self.cx.rt.str_slice;
            for t in [b, l, h] {
                self.c().local_get(t);
            }
            self.c().i32_const(loc);
            self.c().call(f);
            return;
        }
        if self.keeps(Check::Op(id)) {
            let (what, f) = (self.cx.str("an array"), self.cx.rt.slice_check);
            self.c().local_get(l);
            self.c().local_get(h);
            self.c().local_get(b);
            self.c().load(PTR, 0);
            self.c().op(I64_EXTEND_I32_U);
            self.c().i32_const(what);
            self.c().i32_const(loc);
            self.c().call(f);
        }
        let elem = layout::elem(self.prog, ty);
        let new_array = self.cx.rt.new_array;
        self.c().local_get(h);
        self.c().local_get(l);
        self.c().op(I64_SUB);
        self.c().op(I32_WRAP_I64);
        let n = self.stash(Val::I32);
        self.c().local_get(n);
        self.c().call(new_array);
        let a = self.stash(PTR);
        // Source: b.data + 8 * lo.
        self.c().local_get(b);
        self.c().load(PTR, 8);
        self.c().local_get(l);
        self.c().op(I32_WRAP_I64);
        self.c().i32_const(3);
        self.c().op(I32_SHL);
        self.c().op(I32_ADD);
        let src = self.stash(PTR);
        self.c().local_get(a);
        self.c().load(PTR, 8);
        let dst = self.stash(PTR);
        if self.prog.is_copy(&elem) {
            self.c().local_get(dst);
            self.c().local_get(src);
            self.c().local_get(n);
            self.c().i32_const(3);
            self.c().op(I32_SHL);
            self.c().memory_copy();
        } else {
            let copy = self.cx.derived(Derived::Clone, &elem);
            let k = self.temp(Val::I32);
            self.count(k, n, |g| {
                for t in [dst, src] {
                    g.c().local_get(t);
                    g.c().local_get(k);
                    g.c().i32_const(3);
                    g.c().op(I32_SHL);
                    g.c().op(I32_ADD);
                }
                g.c().load(PTR, 0);
                g.c().call(copy);
                g.c().store(PTR, 0);
            });
        }
        self.c().local_get(a);
    }

    /// `for k in 0..n` over i32 temporaries.
    pub fn count(&mut self, k: u32, n: u32, body: impl FnOnce(&mut Self)) {
        self.c().i32_const(0);
        self.c().local_set(k);
        self.c().block(None);
        self.c().loop_(None);
        self.c().local_get(k);
        self.c().local_get(n);
        self.c().op(I32_GE_S);
        self.c().br_if(1);
        body(self);
        self.c().local_get(k);
        self.c().i32_const(1);
        self.c().op(I32_ADD);
        self.c().local_set(k);
        self.c().br(0);
        self.c().end();
        self.c().end();
    }

    /// `a.ct_eq(b)`: every byte compared, with no early exit. Lengths
    /// are public.
    fn ct_eq(&mut self, a: TExprId, b: TExprId) {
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
    fn text_op(&mut self, op: TextOp, v: TExprId) {
        self.expr(v);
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
