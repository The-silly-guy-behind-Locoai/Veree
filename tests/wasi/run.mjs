// Runs a WASI module: `node run.mjs FILE.wasm WORDS...`. Only for tests:
// any WASI runtime runs one (`wasmtime --dir . FILE.wasm`). In a worker,
// whose stack is large enough for 10000 nested calls.
import { readFileSync } from 'node:fs';
import { WASI } from 'node:wasi';
import { isMainThread, Worker } from 'node:worker_threads';

if (isMainThread) {
  const worker = new Worker(new URL(import.meta.url), {
    argv: process.argv.slice(2),
    resourceLimits: { stackSizeMb: 256 },
  });
  worker.on('error', (e) => {
    console.error(e);
    process.exitCode = 1;
  });
  worker.on('exit', (code) => {
    process.exitCode ||= code;
  });
} else {
  // The folders the program may use: the current one, and the whole
  // disk unless VEREE_WASI_FOLDERS is `.`.
  const all = process.env.VEREE_WASI_FOLDERS !== '.';
  const preopens = all ? { '.': '.', '/': '/' } : { '.': '.' };
  const wasi = new WASI({
    version: 'preview1',
    args: process.argv.slice(2),
    env: process.env,
    preopens,
  });
  const module = await WebAssembly.compile(readFileSync(process.argv[2]));
  const instance = await WebAssembly.instantiate(module, wasi.getImportObject());
  process.exit(wasi.start(instance) ?? 0);
}
