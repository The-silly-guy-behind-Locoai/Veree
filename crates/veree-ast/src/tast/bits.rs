//! Bit operations on `i32` and `i64`, which are methods: `&` already means
//! borrowing, and the precedence of `&` and `|` is a known source of
//! mistakes. Both types are two's complement on every target.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BitOp {
    /// `a.bit_and(b)`
    And,
    /// `a.bit_or(b)`
    Or,
    /// `a.bit_xor(b)`
    Xor,
    /// `a.bit_not()`
    Not,
    /// `a.shift_left(n)`: bits pushed out at the top are dropped.
    ShiftLeft,
    /// `a.shift_right(n)`: keeps the sign, the floor of `a / 2^n`.
    ShiftRight,
    /// `a.shift_right_zeros(n)`: fills with zeros.
    ShiftRightZeros,
    /// `a.count_ones()`: an i64.
    CountOnes,
}

impl BitOp {
    pub const ALL: [BitOp; 8] = [
        BitOp::And,
        BitOp::Or,
        BitOp::Xor,
        BitOp::Not,
        BitOp::ShiftLeft,
        BitOp::ShiftRight,
        BitOp::ShiftRightZeros,
        BitOp::CountOnes,
    ];

    /// How the method is written.
    pub fn as_str(self) -> &'static str {
        match self {
            BitOp::And => "bit_and",
            BitOp::Or => "bit_or",
            BitOp::Xor => "bit_xor",
            BitOp::Not => "bit_not",
            BitOp::ShiftLeft => "shift_left",
            BitOp::ShiftRight => "shift_right",
            BitOp::ShiftRightZeros => "shift_right_zeros",
            BitOp::CountOnes => "count_ones",
        }
    }

    pub fn named(name: &str) -> Option<BitOp> {
        BitOp::ALL.into_iter().find(|op| op.as_str() == name)
    }

    /// Whether the method takes a value besides the receiver.
    pub fn has_argument(self) -> bool {
        !matches!(self, BitOp::Not | BitOp::CountOnes)
    }

    /// The argument is an amount to shift by, which can be out of range.
    pub fn is_shift(self) -> bool {
        matches!(
            self,
            BitOp::ShiftLeft | BitOp::ShiftRight | BitOp::ShiftRightZeros
        )
    }

    /// The result for `a` and `b` (0 where there is no argument) of an
    /// integer `width` bits wide, 32 or 64. Values of an i32 are held sign
    /// extended. A shift amount is already checked to be in `0..width`.
    pub fn apply(self, a: i64, b: i64, width: u32) -> i64 {
        let narrow = |x: i64| {
            if width == 32 {
                i64::from(x as i32)
            } else {
                x
            }
        };
        let unsigned = if width == 32 {
            u64::from(a as u32)
        } else {
            a as u64
        };
        match self {
            BitOp::And => a & b,
            BitOp::Or => a | b,
            BitOp::Xor => a ^ b,
            BitOp::Not => !a,
            BitOp::ShiftLeft => narrow(((a as u64) << b) as i64),
            BitOp::ShiftRight => a >> b,
            BitOp::ShiftRightZeros => narrow((unsigned >> b) as i64),
            BitOp::CountOnes => i64::from(unsigned.count_ones()),
        }
    }
}

/// The trap of a shift by `n` of an integer `width` bits wide.
pub fn shift_out_of_range(n: i64, width: u32) -> String {
    format!("shift amount {n} is out of range 0..{width}")
}
