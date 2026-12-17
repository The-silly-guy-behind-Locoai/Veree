//! Expressions on one line, with only the parentheses that are needed.

use crate::printer::Printer;
use veri_ast::*;

/// Precedence of an expression as printed; higher binds tighter.
fn precedence(kind: &ExprKind) -> u8 {
    match kind {
        ExprKind::Quantified { .. } => 0,
        ExprKind::Binary(op, ..) => op.precedence(),
        ExprKind::Unary(UnaryOp::Not, _) => 3,
        ExprKind::Chain(..) => 4,
        ExprKind::Unary(UnaryOp::Neg, _) => 7,
        _ => 8,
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
            ExprKind::Unary(UnaryOp::Not, inner) => format!("not {}", self.expr_prec(*inner, 3)),
            ExprKind::Unary(UnaryOp::Neg, inner) => {
                let inner_is_neg =
                    matches!(self.ast.expr(*inner).kind, ExprKind::Unary(UnaryOp::Neg, _));
                if inner_is_neg {
                    format!("-({})", self.expr(*inner))
                } else {
                    format!("-{}", self.expr_prec(*inner, 7))
                }
            }
            ExprKind::Binary(op, l, r) => {
                let p = op.precedence();
                let left_min = if op.is_comparison() { p + 1 } else { p };
                format!(
                    "{} {} {}",
                    self.expr_prec(*l, left_min),
                    op.as_str(),
                    self.expr_prec(*r, p + 1)
                )
            }
            ExprKind::Chain(first, rest) => {
                let mut s = self.expr_prec(*first, 5);
                for (op, e) in rest {
                    s.push_str(&format!(" {} {}", op.as_str(), self.expr_prec(*e, 5)));
                }
                s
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
                    self.expr_prec(*recv, 8),
                    name.text,
                    args.join(", ")
                )
            }
            ExprKind::Field(base, name) => format!("{}.{}", self.expr_prec(*base, 8), name.text),
            ExprKind::Index(base, index) => {
                format!("{}[{}]", self.expr_prec(*base, 8), self.expr(*index))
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
                    self.expr_prec(*lo, 5),
                    self.expr_prec(*hi, 5),
                    self.expr(*body)
                )
            }
            // Block expressions only appear where statements print them.
            ExprKind::If { .. } | ExprKind::Match { .. } | ExprKind::For { .. } => "<block>".into(),
        }
    }
}

fn escape(text: &str) -> String {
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
