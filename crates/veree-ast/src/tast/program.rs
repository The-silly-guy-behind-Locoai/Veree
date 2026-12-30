//! Queries on a typed program: looking up nodes, functions and types,
//! and facts about types (their base, refinement, whether they copy).

use super::*;

impl TProgram {
    /// Whether `f` is an example or a test: run only by `veree test`.
    pub fn is_test(&self, f: FnId) -> bool {
        self.examples.iter().any(|e| e.func == f)
            || self.tests.iter().any(|t| t.func == f)
            || self.dropped.contains(&f)
            || self.dispatch.contains(&f)
    }

    /// The name of `f` in messages: for the code of a view (`App click`),
    /// the view's.
    pub fn shown_name(&self, f: FnId) -> String {
        let name = &self.func(f).name;
        match name.split_once(' ') {
            Some((view, _)) if self.view_fns.contains(&f) => view.to_string(),
            _ => name.clone(),
        }
    }

    /// The functions a compiled program leaves out: laws (proved, never
    /// run), examples, tests and the functions of views.
    pub fn not_compiled(&self) -> Vec<usize> {
        let laws = self.laws.iter().map(|l| l.func);
        let examples = self.examples.iter().map(|e| e.func);
        let tests = self.tests.iter().map(|t| t.func);
        laws.chain(examples)
            .chain(tests)
            .chain(self.view_fns.iter().copied())
            .chain(self.dropped.iter().copied())
            .map(|f| f.0 as usize)
            .collect()
    }

    /// The base type of a distinct or refinement type; any other type
    /// unchanged.
    pub fn base(&self, ty: &Ty) -> Ty {
        match ty {
            Ty::Distinct(id) => match self.type_def(*id) {
                TypeDef::Distinct { base, .. } => base.clone(),
                _ => ty.clone(),
            },
            _ => ty.clone(),
        }
    }

    /// Whether `ty` is a linear type, or an Option or Result of one.
    pub fn is_linear(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Struct(id) | Ty::Sum(id) => self.linear.contains(id),
            Ty::Option(t) => self.is_linear(t),
            Ty::Result(t, e) => self.is_linear(t) || self.is_linear(e),
            _ => false,
        }
    }

    /// Whether values of `ty` are copied rather than moved: it holds no
    /// array.
    pub fn is_copy(&self, ty: &Ty) -> bool {
        !self.holds(ty, 0, &|t| match t {
            Ty::Array(_) => true,
            Ty::Struct(id) => self.moves.contains(id),
            _ => false,
        })
    }

    /// Whether a value of `ty` holds an array, directly or inside. (Not a
    /// cell: a copy of one is the same cell.)
    pub fn holds_array(&self, ty: &Ty) -> bool {
        self.holds(ty, 0, &|t| matches!(t, Ty::Array(_)))
    }

    /// Whether `ty` is or holds a type that `is` accepts.
    fn holds(&self, ty: &Ty, depth: usize, is: &dyn Fn(&Ty) -> bool) -> bool {
        if depth > 32 {
            return false;
        }
        let go = |t: &Ty| self.holds(t, depth + 1, is);
        is(ty)
            || match ty {
                Ty::Option(t) | Ty::Secret(t) | Ty::Untrusted(t) => go(t),
                Ty::Result(t, e) => go(t) || go(e),
                Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => match self.type_def(*id) {
                    TypeDef::Struct { fields, .. } => fields.iter().any(|f| go(&f.ty)),
                    TypeDef::Sum { variants, .. } => {
                        variants.iter().any(|v| v.fields.iter().any(|f| go(&f.ty)))
                    }
                    TypeDef::Distinct { base, .. } => go(base),
                },
                _ => false,
            }
    }

    /// The refinement of `ty`, if it is a refinement type.
    pub fn refinement(&self, ty: &Ty) -> Option<&Refinement> {
        match ty {
            Ty::Distinct(id) => match self.type_def(*id) {
                TypeDef::Distinct { refine, .. } => refine.as_ref(),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn expr(&self, id: TExprId) -> &TExpr {
        &self.exprs[id.0 as usize]
    }
    pub fn func(&self, id: FnId) -> &TFn {
        &self.fns[id.0 as usize]
    }
    pub fn type_def(&self, id: TypeId) -> &TypeDef {
        &self.types[id.0 as usize]
    }
    pub fn add_expr(&mut self, kind: TExprKind, ty: Ty, span: Span) -> TExprId {
        self.exprs.push(TExpr { kind, ty, span });
        TExprId(self.exprs.len() as u32 - 1)
    }

    /// Readable name of a type, as written in source.
    pub fn ty_name(&self, ty: &Ty) -> String {
        match ty {
            Ty::I32 => "i32".into(),
            Ty::I64 => "i64".into(),
            Ty::F64 => "f64".into(),
            Ty::Bool => "bool".into(),
            Ty::Str => "Str".into(),
            Ty::Unit => "()".into(),
            Ty::Never => "!".into(),
            Ty::Error => "?".into(),
            Ty::Param(name) | Ty::State(name) => name.clone(),
            Ty::Measure(base, units) => {
                format!(
                    "{}[{}]",
                    self.ty_name(base),
                    crate::ast::unit_text(units.clone())
                )
            }
            Ty::Array(t) => format!("[{}]", self.ty_name(t)),
            Ty::Secret(t) => format!("Secret[{}]", self.ty_name(t)),
            Ty::Untrusted(t) => format!("Untrusted[{}]", self.ty_name(t)),
            Ty::Option(t) => format!("Option[{}]", self.ty_name(t)),
            Ty::Shared(t) => match &**t {
                Ty::Array(e) => format!("Channel[{}]", self.ty_name(e)),
                _ => format!("Shared[{}]", self.ty_name(t)),
            },
            Ty::Result(t, e) => format!("Result[{}, {}]", self.ty_name(t), self.ty_name(e)),
            Ty::Fn(params, ret) => {
                let params: Vec<String> = params.iter().map(|p| self.ty_name(p)).collect();
                match &**ret {
                    Ty::Unit => format!("fn({})", params.join(", ")),
                    r => format!("fn({}) -> {}", params.join(", "), self.ty_name(r)),
                }
            }
            Ty::Struct(id) | Ty::Sum(id) | Ty::Distinct(id) => {
                self.type_def(*id).name().to_string()
            }
        }
    }
}
