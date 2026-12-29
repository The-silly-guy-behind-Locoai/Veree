"use strict";
const fs = require("node:fs");
const path = require("node:path");

const ROOT = path.resolve(__dirname, "../../..");

function veriBinary() {
  const candidates = [
    process.env.VERI_BIN,
    process.env.CARGO_TARGET_DIR && path.join(process.env.CARGO_TARGET_DIR, "debug", "veri"),
    path.join(ROOT, "target", "debug", "veri"),
    path.join(ROOT, "..", "vscode_t", "debug", "veri"),
  ].filter(Boolean);
  return candidates.find((p) => fs.existsSync(p)) || null;
}

const read = (...p) => fs.readFileSync(path.join(ROOT, ...p), "utf8");
const exists = (...p) => fs.existsSync(path.join(ROOT, ...p));
const sourcesPresent = exists("crates", "veri-lexer", "src", "token.rs");

function z3Present() {
  return (process.env.PATH || "").split(path.delimiter).some((d) => d && fs.existsSync(path.join(d, "z3")));
}

/** The lexer's keywords, read from its source. */
function reservedKeywords() {
  const body = /keywords! \{([\s\S]*?)\n\}/.exec(read("crates", "veri-lexer", "src", "token.rs"))[1];
  return [...body.matchAll(/= "([a-z]+)"/g)].map((m) => m[1]);
}

module.exports = { reservedKeywords, ROOT, veriBinary, read, exists, sourcesPresent, z3Present };
