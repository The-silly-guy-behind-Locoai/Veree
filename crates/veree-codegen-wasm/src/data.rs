//! Constant strings (literals, source locations, messages) in the data
//! segment, each stored once in the layout of a `Str`.

use std::collections::HashMap;

/// Where the data segment starts; address 0 stays unused.
pub const BASE: u32 = 16;

#[derive(Default)]
pub struct Data {
    pub bytes: Vec<u8>,
    seen: HashMap<String, u32>,
}

impl Data {
    /// The address of `s` as a `Str`.
    pub fn intern(&mut self, s: &str) -> u32 {
        if let Some(&a) = self.seen.get(s) {
            return a;
        }
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
        let addr = BASE + self.bytes.len() as u32;
        self.bytes.extend((s.len() as u32).to_le_bytes());
        self.bytes.extend(s.as_bytes());
        self.seen.insert(s.to_string(), addr);
        addr
    }

    /// The first address after the data, aligned to 8: where the heap starts.
    pub fn end(&self) -> u32 {
        (BASE + self.bytes.len() as u32 + 7) & !7
    }
}
