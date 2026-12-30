//! Trait laws: `law assoc(a: Self, b: Self, c: Self): ...`.
//!
//! A law is checked once with `Self` open, which reports mistakes in the
//! trait itself, and then once for each `impl` of the trait, with `Self`
//! the implementing type. Each concrete copy becomes a function from the
//! law's parameters to `bool`, listed in `TProgram.laws`; `veree prove`
//! proves that it returns `true` for every argument. Laws never run.

use crate::{Checker, FnCtx, Mode};
use veree_ast::tast::*;
use veree_ast::{ItemKind, Member, Name, Param, TraitItem};

impl Checker<'_> {
    pub(crate) fn check_laws(&mut self) {
        let mut traits: Vec<String> = self.traits.keys().cloned().collect();
        traits.sort();
        for key in traits {
            let info = self.traits[&key].clone();
            let ItemKind::Trait { members, .. } =
                &self.modules[info.module].ast.items[info.item].kind
            else {
                continue;
            };
            // Each type that implements the trait, once.
            let mut impls: Vec<(String, Ty)> = self
                .pending_impls
                .iter()
                .filter(|i| self.impls.contains(&(key.clone(), i.owner.clone())))
                .map(|i| (i.owner.clone(), i.self_ty.clone()))
                .collect();
            impls.sort_by(|a, b| a.0.cmp(&b.0));
            impls.dedup_by(|a, b| a.0 == b.0);
            for m in members {
                let Member::Item {
                    item: TraitItem::Law { name, params, body },
                    ..
                } = m
                else {
                    continue;
                };
                let before = self.diags.len();
                self.law(
                    &key,
                    info.module,
                    name,
                    params,
                    *body,
                    Ty::Param("Self".into()),
                );
                if self.diags.len() > before {
                    continue;
                }
                for (owner, ty) in &impls {
                    let Some(f) = self.law(&key, info.module, name, params, *body, ty.clone())
                    else {
                        continue;
                    };
                    let text = self.text(self.modules[info.module].ast.block(*body).span);
                    self.enter(info.module);
                    let text = if text.is_empty() {
                        name.text.clone()
                    } else {
                        text
                    };
                    self.prog.laws.push(TLaw {
                        name: name.text.clone(),
                        trait_name: short(&key),
                        ty_name: short(owner),
                        func: f,
                        text,
                    });
                }
            }
        }
        self.enter(0);
    }

    /// Check one law with `Self` standing for `self_ty`. For a concrete
    /// type, the law becomes a function, returned.
    fn law(
        &mut self,
        key: &str,
        module: usize,
        name: &Name,
        params: &[Param],
        body: veree_ast::BlockId,
        self_ty: Ty,
    ) -> Option<FnId> {
        self.enter(module);
        let open = matches!(self_ty, Ty::Param(_));
        let saved_env =
            std::mem::replace(&mut self.type_env, vec![("Self".into(), self_ty.clone())]);
        let saved_bounds = std::mem::replace(
            &mut self.bounds,
            if open {
                vec![("Self".into(), vec![key.to_string()])]
            } else {
                vec![]
            },
        );
        self.f = FnCtx {
            ret: Some(Ty::Bool),
            in_contract: true,
            ..FnCtx::default()
        };
        self.push_scope();
        let mut types = Vec::new();
        for p in params {
            let ty = p.ty.map_or(Ty::Error, |t| self.resolve(t));
            self.declare(&p.name.text, ty.clone(), false, p.name.span);
            types.push(ty);
        }
        let block = self.ast.block(body);
        let v = self.stmts(&block.stmts, Mode::Value(Some(Ty::Bool)), true, block.span);
        self.require(v, &Ty::Bool, "a law");
        self.pop_scope();
        let result = self.hidden_local("result", Ty::Bool);
        self.type_env = saved_env;
        self.bounds = saved_bounds;
        let f = std::mem::take(&mut self.f);
        if open {
            return None;
        }
        let id = FnId(self.prog.fns.len() as u32);
        self.prog.fns.push(TFn {
            name: format!("{} for {}", short(key), self.name(&self_ty)),
            params: (0..types.len() as u32).map(LocalId).collect(),
            ret: Ty::Bool,
            locals: f.locals,
            requires: vec![],
            ensures: vec![],
            olds: vec![],
            result,
            body: v,
            span: name.span,
            effects: vec![],
            modes: vec![ParamMode::Owned; types.len()],
            no_alloc: None,
            stack: None,
            decreases: None,
            level: self.level(),
        });
        Some(id)
    }
}

/// `Monoid` for `geo.Monoid`.
fn short(key: &str) -> String {
    key.rsplit('.').next().unwrap_or(key).to_string()
}
