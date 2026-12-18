//! The parsed AST: exactly what the source says, before name resolution.
//!
//! Expressions, blocks and type expressions live in arenas inside [`Ast`] and
//! are referred to by typed IDs. Every node keeps its source span.

use crate::expr::*;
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
#[derive(Clone, Debug)]
pub struct Item {
    pub kind: ItemKind,
    /// `@linear` and `@must_use` on the lines before a type.
    pub attrs: Vec<Name>,
    /// `pub`: visible to the files that `use` this one.
    pub public: bool,
    pub span: Span,
    /// True when a blank line precedes this item in the source.
    pub blank_before: bool,
}

#[derive(Clone, Debug)]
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
        params: Vec<Name>,
        /// For each parameter, the states it ranges over, if it is a state
        /// parameter: `type Conn[S: Closed or Open]:`. Empty otherwise.
        states: Vec<Vec<Name>>,
        comment: Option<Comment>,
        fields: Vec<Member<Field>>,
    },
    /// `type Name = A(x: i32) or B`.
    Sum {
        name: Name,
        params: Vec<Name>,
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
        members: Vec<Member<TraitItem>>,
    },
    /// `impl Type:` (or `impl Type[A, B]:`) with indented methods, or
    /// `impl Trait for Type:` with the trait's functions.
    Impl {
        target: Name,
        params: Vec<Name>,
        trait_name: Option<Name>,
        comment: Option<Comment>,
        fns: Vec<Member<FnDecl>>,
    },
    /// `style name:` with indented properties.
    Style {
        name: Name,
        lines: Vec<crate::view::StyleLine>,
    },
    /// `view Name(params):`.
    View(crate::view::ViewDecl),
    /// `test "name":` with a block of statements, run by `veri test`.
    Test {
        name: String,
        name_span: Span,
        body: BlockId,
    },
    Comment(Comment),
}

#[derive(Clone, Debug)]
pub struct FnDecl {
    /// `pub fn` inside an `impl` block. (A top-level function's `pub` is
    /// on its [`Item`].)
    pub public: bool,
    pub name: Name,
    /// Type parameters: `fn first[T](xs: [T]) -> Option[T]:`.
    pub type_params: Vec<Name>,
    /// The traits each type parameter must implement, in the same order:
    /// `fn show_all[T: Show](xs: [T])`.
    pub bounds: Vec<Vec<Name>>,
    pub params: Vec<Param>,
    pub ret: Option<TypeExprId>,
    /// `! io, diverge`: the effects written in the signature.
    pub effects: Vec<Name>,
    pub body: BlockId,
}

/// A line of a trait: a function signature or a law.
#[derive(Clone, Debug)]
pub enum TraitItem {
    /// `fn name(params) -> Ret`, without a body; `Self` is the type that
    /// implements the trait.
    Sig {
        name: Name,
        params: Vec<Param>,
        ret: Option<TypeExprId>,
    },
    /// `law name(params): body`: a `bool` that must hold for all
    /// arguments, in every `impl`.
    Law {
        name: Name,
        params: Vec<Param>,
        body: BlockId,
    },
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: Name,
    /// `&mut self`: a method that changes its receiver.
    pub mut_self: bool,
    /// `None` for `self`, whose type is the `impl` block's type.
    pub ty: Option<TypeExprId>,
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
    /// `&T` or `&mut T`: a borrowed parameter.
    Ref { mutable: bool, inner: TypeExprId },
    /// `f64[m/s]`: a number with a unit of measure.
    Measure { base: Name, unit: UnitExpr },
    /// `()`
    Unit,
}

/// A unit of measure as written: each name with its power, negative
/// after `/`. `kg*m/s^2` is `[(kg, 1), (m, 1), (s, -2)]`; `1/s` is
/// `[(s, -1)]`.
#[derive(Clone, Debug)]
pub struct UnitExpr {
    pub factors: Vec<(Name, i32)>,
    pub span: Span,
}

impl UnitExpr {
    /// The unit in its one written form: names in alphabetical order,
    /// powers summed, positive powers before `/`: `kg*m/s^2`, `1/s`.
    pub fn canonical(&self) -> String {
        let mut powers: std::collections::BTreeMap<&str, i32> = Default::default();
        for (n, p) in &self.factors {
            *powers.entry(n.text.as_str()).or_default() += p;
        }
        if powers.values().all(|p| *p == 0) {
            // It cancels out, which the checker reports: keep it as written.
            return unit_text(self.factors.iter().map(|(n, p)| (n.text.clone(), *p)));
        }
        unit_text(powers.into_iter().map(|(n, p)| (n.to_string(), p)))
    }
}

/// `kg*m/s^2` from names and powers, in the given order.
pub fn unit_text(powers: impl IntoIterator<Item = (String, i32)>) -> String {
    let part = |n: &str, p: i32| {
        if p == 1 {
            n.to_string()
        } else {
            format!("{n}^{p}")
        }
    };
    let (mut up, mut down) = (Vec::new(), Vec::new());
    for (n, p) in powers {
        if p > 0 {
            up.push(part(&n, p));
        } else if p < 0 {
            down.push(part(&n, -p));
        }
    }
    let top = if up.is_empty() {
        "1".to_string()
    } else {
        up.join("*")
    };
    if down.is_empty() {
        top
    } else {
        format!("{top}/{}", down.join("/"))
    }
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
    /// `ensures alloc 0`: the function allocates no memory. The
    /// expression is the literal after `alloc`.
    Alloc,
    Invariant,
    Decreases,
}

impl ContractKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ContractKind::Requires => "requires",
            ContractKind::Ensures => "ensures",
            ContractKind::Alloc => "ensures alloc",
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
    /// `examples:` with one `bool` expression per line, after a function's
    /// `requires` and `ensures`.
    Examples(BlockId),
    /// `scope:`: a block that waits for every task spawned in it.
    Scope(BlockId),
    /// `spawn:`: a task, inside a `scope:` block.
    Spawn(BlockId),
    Comment(Comment),
}
