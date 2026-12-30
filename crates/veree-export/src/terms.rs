//! Expressions as Lean terms: `val` for a value (`Int`, `Bool`, text as
//! the `List` of its bytes, a
//! structure, an inductive type, an `Option` or a `List`), `prop` for a condition
//! (`Prop`). Every compound term is in parentheses, so
//! terms can be put together without precedence rules.

use crate::Writer;
use veree_ast::tast::*;

impl Writer<'_> {
    /// A local's name, or what stands for it (`result` in a theorem is the
    /// call; a loop's variables after it are the helper's results).
    pub(crate) fn local(&self, id: LocalId) -> String {
        match self.subst.get(&id) {
            Some(text) => text.clone(),
            None => ident(&self.f.locals[id.0 as usize].name),
        }
    }

    pub(crate) fn val(&mut self, e: TExprId) -> String {
        let x = self.prog.expr(e);
        match &x.kind {
            TExprKind::Int(n) if *n < 0 => format!("({n})"),
            TExprKind::Int(n) => n.to_string(),
            TExprKind::Bool(b) => b.to_string(),
            TExprKind::Unit => "()".into(),
            TExprKind::Local(id) => self.local(*id),
            TExprKind::Call(g, args) => {
                let mut out = (self.name_of)(*g);
                for &a in args {
                    out = format!("{out} {}", self.val(a));
                }
                format!("({out})")
            }
            TExprKind::Neg(a) => format!("(-{})", self.val(*a)),
            TExprKind::Not(a) => format!("(!{})", self.val(*a)),
            TExprKind::Arith(op, a, b) => {
                let (a, b) = (self.val(*a), self.val(*b));
                match op {
                    ArithOp::Add => format!("({a} + {b})"),
                    ArithOp::Sub => format!("({a} - {b})"),
                    ArithOp::Mul => format!("({a} * {b})"),
                    ArithOp::Div => format!("(Int.tdiv {a} {b})"),
                    ArithOp::Rem => format!("(Int.tmod {a} {b})"),
                }
            }
            TExprKind::Compare(..) | TExprKind::Chain(..) => {
                format!("(decide {})", self.prop(e))
            }
            TExprKind::And(a, b) => format!("({} && {})", self.val(*a), self.val(*b)),
            TExprKind::Or(a, b) => format!("({} || {})", self.val(*a), self.val(*b)),
            TExprKind::Implies(a, b) => format!("(!{} || {})", self.val(*a), self.val(*b)),
            TExprKind::Wrap(a) | TExprKind::Unwrap(a) | TExprKind::Convert(a) => self.val(*a),
            TExprKind::Field(base, k) => {
                let field = self.field_name(&self.prog.expr(*base).ty, *k);
                format!("({}.{field})", self.val(*base))
            }
            TExprKind::Struct(values) => {
                let mut out = format!("{}.mk", self.ty(&x.ty));
                for &v in values {
                    out = format!("{out} {}", self.val(v));
                }
                format!("({out})")
            }
            TExprKind::Variant(tag, values) => {
                let mut out = constructor(self.prog, &x.ty, *tag);
                if values.is_empty() {
                    return out;
                }
                for &v in values {
                    out = format!("{out} {}", self.val(v));
                }
                format!("({out})")
            }
            TExprKind::Is(a, tag) => {
                let ty = self.prog.expr(*a).ty.clone();
                if variants(self.prog, &ty).len() == 1 {
                    return "true".into();
                }
                let pattern = pattern(self.prog, &ty, *tag, &[], &|_| String::new());
                format!(
                    "(match {} with | {pattern} => true | _ => false)",
                    self.val(*a)
                )
            }
            TExprKind::Match(..) => self.match_term(e, None),
            TExprKind::If(..) | TExprKind::Block(_) => self.block(e, None),
            // An array is a `List`; an element past its end is the
            // default value (Veree's prover shows no index is).
            TExprKind::Array(items) => {
                let items: Vec<String> = items.iter().map(|&a| self.val(a)).collect();
                format!("([{}] : {})", items.join(", "), self.ty(&x.ty))
            }
            TExprKind::Str(s) => bytes(s),
            TExprKind::Interp(parts) => self.interpolated(parts),
            TExprKind::Join(parts, sep) => {
                format!("(List.intercalate {} {})", self.val(*sep), self.val(*parts))
            }
            // Text is the list of its bytes.
            TExprKind::Index(a, i) | TExprKind::Byte(a, i) => {
                format!("({}[(Int.toNat {})]!)", self.val(*a), self.val(*i))
            }
            TExprKind::Len(a) => format!("(({}).length : Int)", self.val(*a)),
            TExprKind::Slice(a, lo, hi) => {
                let mut out = self.val(*a);
                if let Some(lo) = lo {
                    out = format!("(List.drop (Int.toNat {}) {out})", self.val(*lo));
                }
                if let Some(hi) = hi {
                    let count = match lo {
                        Some(lo) => format!("({} - {})", self.val(*hi), self.val(*lo)),
                        None => self.val(*hi),
                    };
                    out = format!("(List.take (Int.toNat {count}) {out})");
                }
                out
            }
            TExprKind::Clone(a) => self.val(*a),
            _ => "sorry".into(),
        }
    }

    /// Interpolated text: its pieces one after the other.
    fn interpolated(&mut self, parts: &[TInterp]) -> String {
        let mut pieces = Vec::new();
        for p in parts {
            match p {
                TInterp::Text(t) if t.is_empty() => {}
                TInterp::Text(t) => pieces.push(bytes(t)),
                TInterp::Value(v) => {
                    let text = self.val(*v);
                    pieces.push(match self.prog.base(&self.prog.expr(*v).ty) {
                        Ty::Str => text,
                        Ty::Bool => format!("(veree_bool_text {text})"),
                        _ => format!("(veree_int_text {text})"),
                    });
                }
            }
        }
        match pieces.len() {
            0 => bytes(""),
            1 => pieces.remove(0),
            _ => format!("({})", pieces.join(" ++ ")),
        }
    }

    pub(crate) fn prop(&mut self, e: TExprId) -> String {
        let x = self.prog.expr(e);
        match &x.kind {
            TExprKind::Bool(true) => "True".into(),
            TExprKind::Bool(false) => "False".into(),
            TExprKind::Compare(op, a, b) => {
                let (a, b) = (self.val(*a), self.val(*b));
                format!("({a} {} {b})", cmp(*op))
            }
            TExprKind::Chain(xs, ops) => {
                let vals: Vec<String> = xs.iter().map(|&a| self.val(a)).collect();
                let parts: Vec<String> = ops
                    .iter()
                    .enumerate()
                    .map(|(i, op)| format!("({} {} {})", vals[i], cmp(*op), vals[i + 1]))
                    .collect();
                format!("({})", parts.join(" ∧ "))
            }
            TExprKind::And(a, b) => format!("({} ∧ {})", self.prop(*a), self.prop(*b)),
            TExprKind::Or(a, b) => format!("({} ∨ {})", self.prop(*a), self.prop(*b)),
            TExprKind::Not(a) => format!("(¬{})", self.prop(*a)),
            TExprKind::Implies(a, b) => format!("({} → {})", self.prop(*a), self.prop(*b)),
            TExprKind::Wrap(a) | TExprKind::Unwrap(a) => self.prop(*a),
            TExprKind::Quantified {
                forall,
                var,
                lo,
                hi,
                body,
            } => {
                let v = self.local(*var);
                let (lo, hi) = (self.val(*lo), self.val(*hi));
                let p = self.prop(*body);
                if *forall {
                    format!("(∀ {v} : Int, {lo} ≤ {v} → {v} < {hi} → {p})")
                } else {
                    format!("(∃ {v} : Int, {lo} ≤ {v} ∧ {v} < {hi} ∧ {p})")
                }
            }
            TExprKind::If(arms, Some(other)) if arms.len() == 1 => {
                let (c, t) = arms[0];
                format!(
                    "(if {} then {} else {})",
                    self.prop(c),
                    self.prop(t),
                    self.prop(*other)
                )
            }
            _ => format!("({} = true)", self.val(e)),
        }
    }

    /// The Lean type of a local or result.
    pub(crate) fn ty(&self, ty: &Ty) -> String {
        lean_ty(self.prog, ty)
    }

    /// `match` `e` as a term. With `tail`, each arm runs for what it
    /// changes and gives the tuple of those locals (see
    /// [`Writer::block`]).
    pub(crate) fn match_term(&mut self, e: TExprId, tail: Option<&[LocalId]>) -> String {
        let TExprKind::Match(scrutinee, arms) = &self.prog.expr(e).kind else {
            unreachable!("a match");
        };
        let ty = self.prog.expr(*scrutinee).ty.clone();
        let mut out = format!("(match {} with", self.val(*scrutinee));
        for arm in arms {
            let head = match &arm.pattern {
                TPattern::Tag { tag, bindings } => {
                    pattern(self.prog, &ty, *tag, bindings, &|id| self.local(id))
                }
                TPattern::Wildcard => "_".into(),
            };
            out = format!("{out} | {head} => {}", self.block(arm.body, tail));
        }
        format!("{out})")
    }

    /// The name of field `k` of the struct type `ty`.
    pub(crate) fn field_name(&self, ty: &Ty, k: u32) -> String {
        let Ty::Struct(id) = ty else {
            unreachable!("a field of a struct")
        };
        let TypeDef::Struct { fields, .. } = self.prog.type_def(*id) else {
            unreachable!("a struct type")
        };
        ident(&fields[k as usize].name)
    }
}

/// The Lean type of a value of `ty`, which has one
/// ([`crate::fragment::lean_type`]).
pub(crate) fn lean_ty(prog: &TProgram, ty: &Ty) -> String {
    match ty {
        Ty::Struct(id) | Ty::Sum(id) => ident(prog.type_def(*id).name()),
        Ty::Option(inner) => format!("(Option {})", lean_ty(prog, inner)),
        Ty::Array(inner) => format!("(List {})", lean_ty(prog, inner)),
        t => match prog.base(t) {
            Ty::Bool => "Bool".into(),
            Ty::Str => "(List Int)".into(),
            _ => "Int".into(),
        },
    }
}

/// Text as the list of its bytes.
fn bytes(s: &str) -> String {
    let list: Vec<String> = s.bytes().map(|b| b.to_string()).collect();
    format!("([{}] : (List Int))", list.join(", "))
}

/// The Lean declaration of struct or sum type `id`, whose fields have
/// Lean types: a structure, or an inductive type with a constructor per
/// variant.
pub(crate) fn declaration(prog: &TProgram, id: TypeId) -> String {
    let mut out = match prog.type_def(id) {
        TypeDef::Struct { name, fields } => {
            let mut out = format!("structure {} where\n", ident(name));
            for f in fields {
                out.push_str(&format!(
                    "  {} : {}\n",
                    ident(&f.name),
                    lean_ty(prog, &f.ty)
                ));
            }
            out
        }
        TypeDef::Sum { name, variants } => {
            let mut out = format!("inductive {} where\n", ident(name));
            for v in variants {
                out.push_str(&format!("  | {}", ident(&v.name)));
                for f in &v.fields {
                    out.push_str(&format!(" ({} : {})", ident(&f.name), lean_ty(prog, &f.ty)));
                }
                out.push('\n');
            }
            out
        }
        TypeDef::Distinct { .. } => unreachable!("a struct or sum type"),
    };
    out.push_str("deriving DecidableEq, Inhabited");
    out
}

/// The names of the variants of sum type or `Option` `ty`, by tag.
fn variants(prog: &TProgram, ty: &Ty) -> Vec<String> {
    match ty {
        Ty::Option(_) => vec!["none".into(), "some".into()],
        Ty::Sum(id) => match prog.type_def(*id) {
            TypeDef::Sum { variants, .. } => variants.iter().map(|v| v.name.clone()).collect(),
            _ => unreachable!("a sum type"),
        },
        _ => unreachable!("a sum type or Option"),
    }
}

/// The constructor of variant `tag` of `ty`: `Shape.Circle`,
/// `Option.some`.
fn constructor(prog: &TProgram, ty: &Ty, tag: u32) -> String {
    let head = match ty {
        Ty::Option(_) => "Option".to_string(),
        Ty::Sum(id) => ident(prog.type_def(*id).name()),
        _ => unreachable!("a sum type or Option"),
    };
    format!("{head}.{}", ident(&variants(prog, ty)[tag as usize]))
}

/// The pattern of variant `tag` of `ty` binding the fields `bindings`
/// lists to the names `name` gives, and `_` for the others.
fn pattern(
    prog: &TProgram,
    ty: &Ty,
    tag: u32,
    bindings: &[(u32, LocalId)],
    name: &dyn Fn(LocalId) -> String,
) -> String {
    let count = match ty {
        Ty::Option(_) => tag as usize,
        Ty::Sum(id) => match prog.type_def(*id) {
            TypeDef::Sum { variants, .. } => variants[tag as usize].fields.len(),
            _ => unreachable!("a sum type"),
        },
        _ => unreachable!("a sum type or Option"),
    };
    let mut out = constructor(prog, ty, tag);
    for k in 0..count {
        let bound = bindings.iter().find(|(f, _)| *f as usize == k);
        match bound {
            Some((_, id)) => out = format!("{out} {}", name(*id)),
            None => out.push_str(" _"),
        }
    }
    out
}

fn cmp(op: CmpOp) -> &'static str {
    match op {
        CmpOp::Eq => "=",
        CmpOp::Ne => "≠",
        CmpOp::Lt => "<",
        CmpOp::Le => "≤",
        CmpOp::Gt => ">",
        CmpOp::Ge => "≥",
    }
}

/// Words Lean reads as its own: a Veree name that is one of them is put
/// in `«»`.
const KEYWORDS: [&str; 45] = [
    "at",
    "by",
    "calc",
    "catch",
    "class",
    "def",
    "deriving",
    "do",
    "else",
    "end",
    "example",
    "exists",
    "for",
    "from",
    "fun",
    "have",
    "if",
    "import",
    "in",
    "instance",
    "let",
    "match",
    "mut",
    "namespace",
    "notation",
    "obtain",
    "open",
    "partial",
    "Prop",
    "return",
    "section",
    "show",
    "Sort",
    "structure",
    "suffices",
    "then",
    "theorem",
    "this",
    "try",
    "Type",
    "unless",
    "universe",
    "variable",
    "where",
    "with",
];

/// A Veree name as a Lean identifier: each part of a dotted name quoted
/// if Lean reserves it.
pub(crate) fn ident(name: &str) -> String {
    name.split('.')
        .map(|part| {
            if KEYWORDS.contains(&part) {
                format!("«{part}»")
            } else {
                part.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}
