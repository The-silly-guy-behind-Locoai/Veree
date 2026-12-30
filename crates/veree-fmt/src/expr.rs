//! Expressions on one line, with only the parentheses that are needed.

use crate::printer::Printer;
use veree_ast::*;

/// Precedence of an expression as printed; higher binds tighter.
fn precedence(kind: &ExprKind) -> u8 {
    match kind {
        ExprKind::Quantified { .. } | ExprKind::Lambda { .. } => prec::QUANTIFIER,
        ExprKind::Binary(op, ..) => op.precedence(),
        ExprKind::Unary(UnaryOp::Not, _) => prec::NOT,
        ExprKind::Chain(..) | ExprKind::Is(..) => prec::CMP,
        ExprKind::Unary(UnaryOp::Neg, _) | ExprKind::Borrow { .. } => prec::NEG,
        _ => prec::POSTFIX,
    }
}

impl Printer<'_> {
    pub(crate) fn expr(&self, id: ExprId) -> String {
        self.expr_prec(id, 0)
    }

    /// Print `id`, adding parentheses if it binds looser than `min`.
    pub(crate) fn expr_prec(&self, id: ExprId, min: u8) -> String {
        let kind = &self.ast.expr(id).kind;
        let text = self.expr_inner(kind);
        if precedence(kind) < min {
            format!("({text})")
        } else {
            text
        }
    }

    fn expr_inner(&self, kind: &ExprKind) -> String {
        match kind {
            ExprKind::Int(v) => v.to_string(),
            ExprKind::Float(_, text) => text.clone(),
            ExprKind::Bool(b) => b.to_string(),
            ExprKind::Unit => "()".into(),
            ExprKind::Name(n) => n.clone(),
            ExprKind::Str(pieces) => {
                let mut s = String::from("\"");
                for p in pieces {
                    match p {
                        StrPiece::Text(t) => s.push_str(&escape(t)),
                        StrPiece::Expr(e) => {
                            s.push('{');
                            s.push_str(&self.expr(*e));
                            s.push('}');
                        }
                    }
                }
                s.push('"');
                s
            }
            ExprKind::Borrow { mutable, inner } => {
                let m = if *mutable { "mut " } else { "" };
                format!("&{m}{}", self.expr_prec(*inner, prec::NEG))
            }
            ExprKind::Unary(UnaryOp::Not, inner) => {
                format!("not {}", self.expr_prec(*inner, prec::NOT))
            }
            ExprKind::Unary(UnaryOp::Neg, inner) => {
                let inner_is_neg =
                    matches!(self.ast.expr(*inner).kind, ExprKind::Unary(UnaryOp::Neg, _));
                if inner_is_neg {
                    format!("-({})", self.expr(*inner))
                } else {
                    format!("-{}", self.expr_prec(*inner, prec::NEG))
                }
            }
            ExprKind::Binary(op, l, r) => {
                let p = op.precedence();
                // `implies` groups to the right; the others to the left, and
                // comparisons do not group at all.
                let (left_min, right_min) = match op {
                    BinOp::Implies => (p + 1, p),
                    _ if op.is_comparison() => (p + 1, p + 1),
                    _ => (p, p + 1),
                };
                format!(
                    "{} {} {}",
                    self.expr_prec(*l, left_min),
                    op.as_str(),
                    self.expr_prec(*r, right_min)
                )
            }
            ExprKind::Chain(first, rest) => {
                let mut s = self.expr_prec(*first, prec::ADD);
                for (op, e) in rest {
                    s.push_str(&format!(
                        " {} {}",
                        op.as_str(),
                        self.expr_prec(*e, prec::ADD)
                    ));
                }
                s
            }
            ExprKind::Measure { base, unit, arg } => {
                format!("{}[{}]({})", base.text, unit.canonical(), self.expr(*arg))
            }
            ExprKind::MacroCall { name, args } => {
                let args: Vec<String> = args.iter().map(|a| self.expr(*a)).collect();
                format!("{}!({})", name.text, args.join(", "))
            }
            ExprKind::Call { callee, args } => {
                let args: Vec<String> = args
                    .iter()
                    .map(|a| match &a.name {
                        Some(n) => format!("{}: {}", n.text, self.expr(a.value)),
                        None => self.expr(a.value),
                    })
                    .collect();
                format!("{}({})", callee.text, args.join(", "))
            }
            ExprKind::MethodCall {
                recv,
                name,
                type_args,
                args,
            } => {
                let targs = if type_args.is_empty() {
                    String::new()
                } else {
                    let ts: Vec<String> = type_args.iter().map(|t| self.ty(*t)).collect();
                    format!("[{}]", ts.join(", "))
                };
                let args: Vec<String> = args.iter().map(|a| self.expr(*a)).collect();
                format!(
                    "{}.{}{targs}({})",
                    self.expr_prec(*recv, prec::POSTFIX),
                    name.text,
                    args.join(", ")
                )
            }
            ExprKind::Field(base, name) => {
                format!("{}.{}", self.expr_prec(*base, prec::POSTFIX), name.text)
            }
            ExprKind::Index(base, index) => {
                format!(
                    "{}[{}]",
                    self.expr_prec(*base, prec::POSTFIX),
                    self.expr(*index)
                )
            }
            ExprKind::Slice(base, lo, hi) => {
                let bound = |b: &Option<ExprId>| b.map(|e| self.expr(e)).unwrap_or_default();
                format!(
                    "{}[{}..{}]",
                    self.expr_prec(*base, prec::POSTFIX),
                    bound(lo),
                    bound(hi)
                )
            }
            ExprKind::Is(inner, name) => {
                format!("{} is {}", self.expr_prec(*inner, prec::ADD), name.text)
            }
            ExprKind::Array(items) => {
                let items: Vec<String> = items.iter().map(|i| self.expr(*i)).collect();
                format!("[{}]", items.join(", "))
            }
            ExprKind::Quantified {
                q,
                var,
                lo,
                hi,
                body,
            } => {
                let q = match q {
                    Quantifier::Forall => "forall",
                    Quantifier::Exists => "exists",
                };
                format!(
                    "{q} {} in {}..{}: {}",
                    var.text,
                    self.expr_prec(*lo, prec::ADD),
                    self.expr_prec(*hi, prec::ADD),
                    self.expr(*body)
                )
            }
            ExprKind::Splice(inner) => format!("{{{}}}", self.expr(*inner)),
            ExprKind::Lambda { params, ret, body } => {
                let ret = self.ret_text(*ret);
                format!("fn({}){ret}: {}", self.param_text(params), self.expr(*body))
            }
            // Block expressions only appear where statements print them.
            ExprKind::If { .. }
            | ExprKind::Match { .. }
            | ExprKind::For { .. }
            | ExprKind::Unsafe(_)
            | ExprKind::Quote(_) => "<block>".into(),
        }
    }
}

pub(crate) fn escape(text: &str) -> String {
    let mut s = String::new();
    for c in text.chars() {
        match c {
            '\\' => s.push_str("\\\\"),
            '"' => s.push_str("\\\""),
            '{' => s.push_str("\\{"),
            '}' => s.push_str("\\}"),
            '\n' => s.push_str("\\n"),
            '\t' => s.push_str("\\t"),
            '\r' => s.push_str("\\r"),
            c => s.push(c),
        }
    }
    s
}
