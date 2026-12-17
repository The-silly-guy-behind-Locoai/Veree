//! `if`, `match` and `for`.

use crate::{Checker, Mode};
use veri_ast::tast::*;
use veri_ast::{BlockId, ContractKind, ExprId, ExprKind, ForKind, Member, Pattern, StmtKind};
use veri_diagnostics::{Span, codes};

/// One case a `match` must cover: its name and its fields.
struct Case {
    name: String,
    fields: Vec<FieldDef>,
}

impl Checker<'_> {
    pub(crate) fn if_expr(&mut self, id: ExprId, mode: Mode, tail: bool) -> TExprId {
        let e = self.ast.expr(id);
        let span = e.span;
        let ExprKind::If {
            branches,
            else_block,
        } = &e.kind
        else {
            unreachable!("if_expr on an if")
        };
        let hint = match &mode {
            Mode::Value(h) => h.clone(),
            Mode::Discard => None,
        };
        let wants_value = matches!(mode, Mode::Value(_));
        let mut missing_else = false;
        if wants_value
            && else_block.is_none()
            && let Some(h) = &hint
            && *h != Ty::Unit
            && !h.is_bottom()
        {
            self.error_hint(
                codes::TYPE_MISMATCH,
                span,
                format!(
                    "this `if` has no `else`, so it has no {} value",
                    self.name(h)
                ),
                "add an `else:` branch",
            );
            missing_else = true;
        }
        let has_value = wants_value && else_block.is_some();
        let mut joined = Joined::new(if has_value { hint } else { None });
        let mut out = Vec::new();
        for (cond, block) in branches {
            let c = self.expr(*cond, Some(&Ty::Bool));
            self.require(c, &Ty::Bool, "an `if` condition");
            let b = self.branch(*block, has_value, &joined, tail);
            joined.add(self, b);
            out.push((c, b));
        }
        let else_id = else_block.map(|block| {
            let b = self.branch(block, has_value, &joined, tail);
            joined.add(self, b);
            b
        });
        if missing_else {
            return self.error_expr(span);
        }
        let ty = match (has_value, joined.all_never && else_id.is_some()) {
            (_, true) => Ty::Never,
            (true, false) => joined.ty.unwrap_or(Ty::Unit),
            (false, false) => Ty::Unit,
        };
        self.add(TExprKind::If(out, else_id), ty, span)
    }

    fn branch(&mut self, block: BlockId, has_value: bool, joined: &Joined, tail: bool) -> TExprId {
        let mode = if has_value {
            Mode::Value(joined.ty.clone())
        } else {
            Mode::Discard
        };
        self.block(block, mode, tail)
    }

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
            if own_sum {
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

    pub(crate) fn for_expr(&mut self, id: ExprId) -> TExprId {
        let e = self.ast.expr(id);
        let span = e.span;
        let ExprKind::For { kind, body } = &e.kind else {
            unreachable!("for_expr on a for")
        };
        self.f.loops.push(false);
        self.push_scope();
        let tkind = match kind {
            ForKind::Forever => TLoop::Forever,
            ForKind::While(c) => {
                let c = self.expr(*c, Some(&Ty::Bool));
                self.require(c, &Ty::Bool, "a loop condition");
                TLoop::While(c)
            }
            ForKind::Each { var, iter } => {
                let a = self.expr(*iter, None);
                let elem = match self.ty_of(a).clone() {
                    Ty::Array(t) => *t,
                    Ty::Error => Ty::Error,
                    other => {
                        let msg =
                            format!("`for x in ...` needs an array, found {}", self.name(&other));
                        let hint = "to count, write `for i in 0..n:`";
                        self.error_hint(codes::TYPE_MISMATCH, self.ast.expr(*iter).span, msg, hint);
                        Ty::Error
                    }
                };
                let var = self.declare(&var.text, elem, false, var.span);
                TLoop::Each { var, array: a }
            }
            ForKind::Range { var, lo, hi } => {
                let (l, h) = self.range_bounds(*lo, *hi);
                let ty = self.ty_of(l).clone();
                let var = self.declare(&var.text, ty, false, var.span);
                TLoop::Range { var, lo: l, hi: h }
            }
        };
        let block = self.ast.block(*body);
        let mut invariants = Vec::new();
        let mut decreases = None;
        let mut start = 0;
        for (i, stmt) in block.stmts.iter().enumerate() {
            match &stmt.kind {
                StmtKind::Comment(_) => {}
                StmtKind::Contract(ContractKind::Invariant, e) => {
                    invariants.push(self.contract(*e, stmt.span, false));
                }
                StmtKind::Contract(ContractKind::Decreases, e) => {
                    decreases = Some(self.measure(*e, stmt.span));
                }
                _ => break,
            }
            start = i + 1;
        }
        let body = self.stmts(&block.stmts[start..], Mode::Discard, false, block.span);
        self.pop_scope();
        let has_break = self.f.loops.pop().unwrap_or(false);
        let ty = if matches!(tkind, TLoop::Forever) && !has_break {
            Ty::Never
        } else {
            Ty::Unit
        };
        let kind = TExprKind::Loop {
            kind: tkind,
            invariants,
            decreases,
            body,
        };
        self.add(kind, ty, span)
    }

    /// A `decreases` measure: an integer that must shrink every iteration
    /// and never go below zero.
    fn measure(&mut self, e: ExprId, span: Span) -> TContract {
        let saved = self.f.in_contract;
        self.f.in_contract = true;
        let v = self.expr(e, None);
        self.f.in_contract = saved;
        let ty = self.ty_of(v).clone();
        if !ty.is_int() && !ty.is_bottom() {
            let msg = format!("`decreases` needs an integer, found {}", self.name(&ty));
            self.error(codes::TYPE_MISMATCH, self.ast.expr(e).span, msg);
        }
        TContract {
            cond: v,
            text: self.text(self.ast.expr(e).span),
            span,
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

/// The common type of the branches of an `if` or `match`.
struct Joined {
    ty: Option<Ty>,
    all_never: bool,
}

impl Joined {
    fn new(hint: Option<Ty>) -> Joined {
        Joined {
            ty: hint.filter(|t| !t.is_bottom()),
            all_never: true,
        }
    }

    fn add(&mut self, c: &mut Checker, branch: TExprId) {
        let ty = c.ty_of(branch).clone();
        if ty != Ty::Never {
            self.all_never = false;
        }
        if ty.is_bottom() {
            return;
        }
        match &self.ty {
            None => self.ty = Some(ty),
            Some(t) if *t == ty => {}
            Some(t) => {
                let t = t.clone();
                c.require(branch, &t, "every branch must have the same type");
            }
        }
    }
}
