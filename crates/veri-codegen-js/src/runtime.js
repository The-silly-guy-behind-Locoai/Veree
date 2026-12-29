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
// counted while a contract is checked (veri_spec > 0).
let veri_steps = 0n;
let veri_spec = 0;
let veri_depth = 0;
// Locks the running task holds. A task runs to completion when it is
// spawned, so a held lock always belongs to the running task. A shared
// cell is an object `{ v }`, so copies of it reach the same cell.
let veri_held = 0;

function veri_enter(site) {
  if (veri_depth >= 10000) trap(site, 'stack overflow: more than 10000 nested calls');
  veri_depth++;
}

// ---- Checked integer arithmetic.
function veri_fit_i64(r, loc, sym) {
  if (r < I64_MIN || r > I64_MAX) trap(loc, `integer overflow in \`${sym}\` (i64)`);
  return r;
}

function veri_add_i64(a, b, loc) { return veri_fit_i64(a + b, loc, '+'); }
function veri_sub_i64(a, b, loc) { return veri_fit_i64(a - b, loc, '-'); }
function veri_mul_i64(a, b, loc) { return veri_fit_i64(a * b, loc, '*'); }

function veri_div_i64(a, b, loc) {
  if (b === 0n) trap(loc, 'division by zero');
  if (a === I64_MIN && b === -1n) trap(loc, 'integer overflow in `/` (i64)');
  return a / b;
}

function veri_rem_i64(a, b, loc) {
  if (b === 0n) trap(loc, 'division by zero');
  if (a === I64_MIN && b === -1n) trap(loc, 'integer overflow in `%` (i64)');
  return a % b;
}

function veri_neg_i64(a, loc) {
  if (a === I64_MIN) trap(loc, 'integer overflow in `-` (i64)');
  return -a;
}

// An i32 product beyond 2^53 is inexact, but then far outside the range.
function veri_fit_i32(r, loc, sym) {
  if (r < I32_MIN || r > I32_MAX) trap(loc, `integer overflow in \`${sym}\` (i32)`);
  return r;
}

function veri_add_i32(a, b, loc) { return veri_fit_i32(a + b, loc, '+'); }
function veri_sub_i32(a, b, loc) { return veri_fit_i32(a - b, loc, '-'); }
function veri_mul_i32(a, b, loc) { return veri_fit_i32(a * b, loc, '*'); }

function veri_div_i32(a, b, loc) {
  if (b === 0) trap(loc, 'division by zero');
  if (a === I32_MIN && b === -1) trap(loc, 'integer overflow in `/` (i32)');
  return Math.trunc(a / b) | 0;
}

function veri_rem_i32(a, b, loc) {
  if (b === 0) trap(loc, 'division by zero');
  if (a === I32_MIN && b === -1) trap(loc, 'integer overflow in `%` (i32)');
  return (a % b) | 0;
}

function veri_neg_i32(a, loc) {
  if (a === I32_MIN) trap(loc, 'integer overflow in `-` (i32)');
  return 0 - a;
}

// ---- Bounds.
// Check an array index (a BigInt or a Number); returns it as a Number.
function veri_byte(s, i, loc) {
  if (i < 0 || i >= s.length) {
    trap(loc, `byte ${i} is out of bounds for a string of length ${s.length}`);
  }
  return BigInt(s[Number(i)]);
}

function veri_index(i, len, loc) {
  if (i < 0 || i >= len) trap(loc, `index ${i} is out of bounds for an array of length ${len}`);
  return Number(i);
}

function veri_slice_check(lo, hi, len, what, loc) {
  if (lo < 0 || hi < lo || hi > len) {
    trap(loc, `slice ${lo}..${hi} is out of bounds for ${what} of length ${len}`);
  }
}

// True if byte offset i of s starts a character (or is the end).
function veri_boundary(s, i) {
  return i === 0 || i === s.length || (s[i] & 0xc0) !== 0x80;
}

function veri_str_slice(s, lo, hi, loc) {
  veri_slice_check(lo, hi, s.length, 'a string', loc);
  const l = Number(lo);
  const h = Number(hi);
  if (!veri_boundary(s, l) || !veri_boundary(s, h)) {
    trap(loc, `slice ${lo}..${hi} of a string does not fall on character boundaries`);
  }
  return s.subarray(l, h);
}

// ---- Contracts.
function veri_check(ok, loc, msg) {
  if (!ok) trap(loc, msg);
}

// A `decreases` measure: at least 0, and smaller than last iteration.
function veri_decreases(now, state, loc, text) {
  if (now < 0n) trap(loc, `decreases failed: \`${text}\` is negative (${now})`);
  if (state.has && now >= state.prev) {
    trap(loc, `decreases failed: \`${text}\` did not decrease (was ${state.prev}, now ${now})`);
  }
  state.has = true;
  state.prev = now;
}

// ---- Strings and values.
function veri_cat(parts) {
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

function veri_text_int(v) { return enc.encode(String(v)); }
function veri_text_f64(x) { return enc.encode(formatF64(x)); }
function veri_text_bool(b) { return b ? TRUE_TEXT : FALSE_TEXT; }

function veri_join(parts, sep) {
  const all = [];
  parts.forEach((p, i) => {
    if (i > 0) all.push(sep);
    all.push(p);
  });
  return veri_cat(all);
}

// Structural equality of two values of one type.
function veri_eq(a, b) {
  if (a === b) return true;
  if (a instanceof Uint8Array) {
    if (a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
    return true;
  }
  if (Array.isArray(a)) {
    if (a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) if (!veri_eq(a[i], b[i])) return false;
    return true;
  }
  return false;
}

// A deep copy: new arrays all the way down. Strings never change.
function veri_clone(v) {
  return Array.isArray(v) ? v.map(veri_clone) : v;
}

// Equality for secrets: every element is read, with no early exit.
function veri_ct_eq(a, b) {
  if (typeof a !== 'object') return a === b;
  if (a.length !== b.length) return false;
  let d = 0;
  for (let i = 0; i < a.length; i++) d |= a[i] !== b[i] ? 1 : 0;
  return d === 0;
}

function veri_try_i32(x) {
  return x >= I32_MIN && x <= I32_MAX ? [1, Number(x)] : [0];
}

// ---- Input and text from outside.
function veri_read_line() {
  const line = readLineBytes();
  return line === null ? [0] : [1, line];
}

function veri_check_path(s) { return checkPath(s) ? [1, s] : [0]; }

// The text with these bytes, if they are valid UTF-8.
function veri_from_bytes(xs) {
  if (xs.some((x) => x < 0n || x > 255n)) return [0];
  const text = Uint8Array.from(xs, Number);
  try {
    new TextDecoder('utf-8', { fatal: true }).decode(text);
  } catch {
    return [0];
  }
  return [1, text];
}

function veri_parse_i64(s) {
  const v = parseI64(s);
  return v === null ? [0] : [1, v];
}
