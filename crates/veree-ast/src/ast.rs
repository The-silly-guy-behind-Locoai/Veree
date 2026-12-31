//! The parsed AST: exactly what the source says, before name resolution.
//!
//! Expressions, blocks and type expressions live in arenas inside [`Ast`] and
//! are referred to by typed IDs. Every node keeps its source span.

use crate::expr::*;
pub use crate::types::*;
use veree_diagnostics::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExprId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlockId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TypeExprId(pub u32);

/// A name as written in source, with its span.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Name {
    pub text: String,
    #[serde(skip)]
    pub span: Span,
}

/// A comment line. `doc` is true for `##`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Comment {
    pub text: String,
    #[serde(default)]
    pub doc: bool,
    #[serde(skip)]
    pub span: Span,
}

/// A whole source file.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Ast {
    #[serde(default)]
    pub items: Vec<Item>,
    #[serde(default)]
    pub exprs: Vec<Expr>,
    #[serde(default)]
    pub blocks: Vec<Block>,
    #[serde(default)]
    pub types: Vec<TypeExpr>,
}

impl Ast {
    /// The word after `@level` on the file's first line, if there is one.
    pub fn level(&self) -> Option<&Name> {
        self.items.iter().find_map(|i| match &i.kind {
            ItemKind::Level(name) => Some(name),
            _ => None,
        })
    }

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
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Item {
    pub kind: ItemKind,
    /// `@linear` and `@must_use` on the lines before a type.
    #[serde(default)]
    pub attrs: Vec<Name>,
    /// `pub`: visible to the files that `use` this one.
    #[serde(default)]
    pub public: bool,
    #[serde(skip)]
    pub span: Span,
    /// True when a blank line precedes this item in the source.
    #[serde(default)]
    pub blank_before: bool,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum ItemKind {
    /// `@level proved`: the file's proof level, on its first line.
    Level(Name),
    /// `module net.http`: the first line of a file that others `use`.
    Module {
        path: Name,
        comment: Option<Comment>,
    },
    /// `use net.http`: makes `http.name` refer to that module's `pub` items.
    Use {
        path: Name,
        comment: Option<Comment>,
    },
    Fn(FnDecl),
    /// `type Name:` with indented fields.
    Struct {
        name: Name,
        /// Type parameters: `type Pair[A, B]:`.
        #[serde(default)]
        params: Vec<Name>,
        /// For each parameter, the states it ranges over, if it is a state
        /// parameter: `type Conn[S: Closed or Open]:`. Empty otherwise.
        #[serde(default)]
        states: Vec<Vec<Name>>,
        comment: Option<Comment>,
        #[serde(default)]
        fields: Vec<Member<Field>>,
    },
    /// `type Name = A(x: i32) or B`.
    Sum {
        name: Name,
        #[serde(default)]
        params: Vec<Name>,
        #[serde(default)]
        variants: Vec<Variant>,
    },
    /// `type Name = distinct base`, or, with `pred`, the refinement type
    /// `type Name = base where pred` (`pred` mentions `self`).
    Distinct {
        name: Name,
        base: TypeExprId,
        pred: Option<ExprId>,
    },
    /// `type usd = unit`: a unit of measure.
    Unit {
        name: Name,
    },
    /// `trait Name:` with indented function signatures and laws.
    Trait {
        name: Name,
        comment: Option<Comment>,
        #[serde(default)]
        members: Vec<Member<TraitItem>>,
    },
    /// `impl Type:` (or `impl Type[A, B]:`) with indented methods, or
    /// `impl Trait for Type:` with the trait's functions.
    Impl {
        target: Name,
        #[serde(default)]
        params: Vec<Name>,
        trait_name: Option<Name>,
        comment: Option<Comment>,
        #[serde(default)]
        fns: Vec<Member<FnDecl>>,
    },
    /// `style name:` with indented properties.
    Style {
        name: Name,
        #[serde(default)]
        lines: Vec<crate::view::StyleLine>,
    },
    /// `theme:` with indented `name: value` lines that styles use as
    /// `theme.name`.
    Theme {
        #[serde(default)]
        lines: Vec<crate::view::StyleLine>,
    },
    /// `view Name(params):`.
    View(crate::view::ViewDecl),
    /// `test "name":` with a block of statements, run by `veree test`.
    Test {
        name: String,
        #[serde(skip)]
        name_span: Span,
        /// `test "name" (seed: i64):` inputs drawn for each run.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        params: Vec<Param>,
        body: BlockId,
    },
    /// `macro name(a, b) = expr` or `macro name(a, b):` with a block:
    /// code that `name!(x, y)` stands for (expanded by veree-macro).
    Macro(MacroDecl),
    /// `extern "name":` with the C library's header, opaque types and
    /// functions, indented.
    Extern {
        /// The library, as written between the quotes.
        library: Name,
        /// `header "file.h"`, the block's first line if it has one.
        header: Option<Name>,
        /// A comment after the `:`.
        comment: Option<Comment>,
        #[serde(default)]
        members: Vec<Member<ExternItem>>,
    },
    Comment(Comment),
}

/// A declaration of an `extern` block.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum ExternItem {
    /// `type Db`: an opaque pointer of the library.
    Type {
        #[serde(default)]
        public: bool,
        name: Name,
    },
    /// `fn name(params) -> Ret`, with `requires` and `trusted` lines in
    /// `decl.body`. `pure` promises that the function has no effect.
    Fn {
        #[serde(default)]
        public: bool,
        #[serde(default)]
        pure: bool,
        decl: FnDecl,
    },
}

/// A macro: its parameters and what a call expands to.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct MacroDecl {
    pub name: Name,
    #[serde(default)]
    pub params: Vec<Name>,
    pub body: MacroBody,
    /// A comment after `= expr` on the same line.
    pub comment: Option<Comment>,
}

/// An expression (`= expr`), used anywhere an expression is; a block of
/// statements (`:`), used as a statement; or `macro fn`: a function from
/// the source text of the arguments to the source text of the code, run
/// at compile time.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum MacroBody {
    Expr(ExprId),
    Block(BlockId),
    Code(FnDecl),
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct FnDecl {
    /// `pub fn` inside an `impl` block. (A top-level function's `pub` is
    /// on its [`Item`].)
    #[serde(default)]
    pub public: bool,
    pub name: Name,
    /// Type parameters: `fn first[T](xs: [T]) -> Option[T]:`.
    #[serde(default)]
    pub type_params: Vec<Name>,
    /// The traits each type parameter must implement, in the same order:
    /// `fn show_all[T: Show](xs: [T])`.
    #[serde(default)]
    pub bounds: Vec<Vec<Name>>,
    #[serde(default)]
    pub params: Vec<Param>,
    pub ret: Option<TypeExprId>,
    /// `! io, diverge`: the effects written in the signature.
    #[serde(default)]
    pub effects: Vec<Name>,
    pub body: BlockId,
}

/// A line of a trait: a function signature or a law.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum TraitItem {
    /// `fn name(params) -> Ret`, without a body; `Self` is the type that
    /// implements the trait.
    Sig {
        name: Name,
        #[serde(default)]
        params: Vec<Param>,
        ret: Option<TypeExprId>,
    },
    /// `law name(params): body`: a `bool` that must hold for all
    /// arguments, in every `impl`.
    Law {
        name: Name,
        #[serde(default)]
        params: Vec<Param>,
        body: BlockId,
    },
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Param {
    pub name: Name,
    /// `&mut self`: a method that changes its receiver.
    #[serde(default)]
    pub mut_self: bool,
    /// `None` for `self`, whose type is the `impl` block's type.
    pub ty: Option<TypeExprId>,
}

/// `name: Type`, used for struct fields and variant fields.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Field {
    pub name: Name,
    pub ty: TypeExprId,
}

/// A line inside an indented list (struct fields, match arms) that may also
/// hold comment lines.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum Member<T> {
    Item {
        item: T,
        #[serde(default)]
        blank_before: bool,
        comment: Option<Comment>,
    },
    Comment {
        comment: Comment,
        #[serde(default)]
        blank_before: bool,
    },
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Variant {
    pub name: Name,
    /// `None` for a variant written without parentheses.
    pub fields: Option<Vec<Field>>,
}

/// An indented block, or a one-statement block on its header line.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Block {
    #[serde(default)]
    pub stmts: Vec<Stmt>,
    #[serde(skip)]
    pub span: Span,
    /// Trailing comment on the header line that opens this block.
    pub header_comment: Option<Comment>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Stmt {
    pub kind: StmtKind,
    #[serde(skip)]
    pub span: Span,
    #[serde(default)]
    pub blank_before: bool,
    /// Trailing `# comment` on the statement's last line.
    pub comment: Option<Comment>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ContractKind {
    Requires,
    Ensures,
    /// `ensures alloc 0`: the function allocates no memory. The
    /// expression is the literal after `alloc`.
    Alloc,
    /// `ensures stack <= N`: a call takes at most N bytes of the stack in
    /// native code. The expression is the literal N.
    Stack,
    Invariant,
    Decreases,
    /// `trusted ensures`, at the start of an `unsafe:` block: assumed by
    /// the prover, checked at runtime.
    Trusted,
}

impl ContractKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ContractKind::Requires => "requires",
            ContractKind::Ensures => "ensures",
            ContractKind::Alloc => "ensures alloc",
            ContractKind::Stack => "ensures stack <=",
            ContractKind::Invariant => "invariant",
            ContractKind::Decreases => "decreases",
            ContractKind::Trusted => "trusted ensures",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum StmtKind {
    /// `let x = e` or `var x: T = e`.
    Let {
        #[serde(default)]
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
    /// `examples:` with one `bool` expression per line, after a function's
    /// `requires` and `ensures`.
    Examples(BlockId),
    /// `scope:`: a block that waits for every task spawned in it.
    Scope(BlockId),
    /// `spawn:`: a task, inside a `scope:` block.
    Spawn(BlockId),
    Comment(Comment),
}
