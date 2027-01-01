// Runs __WASM__, made by the Veree compiler: `node __RUNNER__`.
// The module imports a few functions from here (the Veree host, below):
// output, input, traps, float formatting and the functions on text from
// outside. They follow the interpreter's rules byte for byte.
import { readFileSync, readSync, writeFileSync, writeSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { constants } from 'node:os';
import * as threads from 'node:worker_threads';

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

// Values built for the module, in the layout of veree-codegen-wasm
// src/layout.rs: an array is a header {len, cap, data} with 8-byte slots
// at data; a Result has its tag at 0 and its value in the slot at 8; a
// struct has field i in the slot at 8 * i.
function newArray(ptrs) {
  const data = exports.alloc(8 * Math.max(ptrs.length, 1));
  const a = exports.alloc(16);
  const view = new DataView(memory.buffer);
  view.setInt32(a, ptrs.length, true);
  view.setInt32(a + 4, ptrs.length, true);
  view.setInt32(a + 8, data, true);
  ptrs.forEach((p, i) => view.setInt32(data + 8 * i, p, true));
  return a;
}

function strings(a) {
  const view = new DataView(memory.buffer);
  const len = view.getInt32(a, true);
  const data = view.getInt32(a + 8, true);
  const out = [];
  for (let i = 0; i < len; i++) out.push(bytes(view.getInt32(data + 8 * i, true)).slice());
  return out;
}

// The Result `Ok(n)`.
function newNumber(n) {
  const p = newResult(0, 0);
  new DataView(memory.buffer).setBigInt64(p + 8, n, true);
  return p;
}

function newResult(tag, value) {
  const p = exports.alloc(16);
  const view = new DataView(memory.buffer);
  view.setInt32(p, tag, true);
  view.setInt32(p + 8, value, true);
  return p;
}

function newExit([code, out, err]) {
  const o = newStr(out);
  const e = newStr(err);
  const p = exports.alloc(24);
  const view = new DataView(memory.buffer);
  view.setBigInt64(p, code, true);
  view.setInt32(p + 8, o, true);
  view.setInt32(p + 16, e, true);
  return p;
}

const imports = {
  veree: {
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
    random: (lo, hi) => vereeDraw(lo, hi),
    now: () => vereeNow(),
    table_key: () => vereeTableKey(),
    program_args: () => newArray(vereeArgs().map(newStr)),
    read_file(path) {
      const [tag, v] = vereeReadFile(bytes(path).slice());
      return newResult(tag, newStr(v));
    },
    write_file(path, text) {
      const [tag, v] = vereeWriteFile(bytes(path).slice(), bytes(text).slice());
      return newResult(tag, tag === 0 ? 0 : newStr(v));
    },
    exchange(address, data) {
      const [tag, v] = vereeExchange(bytes(address).slice(), bytes(data).slice());
      return newResult(tag, newStr(v));
    },
    exchange_tls(address, data) {
      const [tag, v] = vereeExchangeTls(bytes(address).slice(), bytes(data).slice());
      return newResult(tag, newStr(v));
    },
    open_port(address) {
      const [tag, v] = vereeOpenPort(bytes(address).slice());
      return tag === 0 ? newNumber(v) : newResult(1, newStr(v));
    },
    open_port_tls(address, cert, key) {
      const pem = [cert, key].map((s) => bytes(s).slice());
      const [tag, v] = vereeOpenPortTls(bytes(address).slice(), ...pem);
      return tag === 0 ? newNumber(v) : newResult(1, newStr(v));
    },
    next_request(port) {
      const [tag, v] = vereeNextRequest(port);
      return tag === 0 ? newNumber(v) : newResult(1, newStr(v));
    },
    read_request: (conn) => newStr(vereeReadRequest(conn)),
    send_reply(conn, text) {
      const [tag, v] = vereeSendReply(conn, bytes(text).slice());
      return newResult(tag, tag === 0 ? 0 : newStr(v));
    },
    eprint: (s) => vereeEprint(bytes(s)),
    exit: (code, loc) => vereeExit(code, bytes(loc)),
    run_program(name, words, input) {
      const [tag, v] = vereeRunProgram(bytes(name).slice(), strings(words), bytes(input).slice());
      return newResult(tag, tag === 0 ? newExit(v) : newStr(v));
    },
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
