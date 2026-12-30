//! State types. `type Conn[S: Closed or Open]:` declares a struct whose
//! parameter `S` is one of the states `Closed` and `Open`. `Conn[Open]`
//! and `Conn[Closed]` are then different types with the same fields, so
//! a function that takes `Conn[Open]` cannot get a closed one. Values of
//! a state type move like arrays do: after `close(c)`, `c` is gone.
//!
//! States are type arguments (`Ty::State`), so the generic machinery makes
//! one copy of the struct per state, and a function generic over `S`
//! works in every state.

use crate::Checker;
use veree_ast::tast::*;
use veree_ast::{Name, TypeExprId, TypeExprKind};
use veree_diagnostics::{Span, codes};

impl Checker<'_> {
    /// Record the states of a generic struct's parameters, if it has any.
    pub(crate) fn declare_states(&mut self, key: &str, states: &[Vec<Name>]) {
        if states.iter().all(|s| s.is_empty()) {
            return;
        }
        let mut lists = Vec::new();
        for s in states {
            let mut names: Vec<String> = Vec::new();
            for n in s {
                if names.contains(&n.text) {
                    let msg = format!("the state `{}` is listed twice", n.text);
                    self.error(codes::DUPLICATE, n.span, msg);
                } else {
                    names.push(n.text.clone());
                }
            }
            lists.push(names);
        }
        self.state_params.insert(key.to_string(), lists);
    }

    /// `Conn[Open]` where `Conn` has state parameters: the type, or `None`
    /// if `name` is not a state type.
    pub(crate) fn resolve_stateful(
        &mut self,
        name: &Name,
        args: &[TypeExprId],
        span: Span,
    ) -> Option<Ty> {
        if self.type_env.iter().any(|(n, _)| *n == name.text) {
            return None;
        }
        // The key without reporting anything: the usual path reports an
        // unknown module or a private type.
        let key = match name.text.split_once('.') {
            Some((alias, rest)) => self.key_in(self.module_alias(alias)?, rest),
            None => self.key(&name.text),
        };
        let lists = self.state_params.get(&key)?.clone();
        if name.text.contains('.') {
            self.resolve_key(&name.text, name.span)?;
        }
        if args.len() != lists.len() {
            let params = &self.generic_types[&key].2;
            let msg = format!(
                "`{}` takes {} type argument(s), found {}",
                name.text,
                lists.len(),
                args.len()
            );
            let hint = format!("write `{}[{}]`", name.text, params.join(", "));
            self.error_hint(codes::UNKNOWN_TYPE, span, msg, hint);
            return Some(Ty::Error);
        }
        let mut tys = Vec::new();
        for (a, states) in args.iter().zip(&lists) {
            tys.push(if states.is_empty() {
                self.resolve(*a)
            } else {
                self.state_arg(*a, &name.text, states)
            });
        }
        if tys.contains(&Ty::Error) {
            return Some(Ty::Error);
        }
        Some(self.instance_ty(&key, tys))
    }

    /// A type argument that must be a state, or a type parameter standing
    /// for one.
    fn state_arg(&mut self, a: TypeExprId, ty_name: &str, states: &[String]) -> Ty {
        let texpr = self.ast.ty(a);
        let span = texpr.span;
        if let TypeExprKind::Named { name, args } = &texpr.kind
            && args.is_empty()
        {
            if let Some((_, t)) = self.type_env.iter().rev().find(|(n, _)| *n == name.text) {
                match t {
                    Ty::Param(_) => return t.clone(),
                    Ty::State(s) if states.contains(s) => return t.clone(),
                    _ => {}
                }
            } else if states.contains(&name.text) {
                return Ty::State(name.text.clone());
            }
        }
        let msg = format!("`{}` is not a state of `{ty_name}`", self.text(span));
        let hint = format!("the states of `{ty_name}` are {}", states.join(", "));
        self.error_hint(codes::UNKNOWN_TYPE, span, msg, hint);
        Ty::Error
    }

    /// After a state type's copy is made: its values move, and no field
    /// may have a state as its type.
    pub(crate) fn finish_state_copy(&mut self, name: &str, id: TypeId, report: bool) {
        let Some(lists) = self.state_params.get(name) else {
            return;
        };
        self.prog.moves.insert(id);
        if !report {
            return;
        }
        let state_names: Vec<String> = self.generic_types[name]
            .2
            .iter()
            .zip(lists)
            .filter(|(_, s)| !s.is_empty())
            .map(|(p, _)| p.clone())
            .collect();
        let TypeDef::Struct { fields, .. } = self.prog.type_def(id) else {
            return;
        };
        let bad: Vec<String> = fields
            .iter()
            .filter(|f| mentions(&f.ty, &state_names))
            .map(|f| f.name.clone())
            .collect();
        for field in bad {
            let span = self.generic_type_span(name);
            let msg = format!("the field `{field}` has a state as its type");
            let hint =
                "a state names what a value can do, and holds no data; give the field a data type";
            self.error_hint(codes::UNKNOWN_TYPE, span, msg, hint);
        }
    }
}

fn mentions(ty: &Ty, params: &[String]) -> bool {
    match ty {
        Ty::Param(p) => params.contains(p),
        Ty::State(_) => true,
        Ty::Array(t) | Ty::Option(t) | Ty::Shared(t) => mentions(t, params),
        Ty::Result(t, e) => mentions(t, params) || mentions(e, params),
        Ty::Fn(ps, r) => ps.iter().any(|p| mentions(p, params)) || mentions(r, params),
        _ => false,
    }
}
