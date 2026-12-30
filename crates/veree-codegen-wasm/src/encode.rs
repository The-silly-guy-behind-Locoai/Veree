//! The WebAssembly binary format: as much of it as the code generator
//! uses. A [`Module`] holds imports, functions, globals, one memory, the
//! exports and one data segment; [`Code`] writes instructions.

/// A value type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Val {
    I32,
    I64,
    F64,
}

impl Val {
    fn byte(self) -> u8 {
        match self {
            Val::I32 => 0x7f,
            Val::I64 => 0x7e,
            Val::F64 => 0x7c,
        }
    }
}

/// A function type.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Sig {
    pub params: Vec<Val>,
    pub results: Vec<Val>,
}

impl Sig {
    pub fn new(params: &[Val], results: &[Val]) -> Sig {
        Sig {
            params: params.to_vec(),
            results: results.to_vec(),
        }
    }
}

/// An imported function.
pub struct Import {
    pub module: &'static str,
    pub name: &'static str,
    pub sig: Sig,
}

/// A defined function: its type, its locals after the parameters, and its
/// instructions (without the final `end`).
pub struct Func {
    pub sig: Sig,
    pub locals: Vec<Val>,
    pub code: Code,
}

#[derive(Default)]
pub struct Module {
    pub imports: Vec<Import>,
    pub funcs: Vec<Func>,
    /// Mutable globals with their initial values.
    pub globals: Vec<(Val, i64)>,
    /// Exported functions by name and index.
    pub exports: Vec<(String, u32)>,
    /// Bytes placed in memory at `data_base`.
    pub data: Vec<u8>,
    pub data_base: u32,
    /// Initial memory size in 64 KiB pages.
    pub pages: u32,
    /// The function to call for each Veree function that is compiled.
    pub wrappers: Vec<Option<u32>>,
}

impl Module {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = b"\0asm".to_vec();
        out.extend([1, 0, 0, 0]);
        let mut sigs: Vec<Sig> = Vec::new();
        let mut sig_index = |s: &Sig| -> u32 {
            match sigs.iter().position(|t| t == s) {
                Some(i) => i as u32,
                None => {
                    sigs.push(s.clone());
                    (sigs.len() - 1) as u32
                }
            }
        };
        let import_sigs: Vec<u32> = self.imports.iter().map(|i| sig_index(&i.sig)).collect();
        let func_sigs: Vec<u32> = self.funcs.iter().map(|f| sig_index(&f.sig)).collect();
        // Types.
        section(&mut out, 1, |s| {
            vec_len(s, sigs.len());
            for t in &sigs {
                s.push(0x60);
                vec_len(s, t.params.len());
                s.extend(t.params.iter().map(|v| v.byte()));
                vec_len(s, t.results.len());
                s.extend(t.results.iter().map(|v| v.byte()));
            }
        });
        // Imports.
        section(&mut out, 2, |s| {
            vec_len(s, self.imports.len());
            for (i, sig) in self.imports.iter().zip(&import_sigs) {
                name(s, i.module);
                name(s, i.name);
                s.push(0x00);
                uleb(s, u64::from(*sig));
            }
        });
        // Function types.
        section(&mut out, 3, |s| {
            vec_len(s, func_sigs.len());
            for t in &func_sigs {
                uleb(s, u64::from(*t));
            }
        });
        // One memory, at least `pages` pages.
        section(&mut out, 5, |s| {
            s.extend([1, 0x00]);
            uleb(s, u64::from(self.pages));
        });
        // Globals.
        section(&mut out, 6, |s| {
            vec_len(s, self.globals.len());
            for (v, init) in &self.globals {
                s.extend([v.byte(), 0x01]);
                let mut c = Code::default();
                match v {
                    Val::I32 => c.i32_const(*init as i32),
                    Val::I64 => c.i64_const(*init),
                    Val::F64 => c.f64_const(*init as f64),
                }
                s.extend(&c.bytes);
                s.push(0x0b);
            }
        });
        // Exports: the functions named, and the memory.
        section(&mut out, 7, |s| {
            vec_len(s, self.exports.len() + 1);
            for (n, index) in &self.exports {
                name(s, n);
                s.push(0x00);
                uleb(s, u64::from(*index));
            }
            name(s, "memory");
            s.extend([0x02, 0x00]);
        });
        // Code.
        section(&mut out, 10, |s| {
            vec_len(s, self.funcs.len());
            for f in &self.funcs {
                let mut body = Vec::new();
                let mut runs: Vec<(u32, Val)> = Vec::new();
                for v in &f.locals {
                    match runs.last_mut() {
                        Some((n, w)) if w == v => *n += 1,
                        _ => runs.push((1, *v)),
                    }
                }
                vec_len(&mut body, runs.len());
                for (n, v) in runs {
                    uleb(&mut body, u64::from(n));
                    body.push(v.byte());
                }
                body.extend(&f.code.bytes);
                body.push(0x0b);
                vec_len(s, body.len());
                s.extend(body);
            }
        });
        // Data: one active segment.
        section(&mut out, 11, |s| {
            s.extend([1, 0x00]);
            let mut c = Code::default();
            c.i32_const(self.data_base as i32);
            s.extend(&c.bytes);
            s.push(0x0b);
            vec_len(s, self.data.len());
            s.extend(&self.data);
        });
        out
    }
}

fn section(out: &mut Vec<u8>, id: u8, fill: impl FnOnce(&mut Vec<u8>)) {
    let mut s = Vec::new();
    fill(&mut s);
    out.push(id);
    vec_len(out, s.len());
    out.extend(s);
}

fn vec_len(out: &mut Vec<u8>, n: usize) {
    uleb(out, n as u64);
}

fn name(out: &mut Vec<u8>, n: &str) {
    vec_len(out, n.len());
    out.extend(n.as_bytes());
}

pub fn uleb(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

pub fn sleb(out: &mut Vec<u8>, mut v: i64) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        let done = (v == 0 && byte & 0x40 == 0) || (v == -1 && byte & 0x40 != 0);
        if done {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// Instructions of one function body.
#[derive(Default)]
pub struct Code {
    pub bytes: Vec<u8>,
}

pub mod op;

impl Code {
    pub fn op(&mut self, b: u8) {
        self.bytes.push(b);
    }

    pub fn i32_const(&mut self, v: i32) {
        self.bytes.push(0x41);
        sleb(&mut self.bytes, i64::from(v));
    }

    pub fn i64_const(&mut self, v: i64) {
        self.bytes.push(0x42);
        sleb(&mut self.bytes, v);
    }

    pub fn f64_const(&mut self, v: f64) {
        self.bytes.push(0x44);
        self.bytes.extend(v.to_le_bytes());
    }

    fn with_index(&mut self, op: u8, i: u32) {
        self.bytes.push(op);
        uleb(&mut self.bytes, u64::from(i));
    }

    pub fn local_get(&mut self, i: u32) {
        self.with_index(0x20, i);
    }

    pub fn local_set(&mut self, i: u32) {
        self.with_index(0x21, i);
    }

    pub fn local_tee(&mut self, i: u32) {
        self.with_index(0x22, i);
    }

    pub fn global_get(&mut self, i: u32) {
        self.with_index(0x23, i);
    }

    pub fn global_set(&mut self, i: u32) {
        self.with_index(0x24, i);
    }

    pub fn call(&mut self, f: u32) {
        self.with_index(0x10, f);
    }

    fn block_type(&mut self, op: u8, result: Option<Val>) {
        self.bytes.push(op);
        self.bytes.push(result.map_or(0x40, Val::byte));
    }

    pub fn block(&mut self, result: Option<Val>) {
        self.block_type(0x02, result);
    }

    pub fn loop_(&mut self, result: Option<Val>) {
        self.block_type(0x03, result);
    }

    pub fn if_(&mut self, result: Option<Val>) {
        self.block_type(0x04, result);
    }

    pub fn else_(&mut self) {
        self.bytes.push(0x05);
    }

    pub fn end(&mut self) {
        self.bytes.push(0x0b);
    }

    pub fn br(&mut self, depth: u32) {
        self.with_index(0x0c, depth);
    }

    pub fn br_if(&mut self, depth: u32) {
        self.with_index(0x0d, depth);
    }

    /// Load a value of type `v` from the address on the stack plus `offset`.
    pub fn load(&mut self, v: Val, offset: u32) {
        let (op, align) = match v {
            Val::I32 => (0x28, 2),
            Val::I64 => (0x29, 3),
            Val::F64 => (0x2b, 3),
        };
        self.mem(op, align, offset);
    }

    /// Store a value of type `v` at the address below it plus `offset`.
    pub fn store(&mut self, v: Val, offset: u32) {
        let (op, align) = match v {
            Val::I32 => (0x36, 2),
            Val::I64 => (0x37, 3),
            Val::F64 => (0x39, 3),
        };
        self.mem(op, align, offset);
    }

    pub fn load8_u(&mut self, offset: u32) {
        self.mem(0x2d, 0, offset);
    }

    pub fn store8(&mut self, offset: u32) {
        self.mem(0x3a, 0, offset);
    }

    fn mem(&mut self, op: u8, align: u32, offset: u32) {
        self.bytes.push(op);
        uleb(&mut self.bytes, u64::from(align));
        uleb(&mut self.bytes, u64::from(offset));
    }

    pub fn memory_size(&mut self) {
        self.bytes.extend([0x3f, 0x00]);
    }

    pub fn memory_grow(&mut self) {
        self.bytes.extend([0x40, 0x00]);
    }

    /// `memory.copy`: destination, source, length.
    pub fn memory_copy(&mut self) {
        self.bytes.extend([0xfc, 10, 0x00, 0x00]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leb128() {
        let enc = |v: i64| {
            let mut out = Vec::new();
            sleb(&mut out, v);
            out
        };
        assert_eq!(enc(0), [0]);
        assert_eq!(enc(-1), [0x7f]);
        assert_eq!(enc(63), [0x3f]);
        assert_eq!(enc(64), [0xc0, 0x00]);
        assert_eq!(enc(-64), [0x40]);
        assert_eq!(enc(-65), [0xbf, 0x7f]);
        let mut out = Vec::new();
        uleb(&mut out, 624485);
        assert_eq!(out, [0xe5, 0x8e, 0x26]);
    }
}
