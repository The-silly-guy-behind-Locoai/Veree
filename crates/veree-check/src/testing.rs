//! `examples:` and `test "name":` blocks. Each example line becomes a
//! function from nothing to `bool`, and each test a function from nothing
//! to `()`, listed in `TProgram.examples` and `TProgram.tests`. They are
//! checked like any code, in a scope of their own (an example cannot see
//! the parameters of the function it is written in), run by `veree test`,
//! and never compiled or proved.

use crate::{Checker, FnCtx, Mode};
use veree_ast::tast::*;
use veree_ast::{BlockId, FnDecl, ItemKind, Member, Name, StmtKind};
use veree_diagnostics::Span;

impl Checker<'_> {
    pub(crate) fn check_tests(&mut self) {
        for m in 0..self.modules.len() {
            self.enter(m);
            let ast = self.ast;
            for item in &ast.items {
                match &item.kind {
                    ItemKind::Fn(decl) => self.examples(decl, decl.name.text.clone()),
                    ItemKind::Impl { target, fns, .. }
                        if !self.bad_impls.contains(&target.span) =>
                    {
                        for f in fns {
                            if let Member::Item { item: decl, .. } = f {
                                self.examples(decl, format!("{}.{}", target.text, decl.name.text));
                            }
                        }
                    }
                    ItemKind::Test {
                        name,
                        name_span,
                        body,
                    } => self.test(name, *name_span, *body, &item.attrs),
                    _ => {}
                }
            }
        }
        self.enter(0);
    }

    /// The lines of `decl`'s `examples:`, if it has one.
    fn examples(&mut self, decl: &FnDecl, function: String) {
        let ast = self.ast;
        let Some(block) = ast
            .block(decl.body)
            .stmts
            .iter()
            .find_map(|s| match &s.kind {
                StmtKind::Examples(b) => Some(*b),
                _ => None,
            })
        else {
            return;
        };
        for stmt in &ast.block(block).stmts {
            let StmtKind::Expr(e) = &stmt.kind else {
                continue;
            };
            self.probe_function(&function, None);
            let func = self.nullary(&format!("{function} example"), stmt.span, Ty::Bool, |c| {
                let v = c.expr_mode(*e, Mode::Value(Some(Ty::Bool)), true);
                c.require(v, &Ty::Bool, "an example");
                v
            });
            let text = self.text(stmt.span);
            self.prog.examples.push(TExample {
                function: function.clone(),
                func,
                text,
            });
        }
    }

    fn test(&mut self, name: &str, span: Span, body: BlockId, attrs: &[Name]) {
        self.probe_function(&format!("test {name:?}"), Some(body));
        let func = self.nullary(&format!("test {name:?}"), span, Ty::Unit, |c| {
            let block = c.ast.block(body);
            c.stmts(&block.stmts, Mode::Discard, true, block.span)
        });
        let skip = attrs.iter().find_map(|a| argument(&a.text, "skip"));
        let mut tags: Vec<String> = attrs
            .iter()
            .filter_map(|a| argument(&a.text, "tag"))
            .collect();
        tags.sort();
        self.prog.tests.push(TTest {
            name: name.to_string(),
            func,
            skip,
            tags,
        });
    }

    /// A function with no parameters whose body `body` checks.
    fn nullary(
        &mut self,
        name: &str,
        span: Span,
        ret: Ty,
        body: impl FnOnce(&mut Self) -> TExprId,
    ) -> FnId {
        self.f = FnCtx {
            ret: Some(ret.clone()),
            ..FnCtx::default()
        };
        self.push_scope();
        let v = body(self);
        self.pop_scope();
        let result = self.hidden_local("result", ret.clone());
        let f = std::mem::take(&mut self.f);
        let id = FnId(self.prog.fns.len() as u32);
        self.prog.fns.push(TFn {
            name: name.to_string(),
            params: vec![],
            ret,
            locals: f.locals,
            requires: vec![],
            ensures: vec![],
            olds: vec![],
            result,
            body: v,
            span,
            effects: vec![],
            modes: vec![],
            no_alloc: None,
            stack: None,
            decreases: None,
            level: self.level(),
        });
        id
    }
}

/// The text of attribute `word("...")`, as the parser wrote it.
fn argument(attr: &str, word: &str) -> Option<String> {
    let quoted = attr.strip_prefix(word)?.strip_prefix("(\"")?;
    let mut chars = quoted.strip_suffix("\")")?.chars();
    let mut text = String::new();
    while let Some(c) = chars.next() {
        text.push(match c {
            '\\' => match chars.next()? {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                other => other,
            },
            other => other,
        });
    }
    Some(text)
}
