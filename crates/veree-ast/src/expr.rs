//! Expressions of the parsed AST.

use crate::ast::{BlockId, Comment, ExprId, Member, Name, TypeExprId};
use veree_diagnostics::Span;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Expr {
    pub kind: ExprKind,
    #[serde(skip)]
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum UnaryOp {
    Neg,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    /// `a implies b`, only in contracts.
    Implies,
}

/// Binding strength of each level of the grammar; higher binds tighter.
pub mod prec {
    pub const QUANTIFIER: u8 = 0;
    pub const IMPLIES: u8 = 1;
    pub const OR: u8 = 2;
    pub const AND: u8 = 3;
    pub const NOT: u8 = 4;
    /// Comparisons, chains and `is`.
    pub const CMP: u8 = 5;
    pub const ADD: u8 = 6;
    pub const MUL: u8 = 7;
    pub const NEG: u8 = 8;
    /// Calls, fields, indexing and atoms.
    pub const POSTFIX: u8 = 9;
}

impl BinOp {
    pub fn as_str(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Rem => "%",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::And => "and",
            BinOp::Or => "or",
            BinOp::Implies => "implies",
        }
    }

    pub fn is_comparison(self) -> bool {
        matches!(
            self,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
        )
    }

    /// Binding strength; higher binds tighter.
    pub fn precedence(self) -> u8 {
        match self {
            BinOp::Implies => prec::IMPLIES,
            BinOp::Or => prec::OR,
            BinOp::And => prec::AND,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => prec::CMP,
            BinOp::Add | BinOp::Sub => prec::ADD,
            BinOp::Mul | BinOp::Div | BinOp::Rem => prec::MUL,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Quantifier {
    Forall,
    Exists,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum StrPiece {
    Text(String),
    Expr(ExprId),
}

/// A call argument: `e` or `name: e`.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Arg {
    pub name: Option<Name>,
    pub value: ExprId,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum ForKind {
    /// `for:`
    Forever,
    /// `for cond:`
    While(ExprId),
    /// `for x in xs:`
    Each { var: Name, iter: ExprId },
    /// `for i in a..b:`
    Range { var: Name, lo: ExprId, hi: ExprId },
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum Pattern {
    /// `Name`, `Name(a, b)` or `Name(field: binding)`; also `Some(x)`.
    Variant {
        name: Name,
        bindings: Option<Vec<Binding>>,
    },
    /// `_`
    Wildcard(#[serde(skip)] Span),
}

/// One name inside a pattern: `field` or `field: binding`.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Binding {
    pub field: Name,
    pub rename: Option<Name>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Arm {
    pub pattern: Pattern,
    pub body: BlockId,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum ExprKind {
    Int(u64),
    Float(f64, String),
    Bool(bool),
    Str(Vec<StrPiece>),
    /// `()`
    Unit,
    Name(String),
    Unary(UnaryOp, ExprId),
    /// `&x` or `&mut x`: an argument lent to a call.
    Borrow {
        #[serde(default)]
        mutable: bool,
        inner: ExprId,
    },
    Binary(BinOp, ExprId, ExprId),
    /// A chain of two or more comparisons: `a <= b < c`.
    Chain(ExprId, Vec<(BinOp, ExprId)>),
    /// `f(a, b)`, `Point(x: 1)`, `Some(x)`, `i64(x)`.
    Call {
        callee: Name,
        #[serde(default)]
        args: Vec<Arg>,
    },
    /// `f64[m](x)`: a plain number given a unit.
    Measure {
        base: Name,
        unit: crate::ast::UnitExpr,
        arg: ExprId,
    },
    /// `x.name[T](args)`
    MethodCall {
        recv: ExprId,
        name: Name,
        #[serde(default)]
        type_args: Vec<TypeExprId>,
        #[serde(default)]
        args: Vec<ExprId>,
    },
    Field(ExprId, Name),
    Index(ExprId, ExprId),
    /// `xs[lo..hi]`, where either bound may be left out.
    Slice(ExprId, Option<ExprId>, Option<ExprId>),
    /// `e is Variant`: true when `e` is that variant.
    Is(ExprId, Name),
    Array(Vec<ExprId>),
    If {
        #[serde(default)]
        branches: Vec<(ExprId, BlockId)>,
        else_block: Option<BlockId>,
    },
    Match {
        scrutinee: ExprId,
        comment: Option<Comment>,
        #[serde(default)]
        arms: Vec<Member<Arm>>,
    },
    For {
        kind: ForKind,
        body: BlockId,
    },
    /// `unsafe:` and a block that starts with `trusted ensures` lines:
    /// code the prover does not look into, assuming those lines instead.
    Unsafe(BlockId),
    /// `quote:` and a block: the tree of the code written there as a
    /// `Syntax` value (one expression's tree when the block is one
    /// expression), with each `{x}` in it replaced by the value of `x`.
    /// Replaced by `Syntax(...)` values before checking.
    Quote(BlockId),
    /// `{x}` in a `quote:` block: the `Syntax` value `x` put in the tree.
    Splice(ExprId),
    Quantified {
        q: Quantifier,
        var: Name,
        lo: ExprId,
        hi: ExprId,
        body: ExprId,
    },
    /// `name!(a, b)` or `alias.name!(a, b)`: a macro call, replaced by
    /// what the macro stands for before checking.
    MacroCall {
        name: Name,
        #[serde(default)]
        args: Vec<ExprId>,
    },
    /// `fn(x: i64) -> i64: x * k`: a function value. Its body is one
    /// expression; the names it uses from around it are copied in when the
    /// value is made.
    Lambda {
        #[serde(default)]
        params: Vec<crate::ast::Param>,
        ret: Option<TypeExprId>,
        body: ExprId,
    },
}
