//! Tasks: `scope:` and `spawn:`, shared cells and locks.
//!
//! `spawn:` is only allowed inside a `scope:` block, which waits for its
//! tasks. A task reads the variables of the code around it and changes
//! none of them, and cannot `return`, `break` or `continue` out of its
//! block. Tasks share changing values only through `Shared[T]` cells
//! (`Shared.new(v)`, `c.get()`, `c.set(v)`) and order their work with
//! locks (`Lock.new()`, `l.acquire()`, `l.release()`). Reading or changing
//! a cell or lock is the effect `task`.

use crate::Checker;
use veree_ast::tast::*;
use veree_ast::{BlockId, ExprId, ExprKind, Name};
use veree_diagnostics::{Span, codes};

/// An enclosing `scope:` or `spawn:` block.
pub(crate) enum Conc {
    Scope,
    /// A task, with the number of locals declared before it: those belong
    /// to the code that spawns it.
    Spawn(usize),
}

impl Checker<'_> {
    pub(crate) fn scope_stmt(&mut self, body: BlockId, span: Span) -> TExprId {
        self.f.conc.push(Conc::Scope);
        let b = self.block(body, crate::Mode::Discard, false);
        self.f.conc.pop();
        self.add(TExprKind::Scope(b), Ty::Unit, span)
    }

    pub(crate) fn spawn_stmt(&mut self, body: BlockId, span: Span) -> TExprId {
        if !matches!(self.f.conc.last(), Some(Conc::Scope)) {
            self.error_hint(
                codes::SPAWN_OUTSIDE_SCOPE,
                span,
                "`spawn` is only allowed directly inside a `scope:` block",
                "put the tasks in a `scope:` block, which waits for all of them",
            );
        }
        let start = self.f.locals.len();
        self.f.conc.push(Conc::Spawn(start));
        // `break` and `continue` cannot reach a loop outside the task.
        let loops = std::mem::take(&mut self.f.loops);
        let b = self.block(body, crate::Mode::Discard, false);
        self.f.loops = loops;
        self.f.conc.pop();
        let id = self.add(TExprKind::Spawn(b), Ty::Unit, span);
        let captured = self.captured(b, start);
        let held = captured
            .iter()
            .map(|l| self.f.locals[l.0 as usize].ty.clone())
            .find(|t| self.holds_opaque(t));
        if let Some(ty) = held {
            let what = format!("a task cannot be given {}", self.name(&ty));
            self.opaque_use(span, &what);
        }
        self.prog.captures.insert(id, captured);
        id
    }

    /// The locals before `start` (the spawning code's) that `body` reads.
    fn captured(&self, body: TExprId, start: usize) -> Vec<LocalId> {
        let mut found = std::collections::BTreeSet::new();
        let mut todo = vec![body];
        while let Some(e) = todo.pop() {
            if let TExprKind::Local(l) = self.prog.expr(e).kind
                && (l.0 as usize) < start
            {
                found.insert(l);
            }
            todo.extend(veree_ast::walk::children(&self.prog, e));
        }
        found.into_iter().collect()
    }

    /// The first local of the innermost task around the code being
    /// checked: locals before it belong to the code that spawned it.
    pub(crate) fn task_start(&self) -> Option<usize> {
        self.f.conc.iter().rev().find_map(|c| match c {
            Conc::Spawn(n) => Some(*n),
            Conc::Scope => None,
        })
    }

    /// The built-in `Lock` type, or `Lock[level]`: a distinct type over
    /// the `Shared[bool]` that says whether it is held.
    pub(crate) fn lock_type(&mut self, level: Option<u64>) -> TypeId {
        let name = match level {
            Some(n) => format!("Lock[{n}]"),
            None => "Lock".to_string(),
        };
        if let Some(&id) = self.type_names.get(&name) {
            return id;
        }
        let id = TypeId(self.prog.types.len() as u32);
        self.prog.types.push(TypeDef::Distinct {
            name: name.clone(),
            base: Ty::Shared(Box::new(Ty::Bool)),
            refine: None,
        });
        self.type_names.insert(name, id);
        id
    }

    /// Whether `ty` is a lock type, `Lock` or `Lock[n]`.
    pub(crate) fn is_lock(&self, ty: &Ty) -> bool {
        lock_level(&self.prog, ty).is_some()
    }

    /// `Shared[T]` in a type: `T` holds no array.
    pub(crate) fn shared_type(&mut self, inner: Ty, span: Span) -> Ty {
        if inner.is_bottom() {
            return Ty::Error;
        }
        if self.holds(&inner, |t| matches!(t, Ty::Array(_))) {
            let msg = format!(
                "a shared cell cannot hold {}, which has an array",
                self.name(&inner)
            );
            let hint =
                "share numbers, text or structs of them; collect results by adding them to a cell";
            self.error_hint(codes::NOT_SHAREABLE, span, msg, hint);
            return Ty::Error;
        }
        Ty::Shared(Box::new(inner))
    }

    /// `a == b` on cells or locks.
    pub(crate) fn check_shared_equality(&mut self, ty: &Ty, sym: &str, span: Span) {
        if self.holds(ty, |t| matches!(t, Ty::Shared(_))) {
            let msg = format!("`{sym}` does not compare shared cells or locks");
            let hint = "compare the values in cells: `a.get() == b.get()`";
            self.error_hint(codes::NOT_SHAREABLE, span, msg, hint);
        }
    }

    /// `Shared.new(v)` and `Lock.new()`; `None` if `recv` is neither.
    pub(crate) fn task_call(
        &mut self,
        recv: ExprId,
        name: &Name,
        args: &[ExprId],
        hint: Option<&Ty>,
        span: Span,
    ) -> Option<TExprId> {
        let ExprKind::Name(t) = &self.ast.expr(recv).kind else {
            return None;
        };
        if !matches!(t.as_str(), "Shared" | "Lock" | "Channel") || self.lookup(t).is_some() {
            return None;
        }
        let t = t.clone();
        if name.text != "new" {
            let msg = format!("`{t}` has no function `{}`", name.text);
            let example = match t.as_str() {
                "Lock" => "Lock.new()",
                "Channel" => "Channel.new()",
                _ => "Shared.new(0)",
            };
            self.error_hint(
                codes::BAD_CALL,
                name.span,
                msg,
                format!("make one with `{example}`"),
            );
            return Some(self.error_expr(span));
        }
        if t == "Channel" {
            return Some(self.channel_new(args, hint, span));
        }
        if t == "Lock" {
            if !args.is_empty() {
                let msg = format!("`Lock.new()` takes no arguments, found {}", args.len());
                self.error(codes::BAD_CALL, span, msg);
            }
            let free = self.add(TExprKind::Bool(false), Ty::Bool, span);
            let cell_ty = Ty::Shared(Box::new(Ty::Bool));
            let cell = self.add(TExprKind::Task(TaskOp::New, vec![free]), cell_ty, span);
            // `Lock.new()` makes a lock of the level the context expects.
            let lock = match hint {
                Some(t) if self.is_lock(t) => t.clone(),
                _ => Ty::Distinct(self.lock_type(None)),
            };
            return Some(self.add(TExprKind::Wrap(cell), lock, span));
        }
        let [a] = args else {
            let msg = format!(
                "`Shared.new` takes the first value, found {} arguments",
                args.len()
            );
            self.error(codes::BAD_CALL, span, msg);
            return Some(self.error_expr(span));
        };
        let want = match hint {
            Some(Ty::Shared(t)) => Some((**t).clone()),
            _ => None,
        };
        let mut v = self.expr(*a, want.as_ref());
        if let Some(w) = &want {
            v = self.coerce(v, w, "the first value");
        }
        let ty = self.shared_type(self.ty_of(v).clone(), span);
        if ty.is_bottom() {
            return Some(self.error_expr(span));
        }
        Some(self.add(TExprKind::Task(TaskOp::New, vec![v]), ty, span))
    }

    /// `Channel.new()`: an empty channel, of the type the context expects.
    fn channel_new(&mut self, args: &[ExprId], hint: Option<&Ty>, span: Span) -> TExprId {
        if !args.is_empty() {
            let msg = format!("`Channel.new()` takes no arguments, found {}", args.len());
            self.error(codes::BAD_CALL, span, msg);
        }
        let Some(ty @ Ty::Shared(items)) = hint else {
            let msg = "cannot tell what `Channel.new()` carries";
            let hint = "say the type: `let results: Channel[i64] = Channel.new()`";
            self.error_hint(codes::CANNOT_INFER, span, msg, hint);
            return self.error_expr(span);
        };
        if !matches!(**items, Ty::Array(_)) {
            let msg = format!("`Channel.new()` makes a channel, not {}", self.name(ty));
            self.error(codes::TYPE_MISMATCH, span, msg);
            return self.error_expr(span);
        }
        let (ty, items) = (ty.clone(), (**items).clone());
        let empty = self.add(TExprKind::Array(vec![]), items, span);
        self.add(TExprKind::Task(TaskOp::New, vec![empty]), ty, span)
    }

    /// `ch.send(v)` and `ch.receive()`.
    fn channel_method(
        &mut self,
        r: TExprId,
        elem: Ty,
        name: &Name,
        args: &[ExprId],
        span: Span,
    ) -> TExprId {
        match name.text.as_str() {
            "send" => {
                let [a] = args else {
                    let msg = format!(
                        "`send` takes the value to send, found {} arguments",
                        args.len()
                    );
                    self.error(codes::BAD_CALL, span, msg);
                    return self.error_expr(span);
                };
                let v = self.expr(*a, Some(&elem));
                let v = self.coerce(v, &elem, "the value sent");
                self.add(TExprKind::Task(TaskOp::Send, vec![r, v]), Ty::Unit, span)
            }
            "receive" => {
                self.no_args(TaskOp::Receive, args, span);
                let ty = Ty::Option(Box::new(elem));
                self.add(TExprKind::Task(TaskOp::Receive, vec![r]), ty, span)
            }
            _ => {
                let msg = format!("a channel has no method `{}`", name.text);
                let hint = "a channel has `send(v)` and `receive()`";
                self.error_hint(codes::BAD_CALL, name.span, msg, hint);
                self.error_expr(span)
            }
        }
    }

    /// `c.get()`, `c.set(v)`, `l.acquire()` and `l.release()`; `None` if
    /// `r` is not a cell or lock.
    pub(crate) fn task_method(
        &mut self,
        r: TExprId,
        name: &Name,
        args: &[ExprId],
        span: Span,
    ) -> Option<TExprId> {
        let rty = self.ty_of(r).clone();
        let is_lock = self.is_lock(&rty);
        if is_lock {
            let op = match name.text.as_str() {
                "acquire" => TaskOp::Acquire,
                "release" => TaskOp::Release,
                _ => {
                    let msg = format!("Lock has no method `{}`", name.text);
                    let hint = "a lock has `acquire()` and `release()`";
                    self.error_hint(codes::BAD_CALL, name.span, msg, hint);
                    return Some(self.error_expr(span));
                }
            };
            self.no_args(op, args, span);
            let cell = self.add(TExprKind::Unwrap(r), Ty::Shared(Box::new(Ty::Bool)), span);
            return Some(self.add(TExprKind::Task(op, vec![cell]), Ty::Unit, span));
        }
        let Ty::Shared(inner) = rty else {
            return None;
        };
        if let Ty::Array(elem) = *inner {
            return Some(self.channel_method(r, *elem, name, args, span));
        }
        match name.text.as_str() {
            "get" => {
                self.no_args(TaskOp::Get, args, span);
                Some(self.add(TExprKind::Task(TaskOp::Get, vec![r]), *inner, span))
            }
            "set" => {
                let [a] = args else {
                    let msg = format!("`set` takes the new value, found {} arguments", args.len());
                    self.error(codes::BAD_CALL, span, msg);
                    return Some(self.error_expr(span));
                };
                let v = self.expr(*a, Some(&inner));
                let v = self.coerce(v, &inner, "the new value");
                Some(self.add(TExprKind::Task(TaskOp::Set, vec![r, v]), Ty::Unit, span))
            }
            _ => {
                let msg = format!(
                    "{} has no method `{}`",
                    self.name(&Ty::Shared(inner)),
                    name.text
                );
                let hint = "a shared cell has `get()` and `set(v)`";
                self.error_hint(codes::BAD_CALL, name.span, msg, hint);
                Some(self.error_expr(span))
            }
        }
    }

    fn no_args(&mut self, op: TaskOp, args: &[ExprId], span: Span) {
        if !args.is_empty() {
            let msg = format!(
                "`{}()` takes no arguments, found {}",
                op.as_str(),
                args.len()
            );
            self.error(codes::BAD_CALL, span, msg);
        }
    }
}

/// The level of a lock type: `Some(None)` for `Lock`, `Some(Some(n))` for
/// `Lock[n]`, and `None` if `ty` is not a lock.
pub(crate) fn lock_level(prog: &TProgram, ty: &Ty) -> Option<Option<u64>> {
    let Ty::Distinct(id) = ty else {
        return None;
    };
    let TypeDef::Distinct { name, .. } = prog.type_def(*id) else {
        return None;
    };
    if name == "Lock" {
        return Some(None);
    }
    let n = name.strip_prefix("Lock[")?.strip_suffix(']')?;
    n.parse().ok().map(Some)
}
