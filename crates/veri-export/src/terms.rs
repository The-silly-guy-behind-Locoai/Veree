//! Expressions as Lean terms: `val` for a value (`Int`, `Bool` or a
//! structure), `prop` for a condition (`Prop`). Every compound term is in parentheses, so
//! terms can be put together without precedence rules.

use crate::Writer;
use veri_ast::tast::*;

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
            TExprKind::If(..) | TExprKind::Block(_) => self.block(e, None),
            _ => "sorry".into(),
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
        if let Ty::Struct(id) = ty {
            return ident(self.prog.type_def(*id).name());
        }
        if self.prog.base(ty) == Ty::Bool {
            "Bool".into()
        } else {
            "Int".into()
        }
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

/// The Lean structure for struct type `id`, whose fields have Lean types.
pub(crate) fn structure(prog: &TProgram, id: TypeId) -> String {
    let TypeDef::Struct { name, fields } = prog.type_def(id) else {
        unreachable!("a struct type")
    };
    let mut out = format!("structure {} where\n", ident(name));
    for f in fields {
        let ty = match &f.ty {
            Ty::Struct(s) => ident(prog.type_def(*s).name()),
            t if prog.base(t) == Ty::Bool => "Bool".into(),
            _ => "Int".into(),
        };
        out.push_str(&format!("  {} : {ty}\n", ident(&f.name)));
    }
    out.push_str("deriving DecidableEq");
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

/// Words Lean reads as its own: a Veri name that is one of them is put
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

/// A Veri name as a Lean identifier: each part of a dotted name quoted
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
