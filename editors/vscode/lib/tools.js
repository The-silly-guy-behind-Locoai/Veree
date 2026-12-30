"use strict";
// Running `veree`. No `vscode` here either, so the tests can run the real
// program. Every call is execFile with an argument array: no shell.

const { execFile } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const core = require("./core");

const MAX_OUTPUT = 32 * 1024 * 1024;

/** Run `program args`. Never rejects: the result says what happened. */
function run(program, args, { cwd, timeoutMs = 60000, signal } = {}) {
  return new Promise((resolve) => {
    execFile(
      program, args,
      { cwd, timeout: timeoutMs, maxBuffer: MAX_OUTPUT, windowsHide: true, signal, encoding: "utf8" },
      (error, stdout, stderr) => {
        const status = error ? (typeof error.code === "number" ? error.code : null) : 0;
        resolve({
          status, stdout: stdout || "", stderr: stderr || "",
          spawnError: error && typeof error.code === "string" ? error.code : null,
          timedOut: Boolean(error && error.killed && !signal?.aborted),
          aborted: Boolean(signal?.aborted),
        });
      },
    );
  });
}

/** Write `text` to a new private folder as `name`, run `fn(file)`, and remove
 *  the folder (which this function made, and nothing else). */
async function withTempCopy(text, name, fn) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "veree-vscode-"));
  try {
    const file = path.join(dir, path.basename(name));
    fs.writeFileSync(file, text, { encoding: "utf8", mode: 0o600 });
    return await fn(file);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

function failure(result, what) {
  if (result.aborted) return { ok: false, aborted: true, error: "cancelled" };
  if (result.spawnError === "ENOENT") return { ok: false, notFound: true, error: "the veree program could not be started" };
  if (result.timedOut) return { ok: false, error: `${what} took too long and was stopped` };
  if (result.spawnError) return { ok: false, error: `${what} could not run (${result.spawnError})` };
  return null;
}

/** `veree check --json file`: { ok, diagnostics } or { ok: false, error }. */
async function check(program, file, opts) {
  const r = await run(program, core.argsFor("check", file), { cwd: path.dirname(file), ...opts });
  return failure(r, "veree check") || core.parseDiagnostics(r.stdout, r.stderr);
}

/** `veree prove --json file`, then the summary line from the text output
 *  (the JSON has only the failures; the second run is answered by the proof cache). */
async function prove(program, file, opts) {
  const cwd = path.dirname(file);
  const r = await run(program, core.argsFor("prove", file), { cwd, timeoutMs: 300000, ...opts });
  const bad = failure(r, "veree prove");
  if (bad) return bad;
  const parsed = core.parseDiagnostics(r.stdout, r.stderr);
  if (!parsed.ok) return parsed;
  let summary = null;
  if (!parsed.diagnostics.some((d) => d.severity === "error" && !core.fromProver(d))) {
    const t = await run(program, core.argsFor("proveSummary", file), { cwd, timeoutMs: 300000, ...opts });
    summary = core.parseProveSummary(t.stdout);
  }
  return { ok: true, diagnostics: parsed.diagnostics, summary };
}

/** Format `text` on a temporary copy; the user's file is never given to `veree fmt`. */
function format(program, text, name, opts) {
  return withTempCopy(text, name, async (copy) => {
    const r = await run(program, core.argsFor("fmt", copy), { cwd: path.dirname(copy), ...opts });
    const bad = failure(r, "veree fmt");
    if (bad) return bad;
    if (r.status !== 0) {
      // The compiler's error text names the temporary file; show the user's.
      return { ok: false, syntax: true, error: (r.stderr || r.stdout).split(copy).join(name).trim() || "veree fmt failed" };
    }
    const out = fs.readFileSync(copy, "utf8");
    if (out.trim() === "" && text.trim() !== "") return { ok: false, error: "veree fmt produced an empty file; kept your text" };
    return { ok: true, text: out };
  });
}

/** Names in scope at a place (0-based `line`, UTF-16 `character`) of `text`.
 *  Runs on `file` itself when `text` is what is on disk, else on a copy. */
async function names(program, { file, text, onDisk, line, character }, opts) {
  const lines = text.split(/\r\n|\n|\r/);
  const col = core.byteColumn(lines[line] || "", character);
  const place = `${line + 1}:${col}`;
  const go = async (target) => {
    const r = await run(program, core.argsFor("names", target, [place]), { cwd: path.dirname(target), timeoutMs: 20000, ...opts });
    if (r.status !== 0) return null; // the file does not check: fail quietly
    return core.parseNames(r.stdout);
  };
  return onDisk ? go(file) : withTempCopy(text, file, go);
}

const fsProbe = {
  isFile(p) { try { return fs.statSync(p).isFile(); } catch { return false; } },
  isExecutable(p) {
    try {
      if (!fs.statSync(p).isFile()) return false;
      fs.accessSync(p, fs.constants.X_OK);
      return true;
    } catch { return false; }
  },
};

module.exports = { run, withTempCopy, check, prove, format, names, fsProbe };
