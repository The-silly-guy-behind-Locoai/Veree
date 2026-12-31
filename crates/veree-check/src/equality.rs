//! `==` on maps and sets. A key taken out of one leaves a gap (std/
//! collections.vr), which `==` must not see, so it is not the field by
//! field comparison that backends know. Where a program compares or hashes
//! a value that is or holds a map or set, the checker asks for the copy of
//! `same` and `digest` of that type; once the program is checked, `==` on
//! such a value becomes a call of a function `equal T`, written here as
//! typed code, as `hash T` is (hashing.rs).

use crate::Checker;
use crate::hashing::{Made, local_of};
use std::collections::HashMap;
use veree_ast::tast::*;
use veree_diagnostics::{Span, codes};

/// The types of the library that compare in their own way.
const OWN: [&str; 2] = ["std.collections.Map", "std.collections.Set"];

/// Their methods `same` and `digest`, by type.
pub(crate) type Gapped = HashMap<TypeId, [FnId; 2]>;

impl Checker<'_> {
    /// Values of `ty` are compared or hashed: ask for what that calls.
    pub(crate) fn compared(&mut self, ty: &Ty, span: Span) {
        let mut found = Vec::new();
        self.gapped_in(ty, &mut Vec::new(), &mut found);
        for id in found {
            if self.gapped.contains_key(&id) {
                continue;
            }
            let (name, args) = self.instance_of[&id].clone();
            if args.iter().any(|a| self.has_param(a)) {
                continue;
            }
            let method = |m: &str| self.methods[&(name.clone(), m.to_string())];
            let srcs = [method("same"), method("digest")];
            let fns = srcs.map(|s| self.instantiate_fn(s, args.clone(), span));
            if let [Some(same), Some(digest)] = fns {
                self.gapped.insert(id, [same, digest]);
            }
        }
    }

    /// The maps and sets `ty` is or holds.
    fn gapped_in(&self, ty: &Ty, seen: &mut Vec<TypeId>, out: &mut Vec<TypeId>) {
        match ty {
            Ty::Array(t) | Ty::Option(t) | Ty::Untrusted(t) => self.gapped_in(t, seen, out),
            Ty::Result(t, e) => {
                self.gapped_in(t, seen, out);
                self.gapped_in(e, seen, out);
            }
            Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => {
                if seen.contains(id) {
                    return;
                }
                seen.push(*id);
                let own = self.instance_of.get(id);
                if own.is_some_and(|(name, _)| OWN.contains(&name.as_str())) {
                    out.push(*id);
                }
                for t in parts(&self.prog, *id) {
                    self.gapped_in(&t, seen, out);
                }
            }
            _ => {}
        }
    }

    /// `a == b == c` on maps: each operand would be read twice.
    pub(crate) fn no_gapped_chain(&mut self, ty: &Ty, span: Span) {
        let mut found = Vec::new();
        self.gapped_in(ty, &mut Vec::new(), &mut found);
        if !found.is_empty() {
            let msg = format!("a chain cannot compare {}", self.name(ty));
            let hint = "compare two at a time: `a == b and b == c`";
            self.error_hint(codes::BAD_OPERAND, span, msg, hint);
        }
    }
}

/// The types of the parts of type `id`.
fn parts(prog: &TProgram, id: TypeId) -> Vec<Ty> {
    match prog.type_def(id) {
        TypeDef::Struct { fields, .. } => fields.iter().map(|f| f.ty.clone()).collect(),
        TypeDef::Sum { variants, .. } => variants
            .iter()
            .flat_map(|v| v.fields.iter().map(|f| f.ty.clone()))
            .collect(),
        TypeDef::Distinct { base, .. } => vec![base.clone()],
    }
}

impl Made<'_> {
    /// Whether `==` on `ty` needs a function.
    pub(crate) fn needs_equal(&mut self, ty: &Ty) -> bool {
        if self.gapped.is_empty() {
            return false;
        }
        if let Some(known) = self.needs.get(ty) {
            return *known;
        }
        // A type inside itself adds nothing.
        self.needs.insert(ty.clone(), false);
        let needs = match ty {
            Ty::Array(t) | Ty::Option(t) => self.needs_equal(t),
            Ty::Result(t, e) => self.needs_equal(t) || self.needs_equal(e),
            Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => {
                let own = self.gapped.contains_key(id);
                own || parts(self.prog, *id).iter().any(|t| self.needs_equal(t))
            }
            _ => false,
        };
        self.needs.insert(ty.clone(), needs);
        needs
    }

    /// Whether `a` and `b`, of type `ty`, are equal.
    pub(crate) fn equal(&mut self, a: TExprId, b: TExprId, ty: &Ty) -> TExprId {
        let kind = if self.needs_equal(ty) {
            TExprKind::Call(self.equal_fn(ty), vec![a, b])
        } else {
            TExprKind::Compare(CmpOp::Eq, a, b)
        };
        self.add(kind, Ty::Bool)
    }

    /// The function `equal T`; made before its body, which may call it.
    pub(crate) fn equal_fn(&mut self, ty: &Ty) -> FnId {
        if let Ty::Struct(id) = ty
            && let Some([same, _]) = self.gapped.get(id)
        {
            return *same;
        }
        if let Some(f) = self.equals.get(ty) {
            return *f;
        }
        let name = format!("equal {}", self.prog.ty_name(ty));
        let params = vec![local_of("x", ty, false), local_of("y", ty, false)];
        let func = self.declare(name, params, Ty::Bool);
        self.equals.insert(ty.clone(), func);
        let x = self.add(TExprKind::Local(LocalId(0)), ty.clone());
        let y = self.add(TExprKind::Local(LocalId(1)), ty.clone());
        let value = self.equal_parts(func, x, y, ty);
        self.define(func, vec![value]);
        func
    }

    fn equal_parts(&mut self, func: FnId, x: TExprId, y: TExprId, ty: &Ty) -> TExprId {
        match ty {
            Ty::Array(t) => {
                let k = self.local(func, "k", Ty::I64, false);
                let (n, m) = (
                    self.add(TExprKind::Len(x), Ty::I64),
                    self.add(TExprKind::Len(y), Ty::I64),
                );
                let long = self.add(TExprKind::Compare(CmpOp::Eq, n, m), Ty::Bool);
                let at = self.add(TExprKind::Local(k), Ty::I64);
                let one = self.add(TExprKind::Index(x, at), (**t).clone());
                let at = self.add(TExprKind::Local(k), Ty::I64);
                let other = self.add(TExprKind::Index(y, at), (**t).clone());
                let body = self.equal(one, other, t);
                let (lo, hi) = (self.int(0), self.add(TExprKind::Len(x), Ty::I64));
                let kind = TExprKind::Quantified {
                    forall: true,
                    var: k,
                    lo,
                    hi,
                    body,
                };
                let all = self.add(kind, Ty::Bool);
                self.add(TExprKind::And(long, all), Ty::Bool)
            }
            Ty::Option(t) => self.equal_tagged(func, x, y, &[vec![], vec![(**t).clone()]]),
            Ty::Result(t, e) => {
                self.equal_tagged(func, x, y, &[vec![(**t).clone()], vec![(**e).clone()]])
            }
            Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => {
                match self.prog.type_def(*id).clone() {
                    TypeDef::Struct { fields, .. } => {
                        let mut both = Vec::new();
                        for (i, f) in fields.iter().enumerate() {
                            let read = TExprKind::Field(x, i as u32);
                            let one = self.add(read, f.ty.clone());
                            let read = TExprKind::Field(y, i as u32);
                            both.push((one, self.add(read, f.ty.clone()), f.ty.clone()));
                        }
                        self.all_equal(both)
                    }
                    TypeDef::Sum { variants, .. } => {
                        let types: Vec<Vec<Ty>> = variants
                            .iter()
                            .map(|v| v.fields.iter().map(|f| f.ty.clone()).collect())
                            .collect();
                        self.equal_tagged(func, x, y, &types)
                    }
                    TypeDef::Distinct { base, .. } => {
                        let one = self.add(TExprKind::Unwrap(x), base.clone());
                        let other = self.add(TExprKind::Unwrap(y), base.clone());
                        self.equal(one, other, &base)
                    }
                }
            }
            _ => self.add(TExprKind::Compare(CmpOp::Eq, x, y), Ty::Bool),
        }
    }

    fn all_equal(&mut self, both: Vec<(TExprId, TExprId, Ty)>) -> TExprId {
        let mut all = None;
        for (a, b, ty) in both {
            let one = self.equal(a, b, &ty);
            all = Some(match all {
                None => one,
                Some(before) => self.add(TExprKind::And(before, one), Ty::Bool),
            });
        }
        all.unwrap_or_else(|| self.add(TExprKind::Bool(true), Ty::Bool))
    }

    /// Values with a tag: the same tag, with equal fields.
    fn equal_tagged(&mut self, func: FnId, x: TExprId, y: TExprId, types: &[Vec<Ty>]) -> TExprId {
        let mut arms = Vec::new();
        for (tag, fields) in types.iter().enumerate() {
            let (mut left, mut right, mut both) = (Vec::new(), Vec::new(), Vec::new());
            for (i, ty) in fields.iter().enumerate() {
                let v = self.local(func, &format!("v{i}"), ty.clone(), false);
                let w = self.local(func, &format!("w{i}"), ty.clone(), false);
                left.push((i as u32, v));
                right.push((i as u32, w));
                let one = self.add(TExprKind::Local(v), ty.clone());
                both.push((one, self.add(TExprKind::Local(w), ty.clone()), ty.clone()));
            }
            let equal = self.all_equal(both);
            let no = self.add(TExprKind::Bool(false), Ty::Bool);
            let tag = tag as u32;
            let mut inner = vec![self.arm(
                TPattern::Tag {
                    tag,
                    bindings: right,
                },
                equal,
            )];
            if types.len() > 1 {
                inner.push(self.arm(TPattern::Wildcard, no));
            }
            let same = self.add(TExprKind::Match(y, inner), Ty::Bool);
            arms.push(self.arm(
                TPattern::Tag {
                    tag,
                    bindings: left,
                },
                same,
            ));
        }
        self.add(TExprKind::Match(x, arms), Ty::Bool)
    }

    fn arm(&mut self, pattern: TPattern, value: TExprId) -> TArm {
        let ty = self.prog.expr(value).ty.clone();
        TArm {
            pattern,
            body: self.add(TExprKind::Block(vec![value]), ty),
        }
    }
}
