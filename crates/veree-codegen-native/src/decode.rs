//! Instructions of a function body, decoded from the bytes the WebAssembly
//! backend wrote (crates/veree-codegen-wasm src/encode.rs): exactly the
//! instructions that backend uses.

use veree_codegen_wasm::encode::Val;

/// One instruction. Plain numeric instructions keep their opcode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Instr {
    Unreachable,
    Return,
    Drop,
    Block(Option<Val>),
    Loop(Option<Val>),
    If(Option<Val>),
    Else,
    End,
    Br(u32),
    BrIf(u32),
    Call(u32),
    LocalGet(u32),
    LocalSet(u32),
    LocalTee(u32),
    GlobalGet(u32),
    GlobalSet(u32),
    Load(Val, u32),
    Store(Val, u32),
    Load8U(u32),
    Store8(u32),
    MemorySize,
    MemoryGrow,
    MemoryCopy,
    I32Const(i32),
    I64Const(i64),
    F64Const(u64),
    /// A numeric instruction with no immediates, by opcode.
    Num(u8),
}

/// Decode a function body (without its final `end`).
pub fn decode(bytes: &[u8]) -> Vec<Instr> {
    let mut r = Reader { bytes, at: 0 };
    let mut out = Vec::new();
    while r.at < bytes.len() {
        out.push(r.instr());
    }
    out
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> u8 {
        let b = self.bytes[self.at];
        self.at += 1;
        b
    }

    fn uleb(&mut self) -> u64 {
        let (mut v, mut shift) = (0u64, 0);
        loop {
            let b = self.byte();
            v |= u64::from(b & 0x7f) << shift;
            shift += 7;
            if b & 0x80 == 0 {
                return v;
            }
        }
    }

    fn u32(&mut self) -> u32 {
        self.uleb() as u32
    }

    fn sleb(&mut self) -> i64 {
        let (mut v, mut shift) = (0i64, 0);
        loop {
            let b = self.byte();
            v |= i64::from(b & 0x7f) << shift;
            shift += 7;
            if b & 0x80 == 0 {
                if shift < 64 && b & 0x40 != 0 {
                    v |= -1 << shift;
                }
                return v;
            }
        }
    }

    fn block_type(&mut self) -> Option<Val> {
        match self.byte() {
            0x40 => None,
            b => Some(val(b)),
        }
    }

    /// A memory access's alignment (ignored) and offset.
    fn offset(&mut self) -> u32 {
        self.uleb();
        self.u32()
    }

    fn instr(&mut self) -> Instr {
        let op = self.byte();
        match op {
            0x00 => Instr::Unreachable,
            0x02 => Instr::Block(self.block_type()),
            0x03 => Instr::Loop(self.block_type()),
            0x04 => Instr::If(self.block_type()),
            0x05 => Instr::Else,
            0x0b => Instr::End,
            0x0c => Instr::Br(self.u32()),
            0x0d => Instr::BrIf(self.u32()),
            0x0f => Instr::Return,
            0x10 => Instr::Call(self.u32()),
            0x1a => Instr::Drop,
            0x20 => Instr::LocalGet(self.u32()),
            0x21 => Instr::LocalSet(self.u32()),
            0x22 => Instr::LocalTee(self.u32()),
            0x23 => Instr::GlobalGet(self.u32()),
            0x24 => Instr::GlobalSet(self.u32()),
            0x28 => Instr::Load(Val::I32, self.offset()),
            0x29 => Instr::Load(Val::I64, self.offset()),
            0x2b => Instr::Load(Val::F64, self.offset()),
            0x2d => Instr::Load8U(self.offset()),
            0x36 => Instr::Store(Val::I32, self.offset()),
            0x37 => Instr::Store(Val::I64, self.offset()),
            0x39 => Instr::Store(Val::F64, self.offset()),
            0x3a => Instr::Store8(self.offset()),
            0x3f => {
                self.byte();
                Instr::MemorySize
            }
            0x40 => {
                self.byte();
                Instr::MemoryGrow
            }
            0x41 => Instr::I32Const(self.sleb() as i32),
            0x42 => Instr::I64Const(self.sleb()),
            0x44 => {
                let mut b = [0u8; 8];
                for x in &mut b {
                    *x = self.byte();
                }
                Instr::F64Const(u64::from_le_bytes(b))
            }
            0xfc => {
                let sub = self.u32();
                assert_eq!(sub, 10, "the only 0xfc instruction used is memory.copy");
                self.byte();
                self.byte();
                Instr::MemoryCopy
            }
            0x45..=0xbf => Instr::Num(op),
            _ => panic!("opcode {op:#x} is not used by the WebAssembly backend"),
        }
    }
}

/// A value type from its byte.
pub fn val(b: u8) -> Val {
    match b {
        0x7f => Val::I32,
        0x7e => Val::I64,
        0x7c => Val::F64,
        _ => panic!("value type {b:#x} is not used by the WebAssembly backend"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veree_codegen_wasm::encode::Code;

    #[test]
    fn decodes_what_the_encoder_writes() {
        let mut c = Code::default();
        c.i32_const(-5);
        c.i64_const(i64::MIN);
        c.f64_const(0.5);
        c.block(Some(Val::I64));
        c.br_if(3);
        c.load(Val::F64, 300);
        c.end();
        assert_eq!(
            decode(&c.bytes),
            vec![
                Instr::I32Const(-5),
                Instr::I64Const(i64::MIN),
                Instr::F64Const(0.5f64.to_bits()),
                Instr::Block(Some(Val::I64)),
                Instr::BrIf(3),
                Instr::Load(Val::F64, 300),
                Instr::End,
            ]
        );
    }
}
