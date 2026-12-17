//! The parsed AST: exactly what the source says, before name resolution.
//!
//! Expressions, blocks and type expressions live in arenas inside [`Ast`] and
//! are referred to by typed IDs. Every node keeps its source span.

use veri_diagnostics::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExprId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlockId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TypeExprId(pub u32);

/// A name as written in source, with its span.
#[derive(Clone, Debug, PartialEq)]
pub struct Name {
    pub text: String,
    pub span: Span,
}

/// A comment line. `doc` is true for `##`.
#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    pub text: String,
    pub doc: bool,
    pub span: Span,
}

/// A whole source file.
#[derive(Clone, Debug, Default)]
pub struct Ast {
    pub items: Vec<Item>,
    pub exprs: Vec<Expr>,
    pub blocks: Vec<Block>,
    pub types: Vec<TypeExpr>,
}

impl Ast {
    pub fn expr(&self, id: ExprId) -> &Expr {
        &self.exprs[id.0 as usize]
    }
    pub fn block(&self, id: BlockId) -> &Block {
        &self.blocks[id.0 as usize]
    }
    pub fn ty(&self, id: TypeExprId) -> &TypeExpr {
        &self.types[id.0 as usize]
    }
    pub fn add_expr(&mut self, kind: ExprKind, span: Span) -> ExprId {
        self.exprs.push(Expr { kind, span });
        ExprId(self.exprs.len() as u32 - 1)
    }
    pub fn add_block(&mut self, block: Block) -> BlockId {
        self.blocks.push(block);
        BlockId(self.blocks.len() as u32 - 1)
    }
    pub fn add_type(&mut self, kind: TypeExprKind, span: Span) -> TypeExprId {
        self.types.push(TypeExpr { kind, span });
        TypeExprId(self.types.len() as u32 - 1)
    }
}

/// A top-level declaration.
#[derive(Clone, Debug)]
pub struct Item {
    pub kind: ItemKind,
    pub span: Span,
    /// True when a blank line precedes this item in the source.
    pub blank_before: bool,
}

#[derive(Clone, Debug)]
pub enum ItemKind {
    Fn(FnDecl),
    /// `type Name:` with indented fields.
    Struct {
        name: Name,
        comment: Option<Comment>,
        fields: Vec<Member<Field>>,
    },
    /// `type Name = A(x: i32) or B`.
    Sum {
        name: Name,
        variants: Vec<Variant>,
    },
    /// `type Name = distinct base`.
    Distinct {
        name: Name,
        base: TypeExprId,
    },
    Comment(Comment),
}

#[derive(Clone, Debug)]
pub struct FnDecl {
    pub name: Name,
    pub params: Vec<Param>,
    pub ret: Option<TypeExprId>,
    pub body: BlockId,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: Name,
    pub ty: TypeExprId,
}

/// `name: Type`, used for struct fields and variant fields.
#[derive(Clone, Debug)]
pub struct Field {
    pub name: Name,
    pub ty: TypeExprId,
}

/// A line inside an indented list (struct fields, match arms) that may also
/// hold comment lines.
#[derive(Clone, Debug)]
pub enum Member<T> {
    Item {
        item: T,
        blank_before: bool,
        comment: Option<Comment>,
    },
    Comment {
        comment: Comment,
        blank_before: bool,
    },
}

#[derive(Clone, Debug)]
pub struct Variant {
    pub name: Name,
    /// `None` for a variant written without parentheses.
    pub fields: Option<Vec<Field>>,
}

#[derive(Clone, Debug)]
pub struct TypeExpr {
    pub kind: TypeExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TypeExprKind {
    /// `i32`, `Str`, `Point`, `Option[i32]`, `Result[i32, Str]`.
    Named { name: Name, args: Vec<TypeExprId> },
    /// `[T]`
    Array(TypeExprId),
    /// `()`
    Unit,
}

/// An indented block, or a one-statement block on its header line.
#[derive(Clone, Debug)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub span: Span,
    /// Trailing comment on the header line that opens this block.
    pub header_comment: Option<Comment>,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
    pub blank_before: bool,
    /// Trailing `# comment` on the statement's last line.
    pub comment: Option<Comment>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContractKind {
    Requires,
    Ensures,
    Invariant,
    Decreases,
}

impl ContractKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ContractKind::Requires => "requires",
            ContractKind::Ensures => "ensures",
            ContractKind::Invariant => "invariant",
            ContractKind::Decreases => "decreases",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignOp {
    Set,
    Add,
    Sub,
    Mul,
}

impl AssignOp {
    pub fn as_str(self) -> &'static str {
        match self {
            AssignOp::Set => "=",
            AssignOp::Add => "+=",
            AssignOp::Sub => "-=",
            AssignOp::Mul => "*=",
        }
    }
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    /// `let x = e` or `var x: T = e`.
    Let {
        mutable: bool,
        name: Name,
        ty: Option<TypeExprId>,
        value: ExprId,
    },
    Assign {
        target: ExprId,
        op: AssignOp,
        value: ExprId,
    },
    Expr(ExprId),
    Return(Option<ExprId>),
    Break,
    Continue,
    Assert(ExprId),
    Contract(ContractKind, ExprId),
    Comment(Comment),
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
            BinOp::Or => 1,
            BinOp::And => 2,
            // 3 is `not`
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => 4,
            BinOp::Add | BinOp::Sub => 5,
            BinOp::Mul | BinOp::Div | BinOp::Rem => 6,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quantifier {
    Forall,
    Exists,
}

#[derive(Clone, Debug)]
pub enum StrPiece {
    Text(String),
    Expr(ExprId),
}

/// A call argument: `e` or `name: e`.
#[derive(Clone, Debug)]
pub struct Arg {
    pub name: Option<Name>,
    pub value: ExprId,
}

#[derive(Clone, Debug)]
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

#[derive(Clone, Debug)]
pub enum Pattern {
    /// `Name`, `Name(a, b)` or `Name(field: binding)`; also `Some(x)`.
    Variant {
        name: Name,
        bindings: Option<Vec<Binding>>,
    },
    /// `_`
    Wildcard(Span),
}

/// One name inside a pattern: `field` or `field: binding`.
#[derive(Clone, Debug)]
pub struct Binding {
    pub field: Name,
    pub rename: Option<Name>,
}

#[derive(Clone, Debug)]
pub struct Arm {
    pub pattern: Pattern,
    pub body: BlockId,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Int(u64),
    Float(f64, String),
    Bool(bool),
    Str(Vec<StrPiece>),
    /// `()`
    Unit,
    Name(String),
    Unary(UnaryOp, ExprId),
    Binary(BinOp, ExprId, ExprId),
    /// A chain of two or more comparisons: `a <= b < c`.
    Chain(ExprId, Vec<(BinOp, ExprId)>),
    /// `f(a, b)`, `Point(x: 1)`, `Some(x)`, `i64(x)`.
    Call {
        callee: Name,
        args: Vec<Arg>,
    },
    /// `x.name[T](args)`
    MethodCall {
        recv: ExprId,
        name: Name,
        type_args: Vec<TypeExprId>,
        args: Vec<ExprId>,
    },
    Field(ExprId, Name),
    Index(ExprId, ExprId),
    Array(Vec<ExprId>),
    If {
        branches: Vec<(ExprId, BlockId)>,
        else_block: Option<BlockId>,
    },
    Match {
        scrutinee: ExprId,
        comment: Option<Comment>,
        arms: Vec<Member<Arm>>,
    },
    For {
        kind: ForKind,
        body: BlockId,
    },
    Quantified {
        q: Quantifier,
        var: Name,
        lo: ExprId,
        hi: ExprId,
        body: ExprId,
    },
}
