//! Function signatures and bodies, including `requires` and `ensures`.

use crate::{Checker, FnCtx, Mode};
use veri_ast::tast::*;
use veri_ast::{ContractKind, FnDecl, ItemKind, StmtKind};
use veri_diagnostics::codes;

/// Function names that are built in and cannot be redefined.
const BUILTIN_FNS: &[&str] = &["print", "old", "i32", "i64", "f64"];

impl Checker<'_> {
    pub(crate) fn declare_fns(&mut self) {
        let ast = self.ast;
        for item in &ast.items {
            let ItemKind::Fn(decl) = &item.kind else {
                continue;
            };
            let name = &decl.name;
            if BUILTIN_FNS.contains(&name.text.as_str()) {
                self.error(
                    codes::DUPLICATE,
                    name.span,
                    format!("`{}` is a built-in function", name.text),
                );
            } else if self.fn_names.contains_key(&name.text) {
                self.duplicate(&name.text, name.span);
            }
            let mut locals = Vec::new();
            for p in &decl.params {
                let ty = self.resolve(p.ty);
                locals.push(Local {
                    name: p.name.text.clone(),
                    ty,
                    mutable: false,
                });
            }
            let ret = decl.ret.map(|t| self.resolve(t)).unwrap_or(Ty::Unit);
            let id = FnId(self.prog.fns.len() as u32);
            self.prog.fns.push(TFn {
                name: name.text.clone(),
                params: (0..locals.len() as u32).map(LocalId).collect(),
                ret,
                locals,
                requires: vec![],
                ensures: vec![],
                olds: vec![],
                result: LocalId(0),
                body: TExprId(0),
                span: item.span,
            });
            self.fn_names.entry(name.text.clone()).or_insert(id);
            if name.text == "main" {
                let f = self.prog.func(id);
                if !f.params.is_empty() || f.ret != Ty::Unit {
                    self.error_hint(
                        codes::BAD_MAIN,
                        name.span,
                        "`main` must take no parameters and return nothing",
                        "write `fn main():`",
                    );
                }
                self.prog.main = Some(id);
            }
        }
    }

    pub(crate) fn check_fns(&mut self) {
        let ast = self.ast;
        let mut index = 0;
        for item in &ast.items {
            if let ItemKind::Fn(decl) = &item.kind {
                self.check_fn(FnId(index), decl);
                index += 1;
            }
        }
    }

    fn check_fn(&mut self, id: FnId, decl: &FnDecl) {
        let tfn = self.prog.func(id).clone();
        self.f = FnCtx {
            ret: Some(tfn.ret.clone()),
            ..FnCtx::default()
        };
        self.push_scope();
        for (p, local) in decl.params.iter().zip(&tfn.locals) {
            self.declare(&p.name.text, local.ty.clone(), false, p.name.span);
        }
        let result = self.hidden_local("result", tfn.ret.clone());
        self.f.result = Some(result);

        let block = self.ast.block(decl.body);
        let mut requires = Vec::new();
        let mut ensures = Vec::new();
        let mut body_start = 0;
        for (i, stmt) in block.stmts.iter().enumerate() {
            match &stmt.kind {
                StmtKind::Comment(_) => {}
                StmtKind::Contract(ContractKind::Requires, e) => {
                    requires.push(self.contract(*e, stmt.span, false));
                }
                StmtKind::Contract(ContractKind::Ensures, e) => {
                    ensures.push(self.contract(*e, stmt.span, true));
                }
                _ => {
                    body_start = i;
                    break;
                }
            }
            body_start = i + 1;
        }
        let mode = if tfn.ret == Ty::Unit {
            Mode::Discard
        } else {
            Mode::Value(Some(tfn.ret.clone()))
        };
        let body = self.stmts(&block.stmts[body_start..], mode, true, block.span);
        if tfn.ret != Ty::Unit {
            self.require(body, &tfn.ret, "the function's result");
        }
        self.pop_scope();
        let f = std::mem::take(&mut self.f);
        let out = &mut self.prog.fns[id.0 as usize];
        out.locals = f.locals;
        out.requires = requires;
        out.ensures = ensures;
        out.olds = f.olds;
        out.result = result;
        out.body = body;
    }

    /// Check a contract condition: a `bool` expression, where quantifiers
    /// are allowed, and `result` and `old` too if `ensures` is true.
    pub(crate) fn contract(
        &mut self,
        e: veri_ast::ExprId,
        span: veri_diagnostics::Span,
        ensures: bool,
    ) -> TContract {
        let saved = (self.f.in_contract, self.f.in_ensures);
        self.f.in_contract = true;
        self.f.in_ensures = ensures;
        let cond = self.expr_mode(e, Mode::Value(Some(Ty::Bool)), false);
        self.require(cond, &Ty::Bool, "a condition");
        (self.f.in_contract, self.f.in_ensures) = saved;
        TContract {
            cond,
            text: self.text(self.ast.expr(e).span),
            span,
        }
    }
}
