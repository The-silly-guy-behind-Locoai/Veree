//! `unsafe:` blocks. The block's leading `trusted ensures` lines say what
//! it promises about its value, `result`. Backends run the block and
//! then check those lines, like assertions; the prover does not look
//! into the block, and assumes them instead. `veree trust` lists every
//! block. Nothing may leave the block early, since its lines are checked
//! at its end.

use crate::{Checker, Mode};
use veree_ast::tast::*;
use veree_ast::{BlockId, ContractKind, StmtKind};
use veree_diagnostics::{Span, codes};

impl Checker<'_> {
    pub(crate) fn unsafe_expr(&mut self, body: BlockId, mode: Mode, span: Span) -> TExprId {
        let block = self.ast.block(body);
        let mut lines = Vec::new();
        let mut start = 0;
        for (i, s) in block.stmts.iter().enumerate() {
            match &s.kind {
                StmtKind::Comment(_) => {}
                StmtKind::Contract(ContractKind::Trusted, e) => lines.push((*e, s.span)),
                _ => {
                    start = i;
                    break;
                }
            }
            start = i + 1;
        }
        // An enclosing loop is out of reach: `break` cannot leave the block.
        let loops = std::mem::take(&mut self.f.loops);
        self.f.unsafe_depth += 1;
        let inner = self.stmts(&block.stmts[start..], mode, false, block.span);
        self.f.unsafe_depth -= 1;
        self.f.loops = loops;
        let ty = self.ty_of(inner).clone();
        let result = self.hidden_local("result", ty.clone());
        let saved = self.f.result.replace(result);
        let trusted: Vec<TContract> = lines
            .iter()
            .map(|(e, line)| {
                let mut c = self.contract(*e, *line, true);
                c.trusted = true;
                c
            })
            .collect();
        self.f.result = saved;
        let asserts: Vec<TExprId> = trusted
            .iter()
            .map(|c| self.add(TExprKind::Assert(c.clone()), Ty::Unit, c.span))
            .collect();
        let items = if matches!(ty, Ty::Unit | Ty::Never) {
            let mut items = vec![inner];
            items.extend(asserts);
            items
        } else {
            let mut items = vec![self.add(TExprKind::Let(result, inner), Ty::Unit, span)];
            items.extend(asserts);
            items.push(self.add(TExprKind::Local(result), ty.clone(), span));
            items
        };
        let lowered = self.add(TExprKind::Block(items), ty.clone(), span);
        let kind = TExprKind::Unsafe {
            lowered,
            body: inner,
            result,
            trusted,
        };
        self.add(kind, ty, span)
    }

    /// `return` inside an `unsafe:` block would skip its trusted lines.
    pub(crate) fn check_return_in_unsafe(&mut self, span: Span) {
        if self.f.unsafe_depth > 0 {
            self.error_hint(
                codes::BAD_UNSAFE,
                span,
                "`return` cannot leave an `unsafe:` block",
                "its `trusted ensures` lines are checked where it ends; let the block end with its value",
            );
        }
    }
}
