//! Calls: functions, built-ins, conversions, constructors and methods.

use crate::Checker;
use veri_ast::tast::*;
use veri_ast::{Arg, ExprId, Name, TypeExprId};
use veri_diagnostics::{Span, codes};

impl Checker<'_> {
    pub(crate) fn call(
        &mut self,
        callee: &Name,
        args: &[Arg],
        hint: Option<&Ty>,
        span: Span,
    ) -> TExprId {
        let name = callee.text.as_str();
        match name {
            "print" => {
                let Some([a]) = self.positional::<1>(args, name, span) else {
                    return self.error_expr(span);
                };
                let v = self.expr(a, None);
                self.require_printable(v, "print");
                self.add(TExprKind::Print(v), Ty::Unit, span)
            }
            "old" => self.old(args, span),
            "i32" | "i64" | "f64" => self.convert(name, args, span),
            "Some" | "Ok" | "Err" => self.wrap_builtin(name, args, hint, span),
            _ => {
                if let Some(&tid) = self.type_names.get(name) {
                    return self.construct(tid, args, span);
                }
                if let Some(&(tid, tag)) = self.variants.get(name) {
                    return self.variant(tid, tag, args, span);
                }
                if let Some(&fid) = self.fn_names.get(name) {
                    return self.fn_call(fid, args, span);
                }
                if self.lookup(name).is_some() {
                    let msg = format!("`{name}` is a variable, not a function");
                    self.error(codes::UNKNOWN_NAME, callee.span, msg);
                } else {
                    let msg = format!("unknown function `{name}`");
                    match unknown_function_hint(name) {
                        Some(hint) => self.error_hint(codes::UNKNOWN_NAME, callee.span, msg, hint),
                        None => self.error(codes::UNKNOWN_NAME, callee.span, msg),
                    }
                }
                for a in args {
                    self.expr(a.value, None);
                }
                self.error_expr(span)
            }
        }
    }

    /// Exactly `N` positional arguments.
    fn positional<const N: usize>(
        &mut self,
        args: &[Arg],
        what: &str,
        span: Span,
    ) -> Option<[ExprId; N]> {
        if let Some(named) = args.iter().find_map(|a| a.name.as_ref()) {
            let msg = format!("`{what}` takes positional arguments, not named ones");
            self.error(codes::BAD_CALL, named.span, msg);
            return None;
        }
        if args.len() != N {
            let msg = format!("`{what}` takes {N} argument(s), found {}", args.len());
            self.error(codes::ARG_COUNT, span, msg);
            return None;
        }
        let ids: Vec<ExprId> = args.iter().map(|a| a.value).collect();
        ids.try_into().ok()
    }

    fn old(&mut self, args: &[Arg], span: Span) -> TExprId {
        if !self.f.in_ensures {
            self.error_hint(
                codes::CONTRACT_ONLY,
                span,
                "`old(...)` is only allowed in `ensures`",
                "`old(x)` is the value of x when the function was called",
            );
        }
        let Some([a]) = self.positional::<1>(args, "old", span) else {
            return self.error_expr(span);
        };
        // The expression is evaluated on entry, where only the parameters
        // exist: hide every other scope while checking it.
        let saved_scopes = std::mem::take(&mut self.f.scopes);
        self.f.scopes = saved_scopes.first().cloned().into_iter().collect();
        let saved_ensures = std::mem::replace(&mut self.f.in_ensures, false);
        let v = self.expr(a, None);
        self.f.in_ensures = saved_ensures;
        self.f.scopes = saved_scopes;
        let ty = self.ty_of(v).clone();
        let local = self.hidden_local("old", ty.clone());
        self.f.olds.push((local, v));
        self.add(TExprKind::Local(local), ty, span)
    }

    fn convert(&mut self, target: &str, args: &[Arg], span: Span) -> TExprId {
        let Some([a]) = self.positional::<1>(args, target, span) else {
            return self.error_expr(span);
        };
        let to = match target {
            "i32" => Ty::I32,
            "i64" => Ty::I64,
            _ => Ty::F64,
        };
        let v = self.expr(a, Some(&to));
        let from = self.ty_of(v).clone();
        if from == to || from.is_bottom() {
            return v;
        }
        if matches!((&from, &to), (Ty::I32, Ty::I64) | (Ty::I32, Ty::F64)) {
            return self.add(TExprKind::Convert(v), to, span);
        }
        let hint = match (&from, &to) {
            (Ty::I64, Ty::I32) => {
                "narrow with `x.try_into[i32]()`, which returns None if the value does not fit"
            }
            (Ty::F64, _) => "phase 1 has no float-to-integer conversion",
            (Ty::I64, Ty::F64) => {
                "i64 to f64 can lose precision, so phase 1 has no such conversion"
            }
            (Ty::Distinct(_), _) => "unwrap a distinct value with `.raw` first",
            _ => "bool and numbers never convert to each other",
        };
        let msg = format!(
            "cannot convert {} to {} without losing values",
            self.name(&from),
            self.name(&to)
        );
        self.error_hint(codes::LOSSY_CONVERSION, span, msg, hint);
        self.error_expr(span)
    }

    /// `Some(x)`, `Ok(x)` and `Err(e)`.
    fn wrap_builtin(&mut self, name: &str, args: &[Arg], hint: Option<&Ty>, span: Span) -> TExprId {
        let Some([a]) = self.positional::<1>(args, name, span) else {
            return self.error_expr(span);
        };
        match name {
            "Some" => {
                let inner = match hint {
                    Some(Ty::Option(t)) => Some((**t).clone()),
                    _ => None,
                };
                let v = self.expr(a, inner.as_ref());
                if let Some(t) = &inner {
                    self.require(v, t, "the value in `Some`");
                }
                let ty = Ty::Option(Box::new(inner.unwrap_or_else(|| self.ty_of(v).clone())));
                self.add(TExprKind::Variant(1, vec![v]), ty, span)
            }
            _ => {
                let is_ok = name == "Ok";
                let (ok, err) = match hint {
                    Some(Ty::Result(o, e)) => (Some((**o).clone()), Some((**e).clone())),
                    _ => (None, None),
                };
                let want = if is_ok { ok.clone() } else { err.clone() };
                let v = self.expr(a, want.as_ref());
                if let Some(t) = &want {
                    self.require(v, t, &format!("the value in `{name}`"));
                }
                let got = self.ty_of(v).clone();
                let (ok, err) = if is_ok {
                    (Some(got), err)
                } else {
                    (ok, Some(got))
                };
                let (Some(ok), Some(err)) = (ok, err) else {
                    let other = if is_ok { "error" } else { "success" };
                    self.error_hint(
                        codes::CANNOT_INFER,
                        span,
                        format!("cannot tell the {other} type of this Result"),
                        "add a type annotation, like `let r: Result[i32, Str] = Ok(1)`",
                    );
                    return self.error_expr(span);
                };
                let tag = if is_ok { 0 } else { 1 };
                self.add(
                    TExprKind::Variant(tag, vec![v]),
                    Ty::Result(Box::new(ok), Box::new(err)),
                    span,
                )
            }
        }
    }

    /// `Point(x: 1, y: 2)` or `UserId(5)`.
    fn construct(&mut self, tid: TypeId, args: &[Arg], span: Span) -> TExprId {
        match self.prog.type_def(tid).clone() {
            TypeDef::Struct { name, fields } => {
                let Some(values) = self.named_fields(&name, &fields, args, span) else {
                    return self.error_expr(span);
                };
                self.add(TExprKind::Struct(values), Ty::Struct(tid), span)
            }
            TypeDef::Distinct { name, base } => {
                let Some([a]) = self.positional::<1>(args, &name, span) else {
                    return self.error_expr(span);
                };
                let v = self.expr(a, Some(&base));
                self.require(v, &base, &format!("the value wrapped in {name}"));
                self.add(TExprKind::Wrap(v), Ty::Distinct(tid), span)
            }
            TypeDef::Sum { name, .. } => {
                let msg = format!("`{name}` is a sum type; create one of its variants instead");
                self.error(codes::BAD_CALL, span, msg);
                self.error_expr(span)
            }
        }
    }

    fn variant(&mut self, tid: TypeId, tag: u32, args: &[Arg], span: Span) -> TExprId {
        let TypeDef::Sum { variants, .. } = self.prog.type_def(tid).clone() else {
            unreachable!("variant of a sum type")
        };
        let v = &variants[tag as usize];
        if v.fields.is_empty() {
            let msg = format!("variant `{}` has no fields", v.name);
            self.error_hint(
                codes::BAD_FIELDS,
                span,
                msg,
                format!("write `{}` without parentheses", v.name),
            );
            return self.error_expr(span);
        }
        let Some(values) = self.named_fields(&v.name, &v.fields, args, span) else {
            return self.error_expr(span);
        };
        self.add(TExprKind::Variant(tag, values), Ty::Sum(tid), span)
    }

    /// Every field named, in declaration order.
    fn named_fields(
        &mut self,
        what: &str,
        fields: &[FieldDef],
        args: &[Arg],
        span: Span,
    ) -> Option<Vec<TExprId>> {
        let expected: Vec<String> = fields.iter().map(|f| format!("{}: ...", f.name)).collect();
        let form = format!("`{what}({})`", expected.join(", "));
        if args.iter().any(|a| a.name.is_none()) {
            let msg = format!("`{what}` is created with named fields");
            self.error_hint(codes::BAD_FIELDS, span, msg, format!("write {form}"));
            return None;
        }
        let mut values = Vec::new();
        let mut ok = true;
        for (i, a) in args.iter().enumerate() {
            let n = a.name.as_ref().expect("all arguments are named");
            match fields.get(i) {
                Some(f) if f.name == n.text => {
                    let v = self.expr(a.value, Some(&f.ty));
                    self.require(v, &f.ty, &format!("field `{}`", f.name));
                    values.push(v);
                }
                _ => {
                    ok = false;
                    if fields.iter().any(|f| f.name == n.text) {
                        let msg =
                            format!("fields of `{what}` must be written in declaration order");
                        self.error_hint(codes::BAD_FIELDS, n.span, msg, format!("write {form}"));
                    } else {
                        let msg = format!("`{what}` has no field `{}`", n.text);
                        self.error_hint(codes::UNKNOWN_FIELD, n.span, msg, format!("write {form}"));
                    }
                    break;
                }
            }
        }
        if ok && args.len() < fields.len() {
            let missing: Vec<&str> = fields[args.len()..]
                .iter()
                .map(|f| f.name.as_str())
                .collect();
            let msg = format!("missing field(s) of `{what}`: {}", missing.join(", "));
            self.error_hint(codes::BAD_FIELDS, span, msg, format!("write {form}"));
            ok = false;
        }
        ok.then_some(values)
    }

    fn fn_call(&mut self, fid: FnId, args: &[Arg], span: Span) -> TExprId {
        let f = self.prog.func(fid);
        let name = f.name.clone();
        let params: Vec<Ty> = f
            .params
            .iter()
            .map(|p| f.locals[p.0 as usize].ty.clone())
            .collect();
        let ret = f.ret.clone();
        if let Some(named) = args.iter().find_map(|a| a.name.as_ref()) {
            let msg = format!("`{name}` takes positional arguments, not named ones");
            self.error(codes::BAD_CALL, named.span, msg);
            return self.error_expr(span);
        }
        if args.len() != params.len() {
            let msg = format!(
                "`{name}` takes {} argument(s), found {}",
                params.len(),
                args.len()
            );
            self.error(codes::ARG_COUNT, span, msg);
            return self.error_expr(span);
        }
        let mut values = Vec::new();
        for (a, p) in args.iter().zip(&params) {
            let v = self.expr(a.value, Some(p));
            self.require(v, p, &format!("an argument of `{name}`"));
            values.push(v);
        }
        self.add(TExprKind::Call(fid, values), ret, span)
    }

    pub(crate) fn method_call(
        &mut self,
        recv: ExprId,
        name: &Name,
        type_args: &[TypeExprId],
        args: &[ExprId],
        span: Span,
    ) -> TExprId {
        if let Some(v) = self.str_function(recv, name, args, span) {
            return v;
        }
        let r = self.expr(recv, None);
        if let Ty::Array(elem) = self.ty_of(r).clone()
            && name.text != "try_into"
        {
            return self.array_method(recv, r, &elem, name, args, span);
        }
        if name.text != "try_into" {
            if self.ty_of(r).is_bottom() {
                return self.error_expr(span);
            }
            let msg = format!("unknown method `{}`", name.text);
            self.error_hint(
                codes::BAD_CALL,
                name.span,
                msg,
                "the built-in methods are `xs.push(v)`, `xs.pop()` and `x.try_into[T]()`",
            );
            return self.error_expr(span);
        }
        if type_args.len() != 1 || !args.is_empty() {
            self.error_hint(
                codes::BAD_CALL,
                span,
                "wrong form of `try_into`",
                "write `x.try_into[i32]()`",
            );
            return self.error_expr(span);
        }
        let to = self.resolve(type_args[0]);
        let from = self.ty_of(r).clone();
        if from.is_bottom() || to.is_bottom() {
            return self.error_expr(span);
        }
        if !from.is_int() || !to.is_int() {
            let msg = format!(
                "`try_into` converts between integer types, not {} to {}",
                self.name(&from),
                self.name(&to)
            );
            self.error(codes::BAD_CALL, span, msg);
            return self.error_expr(span);
        }
        self.add(TExprKind::TryInto(r), Ty::Option(Box::new(to)), span)
    }
}

/// What to write instead of a function from another language.
fn unknown_function_hint(name: &str) -> Option<&'static str> {
    Some(match name {
        "range" => "loop over a range with `for i in 0..n:`",
        "len" => "an array's length is the field `xs.len`",
        "str" | "String" | "to_string" | "format" | "sprintf" => {
            "build strings with interpolation: \"{x}\""
        }
        "int" | "float" | "double" => "convert with `i64(x)`, `f64(x)` or `x.try_into[i32]()`",
        "println" | "printf" | "puts" | "echo" | "write" => "write `print(x)`; it adds a new line",
        _ => return None,
    })
}
