//! Places, assignment and calls.
//!
//! A place is a local followed by field and index steps. Structs are
//! values, but JavaScript arrays (which hold them) are references, so
//! before a field is changed, the struct holding it is copied and the copy
//! put back where it was (copy on write); every enclosing struct on the
//! path gets the same treatment. Veree arrays are changed in place: each
//! has one owner.
//!
//! A `&mut` argument is a reference `[container, key]`: the slot of a
//! field or element, or a one-element cell holding a local's value, which
//! is copied back after the call.

use crate::FnGen;
use veree_ast::tast::*;
use veree_diagnostics::Span;

/// One step from a local to a place.
enum Step {
    /// Field `i` of a struct.
    Field(u32),
    /// An element of an array; the index is in a temporary, checked at
    /// `Some(span)` (unless proved).
    Index(String, Option<Span>),
}

impl FnGen<'_, '_> {
    /// The local and steps of place `id`, evaluating index expressions in
    /// order into temporaries.
    fn place_path(&mut self, id: TExprId) -> (LocalId, Vec<Step>) {
        let e = self.prog.expr(id);
        let span = e.span;
        match &e.kind {
            TExprKind::Local(l) => (*l, Vec::new()),
            TExprKind::Unwrap(inner) => self.place_path(*inner),
            TExprKind::Field(base, i) => {
                let i = *i;
                let (root, mut steps) = self.place_path(*base);
                steps.push(Step::Field(i));
                (root, steps)
            }
            TExprKind::Index(base, index) => {
                let (root, mut steps) = self.place_path(*base);
                let i = self.expr(*index);
                let t = self.bind(&i);
                let check = self.keeps(Check::Op(id)).then_some(span);
                steps.push(Step::Index(t, check));
                (root, steps)
            }
            _ => unreachable!("checked program: a place"),
        }
    }

    /// The JavaScript place reached by `steps` from `root`.
    fn lvalue(&self, root: LocalId, steps: &[Step]) -> String {
        let mut s = self.local(root);
        for step in steps {
            match step {
                Step::Field(i) => s.push_str(&format!("[{i}]")),
                Step::Index(t, _) => s.push_str(&format!("[{t}]")),
            }
        }
        s
    }

    /// Check the indices of a path in order, turning them into Numbers.
    fn check_indices(&mut self, root: LocalId, steps: &[Step]) {
        for (k, step) in steps.iter().enumerate() {
            if let Step::Index(t, check) = step {
                let array = self.lvalue(root, &steps[..k]);
                let value = match check {
                    Some(span) => format!("veree_index({t}, {array}.length, {})", self.loc(*span)),
                    None => format!("Number({t})"),
                };
                self.line(&format!("{t} = {value};"));
            }
        }
    }

    /// Copy every struct a field step of `steps` leaves, so the place can
    /// be changed without changing other copies of those structs.
    fn own(&mut self, root: LocalId, steps: &[Step]) {
        for (k, step) in steps.iter().enumerate() {
            if !matches!(step, Step::Field(_)) {
                continue;
            }
            // Lending fields of one struct to one call: copy it once.
            let key: Option<Vec<u32>> = steps[..k]
                .iter()
                .map(|s| match s {
                    Step::Field(i) => Some(*i),
                    Step::Index(..) => None,
                })
                .collect();
            if let (Some(owned), Some(key)) = (&mut self.owned, key) {
                if owned.contains(&(root, key.clone())) {
                    continue;
                }
                owned.push((root, key));
            }
            let s = self.lvalue(root, &steps[..k]);
            self.line(&format!("{s} = {s}.slice();"));
        }
    }

    /// `target op= value`: the target's indices, then the value, then the
    /// bounds checks, then the store (and a refinement's check).
    pub fn assign(&mut self, id: TExprId, target: TExprId, op: Option<ArithOp>, value: TExprId) {
        let (root, steps) = self.place_path(target);
        let full = self.prog.expr(target).ty.clone();
        let mut v = self.expr(value);
        self.check_indices(root, &steps);
        self.own(root, &steps);
        let place = self.lvalue(root, &steps);
        if let Some(op) = op {
            let base = self.prog.base(&full);
            let span = self.prog.expr(target).span;
            v = self.arith(op, &base, &place, &v, self.keeps(Check::Op(id)), span);
        }
        self.line(&format!("{place} = {v};"));
        if op.is_some() && self.keeps(Check::Refine(id)) {
            let at = self.prog.expr(id).span;
            self.refine_check(&full, &place, at);
        }
    }

    /// A call: arguments in order, `&mut` ones lent; then lent locals are
    /// copied back.
    pub fn call(&mut self, id: TExprId, func: FnId, args: &[TExprId]) -> String {
        let mut values = vec![self.loc(self.prog.expr(id).span)];
        let modes = self.prog.func(func).modes.clone();
        let mut lent_back: Vec<(LocalId, String)> = Vec::new();
        let outer = self.owned.take();
        for (a, mode) in args.iter().zip(modes) {
            if mode == ParamMode::Mut {
                self.owned.get_or_insert_with(Vec::new);
                values.push(self.lend(*a, &mut lent_back));
            } else {
                let lending = self.owned.take();
                values.push(self.expr(*a));
                self.owned = lending;
            }
        }
        self.owned = outer;
        let call = format!(
            "v_{}({})",
            crate::fn_name(self.prog, func),
            values.join(", ")
        );
        let result = self.bind(&call);
        for (local, cell) in lent_back {
            let name = self.local(local);
            self.line(&format!("{name} = {cell}[0];"));
        }
        result
    }

    /// The reference a `&mut` argument lends.
    fn lend(&mut self, arg: TExprId, lent_back: &mut Vec<(LocalId, String)>) -> String {
        let (root, steps) = self.place_path(arg);
        self.check_indices(root, &steps);
        match steps.split_last() {
            None if self.lent(root) => self.local_var(root),
            None => {
                let value = self.local(root);
                let cell = self.bind(&format!("[{value}]"));
                lent_back.push((root, cell.clone()));
                format!("[{cell}, 0]")
            }
            Some((last, prefix)) => {
                self.own(root, &steps);
                let container = self.lvalue(root, prefix);
                let key = match last {
                    Step::Field(i) => i.to_string(),
                    Step::Index(t, _) => t.clone(),
                };
                self.bind(&format!("[{container}, {key}]"))
            }
        }
    }
}
