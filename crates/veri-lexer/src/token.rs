use veri_diagnostics::Span;

/// One token with its source span.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// A piece of a string literal: plain text, or an interpolated expression
/// `{...}` already split into tokens.
#[derive(Clone, Debug, PartialEq)]
pub enum StrPart {
    Text(String),
    Code(Vec<Token>, Span),
}

#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    Ident(String),
    Int(u64),
    /// A float literal: its value and its exact source text.
    Float(f64, String),
    Str(Vec<StrPart>),
    /// A comment. `doc` is true for `##` comments. `text` excludes the `#`s.
    Comment {
        text: String,
        doc: bool,
    },
    Keyword(Keyword),

    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Colon,
    Dot,
    DotDot,
    Arrow,
    Eq,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    EqEq,
    NotEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    Bang,
    Question,
    PlusPlus,
    MinusMinus,
    Underscore,

    Newline,
    Indent,
    Dedent,
    Eof,
}

macro_rules! keywords {
    ($($variant:ident = $text:literal,)*) => {
        /// The 34 keywords of the full language. Phase 1 uses some of them; the
        /// rest are reserved so that programs written today keep working later.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Keyword { $($variant,)* }

        impl Keyword {
            pub fn from_word(s: &str) -> Option<Keyword> {
                match s { $($text => Some(Keyword::$variant),)* _ => None }
            }

            pub fn as_str(self) -> &'static str {
                match self { $(Keyword::$variant => $text,)* }
            }
        }
    };
}

keywords! {
    Fn = "fn", Type = "type", Trait = "trait", Impl = "impl", Module = "module",
    Use = "use", Pub = "pub", Let = "let", Var = "var", If = "if", Elif = "elif",
    Else = "else", Match = "match", For = "for", In = "in", Return = "return",
    Break = "break", Continue = "continue", And = "and", Or = "or", Not = "not",
    Is = "is", Requires = "requires", Ensures = "ensures", Invariant = "invariant",
    Decreases = "decreases", Lemma = "lemma", Law = "law", Ghost = "ghost",
    By = "by", Test = "test", Assert = "assert", Unsafe = "unsafe", View = "view",
}

impl Keyword {
    /// Keywords that phase 1 reserves but does not give a meaning yet.
    pub fn is_reserved_only(self) -> bool {
        use Keyword::*;
        matches!(
            self,
            Trait
                | Impl
                | Module
                | Use
                | Pub
                | Is
                | Lemma
                | Law
                | Ghost
                | By
                | Test
                | Unsafe
                | View
        )
    }
}

impl TokenKind {
    /// How the token looks in source, for error messages.
    pub fn describe(&self) -> String {
        use TokenKind::*;
        match self {
            Ident(name) => format!("name `{name}`"),
            Int(_) | Float(..) => "a number".into(),
            Str(_) => "a string".into(),
            Comment { .. } => "a comment".into(),
            Keyword(k) => format!("`{}`", k.as_str()),
            Newline => "end of line".into(),
            Indent => "an indented block".into(),
            Dedent => "the end of the block".into(),
            Eof => "end of file".into(),
            other => format!("`{}`", other.punct_text()),
        }
    }

    /// Source text of a punctuation token (empty for other tokens).
    pub fn punct_text(&self) -> &'static str {
        use TokenKind::*;
        match self {
            LParen => "(",
            RParen => ")",
            LBracket => "[",
            RBracket => "]",
            LBrace => "{",
            RBrace => "}",
            Comma => ",",
            Colon => ":",
            Dot => ".",
            DotDot => "..",
            Arrow => "->",
            Eq => "=",
            PlusEq => "+=",
            MinusEq => "-=",
            StarEq => "*=",
            SlashEq => "/=",
            PercentEq => "%=",
            Plus => "+",
            Minus => "-",
            Star => "*",
            Slash => "/",
            Percent => "%",
            EqEq => "==",
            NotEq => "!=",
            Lt => "<",
            LtEq => "<=",
            Gt => ">",
            GtEq => ">=",
            Bang => "!",
            Question => "?",
            PlusPlus => "++",
            MinusMinus => "--",
            Underscore => "_",
            _ => "",
        }
    }
}
