//! Units of measure. `f64[m/s]` is a number with a unit: `+`, `-`, `%`
//! and comparisons need the same unit on both sides, `*` and `/` combine
//! units, and a literal takes the unit it is expected to have. `f64[m](x)`
//! gives a plain number a unit and `d.raw` takes it away. Units exist only
//! here: `erase_units` turns every measure back into its number type
//! before the backends see the program.

use crate::Checker;
use std::collections::BTreeMap;
use veree_ast::tast::*;
use veree_ast::{ExprId, ItemKind, Name, UnitExpr};
use veree_diagnostics::{Span, codes};

/// The seven SI base units.
const BUILTIN_UNITS: &[&str] = &["m", "s", "kg", "A", "K", "mol", "cd"];

/// Units with their powers, sorted by name, without zero powers.
pub(crate) type Units = Vec<(String, i32)>;

fn normalize(powers: BTreeMap<String, i32>) -> Units {
    powers.into_iter().filter(|(_, p)| *p != 0).collect()
}

/// `a * b` (sign 1) or `a / b` (sign -1).
fn combine(a: &Units, b: &Units, sign: i32) -> Units {
    let mut powers: BTreeMap<String, i32> = a.iter().cloned().collect();
    for (n, p) in b {
        *powers.entry(n.clone()).or_default() += sign * p;
    }
    normalize(powers)
}

/// A number type with `units`, or the plain type if there are none.
fn measure(base: &Ty, units: Units) -> Ty {
    if units.is_empty() {
        base.clone()
    } else {
        Ty::Measure(Box::new(base.clone()), units)
    }
}

fn units_of(ty: &Ty) -> Units {
    match ty {
        Ty::Measure(_, u) => u.clone(),
        _ => Vec::new(),
    }
}

impl Checker<'_> {
    /// Register the built-in units and every `type name = unit`.
    pub(crate) fn declare_units(&mut self) {
        for u in BUILTIN_UNITS {
            self.units.insert(u.to_string(), None);
        }
        for m in 0..self.modules.len() {
            self.enter(m);
            for item in &self.ast.items {
                let ItemKind::Unit { name } = &item.kind else {
                    continue;
                };
                if let Some(earlier) = self.units.get(&name.text) {
                    let msg = match earlier {
                        None => format!("`{}` is a built-in unit", name.text),
                        Some(_) => format!("the unit `{}` is declared twice", name.text),
                    };
                    self.error(codes::DUPLICATE, name.span, msg);
                    continue;
                }
                self.units.insert(name.text.clone(), Some(name.span));
            }
        }
        self.enter(0);
    }

    /// The units of a written unit, checking each name.
    fn units(&mut self, unit: &UnitExpr) -> Option<Units> {
        let mut powers: BTreeMap<String, i32> = BTreeMap::new();
        let mut ok = true;
        for (name, p) in &unit.factors {
            if !self.units.contains_key(&name.text) {
                self.unknown_unit(name);
                ok = false;
            }
            *powers.entry(name.text.clone()).or_default() += p;
        }
        let units = normalize(powers);
        if ok && units.is_empty() {
            self.error_hint(
                codes::BAD_OPERAND,
                unit.span,
                format!("the unit `{}` cancels out", unit.canonical()),
                "a number without a unit is written without brackets",
            );
            return None;
        }
        ok.then_some(units)
    }

    fn unknown_unit(&mut self, name: &Name) {
        let msg = format!("unknown unit `{}`", name.text);
        let hint = format!(
            "the built-in units are {}; declare others with `type {} = unit`",
            BUILTIN_UNITS.join(", "),
            name.text
        );
        self.error_hint(codes::UNKNOWN_TYPE, name.span, msg, hint);
    }

    fn number_type(name: &str) -> Ty {
        match name {
            "i32" => Ty::I32,
            "i64" => Ty::I64,
            _ => Ty::F64,
        }
    }

    /// The type `f64[m/s]`.
    pub(crate) fn resolve_measure(&mut self, base: &Name, unit: &UnitExpr) -> Ty {
        let b = Self::number_type(&base.text);
        match self.units(unit) {
            Some(units) => measure(&b, units),
            None => Ty::Error,
        }
    }

    /// `f64[m](x)`: a plain number of the base type gets the unit.
    pub(crate) fn measure_expr(
        &mut self,
        base: &Name,
        unit: &UnitExpr,
        arg: ExprId,
        span: Span,
    ) -> TExprId {
        let b = Self::number_type(&base.text);
        let v = self.expr(arg, Some(&b));
        let vty = self.ty_of(v).clone();
        let Some(units) = self.units(unit) else {
            return self.error_expr(span);
        };
        let ty = measure(&b, units);
        if vty != b && !vty.is_bottom() {
            let msg = format!(
                "`{}` needs a plain {}, found {}",
                self.name(&ty),
                base.text,
                self.name(&vty)
            );
            let hint = match vty {
                Ty::Measure(..) => {
                    "it has a unit already; take it away with `.raw` first".to_string()
                }
                _ => format!(
                    "convert it first: `{}({})`",
                    base.text,
                    self.text(self.ast.expr(arg).span)
                ),
            };
            self.error_hint(codes::TYPE_MISMATCH, span, msg, hint);
            return self.error_expr(span);
        }
        self.add(TExprKind::Unwrap(v), ty, span)
    }

    /// The type of `l op r` when either side has a unit.
    pub(crate) fn measure_arith(&mut self, op: ArithOp, lty: &Ty, rty: &Ty, span: Span) -> Ty {
        let sym = match op {
            ArithOp::Add => "+",
            ArithOp::Sub => "-",
            ArithOp::Mul => "*",
            ArithOp::Div => "/",
            ArithOp::Rem => "%",
        };
        if lty.plain() != rty.plain() {
            let msg = format!(
                "`{sym}` needs numbers of the same type, found {} and {}",
                self.name(lty),
                self.name(rty)
            );
            self.error_hint(codes::MIXED_NUMERIC, span, msg, "convert one side first");
            return Ty::Error;
        }
        match op {
            ArithOp::Mul => measure(lty.plain(), combine(&units_of(lty), &units_of(rty), 1)),
            ArithOp::Div => measure(lty.plain(), combine(&units_of(lty), &units_of(rty), -1)),
            _ if lty == rty => lty.clone(),
            _ => {
                let msg = format!(
                    "cannot {} {} and {}",
                    verb(op),
                    self.name(lty),
                    self.name(rty)
                );
                let hint = if matches!(lty, Ty::Measure(..)) && matches!(rty, Ty::Measure(..)) {
                    format!("both sides of `{sym}` need the same unit")
                } else {
                    let m = if matches!(lty, Ty::Measure(..)) {
                        lty
                    } else {
                        rty
                    };
                    format!(
                        "one side has no unit; give it one with `{}(x)`, or write a literal where the unit is known",
                        self.name(m)
                    )
                };
                self.error_hint(codes::BAD_OPERAND, span, msg, hint);
                Ty::Error
            }
        }
    }
}

fn verb(op: ArithOp) -> &'static str {
    match op {
        ArithOp::Add => "add",
        ArithOp::Sub => "subtract",
        _ => "take the remainder of",
    }
}

/// Whether `Secret` is written in `ty`.
fn holds_secret(ty: &Ty) -> bool {
    match ty {
        Ty::Secret(_) => true,
        Ty::Array(t) | Ty::Option(t) | Ty::Shared(t) => holds_secret(t),
        Ty::Result(t, e) => holds_secret(t) || holds_secret(e),
        _ => false,
    }
}

/// Every measure in the program becomes its number type: units are a
/// check, not a representation.
pub(crate) fn erase_units(prog: &mut TProgram) {
    remember_secrets(prog);
    fn erase(ty: &mut Ty, safe: &[TypeId]) {
        match ty {
            Ty::Measure(base, _) => *ty = (**base).clone(),
            Ty::Secret(inner) | Ty::Untrusted(inner) => {
                let mut inner = (**inner).clone();
                erase(&mut inner, safe);
                *ty = inner;
            }
            // An array of a safe type is one of `Str`, so that it can be
            // joined and handed to a program.
            Ty::Array(t) if matches!(**t, Ty::Distinct(id) if safe.contains(&id)) => {
                **t = Ty::Str;
            }
            Ty::Array(t) | Ty::Option(t) | Ty::Shared(t) => erase(t, safe),
            Ty::Result(t, e) => {
                erase(t, safe);
                erase(e, safe);
            }
            Ty::Fn(ps, r) => {
                ps.iter_mut().for_each(|p| erase(p, safe));
                erase(r, safe);
            }
            _ => {}
        }
    }
    let is_safe = |t: &TypeDef| matches!(t, TypeDef::Distinct { name, .. } if crate::untrusted::SAFE_TYPES.contains(&name.as_str()));
    let safe: Vec<TypeId> = (0..prog.types.len())
        .filter(|i| is_safe(&prog.types[*i]))
        .map(|i| TypeId(i as u32))
        .collect();
    let erase = |ty: &mut Ty| erase(ty, &safe);
    prog.secrets = prog.exprs.iter().any(|e| holds_secret(&e.ty));
    for e in &mut prog.exprs {
        erase(&mut e.ty);
    }
    for f in &mut prog.fns {
        erase(&mut f.ret);
        for l in &mut f.locals {
            erase(&mut l.ty);
        }
    }
    for t in &mut prog.types {
        match t {
            TypeDef::Struct { fields, .. } => fields.iter_mut().for_each(|f| erase(&mut f.ty)),
            TypeDef::Sum { variants, .. } => variants
                .iter_mut()
                .flat_map(|v| v.fields.iter_mut())
                .for_each(|f| erase(&mut f.ty)),
            TypeDef::Distinct { base, .. } => erase(base),
        }
    }
}

/// Before erasing: the written types of parameters and fields that hold
/// a secret (`TProgram.written_params`, `written_fields`).
fn remember_secrets(prog: &mut TProgram) {
    fn secret(ty: &Ty) -> bool {
        match ty {
            Ty::Secret(_) | Ty::Untrusted(_) => true,
            Ty::Array(t) | Ty::Option(t) | Ty::Shared(t) => secret(t),
            Ty::Result(t, e) => secret(t) || secret(e),
            _ => false,
        }
    }
    for f in &prog.fns {
        let tys: Vec<Ty> = f
            .params
            .iter()
            .map(|p| f.locals[p.0 as usize].ty.clone())
            .collect();
        if tys.iter().any(secret) {
            prog.written_params.insert(f.name.clone(), tys);
        }
    }
    for (i, t) in prog.types.iter().enumerate() {
        let lists: Vec<Vec<Ty>> = match t {
            TypeDef::Struct { fields, .. } => vec![fields.iter().map(|f| f.ty.clone()).collect()],
            TypeDef::Sum { variants, .. } => variants
                .iter()
                .map(|v| v.fields.iter().map(|f| f.ty.clone()).collect())
                .collect(),
            TypeDef::Distinct { .. } => continue,
        };
        if lists.iter().flatten().any(secret) {
            prog.written_fields.insert(TypeId(i as u32), lists);
        }
    }
}
