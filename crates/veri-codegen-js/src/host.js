// The Veri host: output, input, traps, float formatting and the functions
// on text from outside, shared by the JavaScript backend and the
// WebAssembly runner. Byte strings are Uint8Arrays. The module that
// includes this imports readFileSync, readSync, writeFileSync and
// writeSync (node:fs), spawnSync (node:child_process), constants
// (node:os), and isMainThread and Worker (node:worker_threads).

const enc = new TextEncoder();
// A byte-order mark is a character like any other.
const dec = new TextDecoder('utf-8', { ignoreBOM: true });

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

// Print bytes (a Uint8Array) and a newline.
function printBytes(b) {
  pending.push(Buffer.from(b), Buffer.from([10]));
  pendingLen += b.length + 1;
  if (pendingLen > 65536) flush();
}

function exit(code, message) {
  flush();
  if (message) writeAll(2, message);
  process.exit(code);
}

// A runtime error: location and message as strings or byte arrays.
function trap(loc, msg) {
  exit(101, Buffer.concat([
    Buffer.from('runtime error at '), Buffer.from(loc), Buffer.from(': '),
    Buffer.from(msg), Buffer.from('\n'),
  ]));
}

// `eprint(x)`: the text and a newline on the error output, after the
// output printed so far.
function veriEprint(b) {
  flush();
  writeAll(2, Buffer.concat([Buffer.from(b), Buffer.from([10])]));
  return 0;
}

// `exit(code)`: end the program, keeping what it printed.
function veriExit(code, loc) {
  if (code < 0n || code > 255n) trap(loc, `exit code ${code} is not between 0 and 255`);
  exit(Number(code));
}

function outOfMemory() {
  exit(101, Buffer.from('runtime error: out of memory\n'));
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

// The next line without its end, or null at the end of the input.
function readLineBytes() {
  flush();
  let nl = inBuf.indexOf(10);
  while (nl < 0 && !inDone) {
    readMore();
    nl = inBuf.indexOf(10);
  }
  if (nl < 0 && inBuf.length === 0) return null;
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
  return enc.encode(dec.decode(line));
}

// ---- Text from outside (veri-ast tast/text.rs), on byte arrays.
const ENTITIES = { 38: '&amp;', 60: '&lt;', 62: '&gt;', 34: '&quot;', 39: '&#39;' };

function escapeHtml(b) {
  const out = [];
  for (const x of b) {
    const e = ENTITIES[x];
    if (e) out.push(...enc.encode(e));
    else out.push(x);
  }
  return Uint8Array.from(out);
}

function quote(b, shell) {
  const inner = shell ? [39, 92, 39, 39] : [39, 39];
  const out = [39];
  for (const x of b) {
    if (x === 39) out.push(...inner);
    else out.push(x);
  }
  out.push(39);
  return Uint8Array.from(out);
}

function checkPath(b) {
  if (b.length === 0 || b[0] === 47) return false;
  let start = 0;
  for (let i = 0; i <= b.length; i++) {
    if (i < b.length && (b[i] === 92 || b[i] === 0)) return false;
    if (i === b.length || b[i] === 47) {
      const n = i - start;
      if (n === 0) return false;
      if (n === 1 && b[start] === 46) return false;
      if (n === 2 && b[start] === 46 && b[start + 1] === 46) return false;
      start = i + 1;
    }
  }
  return true;
}

// An optional '-' and decimal digits that fit in i64, or null.
function parseI64(b) {
  const t = dec.decode(b);
  if (!/^-?[0-9]+$/.test(t)) return null;
  const v = BigInt(t);
  return v < -(2n ** 63n) || v >= 2n ** 63n ? null : v;
}

// ---- Random numbers and the clock (veri-ast tast/outside.rs): the same
// splitmix64 generator as every backend, seeded by VERI_SEED (else the
// time), and a fake clock from VERI_CLOCK (else the real one).
const M64 = (1n << 64n) - 1n;

function envNumber(name) {
  const v = typeof process === 'undefined' ? undefined : process.env[name];
  return v !== undefined && /^-?[0-9]+$/.test(v) ? BigInt(v) : null;
}

let rngState = null;

function veriDraw(lo, hi) {
  if (rngState === null) {
    const seed = envNumber('VERI_SEED');
    const now = BigInt(Date.now()) * 1000000n + BigInt(Math.floor(Math.random() * 1e6));
    rngState = (seed === null ? now : seed) & M64;
  }
  rngState = (rngState + 0x9e3779b97f4a7c15n) & M64;
  let z = rngState;
  z = ((z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n) & M64;
  z = ((z ^ (z >> 27n)) * 0x94d049bb133111ebn) & M64;
  z ^= z >> 31n;
  return BigInt.asIntN(64, lo + (z % ((hi - lo) & M64)));
}

// ---- Files, programs and the command line (veri-ast tast/system.rs):
// results are [0, value] or [1, message], as Result values are here.
function veriFailure(verb, what, e) {
  const reason =
    e.code === 'ENOENT'
      ? 'not found'
      : e.code === 'EACCES' || e.code === 'EPERM'
        ? 'permission denied'
        : (e.reason ?? 'failed');
  return Buffer.concat([enc.encode(`cannot ${verb} \``), what, enc.encode(`\`: ${reason}`)]);
}

// Invalid UTF-8 becomes U+FFFD, as in the interpreter.
function lossy(b) {
  return enc.encode(dec.decode(b));
}

function veriArgs() {
  return process.argv.slice(2).map((a) => enc.encode(a));
}

function veriReadFile(path) {
  try {
    return [0, lossy(readFileSync(Buffer.from(path)))];
  } catch (e) {
    return [1, veriFailure('read', path, e)];
  }
}

function veriWriteFile(path, text) {
  try {
    writeFileSync(Buffer.from(path), text);
    return [0, 0];
  } catch (e) {
    return [1, veriFailure('write', path, e)];
  }
}

// A program's exit code (128 + n for signal n), output and error output.
function veriRunProgram(name, words, input) {
  const r = spawnSync(dec.decode(name), words.map((w) => dec.decode(w)), {
    input,
    maxBuffer: 1 << 30,
  });
  if (r.error) return [1, veriFailure('run', name, r.error)];
  const code = r.status !== null ? r.status : 128 + (constants.signals[r.signal] ?? 0);
  return [0, [BigInt(code), lossy(r.stdout), lossy(r.stderr)]];
}

// Node.js has no synchronous sockets, so another node talks to the other
// side; its exit code says what went wrong.
const TALK = `
const net = require('node:net');
const chunks = [];
process.stdin.on('data', (c) => chunks.push(c));
process.stdin.on('end', () => {
  const s = net.connect({ host: process.argv[1], port: Number(process.argv[2]) });
  const end = (code) => { process.exitCode = code; s.destroy(); };
  s.setTimeout(30000, () => end(3));
  s.on('connect', () => s.write(Buffer.concat(chunks)));
  s.on('data', (c) => process.stdout.write(c));
  s.on('end', () => end(0));
  s.on('error', (e) => {
    const first = e.errors ? e.errors[e.errors.length - 1] : e;
    if (first.code === 'EPIPE') return;
    if (first.syscall === 'getaddrinfo') end(4);
    else if (first.code === 'ECONNREFUSED') end(5);
    else end(first.code === 'ETIMEDOUT' ? 3 : 6);
  });
});
`;
const TALK_ENDS = { 3: 'timed out', 4: 'not found', 5: 'connection refused' };

function veriExchange(address, data) {
  const m = /^([A-Za-z0-9._-]+):([0-9]{1,5})$/.exec(dec.decode(address));
  const port = m ? Number(m[2]) : 0;
  if (port < 1 || port > 65535) {
    return [1, veriFailure('reach', address, { reason: 'not an address like `host:80`' })];
  }
  const r = spawnSync(process.execPath, ['-e', TALK, '--', m[1], m[2]], {
    input: data,
    maxBuffer: 1 << 30,
  });
  if (r.status === 0) return [0, lossy(r.stdout)];
  return [1, veriFailure('reach', address, { reason: TALK_ENDS[r.status] })];
}

let fakeClock;

function veriNow() {
  if (fakeClock === undefined) {
    const start = envNumber('VERI_CLOCK');
    fakeClock = start === null ? null : BigInt.asIntN(64, start);
  }
  if (fakeClock === null) return BigInt(Date.now());
  const t = fakeClock;
  fakeClock = BigInt.asIntN(64, fakeClock + 1n);
  return t;
}

// ---- Start: the program runs in a worker thread, whose stack can be made
// large enough for 10000 nested calls.
function start(run) {
  if (isMainThread) {
    const worker = new Worker(new URL(import.meta.url), {
      argv: process.argv.slice(2),
      resourceLimits: { stackSizeMb: 256 },
    });
    let failed = false;
    worker.on('error', (e) => {
      failed = true;
      console.error(e);
    });
    worker.on('exit', (code) => process.exit(failed ? 1 : code));
  } else {
    Promise.resolve(run()).then(flush);
  }
}
