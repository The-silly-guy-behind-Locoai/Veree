//! The typed AST, produced by the checker and read by the backends.
//!
//! Names are resolved: locals are slots ([`LocalId`]) in their function,
//! calls point at a [`FnId`], fields and variants are indices. Every
//! expression has a [`Ty`]. Statements are expressions of type `()` or `!`.

mod level;
mod program;

pub use level::Level;

use veri_diagnostics::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TExprId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FnId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TypeId(pub u32);

/// A type. Option and Result are built in: `None`/`Ok` are tag 0 and
/// `Some`/`Err` are tag 1, each with one field.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    I32,
    I64,
    F64,
    Bool,
    Str,
    Unit,
    /// The type of `return`, `break`, `continue` and a `for:` loop without
    /// `break`. It fits wherever any type is expected.
    Never,
    Array(Box<Ty>),
    Option(Box<Ty>),
    Result(Box<Ty>, Box<Ty>),
    Struct(TypeId),
    Sum(TypeId),
    Distinct(TypeId),
    /// A number with a unit of measure: the base (i32, i64 or f64) and each
    /// unit with its power, sorted by name, no power zero. Never reaches a
    /// backend: the checker erases units when it is done.
    Measure(Box<Ty>, Vec<(String, i32)>),
    /// `Secret[T]`: a value that must not leak through a branch, an index,
    /// a loop bound or `print`. Never reaches a backend: the checker erases
    /// it to `T` when it is done.
    Secret(Box<Ty>),
    /// A state of a state type, as its type argument: `Open` in
    /// `Conn[Open]`. Never the type of a value.
    State(String),
    /// A type parameter, inside a generic function or type while its body
    /// is checked. Never reaches a backend: generic code is copied with
    /// concrete types for each use.
    Param(String),
    /// Stands in after an error, to avoid follow-on errors. Never reaches
    /// a backend.
    Error,
}

impl Ty {
    pub fn is_int(&self) -> bool {
        matches!(self, Ty::I32 | Ty::I64)
    }
    /// A number, with or without a unit.
    pub fn is_numeric(&self) -> bool {
        matches!(self, Ty::I32 | Ty::I64 | Ty::F64 | Ty::Measure(..))
    }
    /// The number type without its unit.
    pub fn plain(&self) -> &Ty {
        match self {
            Ty::Measure(base, _) => base,
            other => other,
        }
    }
    /// Never or Error: types that fit anywhere.
    pub fn is_bottom(&self) -> bool {
        matches!(self, Ty::Never | Ty::Error)
    }
}

#[derive(Clone, Debug)]
pub struct FieldDef {
    pub name: String,
    pub ty: Ty,
}

#[derive(Clone, Debug)]
pub struct VariantDef {
    pub name: String,
    pub fields: Vec<FieldDef>,
}

#[derive(Clone, Debug)]
pub enum TypeDef {
    Struct {
        name: String,
        fields: Vec<FieldDef>,
    },
    Sum {
        name: String,
        variants: Vec<VariantDef>,
    },
    Distinct {
        name: String,
        base: Ty,
        /// Set for a refinement type (`type Percent = i64 where self <=
        /// 100`): a value of the base type becomes one where it is
        /// expected, after its predicate is checked, and a value of it is
        /// read as the base type.
        refine: Option<Refinement>,
    },
}

/// The fact a refinement type adds to its base type.
#[derive(Clone, Debug)]
pub struct Refinement {
    /// The predicate as a function from the base type (`self`) to bool.
    pub pred: FnId,
    /// Its source text, for messages.
    pub text: String,
}

impl TypeDef {
    pub fn name(&self) -> &str {
        match self {
            TypeDef::Struct { name, .. }
            | TypeDef::Sum { name, .. }
            | TypeDef::Distinct { name, .. } => name,
        }
    }
}

/// A runtime check, named by the expression it belongs to. The prover
/// says which checks can never fail; a backend may then leave them out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Check {
    /// The trap of an operation: integer overflow and division by zero
    /// (`Arith`, `Neg`, an op-assignment's `Assign`), or bounds (`Index`,
    /// `Slice`).
    Op(TExprId),
    /// The bounds of the element a for-each loop reads, by its array
    /// expression.
    Element(TExprId),
    /// A contract clause (`requires`, `ensures`, `invariant`,
    /// `decreases`, `assert`), by its condition, at every place it runs.
    Contract(TExprId),
    /// The predicate of a refinement type, by its `Refine` expression.
    Refine(TExprId),
}

/// A whole checked program.
#[derive(Clone, Debug, Default)]
pub struct TProgram {
    pub types: Vec<TypeDef>,
    /// Struct types whose values move although they hold no array:
    /// copies of state types.
    pub moves: std::collections::BTreeSet<TypeId>,
    /// `@linear` types: every value is used up exactly once.
    pub linear: std::collections::BTreeSet<TypeId>,
    /// `@must_use` types: a value cannot be ignored as a statement.
    pub must_use: std::collections::BTreeSet<TypeId>,
    /// Types as written, for parameters and fields whose types the checker
    /// erased (`Secret[T]` became `T`), so that values can be written back
    /// as source: by function name, and by type with one list per variant.
    pub written_params: std::collections::BTreeMap<String, Vec<Ty>>,
    pub written_fields: std::collections::BTreeMap<TypeId, Vec<Vec<Ty>>>,
    pub fns: Vec<TFn>,
    pub exprs: Vec<TExpr>,
    pub main: Option<FnId>,
    /// Copies of generic types that still mention type parameters. They
    /// exist only for checking generic bodies; backends skip them.
    pub open_types: Vec<TypeId>,
    /// One function per trait law and `impl`: it must return `true` for
    /// all arguments. Laws are proved, never run.
    pub laws: Vec<TLaw>,
}

/// Law `name` of trait `trait_name` for type `ty_name`.
#[derive(Clone, Debug)]
pub struct TLaw {
    pub name: String,
    pub trait_name: String,
    pub ty_name: String,
    pub func: FnId,
    /// The law's source text.
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Local {
    pub name: String,
    pub ty: Ty,
    pub mutable: bool,
}

/// A contract clause or assertion: its condition, its source text for
/// error messages, and where it is.
#[derive(Clone, Debug)]
pub struct TContract {
    pub cond: TExprId,
    pub text: String,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct TFn {
    pub name: String,
    pub params: Vec<LocalId>,
    pub ret: Ty,
    /// Every local of the function, including parameters, loop variables,
    /// pattern bindings, the `result` slot and `old(...)` slots.
    pub locals: Vec<Local>,
    pub requires: Vec<TContract>,
    pub ensures: Vec<TContract>,
    /// `old(e)` values: each local is set to its expression on entry,
    /// after `requires` is checked.
    pub olds: Vec<(LocalId, TExprId)>,
    /// The slot that `result` reads in `ensures`.
    pub result: LocalId,
    pub body: TExprId,
    pub span: Span,
    /// What the function does besides computing its result, sorted:
    /// `diverge` (may run forever) and `io` (prints). Empty when pure.
    pub effects: Vec<String>,
    /// How each parameter is passed, in order.
    pub modes: Vec<ParamMode>,
    /// `ensures alloc 0`, where it is written.
    pub no_alloc: Option<Span>,
    /// The proof level of the module the function is written in.
    pub level: Level,
}

/// How a parameter is passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamMode {
    /// `x: T`: the function owns the value (a copy, or a moved array).
    Owned,
    /// `x: &T` or `self`: lent to the call, read only.
    Shared,
    /// `x: &mut T` or `&mut self`: lent to the call, which may change its
    /// contents; the caller sees the changes.
    Mut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArithOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Debug)]
pub enum TInterp {
    Text(String),
    Value(TExprId),
}

#[derive(Clone, Debug)]
pub enum TLoop {
    Forever,
    While(TExprId),
    Each {
        var: LocalId,
        array: TExprId,
    },
    Range {
        var: LocalId,
        lo: TExprId,
        hi: TExprId,
    },
}

/// A match pattern: a tag (variant index; for Option and Result see [`Ty`])
/// with field bindings, or `_`.
#[derive(Clone, Debug)]
pub enum TPattern {
    Tag {
        tag: u32,
        bindings: Vec<(u32, LocalId)>,
    },
    Wildcard,
}

#[derive(Clone, Debug)]
pub struct TArm {
    pub pattern: TPattern,
    pub body: TExprId,
}

#[derive(Clone, Debug)]
pub struct TExpr {
    pub kind: TExprKind,
    pub ty: Ty,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TExprKind {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Unit,
    Interp(Vec<TInterp>),
    Local(LocalId),
    Call(FnId, Vec<TExprId>),
    Print(TExprId),
    Neg(TExprId),
    Not(TExprId),
    /// Arithmetic on two operands of the expression's own type.
    Arith(ArithOp, TExprId, TExprId),
    Compare(CmpOp, TExprId, TExprId),
    /// `a < b <= c`: operands and the operators between them.
    Chain(Vec<TExprId>, Vec<CmpOp>),
    And(TExprId, TExprId),
    Or(TExprId, TExprId),
    Array(Vec<TExprId>),
    Index(TExprId, TExprId),
    /// Length of an array, or of a string in bytes.
    Len(TExprId),
    /// `xs[lo..hi]` of an array or string: a new value. A missing bound is
    /// the start or the end.
    Slice(TExprId, Option<TExprId>, Option<TExprId>),
    /// `xs.push(v)`: append to the array (shared by every alias).
    Push(TExprId, TExprId),
    /// `xs.pop()`: remove and return the last element, or `None`.
    Pop(TExprId),
    /// `Str.join(parts, sep)`.
    Join(TExprId, TExprId),
    /// `e is Variant`: whether `e` has this tag.
    Is(TExprId, u32),
    /// `a implies b`, which is `not a or b`; only in contracts.
    Implies(TExprId, TExprId),
    Field(TExprId, u32),
    /// A struct value; fields in declaration order.
    Struct(Vec<TExprId>),
    /// A variant of a sum type, Option or Result: tag and fields.
    Variant(u32, Vec<TExprId>),
    /// Wrap a value in a distinct type. No runtime effect.
    Wrap(TExprId),
    /// `.raw` of a distinct value, or a refinement type's value read as its
    /// base type. No runtime effect.
    Unwrap(TExprId),
    /// A value of the base type becoming the expression's refinement type:
    /// its predicate is checked.
    Refine(TExprId),
    /// `x.clone()`: a deep copy, with new arrays.
    Clone(TExprId),
    /// `steps` in a contract: the loop iterations started and calls made
    /// since the function was entered, callees' steps included.
    Steps,
    /// `a.ct_eq(b)`: equality of two secrets (or a secret and a plain
    /// value) that takes the same time whatever the contents.
    CtEq(TExprId, TExprId),
    /// `a.near(b, tolerance)` on floats: `|a - b| <= tolerance`.
    Near(TExprId, TExprId, TExprId),
    /// Lossless numeric conversion to the expression's type.
    Convert(TExprId),
    /// `x.try_into[T]()`: `Some` if the value fits in T.
    TryInto(TExprId),
    /// Statements in order. The value is the last one's, unless the block's
    /// type is `()`.
    Block(Vec<TExprId>),
    /// `if`/`elif` branches (condition, block) and an optional `else`.
    /// When the `if` has type `()`, branch values are discarded.
    If(Vec<(TExprId, TExprId)>, Option<TExprId>),
    Match(TExprId, Vec<TArm>),
    Loop {
        kind: TLoop,
        invariants: Vec<TContract>,
        decreases: Option<TContract>,
        body: TExprId,
    },
    Let(LocalId, TExprId),
    /// Assignment to a place (a local, field or index expression). `op` is
    /// `None` for plain `=`.
    Assign(TExprId, Option<ArithOp>, TExprId),
    Return(Option<TExprId>),
    Break,
    Continue,
    Assert(TContract),
    Quantified {
        forall: bool,
        var: LocalId,
        lo: TExprId,
        hi: TExprId,
        body: TExprId,
    },
    /// Placeholder after an error. Never reaches a backend.
    Error,
}
