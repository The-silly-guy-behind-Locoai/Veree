"use strict";
// Lines of real programs against single rules of the grammar. This is not
// a TextMate tokenizer: each case names the rule and says what it must
// capture, and what it must leave alone.
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { ROOT, reservedKeywords } = require("./helpers");

const grammar = JSON.parse(fs.readFileSync(path.join(__dirname, "../syntaxes/veree.tmLanguage.json"), "utf8"));
const R = grammar.repository;
const rx = (s) => new RegExp(s, "u");
/** Captures (groups 1..n) of the first match, or null. */
const caps = (rule, line) => {
  const m = rx(rule.match).exec(line);
  return m ? m.slice(1) : null;
};

test("comments", () => {
  const [doc, plain] = R.comments.patterns;
  assert.ok(rx(doc.match).test("## Clamp x into the range lo..=hi."));
  assert.ok(rx(plain.match).test("# A scoreboard for two teams"));
  assert.ok(rx(plain.match).test("    let x = 1  # trailing"));
});

test("strings: escapes, interpolation, stray braces", () => {
  const [esc, bad, brace, interp] = R.strings.patterns;
  assert.deepEqual(caps({ match: `(${esc.match})` }, 'print("a\\{b\\}\\n")'), ["\\{"]);
  assert.ok(rx(bad.match).test("\\q"));
  assert.ok(rx(brace.match).test("a } b"));
  assert.ok(rx(interp.begin).test("Home leads by {home - away}"));
  assert.ok(rx(R.strings.begin).test('x = "a"'));
});

test("definitions", () => {
  const [macroFn, macro, fn, types, style] = R.definitions.patterns;
  assert.deepEqual(caps(fn, "pub fn leader(home: i64) -> Str:"), ["fn", "leader"]);
  assert.deepEqual(caps(fn, "pub fn roll() -> i64 ! rand: random(1, 7)"), ["fn", "roll"]);
  assert.deepEqual(caps(macroFn, "macro fn derive(x: Syntax) -> Syntax:"), ["macro", "fn", "derive"]);
  assert.deepEqual(caps(macro, "macro square(x) = x * x"), ["macro", "square"]);
  assert.equal(caps(macro, "macro fn derive(x: Syntax):")?.[1], "fn", "macro fn is matched first, so this order matters");
  assert.deepEqual(caps(types, "type Percent = i64 where 0 <= self <= 100"), ["type", "Percent"]);
  assert.deepEqual(caps(types, "view App():"), ["view", "App"]);
  assert.deepEqual(caps(types, "trait Show:"), ["trait", "Show"]);
  assert.deepEqual(caps(style, "style card:"), ["style", "card"]);
  assert.equal(caps(fn, "let fnord = 1"), null);
});

test("effects after !", () => {
  assert.deepEqual(caps(R.effects, "pub fn roll() -> i64 ! rand: random(1, 7)"), ["!", "rand"]);
  assert.deepEqual(caps(R.effects, "pub fn report(scores: [i64]) ! io:"), ["!", "io"]);
  assert.deepEqual(caps(R.effects, "fn f() ! io, fs:"), ["!", "io, fs"]);
  assert.equal(caps(R.effects, "    if a != b: 1"), null);
  assert.equal(caps(R.effects, "    x = a != b:"), null);
});

test("units", () => {
  assert.deepEqual(caps(R.measures, "    a: f64[K]"), ["f64", "[", "K", "]"]);
  assert.deepEqual(caps(R.measures, "let v: f64[m/s^2] = f64[m/s^2](9.8)"), ["f64", "[", "m/s^2", "]"]);
  assert.deepEqual(caps(R.measures, "let a = f64[kg*m](2.0)")?.[2], "kg*m");
  assert.equal(caps(R.measures, "fn f(xs: [f64]) -> f64:"), null);
  assert.equal(caps(R.measures, "let a: [i64] = []"), null);
});

test("numbers", () => {
  const [float, int] = R.numbers.patterns;
  const find = (rule, line) => (rx(rule.match).exec(line) || [])[0];
  assert.equal(find(float, "x = 294.25 + 1e9"), "294.25");
  assert.equal(find(float, "for i in 0..6:"), undefined);
  assert.equal(find(int, "for i in 0..6:"), "0");
  assert.equal(find(float, "let y = 2.5e-3"), "2.5e-3");
  assert.equal(find(int, "let big = 1000"), "1000");
});

test("views and contextual words", () => {
  assert.deepEqual(caps(R["view-lines"], '            button "Home scores" on click:'), ["button"]);
  assert.deepEqual(caps(R["view-lines"], "        text leader(home, away)"), ["text"]);
  assert.deepEqual(caps(R["view-lines"], "    column(gap: 12):"), ["column"]);
  assert.equal(caps(R["view-lines"], "    let n = r.text.len"), null);
  assert.equal(caps(R["view-lines"], "    text = 3"), null);
  assert.deepEqual(caps(R["view-arguments"].patterns[0], 'button "Add" on click: n += 1'), ["on", "click"]);
  assert.deepEqual(caps(R["view-arguments"].patterns[1], 'input "Name" bind: name'), ["bind"]);
  assert.deepEqual(caps(R["line-words"], "    examples:"), ["examples"]);
  assert.deepEqual(caps(R["line-words"], "    state home = 0"), ["state"]);
  assert.deepEqual(caps(R["line-words"], "theme:"), ["theme"]);
  assert.equal(caps(R["line-words"], "    state = 3"), null);
});

test("contracts and attributes", () => {
  const [control, decl, word, contract, contextual] = R.keywords.patterns;
  const find = (rule, line) => (rx(rule.match).exec(line) || [])[1];
  assert.equal(find(contract, "    requires lo <= hi"), "requires");
  assert.equal(find(contract, "    invariant forall i in 0..n: a[i] >= 0"), "invariant");
  assert.equal(find(contextual, "    ensures lo <= result <= hi"), "result");
  assert.equal(find(contextual, "    ensures alloc 0"), "alloc");
  assert.equal(find(contextual, "    ensures old(total) <= total"), "old");
  assert.equal(find(control, "    elif x > hi: hi"), "elif");
  assert.equal(find(decl, "pub fn clamp(x: i64):"), "pub");
  assert.equal(find(word, "if a is Some(x) and not b:"), "is");
  assert.deepEqual(caps(R.attributes.patterns[0], "@level proved"), ["@", "level", "proved"]);
  assert.deepEqual(caps(R.attributes.patterns[1], "@linear\ntype Key:".split("\n")[0]), ["@", "linear"]);
  assert.deepEqual(caps(R.attributes.patterns[2], "@frobnicate"), ["@", "frobnicate"]);
});

test("every example program: keywords found outside strings and comments, escapes valid", () => {
  const dirs = [path.join(ROOT, "examples"), path.join(ROOT, "tests/golden/run")];
  const reservedRules = R.keywords.patterns.slice(0, 4).map((p) => rx(p.match));
  const stringRx = /"(?:\\.|[^"\\])*"/g;
  let files = 0;
  const reserved = reservedKeywords();
  for (const dir of dirs) {
    if (!fs.existsSync(dir)) continue;
    for (const f of fs.readdirSync(dir).filter((x) => x.endsWith(".vr"))) {
      files++;
      const lines = fs.readFileSync(path.join(dir, f), "utf8").split("\n");
      lines.forEach((raw, i) => {
        for (const s of raw.match(stringRx) || []) {
          for (const e of s.matchAll(/\\(.)/gu)) {
            assert.ok("ntr\\\"{}".includes(e[1]), `${f}:${i + 1}: escape \\${e[1]} would be marked illegal`);
          }
        }
        const code = raw.replace(stringRx, '""').replace(/#.*$/, "");
        for (const w of code.match(/[A-Za-z_][A-Za-z0-9_]*/g) || []) {
          if (reserved.includes(w)) {
            assert.ok(reservedRules.some((r) => r.test(w)), `${f}:${i + 1}: ${w} is not coloured`);
          }
        }
      });
    }
  }
  assert.ok(files > 50, "found the example programs");
});
