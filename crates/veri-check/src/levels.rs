//! Proof levels. `@level sketch|checked|proved` on a file's first line
//! sets how much is proved there; `checked` is the default.
//!
//! - `sketch` relaxes the `_` rule for your own sum types, and the format
//!   rule (in the CLI);
//! - `proved` functions must finish (no `diverge` effect), and `veri
//!   build` proves every runtime check in them and leaves those checks
//!   out (in the CLI).
//!
//! A module calls only modules at its own level or higher, so proved code
//! never rests on code that is merely checked. A call from lower code into
//! higher code keeps its `requires` check at runtime.

use crate::Checker;
use veri_ast::tast::*;
use veri_ast::walk::children;
use veri_diagnostics::{Span, codes};

impl Checker<'_> {
    /// The level of the current module.
    pub(crate) fn level(&self) -> Level {
        self.levels[self.module]
    }

    /// Read each module's `@level` line.
    pub(crate) fn read_levels(&mut self) {
        for (m, module) in self.modules.iter().enumerate() {
            let Some(word) = module.ast.level() else {
                continue;
            };
            match Level::parse(&word.text) {
                Some(level) => self.levels[m] = level,
                None if word.text == "certified" => self.diags.push(
                    veri_diagnostics::Diagnostic::new(
                        codes::PROOF_LEVEL,
                        word.span,
                        "level `certified` needs proofs re-checked by an independent kernel, which Veri does not have yet",
                    )
                    .with_hint("use `@level proved`"),
                ),
                None => self.diags.push(
                    veri_diagnostics::Diagnostic::new(
                        codes::PROOF_LEVEL,
                        word.span,
                        format!("unknown proof level `{}`", word.text),
                    )
                    .with_hint("the levels are `sketch`, `checked` and `proved`"),
                ),
            }
        }
    }

    /// Proved functions finish, and calls go to the same level or higher.
    pub(crate) fn check_levels(&mut self) {
        let mut errors: Vec<(Span, String, String)> = Vec::new();
        for (i, f) in self.prog.fns.iter().enumerate() {
            if self.prog.is_test(FnId(i as u32)) {
                continue;
            }
            // Reported where the loop is, not at each caller.
            let diverges = |g: &TFn| g.effects.iter().any(|e| e == "diverge");
            if f.level == Level::Proved
                && diverges(f)
                && !calls_diverging_proved(&self.prog, f.body)
            {
                errors.push((
                    f.span,
                    format!("`{}` is at level `proved`, so it must finish, but it may run forever", f.name),
                    "give each `for:` and `for cond:` loop a `decreases`, or lower the module to `@level checked`".into(),
                ));
            }
            let mut calls = Vec::new();
            let roots = f.requires.iter().chain(&f.ensures).map(|c| c.cond);
            for root in roots.chain([f.body]) {
                lower_calls(&self.prog, root, f.level, &mut calls);
            }
            for (span, callee) in calls {
                let g = self.prog.func(callee);
                errors.push((
                    span,
                    format!(
                        "`{}` is at level `{}`, so it cannot call `{}`, which is only `{}`",
                        f.name,
                        f.level.as_str(),
                        g.name,
                        g.level.as_str()
                    ),
                    format!(
                        "code calls only code at its own level or higher; raise `{}`'s module to `@level {}`",
                        g.name,
                        f.level.as_str()
                    ),
                ));
            }
        }
        for (span, msg, hint) in errors {
            let d =
                veri_diagnostics::Diagnostic::new(codes::PROOF_LEVEL, span, msg).with_hint(hint);
            if !self
                .diags
                .iter()
                .any(|o| o.span == d.span && o.message == d.message)
            {
                self.diags.push(d);
            }
        }
    }
}

/// Calls in `id` to functions below `level`.
fn lower_calls(prog: &TProgram, id: TExprId, level: Level, out: &mut Vec<(Span, FnId)>) {
    let e = prog.expr(id);
    if let TExprKind::Call(g, _) = &e.kind
        && prog.func(*g).level < level
    {
        out.push((e.span, *g));
    }
    for c in children(prog, id) {
        lower_calls(prog, c, level, out);
    }
}

/// Whether `id` calls a function at level `proved` that may run forever
/// (the error is reported there).
fn calls_diverging_proved(prog: &TProgram, id: TExprId) -> bool {
    if let TExprKind::Call(g, _) = &prog.expr(id).kind {
        let g = prog.func(*g);
        if g.level == Level::Proved && g.effects.iter().any(|e| e == "diverge") {
            return true;
        }
    }
    children(prog, id)
        .into_iter()
        .any(|c| calls_diverging_proved(prog, c))
}
