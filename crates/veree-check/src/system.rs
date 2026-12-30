//! Files, programs and the command line (tast/system.rs):
//! `program_args()`, `read_file(path)`, `write_file(path, text)`,
//! `run_program(name, args, input)`, `exchange(address, data)` and the
//! other functions of the network, `eprint(x)` and `exit(code)`. A path is a `Str` or a `SafePath`
//! (text from outside must be checked first); the text written and the
//! input given may be text from outside. `Exit`, the struct
//! `run_program` gives, is made on first use, like the safe types.

use crate::Checker;
use veree_ast::Arg;
use veree_ast::tast::system::{EXIT_FIELDS, EXIT_TYPE};
use veree_ast::tast::*;
use veree_diagnostics::Span;

impl Checker<'_> {
    /// The built-in struct `Exit { code: i64, out: Untrusted[Str],
    /// err: Untrusted[Str] }`, made the first time it is used.
    pub(crate) fn exit_type(&mut self) -> TypeId {
        if let Some(&id) = self.type_names.get(EXIT_TYPE) {
            return id;
        }
        let text = || Ty::Untrusted(Box::new(Ty::Str));
        let types = [Ty::I64, text(), text()];
        let fields = EXIT_FIELDS
            .iter()
            .zip(types)
            .map(|(name, ty)| FieldDef {
                name: name.to_string(),
                ty,
            })
            .collect();
        let id = TypeId(self.prog.types.len() as u32);
        self.prog.types.push(TypeDef::Struct {
            name: EXIT_TYPE.to_string(),
            fields,
        });
        self.type_names.insert(EXIT_TYPE.to_string(), id);
        id
    }

    /// The built-in struct of trees, `Syntax`: `kind`, `text` and `kids`.
    pub(crate) fn syntax_type(&mut self) -> TypeId {
        use veree_ast::syntax::{SYNTAX_FIELDS, SYNTAX_TYPE};
        if let Some(&id) = self.type_names.get(SYNTAX_TYPE) {
            return id;
        }
        let id = TypeId(self.prog.types.len() as u32);
        let types = [Ty::Str, Ty::Str, Ty::Array(Box::new(Ty::Struct(id)))];
        let fields = SYNTAX_FIELDS
            .iter()
            .zip(types)
            .map(|(name, ty)| FieldDef {
                name: name.to_string(),
                ty,
            })
            .collect();
        self.prog.types.push(TypeDef::Struct {
            name: SYNTAX_TYPE.to_string(),
            fields,
        });
        self.type_names.insert(SYNTAX_TYPE.to_string(), id);
        id
    }

    /// A call of one of the functions; `None` if `name` is not one.
    pub(crate) fn system_call(&mut self, name: &str, args: &[Arg], span: Span) -> Option<TExprId> {
        let op = SysOp::from_name(name)?;
        let checked = match op {
            SysOp::Args => self.positional::<0>(args, name, span).map(|_| vec![]),
            SysOp::ReadFile => self
                .positional::<1>(args, name, span)
                .map(|[p]| vec![self.path(p)]),
            SysOp::WriteFile => self
                .positional::<2>(args, name, span)
                .map(|[p, t]| vec![self.path(p), self.outside_text(t, "the text written")]),
            SysOp::RunProgram => self.positional::<3>(args, name, span).map(|[p, a, i]| {
                let program = self.expr(p, Some(&Ty::Str));
                self.require(program, &Ty::Str, "the program's name");
                let words = Ty::Array(Box::new(Ty::Str));
                let list = self.expr(a, Some(&words));
                let quoted = matches!(self.ty_of(list), Ty::Array(e) if self.safe_name(e) == Some("ShellArg"));
                if !quoted {
                    self.require(list, &words, "the program's arguments");
                }
                vec![program, list, self.outside_text(i, "the program's input")]
            }),
            SysOp::Exchange | SysOp::ExchangeTls => {
                self.positional::<2>(args, name, span).map(|[a, d]| {
                    let address = self.expr(a, Some(&Ty::Str));
                    self.require(address, &Ty::Str, "the address");
                    vec![address, self.outside_text(d, "the data sent")]
                })
            }
            SysOp::OpenPort => self.positional::<1>(args, name, span).map(|[a]| {
                let address = self.expr(a, Some(&Ty::Str));
                self.require(address, &Ty::Str, "the address");
                vec![address]
            }),
            SysOp::OpenPortTls => self.positional::<3>(args, name, span).map(|[a, c, k]| {
                let address = self.expr(a, Some(&Ty::Str));
                self.require(address, &Ty::Str, "the address");
                vec![
                    address,
                    self.outside_text(c, "the certificate"),
                    self.outside_text(k, "the key"),
                ]
            }),
            SysOp::NextRequest => self
                .positional::<1>(args, name, span)
                .map(|[p]| vec![self.number(p, "the port's number")]),
            SysOp::ReadRequest => self
                .positional::<1>(args, name, span)
                .map(|[c]| vec![self.number(c, "the connection's number")]),
            SysOp::SendReply => self.positional::<2>(args, name, span).map(|[c, t]| {
                vec![
                    self.number(c, "the connection's number"),
                    self.outside_text(t, "the reply"),
                ]
            }),
            SysOp::Eprint => self
                .positional::<1>(args, name, span)
                .map(|[v]| vec![self.printed(v)]),
            SysOp::Exit => self
                .positional::<1>(args, name, span)
                .map(|[c]| vec![self.number(c, "the exit code")]),
        };
        let Some(args) = checked else {
            return Some(self.error_expr(span));
        };
        let message = || Box::new(Ty::Str);
        let ty = match op {
            SysOp::Args => Ty::Array(Box::new(Ty::Str)),
            SysOp::ReadFile | SysOp::Exchange | SysOp::ExchangeTls => {
                Ty::Result(Box::new(Ty::Untrusted(Box::new(Ty::Str))), message())
            }
            SysOp::OpenPort | SysOp::OpenPortTls | SysOp::NextRequest => {
                Ty::Result(Box::new(Ty::I64), message())
            }
            SysOp::ReadRequest => Ty::Untrusted(Box::new(Ty::Str)),
            SysOp::WriteFile | SysOp::SendReply => Ty::Result(Box::new(Ty::Unit), message()),
            SysOp::RunProgram => Ty::Result(Box::new(Ty::Struct(self.exit_type())), message()),
            SysOp::Eprint => Ty::Unit,
            SysOp::Exit => Ty::Never,
        };
        Some(self.add(TExprKind::System(op, args), ty, span))
    }

    /// A whole number, `what` it stands for.
    fn number(&mut self, e: veree_ast::ExprId, what: &str) -> TExprId {
        let v = self.expr(e, Some(&Ty::I64));
        self.coerce(v, &Ty::I64, what)
    }

    /// A path: a `Str`, or a `SafePath` read as one.
    fn path(&mut self, e: veree_ast::ExprId) -> TExprId {
        let v = self.expr(e, Some(&Ty::Str));
        if let Ty::Distinct(id) = self.ty_of(v)
            && self.prog.type_def(*id).name() == "SafePath"
        {
            let span = self.prog.expr(v).span;
            return self.add(TExprKind::Unwrap(v), Ty::Str, span);
        }
        self.require(v, &Ty::Str, "the path");
        v
    }

    /// What `eprint` prints, as a plain Str: any value `print` takes,
    /// written out as interpolation would (a measure with its unit).
    fn printed(&mut self, e: veree_ast::ExprId) -> TExprId {
        let v = self.expr(e, None);
        self.require_printable(v, "eprint");
        match self.ty_of(v).clone() {
            Ty::Str => v,
            Ty::Untrusted(_) => self.plain_text(v),
            ty if ty.is_bottom() => v,
            ty => {
                let span = self.prog.expr(v).span;
                let mut parts = vec![TInterp::Value(v)];
                if let Ty::Measure(_, units) = ty {
                    parts.push(TInterp::Text(format!(" {}", veree_ast::unit_text(units))));
                }
                self.add(TExprKind::Interp(parts), Ty::Str, span)
            }
        }
    }

    /// Text that may come from outside, read as a plain Str.
    fn outside_text(&mut self, e: veree_ast::ExprId, what: &str) -> TExprId {
        let v = self.expr(e, Some(&Ty::Str));
        let v = self.plain_text(v);
        self.require(v, &Ty::Str, what);
        v
    }
}
