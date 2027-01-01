//! `extern` blocks: the C libraries a program calls. Their functions are
//! functions like any other, whose body is the call and whose `ensures`
//! are their `trusted` lines; their types are opaque pointers, which only
//! they make and take.

use crate::Checker;
use veree_ast::tast::*;
use veree_ast::{ExternItem, ItemKind, Member, Name};
use veree_diagnostics::{Span, codes};

/// Words of C that no C function can be called.
const C_WORDS: &[&str] = &[
    "auto", "break", "case", "char", "const", "continue", "default", "do", "double", "else",
    "enum", "extern", "float", "for", "goto", "if", "inline", "int", "long", "register",
    "restrict", "return", "short", "signed", "sizeof", "static", "struct", "switch", "typedef",
    "union", "unsigned", "void", "volatile", "while", "asm", "typeof", "main",
];

/// Whether `lib` can follow `-l` and be nothing else.
fn library_name(lib: &str) -> bool {
    !lib.is_empty()
        && !lib.starts_with('-')
        && lib
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-+.".contains(c))
}

/// Whether `header` can stand in `#include <...>`: a relative path of
/// plain names.
fn header_name(header: &str) -> bool {
    !header.is_empty()
        && header
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-+./".contains(c))
        && header
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.') && !part.starts_with('-'))
}

/// The types that cross to C, for the messages.
const CROSSING: &str = "i32, i64, f64, bool, Str, an opaque type (`Db`, `&Db`, `Option[Db]`), \
                        `&[i32]`, `&[i64]`, `&[f64]` and `&mut` of these arrays";
const GIVEN: &str = "i32, i64, f64, bool, an opaque type, `Option[Db]`, nothing, \
                     or text as `Option[Untrusted[Str]]`";

impl<'a> Checker<'a> {
    /// The opaque types of the file being declared.
    pub(crate) fn declare_opaque(&mut self, item: &veree_ast::Item) {
        let ItemKind::Extern { members, .. } = &item.kind else {
            return;
        };
        for m in members {
            let Member::Item {
                item: ExternItem::Type { public, name },
                ..
            } = m
            else {
                continue;
            };
            let key = self.key(&name.text);
            if !self.name_is_free(&name.text, name.span) {
                continue;
            }
            self.decl_spans.insert(key.clone(), name.span);
            if *public {
                self.public.insert(key.clone());
            }
            let id = TypeId(self.prog.types.len() as u32);
            self.prog.types.push(TypeDef::Struct {
                name: key.clone(),
                // Where the pointer is kept; no program can name it.
                fields: vec![FieldDef {
                    name: "addr".into(),
                    ty: Ty::I64,
                }],
            });
            self.type_names.insert(key, id);
            self.prog.opaque.insert(id);
            self.prog.linear.insert(id);
            self.prog.moves.insert(id);
        }
    }

    /// Declare the functions of an `extern` block.
    pub(crate) fn declare_externs(&mut self, kind: &'a ItemKind) {
        let ItemKind::Extern {
            library,
            header,
            members,
            ..
        } = kind
        else {
            return;
        };
        if !library_name(&library.text) {
            let msg = format!("`{}` is not a library's name", library.text);
            let hint = "a name holds letters, digits, `_`, `-`, `+` and `.`, and does not start with `-`; write `extern \"m\":` for `-lm`";
            self.error_hint(codes::BAD_EXTERN, library.span, msg, hint);
        }
        if let Some(h) = header
            && !header_name(&h.text)
        {
            let msg = format!("`{}` is not a header's name", h.text);
            let hint = "write a relative path such as `sqlite3.h` or `sys/stat.h`; `--include-dir` names other folders";
            self.error_hint(codes::BAD_EXTERN, h.span, msg, hint);
        }
        for m in members {
            let Member::Item {
                item: ExternItem::Fn { public, pure, decl },
                ..
            } = m
            else {
                continue;
            };
            let name = &decl.name;
            self.c_name(name);
            let id = FnId(self.prog.fns.len() as u32);
            self.declare_fn(decl, None, *public, name.span);
            self.prog.externs.insert(
                id,
                TExtern {
                    library: library.text.clone(),
                    header: header.as_ref().map(|h| h.text.clone()),
                    symbol: name.text.clone(),
                    pure: *pure,
                },
            );
            self.crossing(id, decl);
        }
    }

    fn c_name(&mut self, name: &Name) {
        let text = name.text.as_str();
        let taken = ["veree_", "v_", "vb_", "vt_"]
            .iter()
            .any(|p| text.starts_with(p));
        if taken || C_WORDS.contains(&text) {
            let msg = format!("an extern function cannot be named `{text}`");
            let hint = "the name is a word of C, or one the generated program uses";
            self.error_hint(codes::BAD_EXTERN, name.span, msg, hint);
        }
    }

    fn is_opaque(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Struct(id) if self.prog.opaque.contains(id))
    }

    /// Only these types cross to C and back.
    fn crossing(&mut self, id: FnId, decl: &veree_ast::FnDecl) {
        let f = self.prog.func(id);
        let (params, modes, ret) = (f.params.clone(), f.modes.clone(), f.ret.clone());
        let types: Vec<Ty> = params
            .iter()
            .map(|p| self.prog.func(id).locals[p.0 as usize].ty.clone())
            .collect();
        for ((ty, mode), p) in types.iter().zip(&modes).zip(&decl.params) {
            let scalar = matches!(ty, Ty::I32 | Ty::I64 | Ty::F64 | Ty::Bool | Ty::Str);
            let pointer = self.is_opaque(ty) || matches!(ty, Ty::Option(t) if self.is_opaque(t));
            let array = matches!(ty, Ty::Array(t) if matches!(**t, Ty::I32 | Ty::I64 | Ty::F64));
            let ok = match mode {
                ParamMode::Owned => scalar || pointer,
                ParamMode::Shared => pointer || array,
                ParamMode::Mut => array,
            };
            if !ok && !ty.is_bottom() {
                let amp = match mode {
                    ParamMode::Owned => "",
                    ParamMode::Shared => "&",
                    ParamMode::Mut => "&mut ",
                };
                let msg = format!(
                    "`{}` cannot be given to C: {amp}{} does not cross",
                    p.name.text,
                    self.name(ty)
                );
                let hint = format!(
                    "a parameter is one of {CROSSING}; there are no callbacks, structs by value or varargs"
                );
                let span = p.ty.map_or(p.name.span, |t| self.ast.ty(t).span);
                self.error_hint(codes::BAD_FFI_TYPE, span, msg, hint);
            }
        }
        let text =
            matches!(&ret, Ty::Option(t) if matches!(&**t, Ty::Untrusted(s) if **s == Ty::Str));
        let ok = matches!(ret, Ty::I32 | Ty::I64 | Ty::F64 | Ty::Bool | Ty::Unit)
            || self.is_opaque(&ret)
            || matches!(&ret, Ty::Option(t) if self.is_opaque(t))
            || text;
        if !ok && !ret.is_bottom() {
            let msg = format!("C cannot give back {}", self.name(&ret));
            let hint = format!("a result is one of {GIVEN}");
            let span = decl.ret.map_or(decl.name.span, |t| self.ast.ty(t).span);
            self.error_hint(codes::BAD_FFI_TYPE, span, msg, hint);
        }
    }

    /// Whether `ty` is an opaque type or holds one.
    pub(crate) fn holds_opaque(&self, ty: &Ty) -> bool {
        fn go(c: &Checker, ty: &Ty, depth: usize) -> bool {
            if depth > 32 {
                return false;
            }
            let go_to = |t: &Ty| go(c, t, depth + 1);
            match ty {
                Ty::Array(t) | Ty::Option(t) | Ty::Shared(t) => go_to(t),
                Ty::Result(t, e) => go_to(t) || go_to(e),
                Ty::Struct(id) | Ty::Sum(id) => {
                    c.prog.opaque.contains(id)
                        || match c.prog.type_def(*id) {
                            TypeDef::Struct { fields, .. } => fields.iter().any(|f| go_to(&f.ty)),
                            TypeDef::Sum { variants, .. } => variants
                                .iter()
                                .any(|v| v.fields.iter().any(|f| go_to(&f.ty))),
                            TypeDef::Distinct { .. } => false,
                        }
                }
                _ => false,
            }
        }
        !self.prog.opaque.is_empty() && go(self, ty, 0)
    }

    /// An opaque pointer is not a value to look into: it is not compared,
    /// hashed or printed, and no task gets one.
    pub(crate) fn check_opaque_uses(&mut self) {
        if self.prog.opaque.is_empty() {
            return;
        }
        let mut bad: Vec<(Span, String)> = Vec::new();
        for e in &self.prog.exprs {
            let ty = |i: &TExprId| self.prog.expr(*i).ty.clone();
            let mut report = |t: &Ty, what: &str| {
                if self.holds_opaque(t) {
                    bad.push((e.span, format!("{what} {}", self.name(t))));
                }
            };
            match &e.kind {
                TExprKind::Compare(_, a, _) => report(&ty(a), "cannot compare"),
                TExprKind::Hash(a, ..) => report(&ty(a), "cannot hash"),
                _ => {
                    if matches!(e.ty, Ty::Shared(_)) {
                        report(&e.ty, "tasks cannot share");
                    }
                }
            }
        }
        bad.dedup_by_key(|(s, _)| *s);
        for (span, msg) in bad {
            self.opaque_use(span, &msg);
        }
    }

    pub(crate) fn opaque_use(&mut self, span: Span, what: &str) {
        let msg = format!("{what}, which holds a pointer of a C library");
        let hint = "give it to the library's functions; `&db` lends it";
        self.error_hint(codes::BAD_OPAQUE, span, msg, hint);
    }

    /// Only the library's functions make its pointers, and nothing looks
    /// into them. Reports and returns true for an opaque type.
    pub(crate) fn opaque_inside(&mut self, id: TypeId, span: Span) -> bool {
        if !self.prog.opaque.contains(&id) {
            return false;
        }
        let name = self.name(&Ty::Struct(id));
        let msg =
            format!("`{name}` is an opaque type: only its library's functions make and read it");
        self.error_hint(
            codes::BAD_OPAQUE,
            span,
            msg,
            "declare a function of the library that does what you need",
        );
        true
    }

    /// The body and contracts of an extern function (`check_body`).
    pub(crate) fn extern_contracts(
        &mut self,
        stmts: &[veree_ast::Stmt],
    ) -> (Vec<TContract>, Vec<TContract>) {
        let mut requires = Vec::new();
        let mut ensures = Vec::new();
        for s in stmts {
            match &s.kind {
                veree_ast::StmtKind::Contract(veree_ast::ContractKind::Requires, e) => {
                    requires.push(self.contract(*e, s.span, false));
                }
                veree_ast::StmtKind::Contract(veree_ast::ContractKind::Trusted, e) => {
                    let mut c = self.contract(*e, s.span, true);
                    c.trusted = true;
                    ensures.push(c);
                }
                _ => {}
            }
        }
        (requires, ensures)
    }
}
