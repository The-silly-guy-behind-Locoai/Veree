//! `veree trust file.vr [--json]`: what the program's correctness rests on
//! without proof. Each `unsafe:` block, in the file or a module it uses,
//! with the `trusted ensures` lines the prover assumes for it; and the
//! tools every program trusts.

use crate::{Outcome, frontend};
use veree_ast::tast::{Level, TExprId, TExprKind, TProgram};
use veree_diagnostics::{SourceFile, Sources};

/// Trusted by every program: the tools between the source and the run.
const KERNEL: &str =
    "the Veree compiler, the Z3 solver, and each target's C compiler or JavaScript engine";

/// One `unsafe:` block.
#[derive(serde::Serialize)]
struct Block {
    /// `file:line:column`.
    at: String,
    function: String,
    /// The function is at `@level proved`, so its proof assumes the block.
    proved_level: bool,
    trusted: Vec<String>,
}

pub fn trust(file: &SourceFile, json: bool) -> Outcome {
    let (prog, sources) = match frontend(file) {
        Ok(p) => p,
        Err((sources, diags)) => return Outcome::errors(&diags, &sources, json),
    };
    let blocks = blocks(&prog, &sources);
    if json {
        let value = serde_json::json!({ "unsafe": blocks, "kernel": KERNEL });
        return Outcome::ok(format!("{value:#}\n"));
    }
    let mut out = format!("Trust report for {}\n\n", file.name);
    if blocks.is_empty() {
        out.push_str("Trusted without proof: nothing; every contract is checked or proved.\n");
    } else {
        let n = blocks.len();
        let s = if n == 1 { "" } else { "s" };
        out.push_str(&format!("Trusted without proof: {n} `unsafe` block{s}\n"));
        for b in &blocks {
            let level = if b.proved_level {
                " (level proved)"
            } else {
                ""
            };
            out.push_str(&format!("  {} in `{}`{level}\n", b.at, b.function));
            for t in &b.trusted {
                out.push_str(&format!("    trusted ensures {t}\n"));
            }
        }
    }
    out.push_str(&format!("\nAlways trusted: {KERNEL}.\n"));
    Outcome::ok(out)
}

/// Every `unsafe:` block of the program, in source order, each once
/// (copies of a generic function share their blocks).
fn blocks(prog: &TProgram, sources: &Sources) -> Vec<Block> {
    let mut found: Vec<(u32, Block)> = Vec::new();
    for f in &prog.fns {
        let mut ids = Vec::new();
        collect(prog, f.body, &mut ids);
        for id in ids {
            let e = prog.expr(id);
            let TExprKind::Unsafe { trusted, .. } = &e.kind else {
                continue;
            };
            let start = e.span.start;
            if found.iter().any(|(at, _)| *at == start) {
                continue;
            }
            let block = Block {
                at: sources.location(start),
                function: f.name.clone(),
                proved_level: f.level >= Level::Proved,
                trusted: trusted.iter().map(|c| c.text.clone()).collect(),
            };
            found.push((start, block));
        }
    }
    found.sort_by_key(|(at, _)| *at);
    found.into_iter().map(|(_, b)| b).collect()
}

fn collect(prog: &TProgram, id: TExprId, out: &mut Vec<TExprId>) {
    if matches!(prog.expr(id).kind, TExprKind::Unsafe { .. }) {
        out.push(id);
    }
    for c in veree_ast::walk::children(prog, id) {
        collect(prog, c, out);
    }
}
