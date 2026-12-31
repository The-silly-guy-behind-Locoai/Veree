// The runtime of the JavaScript backend, after the C runtime (runtime.c):
// the same checks and the same trap messages. i64 values are BigInts;
// i32 and f64 values are Numbers; Str values are Uint8Arrays (UTF-8);
// arrays are Arrays; a struct is an Array of its fields; a variant of a
// sum type, Option or Result is [tag, ...fields]; () is 0.

const I64_MIN = -(2n ** 63n);
const I64_MAX = 2n ** 63n - 1n;
const I32_MIN = -(2 ** 31);
const I32_MAX = 2 ** 31 - 1;
const TRUE_TEXT = enc.encode('true');
const FALSE_TEXT = enc.encode('false');

// Loop iterations started and calls made, for `steps` in contracts; not
// counted while a contract is checked (veree_spec > 0).
let veree_steps = 0n;
let veree_spec = 0;
let veree_depth = 0;
// Locks the running task holds. A task runs to completion when it is
// spawned, so a held lock always belongs to the running task. A shared
// cell is an object `{ v }`, so copies of it reach the same cell.
let veree_held = 0;

function veree_enter(site) {
  if (veree_depth >= 10000) trap(site, 'stack overflow: more than 10000 nested calls');
  veree_depth++;
}

// ---- Checked integer arithmetic.
function veree_fit_i64(r, loc, sym) {
  if (r < I64_MIN || r > I64_MAX) trap(loc, `integer overflow in \`${sym}\` (i64)`);
  return r;
}

function veree_add_i64(a, b, loc) { return veree_fit_i64(a + b, loc, '+'); }
function veree_sub_i64(a, b, loc) { return veree_fit_i64(a - b, loc, '-'); }
function veree_mul_i64(a, b, loc) { return veree_fit_i64(a * b, loc, '*'); }

function veree_div_i64(a, b, loc) {
  if (b === 0n) trap(loc, 'division by zero');
  if (a === I64_MIN && b === -1n) trap(loc, 'integer overflow in `/` (i64)');
  return a / b;
}

function veree_rem_i64(a, b, loc) {
  if (b === 0n) trap(loc, 'division by zero');
  if (a === I64_MIN && b === -1n) trap(loc, 'integer overflow in `%` (i64)');
  return a % b;
}

function veree_neg_i64(a, loc) {
  if (a === I64_MIN) trap(loc, 'integer overflow in `-` (i64)');
  return -a;
}

// An i32 product beyond 2^53 is inexact, but then far outside the range.
function veree_fit_i32(r, loc, sym) {
  if (r < I32_MIN || r > I32_MAX) trap(loc, `integer overflow in \`${sym}\` (i32)`);
  return r;
}

function veree_add_i32(a, b, loc) { return veree_fit_i32(a + b, loc, '+'); }
function veree_sub_i32(a, b, loc) { return veree_fit_i32(a - b, loc, '-'); }
function veree_mul_i32(a, b, loc) { return veree_fit_i32(a * b, loc, '*'); }

function veree_div_i32(a, b, loc) {
  if (b === 0) trap(loc, 'division by zero');
  if (a === I32_MIN && b === -1) trap(loc, 'integer overflow in `/` (i32)');
  return Math.trunc(a / b) | 0;
}

function veree_rem_i32(a, b, loc) {
  if (b === 0) trap(loc, 'division by zero');
  if (a === I32_MIN && b === -1) trap(loc, 'integer overflow in `%` (i32)');
  return (a % b) | 0;
}

function veree_neg_i32(a, loc) {
  if (a === I32_MIN) trap(loc, 'integer overflow in `-` (i32)');
  return 0 - a;
}

// ---- Bits. An i32 is a Number, whose operators work on 32 bits; an i64
// is a BigInt, cut back to 64 bits where a shift leaves them.
function veree_shift(n, width, loc) {
  if (n < 0 || n >= width) trap(loc, `shift amount ${n} is out of range 0..${width}`);
  return n;
}

function veree_ones(x) {
  let n = 0;
  for (let rest = x; rest !== 0; rest &= rest - 1) n++;
  return n;
}

function veree_ones32(a) {
  return BigInt(veree_ones(a | 0));
}

function veree_ones64(a) {
  const low = Number(BigInt.asIntN(32, a));
  const high = Number(BigInt.asIntN(32, a >> 32n));
  return BigInt(veree_ones(low) + veree_ones(high));
}

// ---- Bounds.
// Check an array index (a BigInt or a Number); returns it as a Number.
function veree_byte(s, i, loc) {
  if (i < 0 || i >= s.length) {
    trap(loc, `byte ${i} is out of bounds for a string of length ${s.length}`);
  }
  return BigInt(s[Number(i)]);
}

function veree_index(i, len, loc) {
  if (i < 0 || i >= len) trap(loc, `index ${i} is out of bounds for an array of length ${len}`);
  return Number(i);
}

function veree_slice_check(lo, hi, len, what, loc) {
  if (lo < 0 || hi < lo || hi > len) {
    trap(loc, `slice ${lo}..${hi} is out of bounds for ${what} of length ${len}`);
  }
}

// True if byte offset i of s starts a character (or is the end).
function veree_boundary(s, i) {
  return i === 0 || i === s.length || (s[i] & 0xc0) !== 0x80;
}

function veree_str_slice(s, lo, hi, loc) {
  veree_slice_check(lo, hi, s.length, 'a string', loc);
  const l = Number(lo);
  const h = Number(hi);
  if (!veree_boundary(s, l) || !veree_boundary(s, h)) {
    trap(loc, `slice ${lo}..${hi} of a string does not fall on character boundaries`);
  }
  return s.subarray(l, h);
}

// ---- Contracts.
function veree_check(ok, loc, msg) {
  if (!ok) trap(loc, msg);
}

// A `decreases` measure: at least 0, and smaller than last iteration.
function veree_decreases(now, state, loc, text) {
  if (now < 0n) trap(loc, `decreases failed: \`${text}\` is negative (${now})`);
  if (state.has && now >= state.prev) {
    trap(loc, `decreases failed: \`${text}\` did not decrease (was ${state.prev}, now ${now})`);
  }
  state.has = true;
  state.prev = now;
}

// ---- Strings and values.
function veree_cat(parts) {
  let n = 0;
  for (const p of parts) n += p.length;
  const out = new Uint8Array(n);
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

function veree_text_int(v) { return enc.encode(String(v)); }
function veree_text_f64(x) { return enc.encode(formatF64(x)); }
function veree_text_bool(b) { return b ? TRUE_TEXT : FALSE_TEXT; }

function veree_join(parts, sep) {
  const all = [];
  parts.forEach((p, i) => {
    if (i > 0) all.push(sep);
    all.push(p);
  });
  return veree_cat(all);
}

// Structural equality of two values of one type.
function veree_eq(a, b) {
  if (a === b) return true;
  if (a instanceof Uint8Array) {
    if (a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
    return true;
  }
  if (Array.isArray(a)) {
    if (a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) if (!veree_eq(a[i], b[i])) return false;
    return true;
  }
  return false;
}

// A deep copy: new arrays all the way down. Strings never change.
function veree_clone(v) {
  return Array.isArray(v) ? v.map(veree_clone) : v;
}

// Equality for secrets: every element is read, with no early exit.
function veree_ct_eq(a, b) {
  if (typeof a !== 'object') return a === b;
  if (a.length !== b.length) return false;
  let d = 0;
  for (let i = 0; i < a.length; i++) d |= a[i] !== b[i] ? 1 : 0;
  return d === 0;
}

function veree_try_i32(x) {
  return x >= I32_MIN && x <= I32_MAX ? [1, Number(x)] : [0];
}

// ---- Input and text from outside.
function veree_read_line() {
  const line = readLineBytes();
  return line === null ? [0] : [1, line];
}

function veree_check_path(s) { return checkPath(s) ? [1, s] : [0]; }

// The text with these bytes, if they are valid UTF-8.
function veree_from_bytes(xs) {
  if (xs.some((x) => x < 0n || x > 255n)) return [0];
  const text = Uint8Array.from(xs, Number);
  try {
    new TextDecoder('utf-8', { fatal: true }).decode(text);
  } catch {
    return [0];
  }
  return [1, text];
}

function veree_parse_i64(s) {
  const v = parseI64(s);
  return v === null ? [0] : [1, v];
}
