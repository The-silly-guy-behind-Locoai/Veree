"use strict";
// Pure logic of the extension: no `vscode`, no processes, no files read.
// Everything here is tested by plain `node --test`.

const path = require("node:path");

// ---------------------------------------------------------------------------
// Positions. `veree check --json` gives each span as byte offsets into the
// file as UTF-8 (`start`, `end`, end exclusive) plus a 1-based line and a
// 1-based column counted in Unicode characters (not bytes). VS Code counts
// UTF-16 code units from 0. `veree names` wants a column in *bytes*.

/** UTF-16 index of every line start. Breaks are \r\n, \n and \r, as in VS Code. */
function lineStarts(text) {
  const starts = [0];
  for (let i = 0; i < text.length; i++) {
    const c = text.charCodeAt(i);
    if (c === 10) starts.push(i + 1);
    else if (c === 13) {
      if (text.charCodeAt(i + 1) === 10) i++;
      starts.push(i + 1);
    }
  }
  return starts;
}

/** The UTF-16 index of a UTF-8 byte offset. An offset inside a character
 *  rounds up to the end of that character; one past the end is the end. */
function utf8ToUtf16(text, byteOffset) {
  let bytes = 0;
  let i = 0;
  while (i < text.length && bytes < byteOffset) {
    const cp = text.codePointAt(i);
    bytes += cp < 0x80 ? 1 : cp < 0x800 ? 2 : cp < 0x10000 ? 3 : 4;
    i += cp > 0xffff ? 2 : 1;
  }
  return i;
}

/** `{line, character}` (both from 0) of a UTF-16 index. */
function positionAt(starts, index) {
  let lo = 0;
  let hi = starts.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (starts[mid] <= index) lo = mid;
    else hi = mid - 1;
  }
  return { line: lo, character: index - starts[lo] };
}

/** The range a span covers. An empty span is widened by one character so
 *  that it can be seen, unless it sits at a line end or at the end of the file. */
function spanToRange(text, span, starts = lineStarts(text)) {
  const start = utf8ToUtf16(text, span.start);
  let end = Math.max(start, utf8ToUtf16(text, span.end));
  if (end === start && start < text.length && !/[\r\n]/.test(text[start])) {
    end = start + (text.codePointAt(start) > 0xffff ? 2 : 1);
  }
  return { start: positionAt(starts, start), end: positionAt(starts, end) };
}

/** 1-based UTF-8 byte column of a UTF-16 `character` on `lineText` (for `veree names`). */
function byteColumn(lineText, character) {
  return Buffer.byteLength(lineText.slice(0, character), "utf8") + 1;
}

// ---------------------------------------------------------------------------
// Output of the tools.

/** Split `file.vr:3:18` or `mods/panels.vr:6:1`. */
function splitLocation(at) {
  const m = /^(.*):(\d+):(\d+)$/.exec(String(at));
  return m ? { file: m[1], line: Number(m[2]), column: Number(m[3]) } : null;
}

function tail(text, n = 400) {
  const t = String(text || "").trim();
  return t.length > n ? t.slice(0, n) + "…" : t;
}

/** What went wrong when a tool printed something that is not its JSON. */
function describeFailure(stdout, stderr) {
  return tail(stderr) || tail(stdout) || "the program printed nothing";
}

/** Read the `--json` output of `veree check` or `veree prove`. */
function parseDiagnostics(stdout, stderr = "") {
  let value;
  try {
    value = JSON.parse(stdout);
  } catch {
    return { ok: false, error: describeFailure(stdout, stderr) };
  }
  if (!Array.isArray(value)) return { ok: false, error: describeFailure(stdout, stderr) };
  const diagnostics = [];
  for (const d of value) {
    const span = d && d.span;
    if (!d || typeof d.message !== "string" || !span || !Number.isInteger(span.start) || !Number.isInteger(span.end)) {
      return { ok: false, error: "unexpected diagnostic format: " + tail(JSON.stringify(d)) };
    }
    diagnostics.push({
      code: String(d.code || ""),
      kind: String(d.kind || ""),
      message: d.message,
      hint: typeof d.hint === "string" ? d.hint : "",
      severity: d.severity === "warning" ? "warning" : "error",
      at: String(d.at || ""),
      span: { start: span.start, end: span.end, line: span.line, column: span.column },
    });
  }
  return { ok: true, diagnostics };
}

/** Sort diagnostics by file: `""` is the checked file, other keys are the
 *  paths (as `veree` names them) of the modules it uses. */
function groupByFile(diagnostics, mainFile) {
  const mainName = path.basename(mainFile);
  const groups = new Map();
  for (const d of diagnostics) {
    const loc = splitLocation(d.at);
    const key = !loc || loc.file === mainName ? "" : loc.file;
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(d);
  }
  return groups;
}

/** The text VS Code shows for a diagnostic: the message, then the hint. */
function diagnosticText(d) {
  return d.hint ? `${d.message}\nhint: ${d.hint}` : d.message;
}

/** Turn diagnostics of one file into plain objects the extension turns into
 *  `vscode.Diagnostic`s. */
function toEditorDiagnostics(text, diagnostics) {
  const starts = lineStarts(text);
  return diagnostics.map((d) => ({
    range: spanToRange(text, d.span, starts),
    message: diagnosticText(d),
    severity: d.severity,
    code: d.code,
  }));
}

/** `proved 5 of 8 checks` from the text output of `veree prove`. */
function parseProveSummary(stdout) {
  const m = /proved (\d+) of (\d+) checks?/.exec(String(stdout));
  return m ? { proved: Number(m[1]), total: Number(m[2]) } : null;
}

/** Whether a diagnostic is the prover's: a check refuted (V0300) or left
 *  undecided (V0301), or a function nothing can call (V0304). Any other
 *  error means that the file does not check, and nothing was proved. */
function fromProver(d) {
  return ["V0300", "V0301", "V0304"].includes(d.code);
}

/** The message after a prove run. */
function proveMessage(summary, diagnostics) {
  const errors = diagnostics.filter((d) => d.severity === "error");
  if (errors.length && !errors.some(fromProver)) {
    return { level: "error", text: "Veree: the file does not check, so nothing was proved (see Problems)." };
  }
  if (!summary) {
    return { level: errors.length ? "warning" : "info", text: `Veree: prove finished with ${errors.length} unproved check(s).` };
  }
  const failed = summary.total - summary.proved;
  if (failed === 0) return { level: "info", text: `Veree: proved ${summary.proved} of ${summary.total} checks.` };
  return {
    level: "warning",
    text: `Veree: proved ${summary.proved} of ${summary.total} checks; ${failed} could not be proved (see Problems).`,
  };
}

/** Names in scope, from `veree names --json`. Null when the output is not that. */
function parseNames(stdout) {
  let value;
  try {
    value = JSON.parse(stdout);
  } catch {
    return null;
  }
  if (!value || !Array.isArray(value.names)) return null;
  const names = value.names
    .filter((n) => n && typeof n.name === "string")
    .map((n) => ({ name: n.name, type: String(n.type || ""), kind: String(n.kind || "") }));
  return { function: value.function || null, names };
}

// ---------------------------------------------------------------------------
// Choosing the program to run.

function isInside(child, folder, P = path) {
  const rel = P.relative(folder, child);
  return rel === "" || (!rel.startsWith("..") && !P.isAbsolute(rel));
}

/**
 * Decide which `veree` to run. The setting (user or machine scope, never a
 * workspace file: package.json declares it `machine`) is the user's choice.
 * A bare name is looked up in PATH by us, skipping relative entries and
 * folders of the opened workspace, so a `veree` that a repository ships can
 * never be run by accident. (`execFile` on Windows would try the current
 * folder first; this avoids that too.)
 *
 * env: PATH string and PATHEXT; fs: { isFile(p), isExecutable(p) }.
 */
function resolveProgram({ setting, pathEnv = "", pathExt = "", platform = process.platform, workspaceFolders = [], fs }) {
  const wanted = String(setting || "").trim() || "veree";
  const win = platform === "win32";
  const P = win ? path.win32 : path.posix;
  const sep = win ? /[\\/]/ : /\//;
  if (sep.test(wanted) || path.isAbsolute(wanted)) {
    const abs = P.isAbsolute(wanted);
    if (!abs) {
      return { ok: false, reason: "relative", message: `The setting veree.path ("${wanted}") must be an absolute path or just a program name, not a relative path.` };
    }
    if (!fs.isFile(wanted)) {
      return { ok: false, reason: "missing", message: `The program set in veree.path does not exist: ${wanted}` };
    }
    return { ok: true, path: wanted, source: "setting" };
  }
  const dirs = pathEnv.split(win ? ";" : ":");
  const exts = win ? ["", ...(pathExt || ".EXE;.CMD;.BAT").split(";").filter(Boolean)] : [""];
  let skipped = null;
  for (const dir of dirs) {
    const absolute = P.isAbsolute(dir);
    if (!dir || !absolute) continue;
    for (const ext of exts) {
      const candidate = P.join(dir, wanted + ext);
      if (!fs.isExecutable(candidate)) continue;
      if (workspaceFolders.some((w) => isInside(candidate, w, P))) {
        skipped = skipped || candidate;
        continue;
      }
      return { ok: true, path: candidate, source: "PATH" };
    }
  }
  const extra = skipped
    ? ` A program was found inside the opened folder (${skipped}) but is not run unless you choose it: put its absolute path in the setting veree.path.`
    : "";
  return {
    ok: false,
    reason: "notFound",
    message: `Could not find the \`${wanted}\` program on PATH. Install Veree, or set veree.path to its absolute path.${extra}`,
  };
}

// Arguments are arrays, never shell text. Names that start with `-` cannot
// occur (paths are absolute), but `--` is not accepted by `veree`, so check.
function argsFor(command, file, extra = []) {
  if (path.basename(file).startsWith("-") && !path.isAbsolute(file)) throw new Error("file name starts with a dash");
  switch (command) {
    case "check": return ["check", "--json", file];
    case "prove": return ["prove", "--json", file];
    case "proveSummary": return ["prove", file];
    case "fmt": return ["fmt", file];
    case "names": return ["names", "--json", file, extra[0]];
    default: throw new Error("unknown command " + command);
  }
}

module.exports = {
  lineStarts, utf8ToUtf16, positionAt, spanToRange, byteColumn,
  splitLocation, parseDiagnostics, groupByFile, diagnosticText, toEditorDiagnostics,
  parseProveSummary, fromProver, proveMessage, parseNames, resolveProgram, isInside, argsFor,
};
