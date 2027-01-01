//! Random numbers and the time: what a run takes from outside besides
//! its input. Every backend computes `random` the same way from the same
//! seed, so a run with a fixed seed prints the same everywhere.
//!
//! The generator is splitmix64 over a 64-bit state that starts at the
//! seed: each draw adds [`GOLDEN`] to the state and mixes it. A draw in
//! `lo..hi` is `lo + z % (hi - lo)`, all in wrapping 64-bit arithmetic.
//!
//! A run takes its seed from the environment variable `VEREE_SEED`, or
//! from the time if it is not set. With `VEREE_CLOCK` set to a number of
//! milliseconds, `now()` starts there and adds one at each reading;
//! otherwise it reads the real clock.

/// Added to the state at each draw.
pub const GOLDEN: u64 = 0x9E37_79B9_7F4A_7C15;
/// The two multipliers of the mix.
pub const MIX1: u64 = 0xBF58_476D_1CE4_E5B9;
pub const MIX2: u64 = 0x94D0_49BB_1331_11EB;

/// The environment variables a run reads.
pub const SEED_VAR: &str = "VEREE_SEED";
pub const CLOCK_VAR: &str = "VEREE_CLOCK";

/// The seed and clock of tests: `veree test`, and the golden and
/// differential tests (which give compiled programs the same values).
pub const TEST_SEED: u64 = 1;
/// 2026-01-01 00:00 UTC, in milliseconds.
pub const TEST_CLOCK: i64 = 1_767_225_600_000;

/// What `table_key()` gives: a secret the system draws once per run, from
/// 0 to this number, 2^62 - 1. The tables of std/collections.vr hash with
/// it, so that nobody can prepare keys that share a hash.
pub const TABLE_KEY_MAX: i64 = (1 << 62) - 1;
/// The same with a fixed seed, whose runs are all alike.
pub const TEST_TABLE_KEY: i64 = 1_234_567_890_123_456_789;

/// The trap of `s.byte(i)` out of bounds, with the index and the length.
pub fn byte_out_of_bounds(i: i64, len: i64) -> String {
    format!("byte {i} is out of bounds for a string of length {len}")
}

/// The trap of `random(lo, hi)` with `lo >= hi`.
pub const RANDOM_EMPTY: &str = "`random(lo, hi)` needs lo < hi";

/// The next number of the generator.
pub fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(GOLDEN);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(MIX1);
    z = (z ^ (z >> 27)).wrapping_mul(MIX2);
    z ^ (z >> 31)
}

/// A draw in `lo..hi` (`lo < hi`).
pub fn draw(state: &mut u64, lo: i64, hi: i64) -> i64 {
    let span = (hi as u64).wrapping_sub(lo as u64);
    lo.wrapping_add((next(state) % span) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_stay_in_range_and_repeat() {
        let (mut a, mut b) = (TEST_SEED, TEST_SEED);
        for _ in 0..1000 {
            let x = draw(&mut a, -3, 4);
            assert!((-3..4).contains(&x));
            assert_eq!(x, draw(&mut b, -3, 4));
        }
        let mut s = 0;
        assert_eq!(next(&mut s), 0xE220_A839_7B1D_CDAF);
        let mut wide = 7;
        let x = draw(&mut wide, i64::MIN, i64::MAX);
        assert!(x < i64::MAX);
    }
}
