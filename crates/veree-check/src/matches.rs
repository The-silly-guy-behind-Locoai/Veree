//! `match` and its patterns.

use crate::control::Joined;
use crate::{Checker, Mode};
use veree_ast::tast::*;
use veree_ast::{ExprId, ExprKind, Member, Pattern};
use veree_diagnostics::{Span, codes};

/// One case a `match` must cover: its name and its fields.
struct Case {
    name: String,
    fields: Vec<FieldDef>,
}

impl Checker<'_> {
    pub(crate) fn match_expr(&mut self, id: ExprId, mode: Mode, tail: bool) -> TExprId {
        let e = self.ast.expr(id);
        let span = e.span;
        let ExprKind::Match {
            scrutinee, arms, ..
        } = &e.kind
        else {
            unreachable!("match_expr on a match")
        };
        let s = self.expr(*scrutinee, None);
        let sty = self.ty_of(s).clone();
        let cases = match &sty {
            Ty::Sum(tid) => match self.prog.type_def(*tid) {
                TypeDef::Sum { variants, .. } => variants
                    .iter()
                    .map(|v| Case {
                        name: v.name.clone(),
                        fields: v.fields.clone(),
                    })
                    .collect(),
                _ => vec![],
            },
            Ty::Option(t) => vec![case("None", None), case("Some", Some(t))],
            Ty::Result(t, e) => vec![case("Ok", Some(t)), case("Err", Some(e))],
            Ty::Error => return self.error_expr(span),
            other => {
                let msg = format!(
                    "`match` works on sum types, Option and Result, not {}",
                    self.name(other)
                );
                self.error_hint(
                    codes::BAD_MATCH,
                    span,
                    msg,
                    "use `if`/`elif`/`else` to branch on other values",
                );
                return self.error_expr(span);
            }
        };
        let own_sum = matches!(sty, Ty::Sum(_));
        let hint = match &mode {
            Mode::Value(h) => h.clone(),
            Mode::Discard => None,
        };
        let has_value = matches!(mode, Mode::Value(_));
        let mut covered = vec![false; cases.len()];
        let mut wildcard = false;
        let mut joined = Joined::new(hint);
        let mut out = Vec::new();
        for m in arms {
            let Member::Item { item: arm, .. } = m else {
                continue;
            };
            self.push_scope();
            let pattern = self.pattern(
                &arm.pattern,
                &cases,
                &mut covered,
                &mut wildcard,
                own_sum,
                &sty,
            );
            let body = self.branch(arm.body, has_value, &joined, tail);
            self.pop_scope();
            joined.add(self, body);
            out.push(TArm { pattern, body });
        }
        let missing: Vec<&str> = cases
            .iter()
            .zip(&covered)
            .filter(|(_, c)| !**c)
            .map(|(c, _)| c.name.as_str())
            .collect();
        let head = Span {
            start: span.start,
            end: self.ast.expr(*scrutinee).span.end,
        };
        if !wildcard && !missing.is_empty() {
            let examples: Vec<String> = cases
                .iter()
                .zip(&covered)
                .filter(|(_, c)| !**c)
                .map(|(c, _)| pattern_example(c))
                .collect();
            self.error_hint(
                codes::NON_EXHAUSTIVE,
                head,
                format!("`match` does not cover {}", missing.join(", ")),
                format!("add an arm for each: {}", examples.join(", ")),
            );
        }
        let ty = if joined.all_never && !out.is_empty() {
            Ty::Never
        } else if has_value {
            joined.ty.unwrap_or(Ty::Unit)
        } else {
            Ty::Unit
        };
        self.add(TExprKind::Match(s, out), ty, span)
    }

    fn pattern(
        &mut self,
        p: &Pattern,
        cases: &[Case],
        covered: &mut [bool],
        wildcard: &mut bool,
        own_sum: bool,
        sty: &Ty,
    ) -> TPattern {
        let Pattern::Variant { name, bindings } = p else {
            let Pattern::Wildcard(span) = p else {
                unreachable!("two kinds of pattern")
            };
            if own_sum && self.levels[self.module] != Level::Sketch {
                let names: Vec<&str> = cases.iter().map(|c| c.name.as_str()).collect();
                self.error_hint(
                    codes::WILDCARD_OWN_SUM,
                    *span,
                    format!("`_` is not allowed when matching on your own type {}", self.name(sty)),
                    format!(
                        "list every variant ({}) so that adding a variant later points you at this match",
                        names.join(", ")
                    ),
                );
            } else if *wildcard {
                self.error(
                    codes::UNREACHABLE_ARM,
                    *span,
                    "this arm comes after `_`, so it can never match",
                );
            } else if covered.iter().all(|c| *c) {
                self.error(
                    codes::UNREACHABLE_ARM,
                    *span,
                    "`_` can never match: every case is already covered",
                );
            }
            *wildcard = true;
            return TPattern::Wildcard;
        };
        if *wildcard {
            self.error(
                codes::UNREACHABLE_ARM,
                name.span,
                "this arm comes after `_`, so it can never match",
            );
        }
        let Some(tag) = cases.iter().position(|c| c.name == name.text) else {
            let names: Vec<&str> = cases.iter().map(|c| c.name.as_str()).collect();
            let msg = format!("`{}` is not a case of {}", name.text, self.name(sty));
            self.error_hint(
                codes::BAD_PATTERN,
                name.span,
                msg,
                format!("the cases are {}", names.join(", ")),
            );
            return TPattern::Wildcard;
        };
        if covered[tag] {
            let msg = format!("`{}` is already matched by an earlier arm", name.text);
            self.error(codes::UNREACHABLE_ARM, name.span, msg);
        }
        covered[tag] = true;
        let case = &cases[tag];
        let mut out: Vec<(u32, LocalId)> = Vec::new();
        let builtin = !own_sum;
        for b in bindings.iter().flatten() {
            let (index, local_name) = if builtin {
                if case.fields.is_empty()
                    || bindings.as_ref().is_some_and(|bs| bs.len() != 1)
                    || b.rename.is_some()
                {
                    let msg = format!(
                        "`{}` binds exactly one name, like `{}(x)`",
                        case.name, case.name
                    );
                    let msg = if case.fields.is_empty() {
                        format!("`{}` has no value to bind", case.name)
                    } else {
                        msg
                    };
                    self.error(codes::BAD_PATTERN, b.field.span, msg);
                    break;
                }
                (0, &b.field)
            } else {
                let Some(i) = case.fields.iter().position(|f| f.name == b.field.text) else {
                    let fields: Vec<&str> = case.fields.iter().map(|f| f.name.as_str()).collect();
                    let msg = format!("`{}` has no field `{}`", case.name, b.field.text);
                    let hint = if fields.is_empty() {
                        format!("write `{}` without parentheses", case.name)
                    } else {
                        format!("its fields are {}", fields.join(", "))
                    };
                    self.error_hint(codes::UNKNOWN_FIELD, b.field.span, msg, hint);
                    // Declare the name anyway, so its uses do not also fail.
                    let name = &b.rename.as_ref().unwrap_or(&b.field).text;
                    self.declare(name, Ty::Error, false, b.field.span);
                    continue;
                };
                if out.iter().any(|(j, _)| *j == i as u32) {
                    self.error(
                        codes::BAD_PATTERN,
                        b.field.span,
                        format!("field `{}` is bound twice", b.field.text),
                    );
                    continue;
                }
                (i as u32, b.rename.as_ref().unwrap_or(&b.field))
            };
            let ty = case.fields[index as usize].ty.clone();
            let local = self.declare(&local_name.text, ty, false, local_name.span);
            out.push((index, local));
        }
        TPattern::Tag {
            tag: tag as u32,
            bindings: out,
        }
    }
}

fn case(name: &str, ty: Option<&Ty>) -> Case {
    Case {
        name: name.to_string(),
        fields: ty
            .map(|t| {
                vec![FieldDef {
                    name: "value".into(),
                    ty: t.clone(),
                }]
            })
            .unwrap_or_default(),
    }
}

fn pattern_example(c: &Case) -> String {
    if c.fields.is_empty() {
        format!("`{}: ...`", c.name)
    } else if c.name == "Some" || c.name == "Ok" || c.name == "Err" {
        format!("`{}(x): ...`", c.name)
    } else {
        let names: Vec<&str> = c.fields.iter().map(|f| f.name.as_str()).collect();
        format!("`{}({}): ...`", c.name, names.join(", "))
    }
}
