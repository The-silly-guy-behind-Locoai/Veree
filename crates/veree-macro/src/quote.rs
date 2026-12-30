//! `quote:` blocks and `Syntax` values. A `Syntax` value is the parser's
//! tree as `veree ast` prints it, one node per line: the line's first word
//! is its `kind`, the rest its `text`, and the lines indented under it
//! its `kids`. Each `quote:` is replaced, before checking, by the
//! `Syntax(kind: ..., text: ..., kids: [...])` value of its code, with
//! the trees its `{x}` give put in.

use veree_ast::syntax::{SYNTAX_TYPE, Tree};
use veree_ast::*;
use veree_diagnostics::Span;

/// Replace every `quote:` of the file by its `Syntax` value.
pub fn lower(ast: &mut Ast) {
    // The parser refuses a quote inside another, so each is lowered on
    // its own.
    for i in 0..ast.exprs.len() {
        if let ExprKind::Quote(body) = ast.exprs[i].kind {
            let span = ast.exprs[i].span;
            let tree = Tree::of_block(ast, body);
            let mut splices = parts::splices(ast, body).into_iter();
            let value = build(ast, &tree, &mut splices, span);
            ast.exprs[i].kind = ast.expr(value).kind.clone();
        }
    }
}

/// The expression making `node`, with each `Splice` node replaced by a
/// copy of the next spliced value.
fn build(
    ast: &mut Ast,
    node: &Tree,
    splices: &mut impl Iterator<Item = ExprId>,
    span: Span,
) -> ExprId {
    if node.kind == "Splice"
        && let Some(e) = splices.next()
    {
        let at = ast.expr(e).span;
        let clone = Name {
            text: "clone".into(),
            span: at,
        };
        let call = ExprKind::MethodCall {
            recv: e,
            name: clone,
            type_args: vec![],
            args: vec![],
        };
        return ast.add_expr(call, at);
    }
    let kids: Vec<ExprId> = node
        .kids
        .iter()
        .map(|k| build(ast, k, splices, span))
        .collect();
    let text =
        |ast: &mut Ast, s: &str| ast.add_expr(ExprKind::Str(vec![StrPiece::Text(s.into())]), span);
    let kind = text(ast, &node.kind);
    let words = text(ast, &node.text);
    let kids = ast.add_expr(ExprKind::Array(kids), span);
    let arg = |name: &str, value| Arg {
        name: Some(Name {
            text: name.into(),
            span,
        }),
        value,
    };
    let call = ExprKind::Call {
        callee: Name {
            text: SYNTAX_TYPE.into(),
            span,
        },
        args: vec![arg("kind", kind), arg("text", words), arg("kids", kids)],
    };
    ast.add_expr(call, span)
}
