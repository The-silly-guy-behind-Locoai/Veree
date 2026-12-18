// Runs __WASM__, made by the Veri compiler: `node __RUNNER__`.
// The module imports a few functions from here (the Veri host, below):
// output, input, traps, float formatting and the functions on text from
// outside. They follow the interpreter's rules byte for byte.
import { readFileSync, readSync, writeSync } from 'node:fs';
import { isMainThread, Worker } from 'node:worker_threads';

__HOST__
// ---- Strings in the module's memory: a 4-byte length, then the bytes.
let memory;
let exports;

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

const imports = {
  veri: {
    print: (s) => printBytes(bytes(s)),
    trap: (loc, msg) => trap(bytes(loc), bytes(msg)),
    oom: outOfMemory,
    f64_text: (x) => newStr(enc.encode(formatF64(x))),
    f64_rem: (a, b) => a % b,
    read_line() {
      const line = readLineBytes();
      return line === null ? 0 : newStr(line);
    },
    escape_html: (s) => newStr(escapeHtml(bytes(s))),
    quote: (s, shell) => newStr(quote(bytes(s), shell)),
    check_path: (s) => (checkPath(bytes(s)) ? 1 : 0),
    random: (lo, hi) => veriDraw(lo, hi),
    now: () => veriNow(),
    parse_i64(s, out) {
      const v = parseI64(bytes(s));
      if (v === null) return 0;
      new DataView(memory.buffer).setBigInt64(out, v, true);
      return 1;
    },
  },
};

start(async () => {
  const wasm = readFileSync(new URL('./__WASM__', import.meta.url));
  const { instance } = await WebAssembly.instantiate(wasm, imports);
  exports = instance.exports;
  memory = exports.memory;
  exports.main();
});
