//! Function bodies and their contracts: `requires`, `ensures` and the
//! `old` values an `ensures` refers to.

use crate::fns::Checked;
use crate::{Checker, FnCtx, Mode};
use veree_ast::tast::*;
use veree_ast::{ContractKind, FnDecl, StmtKind};
use veree_diagnostics::codes;

impl Checker<'_> {
    /// Check the body of `decl`, function `id` (`None` for a generic
    /// template, whose result is dropped).
    pub(crate) fn check_body(&mut self, decl: &FnDecl, tfn: &TFn, id: Option<FnId>) -> Checked {
        self.probe_function(&tfn.name, Some(decl.body));
        self.f = FnCtx {
            ret: Some(tfn.ret.clone()),
            ..FnCtx::default()
        };
        self.push_scope();
        let mut params = Vec::new();
        for ((p, local), mode) in decl.params.iter().zip(&tfn.locals).zip(&tfn.modes) {
            let local = self.declare(
                &p.name.text,
                local.ty.clone(),
                *mode == ParamMode::Mut,
                p.name.span,
            );
            if *mode != ParamMode::Owned {
                self.f.lent.push(local);
            }
            params.push((local, *mode));
        }
        let result = self.hidden_local("result", tfn.ret.clone());
        self.f.result = Some(result);

        let block = self.ast.block(decl.body);
        if let Some(id) = id.filter(|id| self.prog.externs.contains_key(id)) {
            let (requires, ensures) = self.extern_contracts(&block.stmts);
            let body = self.add(TExprKind::Extern(id), tfn.ret.clone(), tfn.span);
            self.pop_scope();
            let f = std::mem::take(&mut self.f);
            return Checked {
                locals: f.locals,
                requires,
                ensures,
                olds: f.olds,
                result,
                body,
                no_alloc: None,
                stack: None,
                decreases: None,
            };
        }
        let mut requires = Vec::new();
        let mut ensures = Vec::new();
        let mut no_alloc = None;
        let mut stack = None;
        let mut decreases = None;
        let mut body_start = 0;
        for (i, stmt) in block.stmts.iter().enumerate() {
            match &stmt.kind {
                StmtKind::Comment(_) | StmtKind::Examples(_) => {}
                StmtKind::Contract(ContractKind::Requires, e) => {
                    self.f.no_steps = true;
                    requires.push(self.contract(*e, stmt.span, false));
                    self.f.no_steps = false;
                }
                StmtKind::Contract(ContractKind::Alloc, e) => {
                    no_alloc = self.alloc_contract(*e, stmt.span, no_alloc);
                }
                StmtKind::Contract(ContractKind::Stack, e) => {
                    stack = self.stack_contract(*e, stmt.span, stack);
                }
                StmtKind::Contract(ContractKind::Ensures, e) => {
                    ensures.push(self.contract(*e, stmt.span, true));
                }
                StmtKind::Contract(ContractKind::Decreases, e) => {
                    self.one_measure(decreases.is_some(), "a function", stmt.span);
                    decreases = Some((*e, self.fn_measure(*e, stmt.span, &params)));
                }
                _ => {
                    body_start = i;
                    break;
                }
            }
            body_start = i + 1;
        }
        self.probe_contracts(&block.stmts[..body_start]);
        let mode = if tfn.ret == Ty::Unit {
            Mode::Discard
        } else {
            Mode::Value(Some(tfn.ret.clone()))
        };
        let mut body = self.stmts(&block.stmts[body_start..], mode, true, block.span);
        if tfn.ret != Ty::Unit {
            body = self.coerce(body, &tfn.ret, "the function's result");
        }
        if let (Some(id), Some((e, measure)), true) = (id, &decreases, self.diags.is_empty()) {
            self.lower_recursion(id, body, *e, measure, &tfn.name, &params);
        }
        self.pop_scope();
        let f = std::mem::take(&mut self.f);
        Checked {
            locals: f.locals,
            requires,
            ensures,
            olds: f.olds,
            result,
            body,
            no_alloc,
            stack,
            decreases: decreases.map(|(_, m)| m),
        }
    }

    /// Check a contract condition: a `bool` expression, where quantifiers
    /// are allowed, and `result` and `old` too if `ensures` is true. In a
    /// copy of a generic function for a type `==` does not compare (floats,
    /// cells, function values), a line that compares its values says
    /// nothing: `filled(0.0, n)` works, its elements not promised.
    pub(crate) fn contract(
        &mut self,
        e: veree_ast::ExprId,
        span: veree_diagnostics::Span,
        ensures: bool,
    ) -> TContract {
        let saved = (self.f.in_contract, self.f.in_ensures);
        self.f.in_contract = true;
        self.f.in_ensures = ensures;
        let before = self.diags.len();
        let mut cond = self.expr_mode(e, Mode::Value(Some(Ty::Bool)), false);
        self.require(cond, &Ty::Bool, "a condition");
        let incomparable = [
            codes::FLOAT_EQUALITY,
            codes::NOT_SHAREABLE,
            codes::BAD_FN_VALUE,
        ];
        let found = &self.diags[before..];
        if self.in_instance
            && !found.is_empty()
            && found.iter().all(|d| incomparable.contains(&d.code))
        {
            self.diags.truncate(before);
            cond = self.add(TExprKind::Bool(true), Ty::Bool, span);
        }
        (self.f.in_contract, self.f.in_ensures) = saved;
        TContract {
            cond,
            text: self.text(self.ast.expr(e).span),
            span,
            trusted: false,
            recursion: None,
        }
    }
}
