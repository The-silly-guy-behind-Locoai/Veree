//! Calls: functions, built-ins, conversions and methods.

use crate::Checker;
use veree_ast::tast::*;
use veree_ast::{Arg, ExprId, Name, TypeExprId};
use veree_diagnostics::{Span, codes};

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
                let mut v = self.expr(a, None);
                self.require_printable(v, "print");
                // A measure prints with its unit: `12.5 m/s`.
                if let Ty::Measure(_, units) = self.ty_of(v) {
                    let unit = format!(" {}", veree_ast::unit_text(units.clone()));
                    let parts = vec![TInterp::Value(v), TInterp::Text(unit)];
                    v = self.add(TExprKind::Interp(parts), Ty::Str, self.prog.expr(v).span);
                }
                self.add(TExprKind::Print(v), Ty::Unit, span)
            }
            "old" => self.old(args, span),
            "i32" | "i64" | "f64" => self.convert(name, args, span),
            "Some" | "Ok" | "Err" => self.wrap_builtin(name, args, hint, span),
            "Secret" => self.secret_new(args, hint, span),
            "Untrusted" => self.untrusted_new(args, span),
            "read_line" => self.read_line(args, span),
            "random" => {
                let Some([lo, hi]) = self.positional::<2>(args, name, span) else {
                    return self.error_expr(span);
                };
                let lo = self.expr(lo, Some(&Ty::I64));
                let lo = self.coerce(lo, &Ty::I64, "the lowest number");
                let hi = self.expr(hi, Some(&Ty::I64));
                let hi = self.coerce(hi, &Ty::I64, "the number above the highest");
                self.add(TExprKind::Random(lo, hi), Ty::I64, span)
            }
            "now" => {
                if !args.is_empty() {
                    let msg = format!("`now` takes no arguments, found {}", args.len());
                    self.error(codes::BAD_CALL, span, msg);
                    return self.error_expr(span);
                }
                self.add(TExprKind::Now, Ty::I64, span)
            }
            "table_key" if self.in_std() && args.is_empty() => {
                self.add(TExprKind::TableKey, Ty::I64, span)
            }
            "todo" => {
                if !args.is_empty() {
                    let msg = format!("`todo` takes no arguments, found {}", args.len());
                    let hint = "say what is missing in a comment above the line";
                    self.error_hint(codes::BAD_CALL, span, msg, hint);
                    return self.error_expr(span);
                }
                self.add(TExprKind::Todo, Ty::Never, span)
            }
            "Syntax" if self.lookup(name).is_none() => {
                let tid = self.syntax_type();
                self.construct(tid, args, span)
            }
            "Html" | "Sql" | "ShellArg" | "SafePath" if self.lookup(name).is_none() => {
                self.safe_new(name, args, span)
            }
            _ if SysOp::from_name(name).is_some() => self
                .system_call(name, args, span)
                .unwrap_or_else(|| self.error_expr(span)),
            _ => {
                if let Some(local) = self.lookup(name) {
                    match self.f.locals[local.0 as usize].ty {
                        Ty::Fn(..) => return self.value_call(local, callee.span, args, span),
                        Ty::Error => {
                            self.check_args(args.iter().map(|a| a.value));
                            return self.error_expr(span);
                        }
                        _ => {}
                    }
                }
                let Some(key) = self.resolve_key(name, callee.span) else {
                    self.check_args(args.iter().map(|a| a.value));
                    return self.error_expr(span);
                };
                if let Some(&tid) = self.type_names.get(&key) {
                    return self.construct(tid, args, span);
                }
                if let Some(&(tid, tag)) = self.variants.get(&key) {
                    return self.variant(tid, tag, args, span);
                }
                if let Some(&fid) = self.fn_names.get(&key) {
                    return self.fn_call(fid, args, span);
                }
                if self.generic_types.contains_key(&key) {
                    return self.generic_construct(&key, None, args, hint, span);
                }
                if let Some((template, tag)) = self.generic_variants.get(&key).cloned() {
                    return self.generic_construct(&template, Some(tag), args, hint, span);
                }
                if let Some(&src) = self.fn_sources.get(&key) {
                    if let Some(named) = args.iter().find_map(|a| a.name.as_ref()) {
                        let msg = format!("`{name}` takes positional arguments, not named ones");
                        self.error(codes::BAD_CALL, named.span, msg);
                        return self.error_expr(span);
                    }
                    let values: Vec<ExprId> = args.iter().map(|a| a.value).collect();
                    return self.call_source(src, vec![], &values, hint, span);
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
                self.check_args(args.iter().map(|a| a.value));
                self.error_expr(span)
            }
        }
    }

    /// Exactly `N` positional arguments.
    pub(crate) fn positional<const N: usize>(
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
                "i64 to f64 can lose precision; an i32 never does: match on `x.try_into[i32]()`, then convert that"
            }
            (Ty::Distinct(_), _) => "unwrap a distinct value with `.raw` first",
            (Ty::Measure(..), _) => "take the unit away with `.raw` first",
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
                let mut v = self.expr(a, inner.as_ref());
                if let Some(t) = &inner {
                    v = self.coerce(v, t, "the value in `Some`");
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
                let mut v = self.expr(a, want.as_ref());
                if let Some(t) = &want {
                    v = self.coerce(v, t, &format!("the value in `{name}`"));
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
            self.check_args(args.iter().map(|a| a.value));
            return self.error_expr(span);
        }
        let modes = self.prog.func(fid).modes.clone();
        let mut values = Vec::new();
        for ((a, p), mode) in args.iter().zip(&params).zip(modes) {
            let v = self.argument_value(a.value, mode, Some(p), &name);
            let v = self.coerce_argument(v, mode, p, &format!("an argument of `{name}`"));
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
        hint: Option<&Ty>,
        span: Span,
    ) -> TExprId {
        if let Some(v) = self.str_function(recv, name, args, span) {
            return v;
        }
        if name.text != "try_into" && !type_args.is_empty() {
            self.error_hint(
                codes::BAD_CALL,
                span,
                format!("`{}` does not take type arguments", name.text),
                "type arguments are inferred from the arguments and the expected type",
            );
            return self.error_expr(span);
        }
        if let Some(v) = self.safe_call(recv, name, args, span) {
            return v;
        }
        if let Some(v) = self.task_call(recv, name, args, hint, span) {
            return v;
        }
        if let Some(v) = self.module_call(recv, name, args, hint, span) {
            return v;
        }
        if let Some(v) = self.associated_call(recv, name, args, hint, span) {
            return v;
        }
        let r = self.expr(recv, None);
        // Any value can be copied and hashed, type parameters and cells too.
        let special = matches!(self.ty_of(r), Ty::Param(_) | Ty::Shared(_));
        if args.is_empty() && name.text == "hash" {
            return self.hash_call(r, None, span);
        }
        if let ([h, f], "hash_from", true) = (args, name.text.as_str(), self.in_std()) {
            let h = self.expr(*h, Some(&Ty::I64));
            let f = self.expr(*f, Some(&Ty::I64));
            return self.hash_call(r, Some((h, f)), span);
        }
        if args.is_empty() && name.text == "clone" && special {
            return self.clone_call(r, span);
        }
        if let Some(v) = self.task_method(r, name, args, span) {
            return v;
        }
        if let Some(v) = self.value_method(r, recv, name, args, hint, span) {
            return v;
        }
        if name.text == "ct_eq" {
            return self.ct_eq_call(r, args, span);
        }
        if name.text == "to_i64" {
            return self.parse_int_call(r, args, span);
        }
        if name.text == "near" && matches!(self.ty_of(r).plain(), Ty::F64) {
            return self.near_call(r, args, span);
        }
        if name.text == "clone" && args.is_empty() {
            return self.clone_call(r, span);
        }
        if let Some(op) = BitOp::named(&name.text)
            && self.ty_of(r).is_int()
        {
            return self.bits_call(op, r, args, span);
        }
        // A byte is a number, safe to read from untrusted text too.
        let text = matches!(self.ty_of(r), Ty::Str)
            || matches!(self.ty_of(r), Ty::Untrusted(t) if **t == Ty::Str);
        if name.text == "byte" && text {
            let [i] = args else {
                let msg = format!("`byte` takes the index, found {} arguments", args.len());
                self.error(codes::BAD_CALL, span, msg);
                return self.error_expr(span);
            };
            let i = self.expr(*i, Some(&Ty::I64));
            let i = self.coerce(i, &Ty::I64, "the index of `byte`");
            return self.add(TExprKind::Byte(r, i), Ty::I64, span);
        }
        if let Ty::Array(elem) = self.ty_of(r).clone()
            && name.text != "try_into"
        {
            return self.array_method(recv, r, &elem, name, args, span);
        }
        if name.text != "try_into" {
            if self.ty_of(r).is_bottom() {
                return self.error_expr(span);
            }
            let msg = format!("{} has no method `{}`", self.name(self.ty_of(r)), name.text);
            self.error_hint(
                codes::BAD_CALL,
                name.span,
                msg,
                "methods are declared in an `impl` block; the built-in ones are `xs.push(v)`, `xs.pop()` and `x.try_into[T]()`",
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
