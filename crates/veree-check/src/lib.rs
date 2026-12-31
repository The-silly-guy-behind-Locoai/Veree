//! The checker: resolves names, checks types and the one-way rules, and
//! builds the typed AST.
//!
//! It reports as many errors as it can find. After an error, the offending
//! expression gets type `Ty::Error`, which fits anywhere, so one mistake
//! does not cause a cascade of follow-on errors.

mod access;
mod bits;
mod bodies;
mod borrows;
mod calls;
mod closures;
mod collections;
mod construct;
mod control;
mod effects;
mod equality;
mod exprs;
mod externs;
mod floats;
mod fns;
mod generics;
mod hashing;
mod laws;
mod levels;
mod linear;
mod lock_order;
mod matches;
mod measures;
mod methods;
mod mismatch;
mod modules;
mod names;
mod ops;
mod order;
mod ownership;
mod recursion;
mod refine;
mod resources;
mod safe_text;
mod secrets;
mod states;
mod stmts;
mod styles;
mod system;
mod tasks;
mod testing;
mod traits;
mod trusted;
mod types;
mod units;
mod untrusted;
mod view_fns;
mod views;

use std::collections::HashMap;
use veree_ast::Ast;
use veree_ast::tast::*;
use veree_diagnostics::{Code, Diagnostic, Span, one_line};

pub use effects::EFFECTS;
pub use modules::Module;
pub use names::{Named, NamesAt, names_at};

/// Check a parsed file. `src` is its text, used to quote contracts in
/// runtime error messages.
pub fn check(ast: &Ast, src: &str) -> Result<TProgram, Vec<Diagnostic>> {
    let root = Module {
        name: String::new(),
        ast,
        src,
        base: 0,
        uses: Vec::new(),
    };
    check_modules(&[root])
}

/// Check a program made of several files: the first is the file given on
/// the command line, the others the modules it uses (directly or not).
pub fn check_modules(modules: &[Module]) -> Result<TProgram, Vec<Diagnostic>> {
    let mut c = Checker::new(modules);
    c.read_levels();
    c.declare_units();
    c.declare_types();
    c.declare_traits();
    c.declare_fns();
    c.check_impls();
    c.check_fns();
    c.check_refinements();
    c.check_laws();
    c.check_tests();
    c.enter(0);
    c.check_styles();
    c.check_views();
    c.report_type_depth();
    c.check_instances();
    c.report_type_depth();
    c.check_linear_holders();
    c.check_opaque_uses();
    if c.diags.is_empty() {
        c.check_effects();
        c.check_fn_value_effects();
        c.check_lock_order();
        c.check_view_effects();
        c.check_allocs();
        c.check_levels();
        c.check_ownership();
    }
    c.prog.open_types = c
        .instance_of
        .iter()
        .filter(|(_, (_, args))| args.iter().any(|a| c.has_param(a)))
        .map(|(id, _)| *id)
        .collect();
    c.prog.open_types.sort_by_key(|id| id.0);
    if c.diags.is_empty() {
        closures::lower(&mut c.prog);
        units::erase_units(&mut c.prog);
        hashing::lower(&mut c.prog, &c.gapped);
        order::hold_operands(&mut c.prog);
        order::copy_olds(&mut c.prog);
        Ok(c.prog)
    } else {
        c.diags.sort_by_key(|d| (d.span.start, d.span.end));
        Err(c.diags)
    }
}

/// How the value of a block-like expression is used.
#[derive(Clone, Debug)]
pub(crate) enum Mode {
    /// The value is used; the hint (if any) guides literal types.
    Value(Option<Ty>),
    /// The value is thrown away, as for a statement.
    Discard,
}

/// Per-function state.
#[derive(Default)]
pub(crate) struct FnCtx {
    pub locals: Vec<Local>,
    /// Visible names, innermost scope last.
    pub scopes: Vec<Vec<(String, LocalId)>>,
    pub ret: Option<Ty>,
    /// One entry per enclosing loop: whether it contains a `break`.
    pub loops: Vec<bool>,
    /// Inside `requires`, `ensures`, `invariant`, `decreases` or `assert`.
    pub in_contract: bool,
    /// Inside `ensures`: `result` and `old(...)` are allowed.
    pub in_ensures: bool,
    /// Inside `requires` or `decreases`, where `steps` means nothing.
    pub no_steps: bool,
    pub result: Option<LocalId>,
    pub olds: Vec<(LocalId, TExprId)>,
    /// Locals initialized from an integer literal with no type annotation;
    /// they default to i64, and errors about them suggest an annotation.
    pub literal_locals: Vec<(LocalId, String)>,
    /// Borrowed parameters (`&T`, `&mut T`, `self`): never replaced whole.
    pub lent: Vec<LocalId>,
    /// Enclosing `scope:` and `spawn:` blocks, innermost last.
    pub conc: Vec<tasks::Conc>,
    /// How many `unsafe:` blocks enclose the code being checked.
    pub unsafe_depth: u32,
}

pub(crate) struct Checker<'a> {
    /// Every file of the program, and the one being checked: its index,
    /// syntax tree, text and offset.
    pub modules: &'a [Module<'a>],
    pub module: usize,
    /// Each module's proof level, by index.
    pub levels: Vec<Level>,
    pub ast: &'a Ast,
    pub src: &'a str,
    pub base: u32,
    /// Qualified names (`geo.Point`) of the items marked `pub`.
    pub public: std::collections::HashSet<String>,
    /// Where each type and function is declared, by qualified name.
    pub decl_spans: HashMap<String, Span>,
    pub prog: TProgram,
    pub diags: Vec<Diagnostic>,
    /// Struct, sum and distinct type names.
    pub type_names: HashMap<String, TypeId>,
    /// Variant name to (sum type, tag).
    pub variants: HashMap<String, (TypeId, u32)>,
    pub fn_names: HashMap<String, FnId>,
    pub f: FnCtx,
    /// Type parameters in scope and what they stand for: `Ty::Param` while
    /// a generic body is checked, concrete types in a copy of it.
    pub type_env: Vec<(String, Ty)>,
    /// While a copy of a generic function is checked: `.clone()` of a
    /// type parameter that turned out to be copied is the value itself.
    pub in_instance: bool,
    /// The qualified names of `pub` styles and views.
    pub ui_public: std::collections::HashSet<String>,
    /// Generic types: name to (module, index of the item, type parameter
    /// names).
    pub generic_types: HashMap<String, (usize, usize, Vec<String>)>,
    /// Variants of generic sum types: name to (type name, tag).
    pub generic_variants: HashMap<String, (String, u32)>,
    /// Each use of a generic type with its type arguments, and back.
    pub instances: HashMap<(String, Vec<Ty>), TypeId>,
    pub instance_of: HashMap<TypeId, (String, Vec<Ty>)>,
    /// The maps and sets that are compared or hashed (equality.rs).
    gapped: equality::Gapped,
    /// How many copies of generic types are being made inside each other.
    pub type_depth: usize,
    pub type_depth_error: Option<String>,
    /// Every function and method as written.
    pub sources: Vec<FnSource<'a>>,
    /// Top-level functions: name to source.
    pub fn_sources: HashMap<String, usize>,
    /// Methods and associated functions: (type name, name) to source.
    pub methods: HashMap<(String, String), usize>,
    /// Concrete copies of generic functions, and those still to check.
    pub fn_instances: HashMap<(usize, Vec<Ty>), FnId>,
    pub pending: std::collections::VecDeque<(FnId, usize, Vec<Ty>)>,
    /// Refinement types: module, base type, predicate and its function.
    pub refinements: Vec<(usize, Ty, veree_ast::ExprId, FnId)>,
    /// Traits by qualified name.
    pub traits: HashMap<String, traits::TraitInfo>,
    /// `impl Trait for Type:` blocks still to check, and those checked:
    /// (trait, type) by qualified names.
    pub pending_impls: Vec<traits::ImplInfo>,
    pub impls: std::collections::HashSet<(String, String)>,
    /// The bounds of the open type parameters of the generic body being
    /// checked: parameter name to trait names.
    pub bounds: Vec<(String, Vec<String>)>,
    /// Units of measure: built-in ones (no span) and declared ones.
    pub units: HashMap<String, Option<Span>>,
    /// State types: name to the states of each type parameter (empty for
    /// an ordinary parameter).
    pub state_params: HashMap<String, Vec<Vec<String>>>,
    /// Attributes (`linear`, `must_use`) of types, by qualified name.
    pub type_attrs: HashMap<String, Vec<String>>,
    /// The types named by `impl` blocks that could not be used: nothing
    /// in such a block is checked.
    pub bad_impls: Vec<Span>,
    /// What `veree names` looks for, while it checks (names.rs).
    pub probe: Option<names::Probe>,
    /// The lambdas so far in each function, and the function being
    /// checked, which name each (`adder/fn1`); whether a generic template
    /// is being checked, whose lambdas are dropped (closures.rs).
    pub lambdas: HashMap<String, u32>,
    pub home: String,
    pub template: bool,
}

/// A function or method as written, with its signature in terms of its
/// type parameters.
#[derive(Clone)]
pub(crate) struct FnSource<'a> {
    pub decl: &'a veree_ast::FnDecl,
    /// The module it is declared in.
    pub module: usize,
    pub public: bool,
    /// `f` for a function, `Type.f` for a method, qualified by the module
    /// (`geo.area`, `geo.Point.moved`).
    pub name: String,
    /// The `impl` block's type parameters, then the function's own.
    pub generics: Vec<String>,
    pub has_self: bool,
    pub params: Vec<Ty>,
    pub ret: Ty,
    /// The function itself, when it is not generic.
    pub fixed: Option<FnId>,
    /// The traits each type parameter must implement.
    pub bounds: Vec<(String, Vec<String>)>,
    /// How each parameter is passed.
    pub modes: Vec<ParamMode>,
}

impl<'a> Checker<'a> {
    fn new(modules: &'a [Module<'a>]) -> Checker<'a> {
        Checker {
            modules,
            module: 0,
            levels: vec![Level::Checked; modules.len()],
            ast: modules[0].ast,
            src: modules[0].src,
            base: modules[0].base,
            public: Default::default(),
            decl_spans: HashMap::new(),
            prog: TProgram::default(),
            diags: Vec::new(),
            type_names: HashMap::new(),
            variants: HashMap::new(),
            fn_names: HashMap::new(),
            f: FnCtx::default(),
            probe: None,
            lambdas: HashMap::new(),
            home: String::new(),
            template: false,
            type_env: Vec::new(),
            in_instance: false,
            ui_public: Default::default(),
            generic_types: HashMap::new(),
            generic_variants: HashMap::new(),
            instances: HashMap::new(),
            instance_of: HashMap::new(),
            gapped: HashMap::new(),
            type_depth: 0,
            type_depth_error: None,
            sources: Vec::new(),
            fn_sources: HashMap::new(),
            methods: HashMap::new(),
            fn_instances: HashMap::new(),
            pending: std::collections::VecDeque::new(),
            refinements: Vec::new(),
            traits: HashMap::new(),
            pending_impls: Vec::new(),
            impls: Default::default(),
            bounds: Vec::new(),
            units: HashMap::new(),
            state_params: HashMap::new(),
            type_attrs: HashMap::new(),
            bad_impls: Vec::new(),
        }
    }

    pub fn error(&mut self, code: Code, span: Span, msg: impl Into<String>) {
        self.diags.push(Diagnostic::new(code, span, msg));
    }

    pub fn error_hint(
        &mut self,
        code: Code,
        span: Span,
        msg: impl Into<String>,
        hint: impl Into<String>,
    ) {
        self.diags
            .push(Diagnostic::new(code, span, msg).with_hint(hint));
    }

    pub fn add(&mut self, kind: TExprKind, ty: Ty, span: Span) -> TExprId {
        self.prog.add_expr(kind, ty, span)
    }

    pub fn error_expr(&mut self, span: Span) -> TExprId {
        self.add(TExprKind::Error, Ty::Error, span)
    }

    pub fn ty_of(&self, id: TExprId) -> &Ty {
        &self.prog.expr(id).ty
    }

    /// Where a value comes from: for a block, its last expression.
    pub fn value_span(&self, id: TExprId) -> Span {
        match &self.prog.expr(id).kind {
            TExprKind::Block(items) if !items.is_empty() => self.value_span(items[items.len() - 1]),
            _ => self.prog.expr(id).span,
        }
    }

    pub fn name(&self, ty: &Ty) -> String {
        self.prog.ty_name(ty)
    }

    /// Source text of a span, with runs of whitespace collapsed.
    pub fn text(&self, span: Span) -> String {
        let local = (span.start - self.base) as usize..(span.end - self.base) as usize;
        let raw = self.src.get(local).unwrap_or("");
        one_line(raw)
    }

    /// Declare a new local in the innermost scope. Reports shadowing.
    pub fn declare(&mut self, name: &str, ty: Ty, mutable: bool, span: Span) -> LocalId {
        if self.module_alias(name).is_some() {
            self.error_hint(
                veree_diagnostics::codes::SHADOWING,
                span,
                format!("`{name}` is the name of a module this file uses"),
                "choose a different name",
            );
        } else if self.lookup(name).is_some() {
            self.error_hint(
                veree_diagnostics::codes::SHADOWING,
                span,
                format!("`{name}` is already defined in this function"),
                "Veree does not allow a name to be declared again; choose a different name",
            );
        }
        let id = LocalId(self.f.locals.len() as u32);
        self.f.locals.push(Local {
            name: name.to_string(),
            ty,
            mutable,
        });
        if let Some(scope) = self.f.scopes.last_mut() {
            scope.push((name.to_string(), id));
        }
        id
    }

    /// A hidden local (for `result` and `old(...)`), not visible by name.
    pub fn hidden_local(&mut self, name: &str, ty: Ty) -> LocalId {
        let id = LocalId(self.f.locals.len() as u32);
        self.f.locals.push(Local {
            name: name.to_string(),
            ty,
            mutable: false,
        });
        id
    }

    pub fn lookup(&self, name: &str) -> Option<LocalId> {
        self.f
            .scopes
            .iter()
            .rev()
            .flat_map(|s| s.iter().rev())
            .find(|(n, _)| n == name)
            .map(|(_, id)| *id)
    }

    pub fn push_scope(&mut self) {
        self.f.scopes.push(Vec::new());
    }

    pub fn pop_scope(&mut self) {
        self.f.scopes.pop();
    }
}
