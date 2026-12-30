"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const core = require("../lib/core");

test("utf8ToUtf16 counts bytes of 1 to 4 bytes against UTF-16 units", () => {
  const text = "aé日😀z"; // 1, 2, 3, 4, 1 bytes; 1, 1, 1, 2, 1 UTF-16 units
  assert.equal(core.utf8ToUtf16(text, 0), 0);
  assert.equal(core.utf8ToUtf16(text, 1), 1); // after a
  assert.equal(core.utf8ToUtf16(text, 3), 2); // after é
  assert.equal(core.utf8ToUtf16(text, 6), 3); // after 日
  assert.equal(core.utf8ToUtf16(text, 10), 5); // after 😀 (a surrogate pair)
  assert.equal(core.utf8ToUtf16(text, 11), 6);
  assert.equal(core.utf8ToUtf16(text, 99), 6, "past the end is the end");
  assert.equal(core.utf8ToUtf16(text, 2), 2, "inside é rounds up to its end");
});

test("spanToRange on non-ASCII text, with the tool's own line and column as the check", () => {
  const text = 'fn main():\n    let s = "héllo 日本😀"\n    let x: i64 = s\n';
  const bytes = Buffer.from(text);
  const start = bytes.indexOf("= s\n") + 2; // the `s` on line 3
  const r = core.spanToRange(text, { start, end: start + 1 });
  assert.deepEqual(r, { start: { line: 2, character: 17 }, end: { line: 2, character: 18 } });
  // Something after the emoji on line 2: bytes != UTF-16 units != characters.
  const q = bytes.indexOf('本😀"');
  const r2 = core.spanToRange(text, { start: q, end: q + 7 });
  assert.equal(text.split("\n")[1].slice(r2.start.character, r2.end.character), "本😀");
  assert.equal(r2.start.line, 1);
});

test("CRLF, lone CR, and the end of the file", () => {
  const text = "ab\r\ncd\ref\n";
  const at = (i) => core.spanToRange(text, { start: i, end: i + 1 }).start;
  assert.deepEqual(at(4), { line: 1, character: 0 });
  assert.deepEqual(at(7), { line: 2, character: 0 });
  // An empty span at the end of the file stays empty at that place.
  const end = core.spanToRange("ab", { start: 2, end: 2 });
  assert.deepEqual(end, { start: { line: 0, character: 2 }, end: { line: 0, character: 2 } });
  // An empty span in the middle is widened by one character (a whole emoji).
  const wide = core.spanToRange("😀x", { start: 0, end: 0 });
  assert.deepEqual(wide.end, { line: 0, character: 2 });
  // ...but not across a line break.
  const eol = core.spanToRange("ab\ncd", { start: 2, end: 2 });
  assert.deepEqual(eol.end, { line: 0, character: 2 });
});

test("byteColumn is in bytes, from 1", () => {
  assert.equal(core.byteColumn("let s = \"é日\"", 0), 1);
  assert.equal(core.byteColumn("é日x", 2), 1 + 2 + 3);
  assert.equal(core.byteColumn("😀x", 2), 1 + 4);
});

const sample = JSON.stringify([
  { code: "V0103", kind: "type_mismatch", message: "bad", at: "t1.vr:3:18", span: { start: 56, end: 57, line: 3, column: 18 }, hint: "fix" },
  { code: "V0142", kind: "unused", message: "unused `u`", at: "t1.vr:4:9", span: { start: 60, end: 61, line: 4, column: 9 }, severity: "warning" },
  { code: "V0151", kind: "x", message: "in a module", at: "mods/panels.vr:6:1", span: { start: 0, end: 1, line: 6, column: 1 } },
]);

test("parseDiagnostics reads the tool's JSON", () => {
  const r = core.parseDiagnostics(sample);
  assert.ok(r.ok);
  assert.equal(r.diagnostics.length, 3);
  assert.equal(r.diagnostics[0].hint, "fix");
  assert.equal(r.diagnostics[1].severity, "warning");
  assert.equal(r.diagnostics[0].severity, "error");
  assert.equal(core.diagnosticText(r.diagnostics[0]), "bad\nhint: fix");
  assert.deepEqual(core.parseDiagnostics("[]"), { ok: true, diagnostics: [] });
});

test("parseDiagnostics refuses what is not diagnostics", () => {
  assert.deepEqual(core.parseDiagnostics("", "error: cannot read x.vr: No such file"), { ok: false, error: "error: cannot read x.vr: No such file" });
  assert.equal(core.parseDiagnostics("{}").ok, false);
  assert.equal(core.parseDiagnostics('[{"message": 1}]').ok, false);
  assert.equal(core.parseDiagnostics("not json at all").error, "not json at all");
});

test("groupByFile separates the modules from the checked file", () => {
  const { diagnostics } = core.parseDiagnostics(sample);
  const groups = core.groupByFile(diagnostics, "/home/me/proj/t1.vr");
  assert.deepEqual([...groups.keys()].sort(), ["", "mods/panels.vr"]);
  assert.equal(groups.get("").length, 2);
});

test("toEditorDiagnostics converts each span in its own file's text", () => {
  const text = "é\nlet x = 1\n";
  const [d] = core.toEditorDiagnostics(text, [{ code: "V1", message: "m", hint: "", severity: "warning", span: { start: 7, end: 8 } }]);
  assert.equal(d.severity, "warning");
  assert.equal(d.code, "V1");
  assert.deepEqual(d.range.start, { line: 1, character: 4 });
});

test("splitLocation, parseProveSummary, proveMessage, parseNames", () => {
  assert.deepEqual(core.splitLocation("mods/a.vr:6:1"), { file: "mods/a.vr", line: 6, column: 1 });
  assert.equal(core.splitLocation("nonsense"), null);
  assert.deepEqual(core.parseProveSummary("proved 5 of 8 checks\n"), { proved: 5, total: 8 });
  assert.deepEqual(core.parseProveSummary("proved 1 of 1 check"), { proved: 1, total: 1 });
  assert.equal(core.parseProveSummary("nothing"), null);
  assert.equal(core.proveMessage({ proved: 4, total: 4 }, []).level, "info");
  assert.match(core.proveMessage({ proved: 4, total: 4 }, []).text, /proved 4 of 4 checks/);
  const unproved = [{ code: "V0300", severity: "error" }];
  const m = core.proveMessage({ proved: 5, total: 8 }, unproved);
  assert.equal(m.level, "warning");
  assert.match(m.text, /proved 5 of 8 checks; 3 could not/);
  assert.equal(core.proveMessage(null, [{ code: "V0103", severity: "error" }]).level, "error");
  const names = core.parseNames('{"function":"f","names":[{"kind":"parameter","name":"a","type":"i64"}]}');
  assert.deepEqual(names, { function: "f", names: [{ name: "a", type: "i64", kind: "parameter" }] });
  assert.equal(core.parseNames("in `main` at 3:1:"), null);
});

const probe = (files, execs = files) => ({ isFile: (p) => files.includes(p), isExecutable: (p) => execs.includes(p) });

test("resolveProgram: an absolute setting is the user's choice", () => {
  const r = core.resolveProgram({ setting: "/opt/veree/bin/veree", platform: "linux", workspaceFolders: ["/opt/veree"], fs: probe(["/opt/veree/bin/veree"]) });
  assert.deepEqual(r, { ok: true, path: "/opt/veree/bin/veree", source: "setting" });
  assert.equal(core.resolveProgram({ setting: "/no/veree", platform: "linux", fs: probe([]) }).reason, "missing");
});

test("resolveProgram: relative paths are refused", () => {
  for (const s of ["./veree", "bin/veree", "../veree"]) {
    assert.equal(core.resolveProgram({ setting: s, platform: "linux", fs: probe(["./veree", "bin/veree"]) }).reason, "relative", s);
  }
});

test("resolveProgram: a bare name is found on PATH, never in the workspace or a relative entry", () => {
  const files = ["/work/proj/bin/veree", "/usr/local/bin/veree", "bin/veree", "veree"];
  const base = { setting: "veree", platform: "linux", workspaceFolders: ["/work/proj"], fs: probe(files) };
  // Relative and empty entries are skipped, even though `veree` exists there.
  const r = core.resolveProgram({ ...base, pathEnv: ":bin:.:/work/proj/bin:/usr/local/bin" });
  assert.deepEqual(r, { ok: true, path: "/usr/local/bin/veree", source: "PATH" });
  // Only in the workspace: refused, and the message says how to choose it.
  const w = core.resolveProgram({ ...base, pathEnv: "/work/proj/bin" });
  assert.equal(w.ok, false);
  assert.equal(w.reason, "notFound");
  assert.match(w.message, /\/work\/proj\/bin\/veree/);
  assert.match(w.message, /veree\.path/);
  // An empty setting means `veree`.
  assert.equal(core.resolveProgram({ ...base, setting: "  ", pathEnv: "/usr/local/bin" }).path, "/usr/local/bin/veree");
  // Not on PATH at all.
  const n = core.resolveProgram({ ...base, pathEnv: "/usr/bin" });
  assert.equal(n.ok, false);
  assert.match(n.message, /Could not find/);
});

test("resolveProgram on Windows tries PATHEXT and ignores the current folder", () => {
  const files = ["C:\\tools\\veree.EXE", "veree.EXE"];
  const r = core.resolveProgram({ setting: "veree", platform: "win32", pathEnv: ";.;C:\\tools", pathExt: ".EXE;.CMD", workspaceFolders: [], fs: probe(files) });
  assert.equal(r.ok, true);
  assert.match(r.path, /veree\.EXE$/);
  assert.equal(core.resolveProgram({ setting: "C:\\tools\\veree.EXE", platform: "win32", fs: probe(files) }).ok, true);
});

test("argsFor makes argument arrays, not shell text", () => {
  const file = "/tmp/a b; rm -rf x/f.vr";
  assert.deepEqual(core.argsFor("check", file), ["check", "--json", file]);
  assert.deepEqual(core.argsFor("names", file, ["3:9"]), ["names", "--json", file, "3:9"]);
  assert.throws(() => core.argsFor("check", "-x.vr"));
  assert.throws(() => core.argsFor("run", file));
});
