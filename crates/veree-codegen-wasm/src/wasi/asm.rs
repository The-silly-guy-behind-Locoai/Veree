//! A notation for WebAssembly written by hand: words in the order the
//! instructions run. `$x` and `=x` read and set a local, `@g` and `=@g` a
//! global, `7` and `7L` are constants, `#t` the address of a text, and
//! `f!` calls `f`. Operators take their operands from the stack: `+` on
//! i32, `L+` on i64. `ld:8` and `st:8` read and write an i32 8 bytes past
//! an address, `ldL:` and `stL:` an i64, `ld8:` and `st8:` a byte.
//! `block`, `loop`, `if` (`if:i` with a result), `else`, `end`, `br:1`
//! and `brif:1` are WebAssembly's own.

use crate::encode::op::*;
use crate::encode::{Code, Func, Val, uleb};
use crate::global;
use crate::runtime::Fb;
use std::collections::HashMap;

pub struct Names<'a> {
    pub calls: HashMap<String, u32>,
    /// Texts by name: their addresses.
    pub texts: HashMap<&'a str, i32>,
    /// Globals by index.
    pub globals: &'a [&'a str],
}

pub struct Asm<'a> {
    names: &'a Names<'a>,
    f: Fb,
    locals: HashMap<&'a str, u32>,
}

/// `x`, `x:l` or `x:f`: a name and its type.
fn typed(word: &str) -> (&str, Val) {
    match word.split_once(':') {
        Some((n, "l")) => (n, Val::I64),
        Some((n, _)) => (n, Val::F64),
        None => (word, Val::I32),
    }
}

impl<'a> Asm<'a> {
    /// A function with the parameters and result of `sig` (`a b:l > i`)
    /// and more `locals`.
    pub fn new(names: &'a Names<'a>, sig: &'a str, locals: &'a str) -> Asm<'a> {
        let (params, result) = sig.split_once('>').unwrap_or((sig, ""));
        let params: Vec<(&str, Val)> = params.split_whitespace().map(typed).collect();
        let result: Vec<Val> = match result.trim() {
            "" => vec![],
            "l" => vec![Val::I64],
            "f" => vec![Val::F64],
            _ => vec![Val::I32],
        };
        let vals: Vec<Val> = params.iter().map(|(_, v)| *v).collect();
        let mut f = Fb::new(&vals, &result);
        let mut by_name: HashMap<&str, u32> = HashMap::new();
        for (i, (n, _)) in params.iter().enumerate() {
            by_name.insert(n, i as u32);
        }
        for (n, v) in locals.split_whitespace().map(typed) {
            by_name.insert(n, f.local(v));
        }
        Asm {
            names,
            f,
            locals: by_name,
        }
    }

    pub fn function(mut self, code: &str) -> Func {
        for w in code.split_whitespace() {
            self.word(w);
        }
        self.f.done()
    }

    fn global(&self, name: &str) -> u32 {
        let at = self.names.globals.iter().position(|g| *g == name);
        at.expect("a global of the layer") as u32
    }

    fn word(&mut self, w: &str) {
        if let Some(g) = w.strip_prefix("=@") {
            let g = self.global(g);
            return self.f.c.global_set(g);
        }
        if let Some(g) = w.strip_prefix('@') {
            let g = self.global(g);
            return self.f.c.global_get(g);
        }
        if let Some(x) = w.strip_prefix('=') {
            return self.f.c.local_set(self.locals[x]);
        }
        if let Some(x) = w.strip_prefix('$') {
            return self.f.c.local_get(self.locals[x]);
        }
        if let Some(t) = w.strip_prefix('#') {
            return self.f.c.i32_const(self.names.texts[t]);
        }
        if let Some(f) = w.strip_suffix('!') {
            return self.f.c.call(self.names.calls[f]);
        }
        if w.starts_with("veree:") {
            return self.f.c.call(self.names.calls[w]);
        }
        if let Ok(n) = w.parse::<i32>() {
            return self.f.c.i32_const(n);
        }
        if let Some(n) = w.strip_suffix('L').and_then(|n| n.parse::<i64>().ok()) {
            return self.f.c.i64_const(n);
        }
        let d = self.locals.get("d").copied();
        let c = &mut self.f.c;
        // A function of the host module counts its calls from none.
        if w == "enter" {
            let d = d.expect("a local `d`");
            c.global_get(global::DEPTH);
            c.local_set(d);
            c.i32_const(0);
            c.global_set(global::DEPTH);
            return c.i32_const(self.names.texts["host"]);
        }
        if w == "leave" {
            c.local_get(d.expect("a local `d`"));
            return c.global_set(global::DEPTH);
        }
        match w.split_once(':') {
            Some((op, n)) => with_number(c, op, n.parse().unwrap_or(0)),
            None => plain(c, w),
        }
    }
}

fn with_number(c: &mut Code, op: &str, n: u32) {
    match op {
        "ld" => c.load(Val::I32, n),
        "ldL" => c.load(Val::I64, n),
        "ld8" => c.load8_u(n),
        "st" => c.store(Val::I32, n),
        "stL" => c.store(Val::I64, n),
        "st8" => c.store8(n),
        "br" => c.br(n),
        "brif" => c.br_if(n),
        "if" => c.if_(Some(Val::I32)),
        _ => panic!("no instruction `{op}:`"),
    }
}

fn plain(c: &mut Code, w: &str) {
    match w {
        "block" => c.block(None),
        "loop" => c.loop_(None),
        "if" => c.if_(None),
        "else" => c.else_(),
        "end" => c.end(),
        "copy" => c.memory_copy(),
        _ => c.op(match w {
            "return" => RETURN,
            "drop" => DROP,
            "unreachable" => UNREACHABLE,
            "+" => I32_ADD,
            "-" => I32_SUB,
            "*" => I32_MUL,
            "shl" => I32_SHL,
            "or" => I32_OR,
            "eq" => I32_EQ,
            "eqz" => I32_EQZ,
            "lt" => I32_LT_S,
            "le" => I32_LE_S,
            "ge" => I32_GE_S,
            "L+" => I64_ADD,
            "L-" => I64_SUB,
            "L*" => I64_MUL,
            "Lu/" => I64_DIV_U,
            "Lu%" => I64_REM_U,
            "Lxor" => I64_XOR,
            "L<" => I64_LT_S,
            "L>" => I64_GT_S,
            "wrap" => I32_WRAP_I64,
            "extend" => I64_EXTEND_I32_S,
            "bits" => I64_REINTERPRET_F64,
            "float" => F64_REINTERPRET_I64,
            _ => panic!("no instruction `{w}`"),
        }),
    }
}

/// `code` with every call's function given by `place`.
pub fn renumber(code: &[u8], place: impl Fn(u32) -> u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < code.len() {
        let op = code[at];
        let end = after(code, at);
        if op == 0x10 {
            out.push(op);
            uleb(&mut out, u64::from(place(read_uleb(&code[at + 1..end]))));
        } else {
            out.extend(&code[at..end]);
        }
        at = end;
    }
    out
}

fn read_uleb(bytes: &[u8]) -> u32 {
    let parts = bytes.iter().enumerate();
    parts.fold(0, |n, (i, b)| n | u32::from(b & 0x7f) << (7 * i))
}

/// Where the instruction after the one at `at` starts.
fn after(code: &[u8], at: usize) -> usize {
    let leb = |from: usize| {
        let mut i = from;
        while code[i] & 0x80 != 0 {
            i += 1;
        }
        i + 1
    };
    match code[at] {
        // Block types, and the memory of `memory.size` and `memory.grow`.
        0x02..=0x04 | 0x3f | 0x40 => at + 2,
        0x0c | 0x0d | 0x10 | 0x20..=0x24 | 0x41 | 0x42 => leb(at + 1),
        // Loads and stores: the alignment, then the offset.
        0x28..=0x3e => leb(leb(at + 1)),
        0x44 => at + 9,
        0xfc => at + 4,
        _ => at + 1,
    }
}
