//! The spec of each declaration in a file, read from its syntax tree: what
//! `veree diff` compares.

use veree_ast::{Ast, BlockId, ContractKind, ExternItem, FnDecl, ItemKind, Member, StmtKind};
use veree_diagnostics::Span;

/// A function or method: its signature, contracts and body, as source
/// text (files are in canonical layout, so equal text means equal code).
#[derive(Clone, Debug)]
pub struct FnSpec {
    /// `f`, or `Type.f` for a method.
    pub name: String,
    pub public: bool,
    pub params: Vec<ParamSpec>,
    /// For a method: the `impl` block's type, as written.
    pub self_ty: Option<String>,
    /// Generic: type parameters on the function or its `impl`.
    pub generic: bool,
    pub ret: Option<String>,
    /// The effects written after `!` (only `pub` functions write them).
    pub effects: Vec<String>,
    pub requires: Vec<String>,
    pub ensures: Vec<String>,
    /// `ensures alloc N`.
    pub alloc: Option<String>,
    /// `ensures stack <= N`.
    pub stack: Option<String>,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParamSpec {
    pub name: String,
    /// The type as written (`&mut [i64]`), or `None` for `self`.
    pub ty: Option<String>,
    /// `&mut self`, or a `&mut` type.
    pub lent: bool,
}

impl FnSpec {
    /// The signature as one line, for comparing.
    pub fn signature(&self) -> String {
        let params: Vec<String> = self
            .params
            .iter()
            .map(|p| match &p.ty {
                Some(t) => t.clone(),
                None if p.lent => "&mut self".into(),
                None => "self".into(),
            })
            .collect();
        format!(
            "({}) -> {}",
            params.join(", "),
            self.ret.as_deref().unwrap_or("()")
        )
    }
}

/// A type or trait declaration, as written.
#[derive(Clone, Debug)]
pub struct TypeSpec {
    pub name: String,
    pub public: bool,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct Spec {
    pub fns: Vec<FnSpec>,
    pub types: Vec<TypeSpec>,
}

/// The specs of the declarations in one file whose spans start at `base`.
pub fn specs(ast: &Ast, src: &str, base: u32) -> Spec {
    let text = |span: Span| {
        let lo = (span.start - base) as usize;
        let hi = ((span.end - base) as usize).min(src.len());
        src[lo.min(hi)..hi].to_string()
    };
    let mut out = Spec::default();
    for item in &ast.items {
        match &item.kind {
            ItemKind::Fn(d) => out
                .fns
                .push(fn_spec(ast, &text, d, item.public, None, false)),
            ItemKind::Impl {
                target,
                params,
                fns,
                ..
            } => {
                let self_ty = if params.is_empty() {
                    target.text.clone()
                } else {
                    format!("{}[{}]", target.text, names(params))
                };
                for m in fns {
                    if let Member::Item { item: d, .. } = m {
                        let generic = !params.is_empty();
                        let mut f = fn_spec(ast, &text, d, d.public, Some(&self_ty), generic);
                        f.name = format!("{}.{}", target.text, d.name.text);
                        out.fns.push(f);
                    }
                }
            }
            ItemKind::Extern {
                library,
                header,
                members,
                ..
            } => {
                let of = match header {
                    Some(h) => format!("{} ({})", library.text, h.text),
                    None => library.text.clone(),
                };
                for m in members {
                    let Member::Item { item: decl, .. } = m else {
                        continue;
                    };
                    match decl {
                        ExternItem::Type { public, name } => out.types.push(TypeSpec {
                            name: name.text.clone(),
                            public: *public,
                            text: format!("type {} of extern {of}", name.text),
                        }),
                        ExternItem::Fn { pure, decl, public } => {
                            let mut f = fn_spec(ast, &text, decl, *public, None, false);
                            // What is promised of C code is its `trusted`
                            // lines; where it comes from is its body.
                            if !pure {
                                f.effects = vec!["ffi".into()];
                            }
                            f.body = format!("extern {of}");
                            out.fns.push(f);
                        }
                    }
                }
            }
            ItemKind::Struct { name, .. }
            | ItemKind::Sum { name, .. }
            | ItemKind::Distinct { name, .. }
            | ItemKind::Unit { name }
            | ItemKind::Trait { name, .. } => out.types.push(TypeSpec {
                name: name.text.clone(),
                public: item.public,
                text: text(item.span),
            }),
            _ => {}
        }
    }
    out
}

fn names(params: &[veree_ast::Name]) -> String {
    let v: Vec<&str> = params.iter().map(|n| n.text.as_str()).collect();
    v.join(", ")
}

fn fn_spec(
    ast: &Ast,
    text: &dyn Fn(Span) -> String,
    d: &FnDecl,
    public: bool,
    self_ty: Option<&str>,
    generic_impl: bool,
) -> FnSpec {
    let params = d
        .params
        .iter()
        .map(|p| {
            let ty = p.ty.map(|t| text(ast.ty(t).span));
            let lent = p.mut_self || ty.as_deref().is_some_and(|t| t.starts_with("&mut"));
            ParamSpec {
                name: p.name.text.clone(),
                ty,
                lent,
            }
        })
        .collect();
    let mut f = FnSpec {
        name: d.name.text.clone(),
        public,
        params,
        self_ty: self_ty.map(str::to_string),
        generic: generic_impl || !d.type_params.is_empty(),
        ret: d.ret.map(|t| text(ast.ty(t).span)),
        effects: d.effects.iter().map(|e| e.text.clone()).collect(),
        requires: Vec::new(),
        ensures: Vec::new(),
        alloc: None,
        stack: None,
        body: String::new(),
    };
    contracts(ast, text, d.body, &mut f);
    f
}

/// The contracts at the top of a body, and the rest of it as text.
fn contracts(ast: &Ast, text: &dyn Fn(Span) -> String, body: BlockId, f: &mut FnSpec) {
    let block = ast.block(body);
    let mut rest = None;
    for s in &block.stmts {
        match &s.kind {
            StmtKind::Contract(kind, e) => {
                let t = text(ast.expr(*e).span);
                match kind {
                    ContractKind::Requires => f.requires.push(t),
                    // `trusted` is a line of an extern function here; an
                    // `unsafe:` block is no line of the function's body.
                    ContractKind::Ensures | ContractKind::Trusted => f.ensures.push(t),
                    ContractKind::Alloc => f.alloc = Some(t),
                    ContractKind::Stack => f.stack = Some(t),
                    _ => {}
                }
            }
            _ => {
                rest.get_or_insert(s.span.start);
            }
        }
    }
    if let Some(start) = rest {
        f.body = text(Span {
            start,
            end: block.span.end,
        });
    }
}
