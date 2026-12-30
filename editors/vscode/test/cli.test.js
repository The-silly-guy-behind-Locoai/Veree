"use strict";
// Runs the real `veree` (skipped when there is none).
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { ROOT, vereeBinary, z3Present } = require("./helpers");
const core = require("../lib/core");
const tools = require("../lib/tools");

const veree = vereeBinary();
const skip = !veree && "no veree binary (set VEREE_BIN)";

function files(dir, pattern) {
  const full = path.join(ROOT, dir);
  return fs.existsSync(full) ? fs.readdirSync(full).filter((f) => pattern.test(f)).map((f) => path.join(full, f)) : [];
}

/** A diagnostic's range must start where the tool says: its own line and
 *  character column (Unicode characters), checked against our UTF-16 result. */
function assertPlaced(file, text, d) {
  const range = core.toEditorDiagnostics(text, [d])[0].range;
  const lines = text.split(/\r\n|\n|\r/);
  assert.equal(range.start.line + 1, d.span.line, `${file}: line of ${d.code}`);
  const before = lines[range.start.line].slice(0, range.start.character);
  assert.equal([...before].length + 1, d.span.column, `${file}: column of ${d.code}`);
}

test("every example checks without errors", { skip }, async () => {
  const list = files("examples", /\.vr$/);
  assert.ok(list.length > 50);
  for (const file of list) {
    const r = await tools.check(veree, file);
    assert.ok(r.ok, `${file}: ${r.error}`);
    const errors = r.diagnostics.filter((d) => d.severity === "error");
    assert.deepEqual(errors.map((d) => d.code + " " + d.message), [], file);
  }
});

test("every tests/golden/check/err_*.vr gives a diagnostic placed where the tool says", { skip }, async () => {
  const list = files("tests/golden/check", /^err_.*\.vr$/);
  assert.ok(list.length > 100);
  let seen = 0;
  for (const file of list) {
    const r = await tools.check(veree, file);
    assert.ok(r.ok, `${file}: ${r.error}`);
    assert.ok(r.diagnostics.length > 0, `${file}: expected an error`);
    const groups = core.groupByFile(r.diagnostics, file);
    const own = groups.get("") || [];
    const text = fs.readFileSync(file, "utf8");
    for (const d of own) {
      assertPlaced(file, text, d);
      assert.ok(/^V\d{4}$/.test(d.code), d.code);
      seen++;
    }
    for (const [name, list2] of groups) {
      if (name === "") continue;
      const other = path.resolve(path.dirname(file), name);
      if (!fs.existsSync(other)) continue;
      const otherText = fs.readFileSync(other, "utf8");
      for (const d of list2) { assertPlaced(other, otherText, d); seen++; }
    }
  }
  assert.ok(seen > 100);
});

test("non-ASCII text: the range of a type error after multi-byte characters", { skip }, async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "veree-test-"));
  try {
    const file = path.join(dir, "uni.vr");
    const text = 'fn main():\n    let s = "héllo 日本😀"; print(s)\n    let x: i64 = "😀日"\n    print(x)\n';
    // `veree` wants one statement per line: use two lines.
    const fixed = 'fn main():\n    let s = "héllo 日本😀"\n    print(s)\n    let x: i64 = "😀日"\n    print(x)\n';
    void text;
    fs.writeFileSync(file, fixed);
    const r = await tools.check(veree, file);
    assert.ok(r.ok);
    const d = r.diagnostics.find((x) => x.code === "V0103");
    assert.ok(d, JSON.stringify(r.diagnostics));
    const range = core.toEditorDiagnostics(fixed, [d])[0].range;
    const line = fixed.split("\n")[range.start.line];
    assert.equal(line.slice(range.start.character, range.end.character), '"😀日"');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("the program missing, and a file that does not exist", { skip }, async () => {
  const gone = await tools.check("/no/such/veree", "/tmp/x.vr");
  assert.equal(gone.ok, false);
  assert.equal(gone.notFound, true);
  const none = await tools.check(veree, path.join(os.tmpdir(), "veree-no-such-file.vr"));
  assert.equal(none.ok, false);
  assert.match(none.error, /cannot read/);
});

test("fmt works on a copy and never touches the original", { skip }, async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "veree-test-"));
  try {
    const file = path.join(dir, "f.vr");
    const ugly = 'fn  main():\n    print( "é")\n';
    fs.writeFileSync(file, ugly);
    const r = await tools.format(veree, ugly, file);
    assert.ok(r.ok, r.error);
    assert.equal(r.text, 'fn main(): print("é")\n');
    assert.equal(fs.readFileSync(file, "utf8"), ugly, "the user's file is unchanged");
    assert.deepEqual(fs.readdirSync(dir), ["f.vr"], "nothing else is left in the folder");
    // A file that does not parse: an error, and no text to replace yours with.
    const broken = 'fn main():\n    print("é" +)\n';
    const b = await tools.format(veree, broken, file);
    assert.equal(b.ok, false);
    assert.match(b.error, /expected an expression/);
    assert.ok(!b.error.includes(os.tmpdir()), "the error names the user's file, not the temporary copy");
    // Already formatted: same text back.
    const same = await tools.format(veree, r.text, file);
    assert.equal(same.text, r.text);
    // Formatting leaves no temporary folders behind.
    const leftovers = fs.readdirSync(os.tmpdir()).filter((n) => n.startsWith("veree-vscode-"));
    assert.deepEqual(leftovers.filter((n) => fs.existsSync(path.join(os.tmpdir(), n, "f.vr"))), []);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("names: local names with types, in bytes after non-ASCII text; quiet when the file does not parse", { skip }, async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "veree-test-"));
  try {
    const file = path.join(dir, "n.vr");
    const text = 'fn f(a: i64, b: Str) -> i64:\n    let s = "é日"\n    let t = a\n    t\n';
    fs.writeFileSync(file, text);
    const there = { file, text, onDisk: true, line: 3, character: 4 };
    const r = await tools.names(veree, there);
    assert.equal(r.function, "f");
    assert.deepEqual(r.names.map((n) => `${n.name}: ${n.type}`), ["a: i64", "b: Str", "s: Str", "t: i64"]);
    // The same through a temporary copy (a document with unsaved changes).
    const copy = await tools.names(veree, { ...there, onDisk: false });
    assert.deepEqual(copy, r);
    // After the first line's statement only: `s` is not yet in scope on the line of `let s`.
    const early = await tools.names(veree, { ...there, line: 1, character: 4 });
    assert.ok(!early.names.some((n) => n.name === "t"));
    assert.equal(await tools.names(veree, { file, text: "fn f(:\n", onDisk: false, line: 0, character: 1 }), null);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("prove: the summary and unproved checks with counterexample hints", { skip: skip || (!z3Present() && "no z3") }, async () => {
  const ok = await tools.prove(veree, path.join(ROOT, "examples/clamp.vr"));
  assert.ok(ok.ok, ok.error);
  assert.deepEqual(ok.diagnostics, []);
  assert.deepEqual(ok.summary, { proved: 4, total: 4 });
  assert.equal(core.proveMessage(ok.summary, ok.diagnostics).text, "Veree: proved 4 of 4 checks.");

  const file = path.join(ROOT, "tests/golden/prove/fail_invariant.vr");
  const bad = await tools.prove(veree, file);
  assert.ok(bad.ok, bad.error);
  assert.equal(bad.diagnostics.length, 3);
  assert.ok(bad.diagnostics.every((d) => d.code === "V0300"));
  assert.match(bad.diagnostics[0].hint, /it fails when n = 2/);
  assert.deepEqual(bad.summary, { proved: 5, total: 8 });
  assert.match(core.proveMessage(bad.summary, bad.diagnostics).text, /proved 5 of 8 checks; 3 could not/);
  const text = fs.readFileSync(file, "utf8");
  for (const d of bad.diagnostics) assertPlaced(file, text, d);
  assert.match(core.toEditorDiagnostics(text, bad.diagnostics)[0].message, /\nhint: it fails when n = 2/);
});

test("prove on a file that does not check says so", { skip }, async () => {
  const file = path.join(ROOT, "tests/golden/check/err_unsafe_return.vr");
  const r = await tools.prove(veree, file);
  assert.ok(r.ok);
  assert.equal(r.summary, null);
  assert.equal(core.proveMessage(r.summary, r.diagnostics).level, "error");
});
