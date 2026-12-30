"use strict";
// extension.js against a small stand-in for the `vscode` module. This is
// NOT VS Code: it shows that the glue calls the right things in the right
// order, not that the real editor shows what we expect.
const test = require("node:test");
const assert = require("node:assert/strict");
const Module = require("node:module");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { ROOT, vereeBinary, z3Present } = require("./helpers");

const veree = vereeBinary();
const skip = !veree && "no veree binary (set VEREE_BIN)";

function makeVscode(settingPath) {
  const log = { errors: [], warnings: [], infos: [], status: [] };
  const handlers = { open: [], save: [], close: [], change: [], trust: [] };
  const collections = new Map();
  const providers = {};
  const registered = {};
  const uri = (fsPath) => ({ scheme: "file", fsPath, toString: () => "file://" + fsPath });
  const vs = {
    log, handlers, collections, providers, registered,
    workspace: {
      isTrusted: true, workspaceFolders: [], textDocuments: [],
      getConfiguration: () => ({
        inspect: () => ({ globalValue: settingPath.value, defaultValue: "veree" }),
        get: (name) => ({ "check.enable": true, "completion.enable": true })[name],
      }),
      onDidOpenTextDocument: (f) => handlers.open.push(f),
      onDidSaveTextDocument: (f) => handlers.save.push(f),
      onDidCloseTextDocument: (f) => handlers.close.push(f),
      onDidChangeTextDocument: (f) => handlers.change.push(f),
      onDidGrantWorkspaceTrust: (f) => handlers.trust.push(f),
    },
    languages: {
      createDiagnosticCollection: (name) => {
        const map = new Map();
        const c = { name, map, set: (u, d) => map.set(u.toString(), d), delete: (u) => map.delete(u.toString()), dispose() {} };
        collections.set(name, c);
        return c;
      },
      registerDocumentFormattingEditProvider: (_l, p) => (providers.format = p),
      registerCompletionItemProvider: (_l, p) => (providers.completion = p),
    },
    window: {
      activeTextEditor: null,
      createOutputChannel: () => ({ appendLine() {}, dispose() {} }),
      showErrorMessage: (m) => { log.errors.push(m); return Promise.resolve(undefined); },
      showWarningMessage: (m) => { log.warnings.push(m); return Promise.resolve(undefined); },
      showInformationMessage: (m) => { log.infos.push(m); return Promise.resolve(undefined); },
      setStatusBarMessage: (m) => log.status.push(m),
      withProgress: (_o, task) => task({}, { onCancellationRequested() {} }),
    },
    commands: { registerCommand: (n, f) => { registered[n] = f; return { dispose() {} }; }, executeCommand() {} },
    Range: class { constructor(a, b, c, d) { if (typeof a === "object") { this.start = a; this.end = b; } else { this.start = { line: a, character: b }; this.end = { line: c, character: d }; } } },
    Diagnostic: class { constructor(range, message, severity) { Object.assign(this, { range, message, severity }); } },
    DiagnosticSeverity: { Error: 0, Warning: 1, Information: 2, Hint: 3 },
    TextEdit: { replace: (range, newText) => ({ range, newText }) },
    CompletionItem: class { constructor(label, kind) { this.label = label; this.kind = kind; } },
    CompletionItemKind: { Variable: 5 },
    ProgressLocation: { Notification: 15 },
    Uri: { file: uri },
  };
  vs.document = (file, text = fs.readFileSync(file, "utf8")) => ({
    languageId: "veree", uri: uri(file), fileName: file, isDirty: false, isUntitled: false, version: 1,
    getText: () => text,
    positionAt: (i) => { const lines = text.slice(0, i).split("\n"); return { line: lines.length - 1, character: lines.at(-1).length }; },
    save: () => Promise.resolve(true),
  });
  return vs;
}

/** Load a fresh extension.js with `vscode` replaced by `vs`. */
function load(vs) {
  const original = Module._load;
  Module._load = function (request, ...rest) { return request === "vscode" ? vs : original.call(this, request, ...rest); };
  try {
    delete require.cache[require.resolve("../extension.js")];
    const ext = require("../extension.js");
    const context = { subscriptions: [] };
    ext.activate(context);
    return context;
  } finally {
    Module._load = original;
  }
}

// Long, since macOS inspects a new program before it first runs.
const until = async (cond, ms = 60000) => {
  const end = Date.now() + ms;
  while (!cond()) {
    if (Date.now() > end) throw new Error("timed out");
    await new Promise((r) => setTimeout(r, 20));
  }
};

test("activate registers the commands, the formatter and the completion provider", { skip }, () => {
  const vs = makeVscode({ value: veree });
  load(vs);
  assert.deepEqual(Object.keys(vs.registered).sort(), ["veree.check", "veree.prove"]);
  assert.ok(vs.providers.format && vs.providers.completion);
});

test("opening a file with an error shows its diagnostic with code, message and hint", { skip }, async () => {
  const vs = makeVscode({ value: veree });
  load(vs);
  const file = path.join(ROOT, "tests/golden/check/err_unsafe_return.vr");
  const doc = vs.document(file);
  vs.handlers.open[0](doc);
  const c = vs.collections.get("veree");
  await until(() => c.map.has(doc.uri.toString()));
  const list = c.map.get(doc.uri.toString());
  assert.ok(list.length >= 2);
  assert.equal(list[0].code, "V0158");
  assert.equal(list[0].source, "veree");
  assert.match(list[0].message, /`return` cannot leave an `unsafe:` block\nhint: its `trusted ensures` lines/);
  assert.equal(list[0].range.start.line, 7);
  // Closing the document clears them.
  vs.handlers.close[0](doc);
  assert.equal(c.map.has(doc.uri.toString()), false);
});

test("a clean example leaves an empty list", { skip }, async () => {
  const vs = makeVscode({ value: veree });
  load(vs);
  const doc = vs.document(path.join(ROOT, "examples/fib.vr"));
  vs.handlers.open[0](doc);
  const c = vs.collections.get("veree");
  await until(() => c.map.has(doc.uri.toString()));
  assert.deepEqual(c.map.get(doc.uri.toString()), []);
});

test("a diagnostic in a used module goes on that module's file", { skip }, async () => {
  const vs = makeVscode({ value: veree });
  load(vs);
  const doc = vs.document(path.join(ROOT, "tests/golden/check/err_view_module.vr"));
  vs.handlers.open[0](doc);
  const c = vs.collections.get("veree");
  const panels = "file://" + path.join(ROOT, "tests/golden/check/mods/panels.vr");
  await until(() => c.map.has(panels));
  assert.equal(c.map.get(panels)[0].code, "V0151");
  assert.ok(c.map.get(doc.uri.toString()).length >= 1);
});

/** A program that records that it ran, to prove a given program is NOT run. */
function markerProgram(dir) {
  const marker = path.join(dir, "ran");
  const file = path.join(dir, "veree");
  fs.writeFileSync(file, `#!/bin/sh\necho ran > '${marker}'\necho '[]'\n`, { mode: 0o755 });
  return { file, marker };
}

test("an untrusted workspace runs nothing", { skip }, async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "veree-ext-"));
  try {
    const { file, marker } = markerProgram(dir);
    const vs = makeVscode({ value: file });
    vs.workspace.isTrusted = false;
    load(vs);
    vs.handlers.open[0](vs.document(path.join(ROOT, "examples/fib.vr")));
    const edits = await vs.providers.format.provideDocumentFormattingEdits(vs.document(path.join(ROOT, "examples/fib.vr")), {}, { onCancellationRequested() {} });
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(fs.existsSync(marker), false);
    assert.deepEqual(edits, []);
    assert.equal(vs.collections.get("veree").map.size, 0);
    assert.equal(vs.log.warnings.length, 1, "the formatter tells the user why");
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test("a program that is not found gives one clear message", { skip }, async () => {
  const vs = makeVscode({ value: "/no/such/veree" });
  load(vs);
  vs.handlers.open[0](vs.document(path.join(ROOT, "examples/fib.vr")));
  vs.handlers.open[0](vs.document(path.join(ROOT, "examples/gcd.vr")));
  await new Promise((r) => setTimeout(r, 200));
  assert.equal(vs.log.errors.length, 1, "told once, not once per file");
  assert.match(vs.log.errors[0], /veree\.path/);
  assert.match(vs.log.errors[0], /does not exist/);
});

test("a `veree` in the opened folder is not run when named on PATH", { skip }, async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "veree-ext-"));
  const savedPath = process.env.PATH;
  try {
    const { marker } = markerProgram(dir);
    process.env.PATH = `${dir}:.:`;
    const vs = makeVscode({ value: "veree" });
    vs.workspace.workspaceFolders = [{ uri: { fsPath: dir } }];
    load(vs);
    vs.handlers.open[0](vs.document(path.join(ROOT, "examples/fib.vr")));
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(fs.existsSync(marker), false);
    assert.equal(vs.log.errors.length, 1);
    assert.match(vs.log.errors[0], /inside the opened folder/);
  } finally {
    process.env.PATH = savedPath;
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("a program that prints rubbish becomes one warning on the file, not a crash", { skip }, async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "veree-ext-"));
  try {
    const file = path.join(dir, "veree");
    fs.writeFileSync(file, "#!/bin/sh\necho 'boom: something else' >&2\nexit 3\n", { mode: 0o755 });
    const vs = makeVscode({ value: file });
    load(vs);
    const doc = vs.document(path.join(ROOT, "examples/fib.vr"));
    vs.handlers.save[0](doc);
    const c = vs.collections.get("veree");
    await until(() => c.map.has(doc.uri.toString()));
    const [d] = c.map.get(doc.uri.toString());
    assert.equal(d.severity, 1);
    assert.match(d.message, /boom: something else/);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test("formatting returns one whole-file edit, and nothing when veree fails", { skip }, async () => {
  const vs = makeVscode({ value: veree });
  load(vs);
  const token = { onCancellationRequested() {} };
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "veree-ext-"));
  try {
    const file = path.join(dir, "f.vr");
    fs.writeFileSync(file, "fn  main():\n    print( \"é\")\n");
    const doc = vs.document(file);
    const edits = await vs.providers.format.provideDocumentFormattingEdits(doc, {}, token);
    assert.equal(edits.length, 1);
    assert.equal(edits[0].newText, 'fn main(): print("é")\n');
    assert.deepEqual(edits[0].range.start, { line: 0, character: 0 });
    assert.deepEqual(edits[0].range.end, { line: 2, character: 0 });
    // Formatted text: no edit.
    const done = vs.document(file, edits[0].newText);
    assert.deepEqual(await vs.providers.format.provideDocumentFormattingEdits(done, {}, token), []);
    // Broken text: no edit, a status line, and the file on disk is untouched.
    const broken = vs.document(file, 'fn main():\n    print("é" +)\n');
    assert.deepEqual(await vs.providers.format.provideDocumentFormattingEdits(broken, {}, token), []);
    assert.match(vs.log.status.at(-1), /not formatted: .*expected an expression/);
    assert.equal(fs.readFileSync(file, "utf8"), "fn  main():\n    print( \"é\")\n");
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test("completion offers the names in scope with their types", { skip }, async () => {
  const vs = makeVscode({ value: veree });
  load(vs);
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "veree-ext-"));
  try {
    const file = path.join(dir, "n.vr");
    const text = "fn f(a: i64, b: Str) -> i64:\n    let t = a\n    t\n";
    fs.writeFileSync(file, text);
    const items = await vs.providers.completion.provideCompletionItems(vs.document(file), { line: 2, character: 4 }, { onCancellationRequested() {} });
    assert.deepEqual(items.map((i) => `${i.label}: ${i.detail}`), ["a: i64", "b: Str", "t: i64"]);
    const broken = vs.document(file, "fn f(:\n");
    broken.isDirty = true;
    assert.equal(await vs.providers.completion.provideCompletionItems(broken, { line: 0, character: 3 }, { onCancellationRequested() {} }), undefined);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test("Veree: Prove this file reports the counts and shows unproved checks", { skip: skip || (!z3Present() && "no z3") }, async () => {
  const vs = makeVscode({ value: veree });
  load(vs);
  vs.window.activeTextEditor = { document: vs.document(path.join(ROOT, "examples/clamp.vr")) };
  await vs.registered["veree.prove"]();
  assert.deepEqual(vs.log.infos, ["Veree: proved 4 of 4 checks."]);

  const failing = vs.document(path.join(ROOT, "tests/golden/prove/fail_invariant.vr"));
  vs.window.activeTextEditor = { document: failing };
  await vs.registered["veree.prove"]();
  assert.match(vs.log.warnings.at(-1), /proved 5 of 8 checks; 3 could not be proved/);
  const shown = vs.collections.get("veree-prove").map.get(failing.uri.toString());
  assert.equal(shown.length, 3);
  assert.match(shown[0].message, /could not prove that invariant holds when the loop starts[\s\S]*hint: it fails when n = 2/);
  // An edit drops stale proof results.
  vs.handlers.change[0]({ document: failing, contentChanges: [{}] });
  assert.equal(vs.collections.get("veree-prove").map.has(failing.uri.toString()), false);
});

test("a function nothing can call is a result of the prover, not a file that does not check", { skip: skip || (!z3Present() && "no z3") }, async () => {
  const vs = makeVscode({ value: veree });
  load(vs);
  const document = vs.document(path.join(ROOT, "tests/golden/prove/fail_impossible.vr"));
  vs.window.activeTextEditor = { document };
  await vs.registered["veree.prove"]();
  assert.deepEqual(vs.log.errors, []);
  assert.match(vs.log.warnings.at(-1), /proved \d+ of \d+ checks/);
  const shown = vs.collections.get("veree-prove").map.get(document.uri.toString());
  assert.ok(shown.some((d) => d.code === "V0304" && /can never be called/.test(d.message)));
});

test("results are dropped when the text changed while veree ran", { skip }, async () => {
  const vs = makeVscode({ value: veree });
  load(vs);
  const document = vs.document(path.join(ROOT, "tests/golden/check/err_ignored_option.vr"));
  vs.window.activeTextEditor = { document };
  const checking = vs.registered["veree.check"]();
  document.version = 2;
  await checking;
  assert.equal(vs.collections.get("veree").map.has(document.uri.toString()), false);
  const proving = vs.registered["veree.prove"]();
  await new Promise((r) => setImmediate(r)); // saved, and the prover started
  document.version = 3;
  await proving;
  assert.equal(vs.collections.get("veree-prove").map.has(document.uri.toString()), false);
  assert.match(vs.log.infos.at(-1), /changed while it was being proved/);
});
