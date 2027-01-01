//! The typed AST, produced by the checker and read by the backends.
//!
//! Names are resolved: locals are slots ([`LocalId`]) in their function,
//! calls point at a [`FnId`], fields and variants are indices. Every
//! expression has a [`Ty`]. Statements are expressions of type `()` or `!`.

pub mod bits;
mod closure;
mod level;
pub mod outside;
mod program;
pub mod system;
pub mod task;
mod text;
mod typedef;
pub mod view;

/// The trap message of `todo()`.
pub const TODO_REACHED: &str = "todo() reached: this code is not written yet";

pub use bits::BitOp;
pub use closure::Closure;
pub use level::Level;
pub use system::SysOp;
pub use task::TaskOp;
pub use text::TextOp;
pub use typedef::{FieldDef, Refinement, TypeDef, VariantDef};

use veree_diagnostics::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TExprId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
    /// `Shared[T]`: a handle to a cell that tasks share. Copies reach the
    /// same cell.
    Shared(Box<Ty>),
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
    /// `Untrusted[Str]`: text from outside the program. Erased like
    /// `Secret`.
    Untrusted(Box<Ty>),
    /// A state of a state type, as its type argument: `Open` in
    /// `Conn[Open]`. Never the type of a value.
    State(String),
    /// `fn(A, B) -> R`: a function value's parameter types and result.
    /// Never reaches a backend: the checker lowers it to a sum type with a
    /// variant for each function value made (tast/closure.rs).
    Fn(Vec<Ty>, Box<Ty>),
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

    /// Whether an error was already reported where this type was made: a
    /// `[?]` that does not fit is no second error.
    pub fn unknown(&self) -> bool {
        match self {
            Ty::Never | Ty::Error => true,
            Ty::Array(t) | Ty::Option(t) | Ty::Shared(t) | Ty::Secret(t) => t.holds_error(),
            Ty::Result(t, e) => t.holds_error() || e.holds_error(),
            Ty::Fn(params, ret) => params.iter().any(Ty::holds_error) || ret.holds_error(),
            _ => false,
        }
    }

    fn holds_error(&self) -> bool {
        *self != Ty::Never && self.unknown()
    }
}

/// A runtime check, named by the expression it belongs to. The prover
/// says which checks can never fail; a backend may then leave them out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Check {
    /// The trap of an operation: integer overflow and division by zero
    /// (`Arith`, `Neg`, an op-assignment's `Assign`), bounds (`Index`,
    /// `Slice`, `Byte`), a shift amount (`Bits`), or an empty range
    /// (`Random`).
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
    /// The opaque pointer types of `extern` blocks: structs with one
    /// hidden `i64` field, which only externs make and take.
    pub opaque: std::collections::BTreeSet<TypeId>,
    /// The functions of `extern` blocks. Their body is an
    /// [`TExprKind::Extern`] and their `ensures` are their `trusted` lines.
    pub externs: std::collections::BTreeMap<FnId, TExtern>,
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
    /// Whether the program has a `Secret` value: C then wipes memory
    /// before it is freed.
    pub secrets: bool,
    pub fns: Vec<TFn>,
    pub exprs: Vec<TExpr>,
    pub main: Option<FnId>,
    /// Copies of generic types that still mention type parameters. They
    /// exist only for checking generic bodies; backends skip them.
    pub open_types: Vec<TypeId>,
    /// Functions made while a generic template was checked (lambdas in
    /// it), and dispatch functions of open function types: never compiled.
    pub dropped: Vec<FnId>,
    /// The function that calls a function value, one per function type
    /// (veree-check closures/lower.rs): compiled, not proved, since the one
    /// check it holds is the read of a copy kept in an array of one.
    pub dispatch: Vec<FnId>,
    /// The named functions used as values, each with the first place where
    /// one is made: the prover asks that their `requires` hold of any
    /// arguments, since a call of a value does not show its function.
    pub valued: std::collections::BTreeMap<FnId, Span>,
    /// One function per trait law and `impl`: it must return `true` for
    /// all arguments. Laws are proved, never run.
    pub laws: Vec<TLaw>,
    /// One function per line of each `examples:`, from nothing to `bool`.
    /// Run by `veree test`, never compiled.
    pub examples: Vec<TExample>,
    /// One function per `test "name":` block. Run by `veree test`, never
    /// compiled.
    pub tests: Vec<TTest>,
    /// `style` declarations, in source order.
    pub styles: Vec<view::TStyle>,
    /// `view` declarations, in source order. Their functions are compiled
    /// only by the web target.
    pub views: Vec<view::TView>,
    /// The functions views use, in creation order.
    pub view_fns: Vec<FnId>,
    /// The locals of the spawning code each `spawn:` (by its `Spawn`
    /// expression) reads, in order: a backend that runs the task on a
    /// thread copies them when it starts.
    pub captures: std::collections::BTreeMap<TExprId, Vec<LocalId>>,
    /// Ownership as the checker found it (veree-check src/ownership.rs),
    /// for backends that free memory: the reads of a local that move its
    /// value, each with the local a `match` binding is part of (moving
    /// the binding moves it too), and the functions it was found for (by
    /// index).
    pub moved: std::collections::BTreeMap<TExprId, Option<LocalId>>,
    pub owned: std::collections::BTreeSet<u32>,
}

/// One line of the `examples:` of function `function`.
#[derive(Clone, Debug)]
pub struct TExample {
    pub function: String,
    pub func: FnId,
    /// The line's source text.
    pub text: String,
}

/// A `test "name":` block.
#[derive(Clone, Debug)]
pub struct TTest {
    pub name: String,
    pub func: FnId,
    /// `@skip("why")`: the reason the test is not run.
    pub skip: Option<String>,
    /// The `@tag("name")`s, sorted.
    pub tags: Vec<String>,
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
    /// A `trusted ensures` line of an `unsafe:` block, run as an assertion.
    pub trusted: bool,
    /// The check at a call function `name` makes of itself that its
    /// `decreases` measure goes down: `Some(name)`.
    pub recursion: Option<String>,
}

impl TContract {
    /// The trap message when this condition, run as an assertion, fails.
    pub fn failure(&self) -> String {
        if let Some(f) = &self.recursion {
            format!(
                "decreases of `{f}` failed: `{}` did not stay at least 0 and go down at a recursive call",
                self.text
            )
        } else if self.trusted {
            format!("trusted ensures of an `unsafe` block failed: {}", self.text)
        } else {
            format!("assert failed: {}", self.text)
        }
    }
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
    /// `ensures stack <= N`: the bytes, and where it is written. Measured
    /// on native code (veree-codegen-native src/stack.rs).
    pub stack: Option<(i64, Span)>,
    /// The `decreases` measure at the top of the body: every call the
    /// function makes of itself checks that it goes down (see
    /// veree-check src/recursion.rs).
    pub decreases: Option<TContract>,
    /// The proof level of the module the function is written in.
    pub level: Level,
}

/// A function of an `extern` block.
#[derive(Clone, Debug)]
pub struct TExtern {
    /// The library to link, as written: `m`, `sqlite3`.
    pub library: String,
    pub header: Option<String>,
    /// The C function's name.
    pub symbol: String,
    /// `pure fn`: the program promises it has no effect.
    pub pure: bool,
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
    /// The body of the `extern` function: the C call with its parameters.
    Extern(FnId),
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
    /// `x.hash()`, a number equal values share, and in the library
    /// `x.hash_from(h, f)`: the value, the hash so far, the factor. Never
    /// reaches a backend: the checker makes it a call of a function `hash T`.
    Hash(TExprId, TExprId, TExprId),
    /// `read_line()`: the next line of input, or `None` at its end.
    ReadLine,
    /// `random(lo, hi)`: the next number of the run's generator in
    /// `lo..hi` (effect `rand`; see tast/outside.rs).
    Random(TExprId, TExprId),
    /// `now()`: the time in milliseconds since 1970 (effect `clock`).
    Now,
    /// `table_key()`, in the library only: the run's secret number for
    /// tables (tast/outside.rs). Without an effect: it stays the same.
    TableKey,
    /// `s.byte(i)`: the byte of string `s` at `i`, from 0 to 255; traps
    /// unless `0 <= i < s.len`.
    Byte(TExprId, TExprId),
    /// A bit operation on an integer, with its argument if it takes one
    /// (tast/bits.rs). A shift traps unless the amount is in range.
    Bits(BitOp, TExprId, Option<TExprId>),
    /// A function on text: escaping, validating or parsing.
    Text(TextOp, TExprId),
    /// Files, programs and the command line (tast/system.rs), with the
    /// arguments of the call.
    System(SysOp, Vec<TExprId>),
    /// An operation on a shared cell or lock, with its operands (the cell
    /// first).
    Task(TaskOp, Vec<TExprId>),
    /// `scope:`: its block, which waits for every task spawned in it.
    Scope(TExprId),
    /// `spawn:`: a task's block. It reads the variables of the code around
    /// it and changes none of them.
    Spawn(TExprId),
    /// `steps` in a contract: the loop iterations started and calls made
    /// since the function was entered, callees' steps included.
    /// `todo()`: code not written yet. Traps with [`TODO_REACHED`] when
    /// run; its type is `Never`.
    Todo,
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
    /// `unsafe:`. Backends run `lowered`: `{ let result = body; assert
    /// each trusted line; result }`. The prover does not look into
    /// `body`: it assumes the trusted lines about a fresh `result`.
    Unsafe {
        lowered: TExprId,
        body: TExprId,
        result: LocalId,
        trusted: Vec<TContract>,
    },
    /// A function value or a call of one. Never reaches a backend: the
    /// checker lowers each to a sum type and calls (tast/closure.rs).
    Closure(Closure),
    /// Placeholder after an error. Never reaches a backend.
    Error,
}
