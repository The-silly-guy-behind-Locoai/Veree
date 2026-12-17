use super::*;

fn kinds(src: &str) -> Vec<TokenKind> {
    let (tokens, diags) = lex(src);
    assert!(diags.is_empty(), "unexpected errors: {diags:?}");
    tokens.into_iter().map(|t| t.kind).collect()
}

fn errors(src: &str) -> Vec<&'static str> {
    lex(src).1.into_iter().map(|d| d.code.id).collect()
}

#[test]
fn indentation_becomes_indent_and_dedent() {
    use TokenKind::*;
    let k = kinds("if a:\n    b\nc\n");
    assert_eq!(
        k,
        vec![
            Keyword(crate::Keyword::If),
            Ident("a".into()),
            Colon,
            Newline,
            Indent,
            Ident("b".into()),
            Newline,
            Dedent,
            Ident("c".into()),
            Newline,
            Eof
        ]
    );
}

#[test]
fn blank_lines_and_brackets_are_ignored() {
    use TokenKind::*;
    let k = kinds("f(1,\n        2)\n\n\nx\n");
    assert_eq!(
        k,
        vec![
            Ident("f".into()),
            LParen,
            Int(1),
            Comma,
            Int(2),
            RParen,
            Newline,
            Ident("x".into()),
            Newline,
            Eof
        ]
    );
}

#[test]
fn range_is_not_a_float() {
    use TokenKind::*;
    assert_eq!(kinds("0..n")[..3], [Int(0), DotDot, Ident("n".into())]);
    assert_eq!(kinds("1.5")[0], Float(1.5, "1.5".into()));
}

#[test]
fn string_interpolation_is_split() {
    let k = kinds("\"a {n + 1} b\"");
    let TokenKind::Str(parts) = &k[0] else {
        panic!("expected string")
    };
    assert_eq!(parts.len(), 3);
    assert!(matches!(&parts[1], StrPart::Code(t, _) if t.len() == 3));
}

#[test]
fn errors_are_reported() {
    assert_eq!(errors("fn f():\n\tx\n"), vec!["V0001"]);
    assert_eq!(errors("if a:\n      b\n"), vec!["V0002"]);
    assert_eq!(errors("\"abc\n"), vec!["V0004"]);
    assert_eq!(errors("\"\\q\""), vec!["V0005"]);
    assert_eq!(errors("99999999999999999999"), vec!["V0006"]);
    assert_eq!(errors("\"{\""), vec!["V0007"]);
    assert_eq!(errors("a @ b"), vec!["V0003"]);
}

#[test]
fn comment_line_closes_blocks() {
    use TokenKind::*;
    let k = kinds("if a:\n    b\n# c\nd\n");
    let dedent = k.iter().position(|t| *t == Dedent).unwrap();
    assert!(matches!(k[dedent + 1], Comment { .. }));
}
