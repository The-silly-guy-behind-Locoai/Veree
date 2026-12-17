//! The checker: resolves names, checks types and the one-way rules, and
//! builds the typed AST.
//!
//! It reports as many errors as it can find. After an error, the offending
//! expression gets type `Ty::Error`, which fits anywhere, so one mistake
//! does not cause a cascade of follow-on errors.

mod calls;
mod collections;
mod construct;
mod control;
mod exprs;
mod fns;
mod generics;
mod matches;
mod methods;
mod ops;
mod stmts;
mod types;

use std::collections::HashMap;
use veri_ast::Ast;
use veri_ast::tast::*;
use veri_diagnostics::{Code, Diagnostic, Span};

/// Check a parsed file. `src` is its text, used to quote contracts in
/// runtime error messages.
pub fn check(ast: &Ast, src: &str) -> Result<TProgram, Vec<Diagnostic>> {
    let mut c = Checker::new(ast, src);
    c.declare_types();
    c.declare_fns();
    c.check_fns();
    c.report_type_depth();
    c.check_instances();
    c.report_type_depth();
    c.prog.open_types = c
        .instance_of
        .iter()
        .filter(|(_, (_, args))| args.iter().any(|a| c.has_param(a)))
        .map(|(id, _)| *id)
        .collect();
    c.prog.open_types.sort_by_key(|id| id.0);
    if c.diags.is_empty() {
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
    pub result: Option<LocalId>,
    pub olds: Vec<(LocalId, TExprId)>,
    /// Locals initialized from an integer literal with no type annotation;
    /// they default to i64, and errors about them suggest an annotation.
    pub literal_locals: Vec<(LocalId, String)>,
}

pub(crate) struct Checker<'a> {
    pub ast: &'a Ast,
    pub src: &'a str,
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
    /// Generic types: name to (index of the item, type parameter names).
    pub generic_types: HashMap<String, (usize, Vec<String>)>,
    /// Variants of generic sum types: name to (type name, tag).
    pub generic_variants: HashMap<String, (String, u32)>,
    /// Each use of a generic type with its type arguments, and back.
    pub instances: HashMap<(String, Vec<Ty>), TypeId>,
    pub instance_of: HashMap<TypeId, (String, Vec<Ty>)>,
    /// How many copies of generic types are being made inside each other.
    pub type_depth: usize,
    pub type_depth_error: Option<String>,
    /// Every function and method as written.
    pub sources: Vec<FnSource<'a>>,
    /// Generic top-level functions: name to source.
    pub generic_fns: HashMap<String, usize>,
    /// Methods and associated functions: (type name, name) to source.
    pub methods: HashMap<(String, String), usize>,
    /// Concrete copies of generic functions, and those still to check.
    pub fn_instances: HashMap<(usize, Vec<Ty>), FnId>,
    pub pending: Vec<(FnId, usize, Vec<Ty>)>,
}

/// A function or method as written, with its signature in terms of its
/// type parameters.
#[derive(Clone)]
pub(crate) struct FnSource<'a> {
    pub decl: &'a veri_ast::FnDecl,
    /// `f` for a function, `Type.f` for a method.
    pub name: String,
    /// The `impl` block's type parameters, then the function's own.
    pub generics: Vec<String>,
    pub has_self: bool,
    pub params: Vec<Ty>,
    pub ret: Ty,
    /// The function itself, when it is not generic.
    pub fixed: Option<FnId>,
}

impl<'a> Checker<'a> {
    fn new(ast: &'a Ast, src: &'a str) -> Checker<'a> {
        Checker {
            ast,
            src,
            prog: TProgram::default(),
            diags: Vec::new(),
            type_names: HashMap::new(),
            variants: HashMap::new(),
            fn_names: HashMap::new(),
            f: FnCtx::default(),
            type_env: Vec::new(),
            generic_types: HashMap::new(),
            generic_variants: HashMap::new(),
            instances: HashMap::new(),
            instance_of: HashMap::new(),
            type_depth: 0,
            type_depth_error: None,
            sources: Vec::new(),
            generic_fns: HashMap::new(),
            methods: HashMap::new(),
            fn_instances: HashMap::new(),
            pending: Vec::new(),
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
        let raw = self.src.get(span.range()).unwrap_or("");
        raw.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Declare a new local in the innermost scope. Reports shadowing.
    pub fn declare(&mut self, name: &str, ty: Ty, mutable: bool, span: Span) -> LocalId {
        if self.lookup(name).is_some() {
            self.error_hint(
                veri_diagnostics::codes::SHADOWING,
                span,
                format!("`{name}` is already defined in this function"),
                "Veri does not allow a name to be declared again; choose a different name",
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

    /// Check that `id` has type `want`, reporting a mismatch at its span.
    /// Bottom types (`!` and errors) fit anywhere.
    pub fn require(&mut self, id: TExprId, want: &Ty, context: &str) {
        let got = self.ty_of(id).clone();
        if got == *want || got.is_bottom() || want.is_bottom() {
            return;
        }
        let span = self.value_span(id);
        let msg = format!(
            "{context}: expected {}, found {}",
            self.name(want),
            self.name(&got)
        );
        let hint = self
            .literal_hint(id)
            .or_else(|| conversion_hint(&got, want));
        match hint {
            Some(h) => self.error_hint(veri_diagnostics::codes::TYPE_MISMATCH, span, msg, h),
            None => self.error(veri_diagnostics::codes::TYPE_MISMATCH, span, msg),
        }
    }
}

impl Checker<'_> {
    /// If `id` reads a local that got type i64 only because it was
    /// initialized from a literal, suggest annotating it.
    pub fn literal_hint(&self, id: TExprId) -> Option<String> {
        let local = match &self.prog.expr(id).kind {
            TExprKind::Local(local) => *local,
            TExprKind::Block(items) => {
                return items.last().and_then(|last| self.literal_hint(*last));
            }
            _ => return None,
        };
        let (_, init) = self.f.literal_locals.iter().find(|(l, _)| *l == local)?;
        let name = &self.f.locals[local.0 as usize].name;
        Some(format!(
            "`{name}` is i64 because integer literals default to i64; give it a type, like `var {name}: i32 = {init}`"
        ))
    }
}

/// A hint for a mismatch between two types that have an explicit conversion.
fn conversion_hint(got: &Ty, want: &Ty) -> Option<String> {
    match (got, want) {
        (Ty::I32, Ty::I64) => Some("convert explicitly with `i64(x)`".into()),
        (Ty::I32, Ty::F64) => Some("convert explicitly with `f64(x)`".into()),
        (Ty::I64, Ty::I32) => {
            Some("narrow with `x.try_into[i32]()`, which returns an Option".into())
        }
        (Ty::Distinct(_), _) => Some("unwrap a distinct value with `.raw`".into()),
        (_, Ty::Distinct(_)) => {
            Some("wrap the value with the distinct type's name, like `UserId(n)`".into())
        }
        _ => None,
    }
}
