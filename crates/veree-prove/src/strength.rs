//! The spec strength check: make small changes to the body of each fully
//! proved function that has an `ensures`, and prove it again. A change
//! that still passes every proof shows a behavior the contracts do not
//! pin down: the spec is too weak (or the change does not alter behavior).

use crate::{Status, prove, prove_only};
use veree_ast::tast::*;
use veree_diagnostics::{Sources, Span, one_line};

/// A change that every proof still accepts.
#[derive(Debug, Clone, PartialEq)]
pub struct Survivor {
    pub function: String,
    pub span: Span,
    /// What was changed: "`x < lo` changed to `x <= lo`".
    pub change: String,
}

/// What the check did.
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub survivors: Vec<Survivor>,
    /// Changes tried.
    pub tried: usize,
    /// Functions whose bodies were changed.
    pub checked: Vec<String>,
    /// Functions with an `ensures` left out because a check in them is not
    /// proved yet.
    pub unproved: Vec<String>,
}

/// One small change to a program: which expression gets which new kind.
struct Change {
    at: TExprId,
    kind: TExprKind,
    text: String,
}

/// The functions of the standard library are left out: whoever runs the
/// check on their own file cannot change them.
pub fn strength(prog: &TProgram, sources: &Sources) -> Result<Report, String> {
    let goals = prove(prog, sources)?;
    let mut report = Report::default();
    let in_std = |at: u32| {
        let holds = |f: &&veree_diagnostics::SourceFile| f.base <= at && at < f.end();
        let file = sources.files.iter().find(holds);
        file.is_some_and(|f| f.name.starts_with("std/"))
    };
    for (i, f) in prog.fns.iter().enumerate() {
        let external = prog.externs.contains_key(&FnId(i as u32));
        if f.ensures.is_empty() || in_std(f.span.start) || external {
            continue;
        }
        let mine: Vec<_> = goals.iter().filter(|g| g.function == f.name).collect();
        if mine.iter().any(|g| g.status != Status::Proved) {
            report.unproved.push(f.name.clone());
            continue;
        }
        report.checked.push(f.name.clone());
        let fid = FnId(i as u32);
        let mut changes = Vec::new();
        Changer {
            prog,
            sources,
            out: &mut changes,
        }
        .body(f);
        for c in changes {
            report.tried += 1;
            let mut mutant = prog.clone();
            mutant.exprs[c.at.0 as usize].kind = c.kind;
            let goals = prove_only(&mutant, sources, |g| g == fid)?;
            let all_proved = !goals.is_empty() && goals.iter().all(|g| g.status == Status::Proved);
            let span = prog.expr(c.at).span;
            let survivor = Survivor {
                function: f.name.clone(),
                span,
                change: c.text,
            };
            if all_proved && !report.survivors.contains(&survivor) {
                report.survivors.push(survivor);
            }
        }
    }
    Ok(report)
}

struct Changer<'a> {
    prog: &'a TProgram,
    sources: &'a Sources,
    out: &'a mut Vec<Change>,
}

impl Changer<'_> {
    fn body(&mut self, f: &TFn) {
        self.walk(f.body);
        // Return a constant instead of the body's value.
        let value = match &self.prog.expr(f.body).kind {
            TExprKind::Block(items) => items.last().copied(),
            _ => Some(f.body),
        };
        if let Some(v) = value {
            let constant = match f.ret {
                Ty::I32 | Ty::I64 => Some((TExprKind::Int(0), "0")),
                Ty::Bool => Some((TExprKind::Bool(false), "false")),
                _ => None,
            };
            if let Some((kind, shown)) = constant
                && self.prog.expr(v).ty == f.ret
                && !matches!(
                    self.prog.expr(v).kind,
                    TExprKind::Int(0) | TExprKind::Bool(false)
                )
            {
                let text = format!("`{}` changed to `{shown}`", self.text(v));
                self.out.push(Change { at: v, kind, text });
            }
        }
    }

    /// Changes everywhere in the body except inside contracts (loop
    /// invariants, `decreases`, `assert`), which are spec, not code.
    fn walk(&mut self, id: TExprId) {
        let e = self.prog.expr(id);
        match &e.kind {
            TExprKind::Compare(op, a, b) => {
                let flipped = match op {
                    CmpOp::Lt => CmpOp::Le,
                    CmpOp::Le => CmpOp::Lt,
                    CmpOp::Gt => CmpOp::Ge,
                    CmpOp::Ge => CmpOp::Gt,
                    CmpOp::Eq => CmpOp::Ne,
                    CmpOp::Ne => CmpOp::Eq,
                };
                let text = format!(
                    "`{}` changed to `{} {} {}`",
                    self.text(id),
                    self.text(*a),
                    symbol(flipped),
                    self.text(*b)
                );
                self.out.push(Change {
                    at: id,
                    kind: TExprKind::Compare(flipped, *a, *b),
                    text,
                });
            }
            TExprKind::Int(n) => {
                let fits = |m: &i64| e.ty != Ty::I32 || i32::try_from(*m).is_ok();
                for m in [n.checked_add(1), n.checked_sub(1)]
                    .into_iter()
                    .flatten()
                    .filter(fits)
                {
                    let text = format!("`{}` changed to `{m}`", self.text(id));
                    self.out.push(Change {
                        at: id,
                        kind: TExprKind::Int(m),
                        text,
                    });
                }
            }
            TExprKind::If(branches, Some(otherwise)) if branches.len() == 1 => {
                let (cond, then) = branches[0];
                let text = format!("swapped the branches of `if {}`", self.text(cond));
                self.out.push(Change {
                    at: id,
                    kind: TExprKind::If(vec![(cond, *otherwise)], Some(then)),
                    text,
                });
            }
            TExprKind::Block(items) => {
                for s in items {
                    let k = &self.prog.expr(*s).kind;
                    if matches!(k, TExprKind::Assign(..) | TExprKind::Push(..)) {
                        let text = format!("deleted `{}`", self.text(*s));
                        self.out.push(Change {
                            at: *s,
                            kind: TExprKind::Unit,
                            text,
                        });
                    }
                }
            }
            _ => {}
        }
        match &e.kind {
            // The prover trusts an `unsafe:` block without reading it, so
            // a change inside it says nothing about the specs.
            TExprKind::Assert(_) | TExprKind::Quantified { .. } | TExprKind::Unsafe { .. } => {}
            TExprKind::Loop { kind, body, .. } => {
                match kind {
                    TLoop::While(c) => self.walk(*c),
                    TLoop::Range { lo, hi, .. } => {
                        self.walk(*lo);
                        self.walk(*hi);
                    }
                    TLoop::Each { array, .. } => self.walk(*array),
                    TLoop::Forever => {}
                }
                self.walk(*body);
            }
            _ => {
                for c in veree_ast::walk::children(self.prog, id) {
                    self.walk(c);
                }
            }
        }
    }

    fn text(&self, id: TExprId) -> String {
        let span = self.prog.expr(id).span;
        let file = self.sources.file_of(span.start);
        let (a, b) = (
            file.local(span.start) as usize,
            file.local(span.end) as usize,
        );
        let raw = file.text.get(a..b).unwrap_or("?");
        one_line(raw)
    }
}

fn symbol(op: CmpOp) -> &'static str {
    match op {
        CmpOp::Eq => "==",
        CmpOp::Ne => "!=",
        CmpOp::Lt => "<",
        CmpOp::Le => "<=",
        CmpOp::Gt => ">",
        CmpOp::Ge => ">=",
    }
}
