//! Control flow in the ownership pass: `match` arms and loops.

use super::{Loop, Origin, Pass, State, join};
use veree_ast::tast::*;
use veree_diagnostics::{Span, codes};

impl Pass<'_> {
    /// `match s:`: a binding is part of `s`, so moving it moves `s`. A
    /// linear `s` is used up by the `match`, and its bindings own their
    /// values.
    pub(super) fn matching(&mut self, scrutinee: TExprId, arms: &[TArm], moves: bool) {
        let linear = self.prog.is_linear(&self.prog.expr(scrutinee).ty);
        self.visit(scrutinee, linear);
        let origin = match &self.prog.expr(scrutinee).kind {
            _ if linear => Origin::Owned,
            TExprKind::Local(l) => match self.origin[l.0 as usize] {
                Origin::Borrowed => Origin::Borrowed,
                Origin::PartOf(o) => Origin::PartOf(o),
                Origin::Owned => Origin::PartOf(*l),
            },
            TExprKind::Field(..) | TExprKind::Index(..) => Origin::Borrowed,
            _ => Origin::Owned,
        };
        let mut out = State {
            dead: true,
            ..State::default()
        };
        for arm in arms {
            let saved = self.state.clone();
            if let TPattern::Tag { bindings, .. } = &arm.pattern {
                for (_, b) in bindings {
                    self.origin[b.0 as usize] = origin;
                    if !linear {
                        self.parent[b.0 as usize] = self.root(scrutinee);
                    }
                    self.declared.push(*b);
                    self.hold(*b, self.prog.expr(arm.body).span);
                }
            }
            self.visit(arm.body, moves);
            out = join(out, std::mem::replace(&mut self.state, saved));
        }
        self.state = out;
    }

    pub(super) fn looping(&mut self, kind: &TLoop, body: TExprId) {
        match kind {
            TLoop::While(c) => self.visit(*c, false),
            TLoop::Range { lo, hi, var } => {
                self.visit(*lo, false);
                self.visit(*hi, false);
                self.declared.push(*var);
            }
            TLoop::Each { array, var } => {
                self.visit(*array, false);
                self.origin[var.0 as usize] = Origin::Borrowed;
                self.parent[var.0 as usize] = self.root(*array);
                self.declared.push(*var);
            }
            TLoop::Forever => {}
        }
        let entry = self.state.clone();
        self.loops.push(Loop {
            outer: self.declared.clone(),
            before: entry.moved.keys().copied().collect(),
            exits: Vec::new(),
        });
        self.visit(body, false);
        self.end_of_iteration();
        let lp = self.loops.pop().expect("in a loop");
        let mut after = if matches!(kind, TLoop::Forever) {
            State {
                dead: true,
                ..State::default()
            }
        } else {
            join(entry, self.state.clone())
        };
        for s in lp.exits {
            after = join(after, s);
        }
        self.state = after;
    }

    /// At the end of a loop body (or a `continue`): a local from outside
    /// the loop must not stay moved, or the next iteration would use it.
    pub(super) fn end_of_iteration(&mut self) {
        let Some(lp) = self.loops.last() else {
            return;
        };
        if self.state.dead {
            return;
        }
        let outer = lp.outer.clone();
        self.leave_iteration(&outer);
        let lp = self.loops.last().expect("in a loop");
        let bad: Vec<(LocalId, Span)> = self
            .state
            .moved
            .iter()
            .filter(|(l, _)| lp.outer.contains(l) && !lp.before.contains(l))
            .map(|(l, s)| (*l, *s))
            .collect();
        for (l, span) in bad {
            let name = self.name(l).to_string();
            self.error(
                codes::USE_OF_MOVED,
                span,
                format!("`{name}` is moved inside a loop, so the next time around it is gone"),
                format!("take a copy with `{name}.clone()`, or give `{name}` a new value before the loop body ends"),
            );
            self.state.moved.remove(&l);
        }
    }
}
