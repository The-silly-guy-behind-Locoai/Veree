//! `x.hash()`: a number that equal values share, for tables of values.
//!
//! It goes with `==`: any type `==` compares has it, and it reads the
//! same parts. Checking leaves a `Hash` node; once the program is checked
//! and units are erased, [`lower`] gives each type hashed a function
//! `hash T`, written here as typed code, and makes each node a call of
//! it. So no backend, and not the prover, knows about hashing.

use crate::Checker;
use crate::equality::Gapped;
use std::collections::HashMap;
use veree_ast::tast::*;
use veree_diagnostics::{Span, codes};

/// Hashes are taken modulo the prime 2^31 - 1, and mixed by multiplying
/// with a number under 2^20, so that nothing passes `i64`.
const PRIME: i64 = 2_147_483_647;
const FACTOR: i64 = 1_000_003;

impl Checker<'_> {
    /// `x.hash()`.
    pub(crate) fn hash_call(&mut self, r: TExprId, span: Span) -> TExprId {
        let ty = self.ty_of(r).clone();
        let shown = self.name(&ty);
        if ty.is_bottom() {
            return self.error_expr(span);
        }
        let (code, why, hint) = if self.holds(&ty, |t| matches!(t, Ty::Fn(..))) {
            let hint = "compare what the functions give for the same arguments";
            (codes::BAD_FN_VALUE, "holds a function value", hint)
        } else if self.holds_float(&ty) {
            let hint = "hash the parts that are not floats";
            (codes::FLOAT_EQUALITY, "holds floats", hint)
        } else if self.holds(&ty, |t| matches!(t, Ty::Secret(_))) {
            let hint = "a hash of a secret tells something about it";
            (codes::SECRET_LEAK, "holds a secret", hint)
        } else if self.holds(&ty, |t| matches!(t, Ty::Shared(_))) {
            let hint = "hash the value the cell holds: `cell.get().hash()`";
            (codes::NOT_SHAREABLE, "is shared between tasks", hint)
        } else {
            self.compared(&ty, span);
            return self.add(TExprKind::Hash(r), Ty::I64, span);
        };
        let msg = format!("`.hash()` needs values that `==` compares, and {shown} {why}");
        self.error_hint(code, span, msg, hint);
        self.error_expr(span)
    }
}

/// Make every `Hash` node of the program a call, and every `==` that
/// needs one (equality.rs).
pub(crate) fn lower(prog: &mut TProgram, gapped: &Gapped) {
    let mut made = Made {
        prog,
        gapped,
        fns: HashMap::new(),
        equals: HashMap::new(),
        needs: HashMap::new(),
    };
    for i in 0..made.prog.exprs.len() {
        if let TExprKind::Compare(op @ (CmpOp::Eq | CmpOp::Ne), a, b) = made.prog.exprs[i].kind {
            let ty = made.prog.expr(a).ty.clone();
            if !has_open(made.prog, &ty) && made.needs_equal(&ty) {
                let call = TExprKind::Call(made.equal_fn(&ty), vec![a, b]);
                made.prog.exprs[i].kind = if op == CmpOp::Eq {
                    call
                } else {
                    let span = made.prog.exprs[i].span;
                    TExprKind::Not(made.prog.add_expr(call, Ty::Bool, span))
                };
            }
        }
        if let TExprKind::Hash(v) = made.prog.exprs[i].kind {
            let ty = made.prog.expr(v).ty.clone();
            // Templates stay as they are: nothing runs them.
            if !has_open(made.prog, &ty) {
                let f = made.function(&ty);
                made.prog.exprs[i].kind = TExprKind::Call(f, vec![v]);
            }
        }
    }
}

fn has_open(prog: &TProgram, ty: &Ty) -> bool {
    match ty {
        Ty::Param(_) => true,
        Ty::Array(t) | Ty::Option(t) => has_open(prog, t),
        Ty::Result(t, e) => has_open(prog, t) || has_open(prog, e),
        Ty::Struct(id) | Ty::Sum(id) => prog.open_types.contains(id),
        _ => false,
    }
}

pub(crate) struct Made<'a> {
    pub(crate) prog: &'a mut TProgram,
    pub(crate) gapped: &'a Gapped,
    /// The function `hash T` of each type so far.
    fns: HashMap<Ty, FnId>,
    /// The function `equal T` of each type so far, and the types that
    /// need one.
    pub(crate) equals: HashMap<Ty, FnId>,
    pub(crate) needs: HashMap<Ty, bool>,
}

pub(crate) fn local_of(name: &str, ty: &Ty, mutable: bool) -> Local {
    Local {
        name: name.into(),
        ty: ty.clone(),
        mutable,
    }
}

impl Made<'_> {
    pub(crate) fn add(&mut self, kind: TExprKind, ty: Ty) -> TExprId {
        self.prog.add_expr(kind, ty, Span::default())
    }

    pub(crate) fn int(&mut self, n: i64) -> TExprId {
        self.add(TExprKind::Int(n), Ty::I64)
    }

    fn arith(&mut self, op: ArithOp, a: TExprId, b: TExprId) -> TExprId {
        self.add(TExprKind::Arith(op, a, b), Ty::I64)
    }

    /// `(h * FACTOR + v) % PRIME`.
    fn mix(&mut self, h: TExprId, v: TExprId) -> TExprId {
        let factor = self.int(FACTOR);
        let product = self.arith(ArithOp::Mul, h, factor);
        let sum = self.arith(ArithOp::Add, product, v);
        let prime = self.int(PRIME);
        self.arith(ArithOp::Rem, sum, prime)
    }

    /// The hash of `v`, of type `ty`.
    fn hash(&mut self, v: TExprId, ty: &Ty) -> TExprId {
        let f = self.function(ty);
        self.add(TExprKind::Call(f, vec![v]), Ty::I64)
    }

    /// `start` mixed with the hash of each of `parts`.
    fn all(&mut self, start: i64, parts: Vec<(TExprId, Ty)>) -> TExprId {
        let mut h = self.int(start);
        for (v, ty) in parts {
            let one = self.hash(v, &ty);
            h = self.mix(h, one);
        }
        h
    }

    /// The function `hash T`; made before its body, which may call it.
    fn function(&mut self, ty: &Ty) -> FnId {
        if let Some(f) = self.fns.get(ty) {
            return *f;
        }
        if let Ty::Struct(id) = ty
            && let Some([_, digest]) = self.gapped.get(id)
        {
            return *digest;
        }
        let name = format!("hash {}", self.prog.ty_name(ty));
        let func = self.declare(name, vec![local_of("x", ty, false)], Ty::I64);
        self.fns.insert(ty.clone(), func);
        let x = self.add(TExprKind::Local(LocalId(0)), ty.clone());
        let body = self.body(func, x, ty);
        self.define(func, body);
        func
    }

    /// A pure function of its own, not of the program, without its body.
    pub(crate) fn declare(&mut self, name: String, params: Vec<Local>, ret: Ty) -> FnId {
        let func = FnId(self.prog.fns.len() as u32);
        let empty = self.add(TExprKind::Unit, Ty::Unit);
        let n = params.len();
        let mut locals = params;
        locals.push(local_of("result", &ret, false));
        self.prog.fns.push(TFn {
            name,
            params: (0..n as u32).map(LocalId).collect(),
            ret,
            locals,
            requires: vec![],
            ensures: vec![],
            olds: vec![],
            result: LocalId(n as u32),
            body: empty,
            span: Span::default(),
            effects: vec![],
            modes: vec![ParamMode::Shared; n],
            no_alloc: None,
            stack: None,
            decreases: None,
            level: Level::Checked,
        });
        self.prog.dispatch.push(func);
        func
    }

    pub(crate) fn define(&mut self, func: FnId, body: Vec<TExprId>) {
        let ty = self.prog.fns[func.0 as usize].ret.clone();
        let block = self.add(TExprKind::Block(body), ty);
        self.prog.fns[func.0 as usize].body = block;
    }

    /// The statements of the function for `ty`, whose parameter is `x`.
    fn body(&mut self, func: FnId, x: TExprId, ty: &Ty) -> Vec<TExprId> {
        let value = match ty {
            Ty::I64 => {
                let (p, q) = (self.int(PRIME), self.int(PRIME));
                let high = self.arith(ArithOp::Div, x, p);
                let low = self.arith(ArithOp::Rem, x, q);
                self.mix(high, low)
            }
            Ty::I32 => self.add(TExprKind::Convert(x), Ty::I64),
            Ty::Bool => {
                let (one, zero) = (self.int(1), self.int(0));
                let yes = self.add(TExprKind::Block(vec![one]), Ty::I64);
                let no = self.add(TExprKind::Block(vec![zero]), Ty::I64);
                self.add(TExprKind::If(vec![(x, yes)], Some(no)), Ty::I64)
            }
            Ty::Str | Ty::Array(_) => return self.each(func, x, ty),
            Ty::Option(t) => self.tagged(func, x, vec![vec![], vec![(**t).clone()]]),
            Ty::Result(t, e) => {
                self.tagged(func, x, vec![vec![(**t).clone()], vec![(**e).clone()]])
            }
            Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => {
                match self.prog.type_def(*id).clone() {
                    TypeDef::Struct { fields, .. } => {
                        let mut parts = Vec::new();
                        for (i, f) in fields.iter().enumerate() {
                            let read = self.add(TExprKind::Field(x, i as u32), f.ty.clone());
                            parts.push((read, f.ty.clone()));
                        }
                        self.all(fields.len() as i64, parts)
                    }
                    TypeDef::Sum { variants, .. } => {
                        let types = variants
                            .iter()
                            .map(|v| v.fields.iter().map(|f| f.ty.clone()).collect())
                            .collect();
                        self.tagged(func, x, types)
                    }
                    TypeDef::Distinct { base, .. } => {
                        let raw = self.add(TExprKind::Unwrap(x), base.clone());
                        self.hash(raw, &base)
                    }
                }
            }
            _ => self.int(0),
        };
        vec![value]
    }

    pub(crate) fn local(&mut self, func: FnId, name: &str, ty: Ty, mutable: bool) -> LocalId {
        let locals = &mut self.prog.fns[func.0 as usize].locals;
        locals.push(Local {
            name: name.into(),
            ty,
            mutable,
        });
        LocalId(locals.len() as u32 - 1)
    }

    /// A value with a tag: its number mixed with the hash of each field.
    fn tagged(&mut self, func: FnId, x: TExprId, variants: Vec<Vec<Ty>>) -> TExprId {
        let mut arms = Vec::new();
        for (tag, fields) in variants.into_iter().enumerate() {
            let mut bindings = Vec::new();
            let mut parts = Vec::new();
            for (i, ty) in fields.into_iter().enumerate() {
                let v = self.local(func, &format!("v{i}"), ty.clone(), false);
                bindings.push((i as u32, v));
                parts.push((self.add(TExprKind::Local(v), ty.clone()), ty));
            }
            let value = self.all(tag as i64 + 1, parts);
            arms.push(TArm {
                pattern: TPattern::Tag {
                    tag: tag as u32,
                    bindings,
                },
                body: self.add(TExprKind::Block(vec![value]), Ty::I64),
            });
        }
        self.add(TExprKind::Match(x, arms), Ty::I64)
    }

    /// A string or an array: its length mixed with each byte or element.
    fn each(&mut self, func: FnId, x: TExprId, ty: &Ty) -> Vec<TExprId> {
        let h = self.local(func, "h", Ty::I64, true);
        let i = self.local(func, "i", Ty::I64, false);
        let len = self.add(TExprKind::Len(x), Ty::I64);
        let start = self.add(TExprKind::Let(h, len), Ty::Unit);
        let (lo, hi) = (self.int(0), self.add(TExprKind::Len(x), Ty::I64));
        let at = self.add(TExprKind::Local(i), Ty::I64);
        let one = match ty {
            Ty::Array(t) => {
                let read = self.add(TExprKind::Index(x, at), (**t).clone());
                self.hash(read, t)
            }
            _ => self.add(TExprKind::Byte(x, at), Ty::I64),
        };
        let before = self.add(TExprKind::Local(h), Ty::I64);
        let mixed = self.mix(before, one);
        let place = self.add(TExprKind::Local(h), Ty::I64);
        let set = self.add(TExprKind::Assign(place, None, mixed), Ty::Unit);
        let body = self.add(TExprKind::Block(vec![set]), Ty::Unit);
        let kind = TLoop::Range { var: i, lo, hi };
        let all = self.add(
            TExprKind::Loop {
                kind,
                invariants: vec![],
                decreases: None,
                body,
            },
            Ty::Unit,
        );
        let end = self.add(TExprKind::Local(h), Ty::I64);
        vec![start, all, end]
    }
}
