//! Assembly text, in a syntax both Apple's and the GNU assembler accept.
//! The two differ only in names: on macOS, C symbols start with `_` and
//! local labels with `L`; elsewhere, C symbols are bare and local labels
//! start with `.L`. The helpers for immediates and memory operands are
//! AArch64's (arm.rs).

use std::fmt::Write;

/// Which object format's naming rules to follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    MacOs,
    Linux,
}

impl Os {
    /// The system the compiler runs on, if native code can be made for it.
    pub fn host() -> Option<Os> {
        if cfg!(target_os = "macos") {
            Some(Os::MacOs)
        } else if cfg!(target_os = "linux") {
            Some(Os::Linux)
        } else {
            None
        }
    }
}

/// An assembly listing being written.
pub struct Asm {
    pub os: Os,
    pub text: String,
    /// Names made so far by [`Asm::fresh`].
    fresh: u32,
}

impl Asm {
    pub fn new(os: Os) -> Asm {
        Asm {
            os,
            text: String::new(),
            fresh: 0,
        }
    }

    /// A new number, for names of values and blocks in LLVM's language.
    pub fn fresh(&mut self) -> u32 {
        self.fresh += 1;
        self.fresh
    }

    /// The assembly name of a C symbol.
    pub fn sym(&self, name: &str) -> String {
        match self.os {
            Os::MacOs => format!("_{name}"),
            Os::Linux => name.to_string(),
        }
    }

    /// The assembly name of a label local to this file.
    pub fn local(&self, name: &str) -> String {
        match self.os {
            Os::MacOs => format!("L{name}"),
            Os::Linux => format!(".L{name}"),
        }
    }

    /// One instruction or directive, indented.
    pub fn ins(&mut self, text: &str) {
        self.text.push_str("    ");
        self.text.push_str(text);
        self.text.push('\n');
    }

    pub fn label(&mut self, name: &str) {
        self.text.push_str(name);
        self.text.push_str(":\n");
    }

    /// Put `value` in register `reg` (an `x` or `w` register).
    pub fn mov_imm(&mut self, reg: &str, value: u64) {
        let chunks = if reg.starts_with('w') { 2 } else { 4 };
        let mut first = true;
        for k in 0..chunks {
            let part = (value >> (16 * k)) & 0xffff;
            if part == 0 {
                continue;
            }
            let op = if first { "movz" } else { "movk" };
            self.ins(&format!("{op} {reg}, #{part}, lsl #{}", 16 * k));
            first = false;
        }
        if first {
            self.ins(&format!("movz {reg}, #0"));
        }
    }

    /// A load or store (`op` is `ldr`, `str`, `ldrb` or `strb`) of `reg`
    /// at `base + off`, where an access is `size` bytes. Large or unaligned
    /// offsets go through x16.
    pub fn mem(&mut self, op: &str, reg: &str, base: &str, off: u64, size: u64) {
        if off.is_multiple_of(size) && off / size < 4096 {
            self.ins(&format!("{op} {reg}, [{base}, #{off}]"));
        } else if off < 256 {
            let unscaled = op.replacen("ldr", "ldur", 1).replacen("str", "stur", 1);
            self.ins(&format!("{unscaled} {reg}, [{base}, #{off}]"));
        } else {
            self.mov_imm("x16", off);
            self.ins(&format!("add x16, {base}, x16"));
            self.ins(&format!("{op} {reg}, [x16]"));
        }
    }

    /// Put `sp + off` in register `reg`.
    pub fn sp_addr(&mut self, reg: &str, off: u64) {
        if off < 4096 {
            self.ins(&format!("add {reg}, sp, #{off}"));
        } else {
            self.mov_imm("x16", off);
            self.ins(&format!("add {reg}, sp, x16"));
        }
    }

    /// Bytes as `.byte` lines.
    pub fn bytes(&mut self, data: &[u8]) {
        for chunk in data.chunks(16) {
            let list: Vec<String> = chunk.iter().map(|b| b.to_string()).collect();
            let _ = writeln!(self.text, "    .byte {}", list.join(", "));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn immediates_take_the_fewest_moves() {
        let mut a = Asm::new(Os::Linux);
        a.mov_imm("w9", 0);
        a.mov_imm("x9", 0x1_0000_0005);
        a.mov_imm("w10", 0xffff_0000);
        assert_eq!(
            a.text,
            "    movz w9, #0\n    movz x9, #5, lsl #0\n    movk x9, #1, lsl #32\n    movz w10, #65535, lsl #16\n"
        );
    }
}
