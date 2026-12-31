//! Creating struct and variant values with named fields.

use crate::Checker;
use veree_ast::Arg;
use veree_ast::tast::*;
use veree_diagnostics::{Span, codes};

impl Checker<'_> {
    /// `Point(x: 1, y: 2)` or `UserId(5)`.
    pub(crate) fn construct(&mut self, tid: TypeId, args: &[Arg], span: Span) -> TExprId {
        if self.opaque_inside(tid, span) {
            return self.error_expr(span);
        }
        match self.prog.type_def(tid).clone() {
            TypeDef::Struct { name, fields } => {
                let Some(values) = self.named_fields(&name, &fields, args, span) else {
                    return self.error_expr(span);
                };
                self.add(TExprKind::Struct(values), Ty::Struct(tid), span)
            }
            TypeDef::Distinct {
                name,
                refine: Some(_),
                ..
            } => self.refined_call(&name, span),
            TypeDef::Distinct { name, base, .. } => {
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

    pub(crate) fn variant(&mut self, tid: TypeId, tag: u32, args: &[Arg], span: Span) -> TExprId {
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
    pub(crate) fn named_fields(
        &mut self,
        what: &str,
        fields: &[FieldDef],
        args: &[Arg],
        span: Span,
    ) -> Option<Vec<TExprId>> {
        self.named_fields_infer(what, fields, args, &[], &mut Vec::new(), span)
    }

    /// Every field named, in declaration order. Field types may mention
    /// `generics`, which are bound in `b` from the values.
    pub(crate) fn named_fields_infer(
        &mut self,
        what: &str,
        fields: &[FieldDef],
        args: &[Arg],
        generics: &[String],
        b: &mut crate::generics::Bindings,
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
                    let context = format!("field `{}`", f.name);
                    if generics.is_empty() {
                        let v = self.expr(a.value, Some(&f.ty));
                        let v = self.coerce(v, &f.ty, &context);
                        values.push(v);
                        continue;
                    }
                    let hint = if self.all_bound(&f.ty, generics, b) {
                        Some(self.subst(&f.ty, b))
                    } else {
                        None
                    };
                    let v = self.expr(a.value, hint.as_ref());
                    let vty = self.ty_of(v).clone();
                    if !self.unify(&f.ty, &vty, b) {
                        let want = self.subst(&f.ty, b);
                        self.require(v, &want, &context);
                    }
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
}
