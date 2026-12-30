"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { read, sourcesPresent } = require("./helpers");

const dir = path.join(__dirname, "..");
const grammar = JSON.parse(fs.readFileSync(path.join(dir, "syntaxes/veree.tmLanguage.json"), "utf8"));
const repo = grammar.repository;

/** Every pattern-like object in the grammar, with where it is. */
function* walk(node, where = "grammar") {
  if (Array.isArray(node)) { for (const [i, n] of node.entries()) yield* walk(n, `${where}[${i}]`); return; }
  if (!node || typeof node !== "object") return;
  yield [where, node];
  for (const [k, v] of Object.entries(node)) yield* walk(v, `${where}.${k}`);
}

/** The words of a `\b(a|b|c)\b` style regex: all alternatives of its first group. */
function words(rx) {
  const m = /\((?:\?:)?([A-Za-z0-9_|]+)\)/.exec(rx);
  assert.ok(m, `no word list in ${rx}`);
  return m[1].split("|");
}

/** Words of every `match` of a repository entry (entry may be one rule or a list). */
function entryWords(key) {
  const rules = repo[key].patterns || [repo[key]];
  return rules.flatMap((r) => (r.match ? words(r.match) : []));
}
function rulesNamed(prefix) {
  return [...walk(grammar)].map(([, n]) => n).filter((n) => n.name?.startsWith(prefix) && n.match);
}
// Rules for operators have no word list; they are skipped here.
const wordsOfScope = (prefix) => rulesNamed(prefix).flatMap((r) => (/\((?:\?:)?[A-Za-z0-9_|]+\)/.test(r.match) ? words(r.match) : []));

test("the grammar is valid JSON with the Veree scope", () => {
  assert.equal(grammar.scopeName, "source.veree");
  assert.ok(Object.keys(repo).length > 5);
});

test("every regular expression compiles and every include exists", () => {
  let count = 0;
  for (const [where, node] of walk(grammar)) {
    for (const field of ["match", "begin", "end", "while"]) {
      if (typeof node[field] === "string") {
        assert.doesNotThrow(() => new RegExp(node[field], "u"), `${where}.${field}: ${node[field]}`);
        count++;
      }
    }
    if (typeof node.include === "string" && node.include.startsWith("#")) {
      assert.ok(repo[node.include.slice(1)], `${where}: unknown include ${node.include}`);
    }
  }
  assert.ok(count > 30);
});

test("language configuration is valid and its patterns compile", () => {
  const cfg = JSON.parse(fs.readFileSync(path.join(dir, "language-configuration.json"), "utf8"));
  assert.equal(cfg.comments.lineComment, "#");
  for (const rx of [cfg.indentationRules.increaseIndentPattern, cfg.indentationRules.decreaseIndentPattern, ...cfg.onEnterRules.map((r) => r.beforeText)]) {
    assert.doesNotThrow(() => new RegExp(rx));
  }
  assert.ok(new RegExp(cfg.indentationRules.increaseIndentPattern).test("fn main():"));
  assert.ok(new RegExp(cfg.indentationRules.increaseIndentPattern).test("    else:   # why"));
  assert.ok(!new RegExp(cfg.indentationRules.increaseIndentPattern).test("# a note: yes"));
  assert.ok(!new RegExp(cfg.indentationRules.increaseIndentPattern).test("    let x = 1"));
});

test("package.json declares the contributions that exist", () => {
  const pkg = JSON.parse(fs.readFileSync(path.join(dir, "package.json"), "utf8"));
  assert.equal(pkg.publisher, "veree-lang");
  assert.equal(pkg.license, "Apache-2.0");
  assert.equal(pkg.contributes.configuration.properties["veree.path"].scope, "machine");
  assert.equal(pkg.capabilities.untrustedWorkspaces.supported, "limited");
  assert.ok(fs.existsSync(path.join(dir, pkg.main)));
  assert.ok(fs.existsSync(path.join(dir, pkg.contributes.grammars[0].path)));
  assert.ok(fs.existsSync(path.join(dir, pkg.contributes.languages[0].configuration)));
});

test("the grammar's words agree with the compiler's sources", { skip: !sourcesPresent && "compiler sources not found" }, async (t) => {
  const keywordMacro = /keywords! \{([\s\S]*?)\n\}/.exec(read("crates/veree-lexer/src/token.rs"))[1];
  const rustKeywords = [...keywordMacro.matchAll(/= "([a-z]+)"/g)].map((m) => m[1]).sort();
  assert.ok(rustKeywords.length >= 34);

  // The four reserved-word rules are the first four of `keywords`.
  const reserved = repo.keywords.patterns.slice(0, 4).flatMap((r) => words(r.match)).sort();

  await t.test("reserved keywords", () => {
    assert.deepEqual(reserved, rustKeywords, "a keyword was added to or removed from the lexer: update the grammar");
  });

  await t.test("effects", () => {
    const src = read("crates/veree-check/src/effects.rs");
    const list = /EFFECTS: \[&str; \d+\] = \[([^\]]*)\]/.exec(src)[1];
    const rust = [...list.matchAll(/"([a-z]+)"/g)].map((m) => m[1]).sort();
    assert.deepEqual(words(repo["effect-name"].match).sort(), rust);
  });

  await t.test("proof levels", () => {
    const src = read("crates/veree-ast/src/tast/level.rs");
    const body = /pub fn as_str[\s\S]*?\n    \}\n/.exec(src)[0];
    const rust = [...body.matchAll(/=> "([a-z]+)"/g)].map((m) => m[1]).sort();
    const levelRule = repo.attributes.patterns[0].match;
    assert.deepEqual(words(levelRule.slice(levelRule.indexOf("(sketch"))).sort(), rust);
  });

  await t.test("attributes the parser accepts", () => {
    const src = read("crates/veree-parser/src/lines.rs");
    const rust = /"linear" \| "must_use"/.test(src);
    assert.ok(rust, "attribute names in veree-parser/src/lines.rs changed");
    assert.deepEqual(words(repo.attributes.patterns[1].match).sort(), ["linear", "must_use"]);
  });

  await t.test("built-in type names", () => {
    const src = read("crates/veree-check/src/types.rs");
    const list = /BUILTIN_TYPE_NAMES: &\[&str\] = &\[([^\]]*)\]/.exec(src)[1];
    const rust = [...list.matchAll(/"([A-Za-z]+)"/g)].map((m) => m[1]);
    const known = new Set([...wordsOfScope("support.type.builtin"), ...wordsOfScope("support.function.constructor"), ...wordsOfScope("constant.language.option")]);
    for (const w of rust) assert.ok(known.has(w), `built-in type name ${w} has no colour`);
    for (const w of ["i32", "i64", "f64", "bool"]) assert.ok(known.has(w), w);
  });

  await t.test("built-in functions", () => {
    const src = read("crates/veree-check/src/fns.rs");
    const list = /BUILTIN_FNS: &\[&str\] = &\[([^\]]*)\]/.exec(src)[1];
    const rust = [...list.matchAll(/"([a-z0-9_]+)"/g)].map((m) => m[1]);
    const known = new Set([...wordsOfScope("support.function.builtin"), ...wordsOfScope("support.type.builtin"), ...wordsOfScope("keyword.contract.contextual")]);
    for (const w of rust) assert.ok(known.has(w), `built-in function ${w} has no colour`);
  });

  await t.test("contextual words of the specification", () => {
    const spec = read("docs/SPEC.md");
    const line = /Contextual keywords[^\n]*: `([^`]*)`/.exec(spec)[1];
    const known = new Set([
      ...wordsOfScope("keyword.contract.contextual"), ...wordsOfScope("keyword.other.contextual"),
      ...repo["line-words"].match.match(/\(([a-z|]+)\)/)[1].split("|"),
    ]);
    for (const w of line.split(/\s+/)) assert.ok(known.has(w), `contextual word ${w} (SPEC.md) has no colour`);
  });

  await t.test("words the parser reads by their text", () => {
    // Every quoted lower-case word in the parser is either coloured or listed
    // here with the reason it is not. A new parser word fails this test.
    const ignored = new Map([
      ["name", "an ordinary name in a doc example"], ["x", "an ordinary name in a test helper"],
      ["while", "only named in an error hint"], ["loop", "only named in an error hint"], ["do", "only named in an error hint"],
    ]);
    const known = new Set([
      ...wordsOfScope("keyword"), ...wordsOfScope("constant.language"), ...wordsOfScope("storage"),
      ...wordsOfScope("support.type"), ...wordsOfScope("entity.other.attribute-name"),
      ...repo["line-words"].match.match(/\(([a-z|]+)\)/)[1].split("|"),
      ...words(repo["view-lines"].match), ...words(repo["view-arguments"].patterns[1].match),
      "on", "click", "level", ...words(repo.attributes.patterns[1].match),
      ...(JSON.stringify(repo.constants).includes("\\\\bself\\\\b") ? ["self"] : []),
    ]);
    const used = new Set();
    for (const f of fs.readdirSync(path.join(require("./helpers").ROOT, "crates/veree-parser/src"))) {
      if (!f.endsWith(".rs") || f === "tests.rs") continue;
      for (const m of read("crates/veree-parser/src", f).matchAll(/"([a-z_]+)"/g)) used.add(m[1]);
    }
    const missing = [...used].filter((w) => !known.has(w) && !ignored.has(w));
    assert.deepEqual(missing, [], "words in veree-parser with no colour (add them to the grammar or to `ignored`)");
  });
});
