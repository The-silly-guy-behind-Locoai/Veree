// Runs __WASM__, made by the Veri compiler: `node __RUNNER__`.
// The module imports a few functions from here: output, input, traps,
// float formatting and the functions on text from outside. They follow
// the interpreter's rules byte for byte.
import { readFileSync, readSync, writeSync } from 'node:fs';
import { isMainThread, Worker } from 'node:worker_threads';

// The program runs in a worker thread, whose stack can be made large
// enough for 10000 nested calls.
if (isMainThread) {
  const worker = new Worker(new URL(import.meta.url), {
    resourceLimits: { stackSizeMb: 256 },
  });
  let failed = false;
  worker.on('error', (e) => {
    failed = true;
    console.error(e);
  });
  worker.on('exit', (code) => process.exit(failed ? 1 : code));
} else {
  await run();
}

async function run() {

const enc = new TextEncoder();
const dec = new TextDecoder();
let memory;
let exports;

// ---- Output: buffered, written synchronously so an exit loses nothing.
const pending = [];
let pendingLen = 0;

function writeAll(fd, buf) {
  let off = 0;
  while (off < buf.length) {
    try {
      off += writeSync(fd, buf, off);
    } catch (e) {
      if (e.code !== 'EAGAIN') throw e;
    }
  }
}

function flush() {
  if (pendingLen > 0) {
    writeAll(1, Buffer.concat(pending, pendingLen));
    pending.length = 0;
    pendingLen = 0;
  }
}

// ---- Strings in memory: a 4-byte length, then the bytes.
function bytes(s) {
  const len = new DataView(memory.buffer).getInt32(s, true);
  return new Uint8Array(memory.buffer, s + 4, len);
}

function newStr(b) {
  const p = exports.alloc(4 + b.length);
  new DataView(memory.buffer).setInt32(p, b.length, true);
  new Uint8Array(memory.buffer, p + 4, b.length).set(b);
  return p;
}

function exit(code, message) {
  flush();
  if (message) writeAll(2, message);
  process.exit(code);
}

// ---- Floats, laid out like the interpreter's format_f64. The digits are
// the shortest that read back as x, as Rust's `{}` gives them; the search
// is the C runtime's (veri_fmt_f64).

// x (> 0, finite) as an exact fraction num / den of BigInts.
function fraction(x) {
  const view = new DataView(new ArrayBuffer(8));
  view.setFloat64(0, x);
  const bits = view.getBigUint64(0);
  const biased = Number((bits >> 52n) & 0x7ffn);
  let m = bits & ((1n << 52n) - 1n);
  let k = -1074;
  if (biased !== 0) {
    m |= 1n << 52n;
    k = biased - 1075;
  }
  return k >= 0 ? [m << BigInt(k), 1n] : [m, 1n << BigInt(-k)];
}

// True if x lies exactly halfway between two decimals of p significant
// digits.
function exactTie(x, p) {
  const [num, den] = fraction(x);
  // e: the decimal exponent of x's first digit.
  let e = parseInt(x.toExponential(16).split('e')[1], 10);
  const pow = (n) => 10n ** BigInt(n);
  const below = (n) => (n >= 0 ? num < den * pow(n) : num * pow(-n) < den);
  if (below(e)) e -= 1;
  else if (!below(e + 1)) e += 1;
  // 2 * x * 10^(p-1-e) must be an odd integer.
  const s = p - 1 - e;
  const top = 2n * num * (s >= 0 ? pow(s) : 1n);
  const bottom = den * (s < 0 ? pow(-s) : 1n);
  return top % bottom === 0n && (top / bottom) % 2n === 1n;
}

// True if the decimal d1.d2d3... * 10^exp is less than x exactly.
function below(digits, exp, x) {
  const [num, den] = fraction(x);
  const s = exp - (digits.length - 1);
  const d = BigInt(digits);
  return s >= 0 ? d * 10n ** BigInt(s) * den < num : d * den < num * 10n ** BigInt(-s);
}

// Add delta (+1 or -1) to the last digit, keeping the number of digits.
function stepDigits(digits, exp, delta) {
  const d = digits.split('').map(Number);
  let i = d.length - 1;
  if (delta > 0) {
    while (i >= 0 && d[i] === 9) d[i--] = 0;
    if (i >= 0) d[i] += 1;
    else {
      d[0] = 1;
      exp += 1;
    }
  } else {
    while (i >= 0 && d[i] === 0) d[i--] = 9;
    if (i >= 0) d[i] -= 1;
    if (d[0] === 0) {
      d.shift();
      d.push(9);
      exp -= 1;
    }
  }
  return [d.join(''), exp];
}

function readsBack(digits, exp, x) {
  return Number(`${digits[0]}.${digits.slice(1) || '0'}e${exp}`) === x;
}

function shortest(x) {
  let digits = '0';
  let exp = 0;
  for (let p = 1; p <= 17; p++) {
    const [m, e] = x.toExponential(p - 1).split('e');
    digits = m.replace('.', '');
    exp = parseInt(e, 10);
    if (readsBack(digits, exp, x)) {
      // On an exact tie the interpreter takes the larger of the two.
      const [ud, ue] = stepDigits(digits, exp, 1);
      const tie = x !== 0 && readsBack(ud, ue, x) && exactTie(x, p);
      if (tie && below(digits, exp, x)) [digits, exp] = [ud, ue];
      break;
    }
    if (x === 0) break;
    const up = stepDigits(digits, exp, 1);
    if (readsBack(up[0], up[1], x)) {
      [digits, exp] = up;
      break;
    }
    const down = stepDigits(digits, exp, -1);
    if (readsBack(down[0], down[1], x)) {
      [digits, exp] = down;
      break;
    }
  }
  return [digits.replace(/(.)0+$/, '$1'), exp];
}

function formatF64(x) {
  if (Number.isNaN(x)) return 'NaN';
  if (x === Infinity) return 'inf';
  if (x === -Infinity) return '-inf';
  const sign = x < 0 || Object.is(x, -0) ? '-' : '';
  const [digits, exp] = shortest(Math.abs(x));
  const n = digits.length;
  if (exp >= -5 && exp < 16) {
    if (exp >= 0) {
      const intLen = exp + 1;
      const intPart = n > intLen ? digits.slice(0, intLen) : digits + '0'.repeat(intLen - n);
      const frac = n > intLen ? digits.slice(intLen) : '0';
      return `${sign}${intPart}.${frac}`;
    }
    return `${sign}0.${'0'.repeat(-exp - 1)}${digits}`;
  }
  const rest = n > 1 ? digits.slice(1) : '0';
  return `${sign}${digits[0]}.${rest}e${exp}`;
}

// ---- Input: lines from standard input.
let inBuf = Buffer.alloc(0);
let inDone = false;

function readMore() {
  const chunk = Buffer.alloc(65536);
  for (;;) {
    try {
      const n = readSync(0, chunk, 0, chunk.length, null);
      if (n === 0) inDone = true;
      else inBuf = Buffer.concat([inBuf, chunk.subarray(0, n)]);
      return;
    } catch (e) {
      if (e.code === 'EAGAIN') continue;
      if (e.code === 'EOF') {
        inDone = true;
        return;
      }
      throw e;
    }
  }
}

function readLine() {
  flush();
  let nl = inBuf.indexOf(10);
  while (nl < 0 && !inDone) {
    readMore();
    nl = inBuf.indexOf(10);
  }
  if (nl < 0 && inBuf.length === 0) return 0;
  let line;
  if (nl < 0) {
    line = inBuf;
    inBuf = Buffer.alloc(0);
  } else {
    line = inBuf.subarray(0, nl);
    inBuf = inBuf.subarray(nl + 1);
    if (line.length > 0 && line[line.length - 1] === 13) line = line.subarray(0, line.length - 1);
  }
  // Invalid UTF-8 becomes U+FFFD, as in the interpreter.
  return newStr(enc.encode(dec.decode(line)));
}

// ---- Text from outside (veri-ast tast/text.rs).
const ENTITIES = { 38: '&amp;', 60: '&lt;', 62: '&gt;', 34: '&quot;', 39: '&#39;' };

function escapeHtml(s) {
  const out = [];
  for (const b of bytes(s)) {
    const e = ENTITIES[b];
    if (e) out.push(...enc.encode(e));
    else out.push(b);
  }
  return newStr(Uint8Array.from(out));
}

function quote(s, shell) {
  const inner = shell ? [39, 92, 39, 39] : [39, 39];
  const out = [39];
  for (const b of bytes(s)) {
    if (b === 39) out.push(...inner);
    else out.push(b);
  }
  out.push(39);
  return newStr(Uint8Array.from(out));
}

function checkPath(s) {
  const b = bytes(s);
  if (b.length === 0 || b[0] === 47) return 0;
  let start = 0;
  for (let i = 0; i <= b.length; i++) {
    if (i < b.length && (b[i] === 92 || b[i] === 0)) return 0;
    if (i === b.length || b[i] === 47) {
      const n = i - start;
      if (n === 0) return 0;
      if (n === 1 && b[start] === 46) return 0;
      if (n === 2 && b[start] === 46 && b[start + 1] === 46) return 0;
      start = i + 1;
    }
  }
  return 1;
}

function parseI64(s, out) {
  const t = dec.decode(bytes(s));
  if (!/^-?[0-9]+$/.test(t)) return 0;
  const v = BigInt(t);
  if (v < -(2n ** 63n) || v >= 2n ** 63n) return 0;
  new DataView(memory.buffer).setBigInt64(out, v, true);
  return 1;
}

const imports = {
  veri: {
    print(s) {
      const b = Buffer.from(bytes(s));
      pending.push(b, Buffer.from([10]));
      pendingLen += b.length + 1;
      if (pendingLen > 65536) flush();
    },
    trap(loc, msg) {
      exit(101, Buffer.concat([
        Buffer.from('runtime error at '), Buffer.from(bytes(loc)), Buffer.from(': '),
        Buffer.from(bytes(msg)), Buffer.from('\n'),
      ]));
    },
    oom() {
      exit(101, Buffer.from('runtime error: out of memory\n'));
    },
    f64_text: (x) => newStr(enc.encode(formatF64(x))),
    f64_rem: (a, b) => a % b,
    read_line: readLine,
    escape_html: escapeHtml,
    quote,
    check_path: checkPath,
    parse_i64: parseI64,
  },
};

const wasm = readFileSync(new URL('./__WASM__', import.meta.url));
const { instance } = await WebAssembly.instantiate(wasm, imports);
exports = instance.exports;
memory = exports.memory;
exports.main();
flush();
}
