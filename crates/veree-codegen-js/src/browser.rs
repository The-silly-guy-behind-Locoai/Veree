//! The program's functions for a web page, with a host for the browser.

use crate::{HOST, RUNTIME, constants, functions};
use std::collections::BTreeSet;
use veree_ast::tast::*;
use veree_diagnostics::Sources;

/// The program's functions for a web page, views' functions included,
/// with a host for the browser in place of Node's: printing goes to the
/// console, there is no input, and a trap throws a `VereeTrap`. A function
/// is called as `v_<fn_name>(site, ...args)`.
pub fn library(prog: &TProgram, file: &Sources) -> String {
    let mut lits = Vec::new();
    let skip: Vec<usize> = prog
        .not_compiled()
        .into_iter()
        .filter(|i| !prog.view_fns.contains(&FnId(*i as u32)))
        .collect();
    let fns = functions(prog, file, &BTreeSet::new(), &skip, &[], &mut lits);
    let mut out = browser_prelude();
    out.push_str(&constants(&lits));
    out.push_str("\n// ---- Functions\n\n");
    out.push_str(&fns);
    out
}

/// What a library for the browser starts with: the browser's host, the
/// parts of Node's host a browser can run, and the runtime.
pub fn browser_prelude() -> String {
    let section = |from: &str, to: &str| {
        let start = HOST.find(from).expect("host section");
        let end = HOST.find(to).expect("host section");
        &HOST[start..end]
    };
    let mut out = String::from(BROWSER_HOST);
    out.push_str(section("// ---- Floats", "// ---- Input"));
    out.push_str(section("// ---- Text from outside", "// ---- Start"));
    out.push_str(RUNTIME);
    out
}

/// The parts of the host that differ in a browser.
const BROWSER_HOST: &str = "\
const enc = new TextEncoder();
const dec = new TextDecoder();

class VereeTrap extends Error {}

function printBytes(b) { console.log(dec.decode(b)); }
function readLineBytes() { return null; }
const asText = (x) => (typeof x === 'string' ? x : dec.decode(x));
function trap(loc, msg) {
  throw new VereeTrap(`runtime error at ${asText(loc)}: ${asText(msg)}`);
}
function outOfMemory() { throw new VereeTrap('runtime error: out of memory'); }

";
