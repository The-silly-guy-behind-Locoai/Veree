//! Control flow: blocks, `if`, `match`, assignment, `return`, `break`,
//! `continue`, `assert` and quantifiers. Loops are in `loops.rs`.

use crate::exec::{Exec, Scope, State, any, merge_all};
use crate::sorts;
use veree_ast::tast::*;

/// A path through a branch that gets to its end.
struct Path {
    /// The branch's own condition (earlier ones having failed).
    cond: String,
    /// The whole condition for taking it.
    full: String,
    /// What was assumed on it.
    facts: String,
    state: State,
    value: String,
}

/// Where an assignment stores.
pub(crate) enum Place {
    Local(LocalId),
    /// Field `index` of the struct at the inner place.
    Field(Box<Place>, u32, Ty),
    /// Element `index` of array `reference`, written `at`.
    Index {
        at: TExprId,
        reference: String,
        index: String,
        array_ty: Ty,
    },
}

impl Exec<'_> {
    pub fn control(&mut self, id: TExprId) -> Option<String> {
        let e = self.prog.expr(id);
        let (ty, span) = (&e.ty, e.span);
        match &e.kind {
            TExprKind::Block(stmts) => {
                let mut last = "0".to_string();
                for s in stmts {
                    last = self.exec(*s)?;
                }
                Some(if *ty == Ty::Unit { "0".into() } else { last })
            }
            TExprKind::If(branches, otherwise) => self.exec_if(branches, *otherwise, ty),
            TExprKind::Match(scrutinee, arms) => self.exec_match(*scrutinee, arms, ty),
            TExprKind::Loop {
                kind,
                invariants,
                decreases,
                body,
            } => self.exec_loop(kind, invariants, decreases.as_ref(), *body),
            TExprKind::Let(l, v) => {
                let x = self.exec(*v)?;
                self.set_local(*l, x);
                Some("0".into())
            }
            TExprKind::Assign(target, op, value) => {
                let place = self.place(*target)?;
                let v = self.exec(*value)?;
                // The bounds are checked after the value is computed.
                self.place_bounds(&place, span);
                let v = match op {
                    None => v,
                    Some(op) => {
                        let old = self.read(&place);
                        let full = self.ty(*target);
                        let ty = self.prog.base(full);
                        let v = self.arith(Check::Op(id), *op, &old, &v, &ty, span, *value);
                        // `p += 1` on a refinement type: the new value is checked.
                        self.refine_goal(Check::Refine(id), full, &v, span);
                        v
                    }
                };
                self.write(&place, v);
                Some("0".into())
            }
            TExprKind::Return(v) => {
                let value = match v {
                    Some(v) => self.exec(*v)?,
                    None => "0".into(),
                };
                self.check_ensures(&value);
                None
            }
            // Code not written yet: proved only where it cannot be reached.
            TExprKind::Todo => {
                self.goal(
                    Check::Op(id),
                    "false",
                    span,
                    "`todo()` is never reached".into(),
                );
                None
            }
            TExprKind::Break | TExprKind::Continue => {
                let cond = self.path_since_loop();
                let state = self.state.clone();
                let ctx = self.loops.last_mut().expect("break inside a loop");
                if matches!(e.kind, TExprKind::Break) {
                    ctx.breaks.push((cond, state));
                } else {
                    ctx.next.push((cond, state));
                }
                None
            }
            // Trusted, not looked into: what the block may change is
            // unknown afterwards, its value is fresh, and its `trusted
            // ensures` lines are assumed. Its steps are some number more.
            TExprKind::Unsafe {
                body,
                result,
                trusted,
                ..
            } => {
                self.havoc_loop(&[*body]);
                let more = self.fresh("Int", "unsafe_steps");
                self.assume(format!("(>= {more} 0)"));
                self.state.steps = format!("(+ {} {more})", self.state.steps);
                let value = if matches!(ty, Ty::Unit | Ty::Never) {
                    "0".to_string()
                } else {
                    let v = self.fresh_ty(&ty.clone(), "result");
                    self.set_local(*result, v.clone());
                    v
                };
                for c in trusted {
                    let v = self.spec_exec(c.cond)?;
                    self.assume(v);
                }
                Some(value)
            }
            TExprKind::Assert(c) => {
                let v = self.spec_exec(c.cond)?;
                let msg = match &c.recursion {
                    Some(f) => format!(
                        "`decreases` goes down and stays non-negative in this call of `{f}`: {}",
                        c.text
                    ),
                    None => format!("`assert` holds: {}", c.text),
                };
                self.goal(Check::Contract(c.cond), &v, c.span, msg);
                self.assume(v);
                Some("0".into())
            }
            TExprKind::Quantified {
                forall,
                var,
                lo,
                hi,
                body,
            } => self.quantified(*forall, *var, *lo, *hi, *body),
            TExprKind::Task(..) | TExprKind::Scope(_) | TExprKind::Spawn(_) => self.task(id),
            // Whatever C gives back.
            TExprKind::Extern(f) => {
                let ret = &self.prog.func(*f).ret;
                Some(self.fresh_ty(ret, "c_result"))
            }
            _ => unreachable!("every expression kind is handled"),
        }
    }

    /// The assumptions made since the innermost loop's body began.
    fn path_since_loop(&self) -> String {
        let depth = self.loops.last().map_or(0, |l| l.depth);
        self.facts_since(depth)
    }

    fn exec_if(
        &mut self,
        branches: &[(TExprId, TExprId)],
        otherwise: Option<TExprId>,
        ty: &Ty,
    ) -> Option<String> {
        let depth = self.scopes.len();
        let mut live: Vec<Path> = Vec::new();
        let mut negs: Vec<String> = Vec::new();
        // What evaluating each condition taught (a call's `ensures`),
        // which holds when the earlier conditions failed.
        let mut learned: Vec<String> = Vec::new();
        // A later condition that never ends (`elif exit(1):`): only the
        // branches taken before it get to the end of the `if`.
        let mut stopped = false;
        for (c, body) in branches {
            let before = self.scopes.len();
            let Some(cond) = self.exec(*c) else {
                stopped = true;
                break;
            };
            let facts = self.facts_since(before);
            if facts != "true" {
                learned.push(format!("(=> (and true {}) {facts})", negs.join(" ")));
            }
            self.branch(&cond, &negs, *body, &mut live);
            negs.push(format!("(not {cond})"));
            self.assume(format!("(not {cond})"));
        }
        match otherwise {
            _ if stopped => {}
            Some(body) => self.branch("true", &negs, body, &mut live),
            None => live.push(Path {
                cond: "true".into(),
                full: format!("(and true {})", negs.join(" ")),
                facts: "true".into(),
                state: self.state.clone(),
                value: "0".into(),
            }),
        }
        self.scopes.truncate(depth);
        for fact in learned {
            self.assume(fact);
        }
        self.join(live, ty)
    }

    /// Run `body` where `cond` holds (after the earlier conditions `negs`
    /// failed), recording the path if it gets to the end.
    fn branch(&mut self, cond: &str, negs: &[String], body: TExprId, live: &mut Vec<Path>) {
        let depth = self.scopes.len();
        let before = self.state.clone();
        self.assume(cond.to_string());
        if let Some(value) = self.exec(body) {
            live.push(Path {
                cond: cond.to_string(),
                full: format!("(and {cond} {})", negs.join(" ")),
                facts: self.facts_since(depth),
                state: self.state.clone(),
                value,
            });
        }
        self.scopes.truncate(depth);
        self.state = before;
    }

    /// Continue after a branching construct with its live paths merged.
    /// What each path learned (callee `ensures`, facts about new arrays)
    /// still holds where that path was taken.
    fn join(&mut self, live: Vec<Path>, ty: &Ty) -> Option<String> {
        let paths: Vec<(String, State)> = live
            .iter()
            .map(|p| (p.cond.clone(), p.state.clone()))
            .collect();
        self.state = merge_all(&paths)?;
        let fulls: Vec<String> = live.iter().map(|p| p.full.clone()).collect();
        self.assume(any(&fulls));
        for p in &live {
            if p.facts != "true" {
                self.assume(format!("(=> {} {})", p.full, p.facts));
            }
        }
        if *ty == Ty::Unit || *ty == Ty::Never {
            return Some("0".into());
        }
        let (last, rest) = live.split_last().expect("a live path");
        let mut value = last.value.clone();
        for p in rest.iter().rev() {
            if p.value != value {
                value = format!("(ite {} {} {value})", p.cond, p.value);
            }
        }
        Some(value)
    }

    fn exec_match(&mut self, scrutinee: TExprId, arms: &[TArm], ty: &Ty) -> Option<String> {
        let sty = self.ty(scrutinee);
        let s = self.exec(scrutinee)?;
        let depth = self.scopes.len();
        let mut live = Vec::new();
        let mut negs: Vec<String> = Vec::new();
        for arm in arms {
            let cond = match &arm.pattern {
                TPattern::Wildcard => "true".to_string(),
                TPattern::Tag { tag, bindings } => {
                    let (c, fields) = sorts::ctor(self.prog, sty, *tag);
                    let types = sorts::field_types(self.prog, sty, *tag);
                    for (field, local) in bindings {
                        let v = format!("({} {s})", fields[*field as usize]);
                        self.set_local(*local, v.clone());
                        self.typed(&v, &types[*field as usize]);
                    }
                    format!("((_ is {c}) {s})")
                }
            };
            self.branch(&cond, &negs, arm.body, &mut live);
            negs.push(format!("(not {cond})"));
            self.assume(format!("(not {cond})"));
        }
        self.scopes.truncate(depth);
        self.join(live, ty)
    }

    fn quantified(
        &mut self,
        forall: bool,
        var: LocalId,
        lo: TExprId,
        hi: TExprId,
        body: TExprId,
    ) -> Option<String> {
        let lo = self.exec(lo)?;
        let hi = self.exec(hi)?;
        *self.counter += 1;
        let q = format!("q_{}", self.counter);
        let before = self.state.clone();
        let depth = self.scopes.len();
        self.scopes.push(Scope::Bind {
            var: q.clone(),
            lo: lo.clone(),
            hi: hi.clone(),
        });
        self.set_local(var, q.clone());
        let value = self.exec(body);
        // Facts learned inside (callee `ensures`) hold for every `q`.
        let facts: Vec<String> = self.scopes[depth + 1..]
            .iter()
            .filter_map(|s| match s {
                Scope::Assume(a) => Some(a.clone()),
                Scope::Bind { .. } => None,
            })
            .collect();
        self.scopes.truncate(depth);
        self.state = before;
        let range = format!("(and (<= {lo} {q}) (< {q} {hi}))");
        if !facts.is_empty() {
            self.assume(format!(
                "(forall (({q} Int)) (=> {range} (and true {})))",
                facts.join(" ")
            ));
        }
        // A body that never ends: the program gets past this only where
        // there is nothing to go through.
        let Some(value) = value else {
            self.assume(format!("(>= {lo} {hi})"));
            return Some(forall.to_string());
        };
        Some(if forall {
            format!("(forall (({q} Int)) (=> {range} {value}))")
        } else {
            format!("(exists (({q} Int)) (and {range} {value}))")
        })
    }

    /// Evaluate the parts of an assignment target, in order.
    pub(crate) fn place(&mut self, id: TExprId) -> Option<Place> {
        let e = self.prog.expr(id);
        Some(match &e.kind {
            TExprKind::Local(l) => Place::Local(*l),
            TExprKind::Field(base, i) => {
                let inner = self.place(*base)?;
                Place::Field(Box::new(inner), *i, self.ty(*base).clone())
            }
            TExprKind::Index(base, index) => {
                let reference = self.exec(*base)?;
                let index = self.exec(*index)?;
                Place::Index {
                    at: id,
                    reference,
                    index,
                    array_ty: self.ty(*base).clone(),
                }
            }
            _ => unreachable!("checked program: assignment to a place"),
        })
    }

    /// Goals: every index in an assignment target is in bounds.
    fn place_bounds(&mut self, place: &Place, span: veree_diagnostics::Span) {
        match place {
            Place::Local(_) => {}
            Place::Field(inner, _, _) => self.place_bounds(inner, span),
            Place::Index {
                reference,
                index,
                at,
                ..
            } => {
                let len = self.array_len(reference);
                let msg = format!("the index in `{}` is within bounds", self.text(span));
                let goal = format!("(and (<= 0 {index}) (< {index} {len}))");
                self.goal(Check::Op(*at), &goal, span, msg);
            }
        }
    }

    fn read(&mut self, place: &Place) -> String {
        match place {
            Place::Local(l) => self.local(*l),
            Place::Field(inner, i, ty) => {
                let base = self.read(inner);
                let (_, fields) = sorts::ctor(self.prog, ty, 0);
                format!("({} {base})", fields[*i as usize])
            }
            Place::Index {
                reference,
                index,
                array_ty,
                ..
            } => {
                let Ty::Array(elem) = array_ty else {
                    unreachable!("array")
                };
                let heap = &self.state.heap[&sorts::heap_name(self.prog, elem)];
                format!("(select (select {heap} {reference}) {index})")
            }
        }
    }

    pub(crate) fn write(&mut self, place: &Place, value: String) {
        match place {
            Place::Local(l) => self.set_local(*l, value),
            Place::Field(inner, i, ty) => {
                let base = self.read(inner);
                let (c, fields) = sorts::ctor(self.prog, ty, 0);
                let parts: Vec<String> = fields
                    .iter()
                    .enumerate()
                    .map(|(k, f)| {
                        if k == *i as usize {
                            value.clone()
                        } else {
                            format!("({f} {base})")
                        }
                    })
                    .collect();
                self.write(inner, format!("({c} {})", parts.join(" ")));
            }
            Place::Index {
                reference,
                index,
                array_ty,
                ..
            } => {
                let (r, i, t) = (reference.clone(), index.clone(), array_ty.clone());
                self.store_index(&t, &r, &i, &value);
            }
        }
    }
}
