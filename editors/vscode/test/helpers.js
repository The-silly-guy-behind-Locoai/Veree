"use strict";
const fs = require("node:fs");
const path = require("node:path");

const ROOT = path.resolve(__dirname, "../../..");

function vereeBinary() {
  const candidates = [
    process.env.VEREE_BIN,
    process.env.CARGO_TARGET_DIR && path.join(process.env.CARGO_TARGET_DIR, "debug", "veree"),
    path.join(ROOT, "target", "debug", "veree"),
    path.join(ROOT, "..", "vscode_t", "debug", "veree"),
  ].filter(Boolean);
  return candidates.find((p) => fs.existsSync(p)) || null;
}

const read = (...p) => fs.readFileSync(path.join(ROOT, ...p), "utf8");
const exists = (...p) => fs.existsSync(path.join(ROOT, ...p));
const sourcesPresent = exists("crates", "veree-lexer", "src", "token.rs");

function z3Present() {
  return (process.env.PATH || "").split(path.delimiter).some((d) => d && fs.existsSync(path.join(d, "z3")));
}

/** The lexer's keywords, read from its source. */
function reservedKeywords() {
  const body = /keywords! \{([\s\S]*?)\n\}/.exec(read("crates", "veree-lexer", "src", "token.rs"))[1];
  return [...body.matchAll(/= "([a-z]+)"/g)].map((m) => m[1]);
}

module.exports = { reservedKeywords, ROOT, vereeBinary, read, exists, sourcesPresent, z3Present };
