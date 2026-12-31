//! The runtime: helper functions written directly in WebAssembly. They
//! match the C runtime (veree-codegen-c src/runtime.c) and print the same
//! trap messages.

use crate::encode::op::*;
use crate::encode::{Code, Func, Sig, Val};
use crate::{Ctx, host};
use arith::*;
pub(crate) use memory::count_loop;
use memory::*;
use strings::*;

mod arith;
mod memory;
mod strings;

/// The index of each helper.
#[derive(Default)]
pub struct Rt {
    pub alloc: u32,
    pub copy: u32,
    pub cat: u32,
    pub i64_text: u32,
    pub str_eq: u32,
    pub ct_eq: u32,
    pub enter: u32,
    /// Checked `+ - * / %` for i64, then for i32.
    pub arith_i64: [u32; 5],
    pub arith_i32: [u32; 5],
    pub neg_i64: u32,
    pub neg_i32: u32,
    pub index: u32,
    pub slice_check: u32,
    pub boundary: u32,
    pub str_slice: u32,
    pub join: u32,
    pub from_bytes: u32,
    pub new_array: u32,
    pub push_slot: u32,
    pub pop_slot: u32,
    pub shift_slot: u32,
    pub byte_index: u32,
    pub decreases: u32,
    pub shift_amount: u32,
}

impl Rt {
    /// Each helper by name, in the order they are defined.
    pub fn helpers(&self) -> Vec<(&'static str, u32)> {
        let mut helpers = vec![
            ("alloc", self.alloc),
            ("copy", self.copy),
            ("cat", self.cat),
            ("i64_text", self.i64_text),
            ("str_eq", self.str_eq),
            ("ct_eq", self.ct_eq),
            ("enter", self.enter),
        ];
        let names = ["add", "sub", "mul", "div", "rem"];
        for (i, n) in names.iter().enumerate() {
            helpers.push((n, self.arith_i64[i]));
        }
        let names32 = ["add32", "sub32", "mul32", "div32", "rem32"];
        for (i, n) in names32.iter().enumerate() {
            helpers.push((n, self.arith_i32[i]));
        }
        helpers.extend([
            ("neg", self.neg_i64),
            ("neg32", self.neg_i32),
            ("index", self.index),
            ("slice_check", self.slice_check),
            ("boundary", self.boundary),
            ("str_slice", self.str_slice),
            ("join", self.join),
            ("from_bytes", self.from_bytes),
            ("new_array", self.new_array),
            ("push_slot", self.push_slot),
            ("pop_slot", self.pop_slot),
            ("shift_slot", self.shift_slot),
            ("byte_index", self.byte_index),
            ("decreases", self.decreases),
            ("shift_amount", self.shift_amount),
        ]);
        helpers
    }
}

/// A function under construction.
pub struct Fb {
    sig: Sig,
    locals: Vec<Val>,
    pub c: Code,
}

impl Fb {
    pub fn new(params: &[Val], results: &[Val]) -> Fb {
        Fb {
            sig: Sig::new(params, results),
            locals: Vec::new(),
            c: Code::default(),
        }
    }

    /// A new local of type `v`.
    pub fn local(&mut self, v: Val) -> u32 {
        self.locals.push(v);
        (self.sig.params.len() + self.locals.len() - 1) as u32
    }

    pub fn done(self) -> Func {
        Func {
            sig: self.sig,
            locals: self.locals,
            code: self.c,
        }
    }
}

/// A part of a message built at run time.
enum Part {
    /// A constant string (its address).
    Text(i32),
    /// A local holding a `Str`.
    Str(u32),
    /// A local holding an i64, written in decimal.
    Int(u32),
}

/// Push the concatenation of `parts`.
fn message(c: &mut Code, rt: &Rt, parts: &[Part]) {
    for (i, p) in parts.iter().enumerate() {
        match p {
            Part::Text(a) => c.i32_const(*a),
            Part::Str(l) => c.local_get(*l),
            Part::Int(l) => {
                c.local_get(*l);
                c.call(rt.i64_text);
            }
        }
        if i > 0 {
            c.call(rt.cat);
        }
    }
}

/// Trap at the location in local `loc` with the message made of `parts`.
fn trap(c: &mut Code, rt: &Rt, loc: u32, parts: &[Part]) {
    c.local_get(loc);
    message(c, rt, parts);
    c.call(host::TRAP);
    c.op(UNREACHABLE);
}

pub fn build(cx: &mut Ctx) {
    let mut rt = Rt {
        alloc: cx.reserve(),
        copy: cx.reserve(),
        cat: cx.reserve(),
        i64_text: cx.reserve(),
        str_eq: cx.reserve(),
        ct_eq: cx.reserve(),
        enter: cx.reserve(),
        ..Rt::default()
    };
    for i in 0..5 {
        rt.arith_i64[i] = cx.reserve();
        rt.arith_i32[i] = cx.reserve();
    }
    rt.neg_i64 = cx.reserve();
    rt.neg_i32 = cx.reserve();
    rt.index = cx.reserve();
    rt.slice_check = cx.reserve();
    rt.boundary = cx.reserve();
    rt.str_slice = cx.reserve();
    rt.join = cx.reserve();
    rt.from_bytes = cx.reserve();
    rt.new_array = cx.reserve();
    rt.push_slot = cx.reserve();
    rt.pop_slot = cx.reserve();
    rt.shift_slot = cx.reserve();
    rt.byte_index = cx.reserve();
    rt.decreases = cx.reserve();
    rt.shift_amount = cx.reserve();
    let defs = vec![
        (rt.alloc, alloc()),
        (rt.copy, copy(&rt)),
        (rt.cat, cat(&rt)),
        (rt.i64_text, i64_text(&rt)),
        (rt.str_eq, str_eq()),
        (rt.ct_eq, ct_eq()),
        (rt.enter, enter(cx)),
        (rt.neg_i64, neg(cx, Val::I64)),
        (rt.neg_i32, neg(cx, Val::I32)),
        (rt.index, index(cx, &rt)),
        (rt.slice_check, slice_check(cx, &rt)),
        (rt.boundary, boundary()),
        (rt.str_slice, str_slice(cx, &rt)),
        (rt.join, join(&rt)),
        (rt.from_bytes, from_bytes(&rt)),
        (rt.new_array, new_array(&rt)),
        (rt.push_slot, push_slot(&rt)),
        (rt.pop_slot, pop_slot()),
        (rt.shift_slot, shift_slot(&rt)),
        (rt.byte_index, byte_index(cx, &rt)),
        (rt.decreases, decreases(cx, &rt)),
        (rt.shift_amount, shift_amount(cx, &rt)),
    ];
    for (i, f) in defs {
        cx.define(i, f);
    }
    for i in 0..5 {
        let f = arith(cx, Val::I64, i);
        cx.define(rt.arith_i64[i], f);
        let f = arith(cx, Val::I32, i);
        cx.define(rt.arith_i32[i], f);
    }
    cx.rt = rt;
}
