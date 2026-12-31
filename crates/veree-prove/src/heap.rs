//! Arrays. An array value is a reference into the heap: `lens` maps it
//! to its length, and one heap per element type maps it to its contents.
//! So every alias sees a `push`, as at runtime. A new array gets a
//! reference that `alloc` does not yet mark as in use.

use crate::exec::{Exec, State};
use crate::sorts;
use veree_ast::tast::*;
use veree_diagnostics::Span;

impl Exec<'_> {
    fn elem(ty: &Ty) -> &Ty {
        match ty {
            Ty::Array(e) => e,
            _ => unreachable!("array type"),
        }
    }

    fn heap_of(&self, elem: &Ty) -> String {
        sorts::heap_name(self.prog, elem)
    }

    /// A new reference with length `len` and contents `contents`.
    fn allocate(&mut self, elem: &Ty, len: &str, contents: &str) -> String {
        let r = self.fresh("Int", "arr");
        self.assume(format!("(not (select {} {r}))", self.state.alloc));
        self.state.alloc = format!("(store {} {r} true)", self.state.alloc);
        self.state.lens = format!("(store {} {r} {len})", self.state.lens);
        let h = self.heap_of(elem);
        let heap = self.state.heap[&h].clone();
        self.state
            .heap
            .insert(h, format!("(store {heap} {r} {contents})"));
        r
    }

    pub fn array_literal(&mut self, items: &[TExprId], ty: &Ty) -> Option<String> {
        let elem = Self::elem(ty);
        let mut values = Vec::new();
        for i in items {
            values.push(self.exec(*i)?);
        }
        let sort = sorts::sort(self.prog, elem);
        let mut contents = self.fresh(&format!("(Array Int {sort})"), "items");
        for (k, v) in values.iter().enumerate() {
            contents = format!("(store {contents} {k} {v})");
        }
        Some(self.allocate(elem, &values.len().to_string(), &contents))
    }

    /// The contents and length of array `r` of element type `elem`.
    pub fn contents(&self, elem: &Ty, r: &str) -> (String, String) {
        let heap = &self.state.heap[&self.heap_of(elem)];
        (
            format!("(select {heap} {r})"),
            format!("(select {} {r})", self.state.lens),
        )
    }

    fn bounds_goal(&mut self, at: TExprId, i: &str, len: &str, index: TExprId, base: TExprId) {
        let span = self.span(at);
        let msg = format!(
            "index `{}` is within the bounds of `{}`",
            self.text(self.span(index)),
            self.text(self.span(base))
        );
        let goal = format!("(and (<= 0 {i}) (< {i} {len}))");
        self.goal(Check::Op(at), &goal, span, msg);
    }

    pub fn index(
        &mut self,
        at: TExprId,
        base: TExprId,
        index: TExprId,
        _span: Span,
    ) -> Option<String> {
        let r = self.exec(base)?;
        let i = self.exec(index)?;
        let elem = Self::elem(self.ty(base));
        let (contents, len) = self.contents(elem, &r);
        self.bounds_goal(at, &i, &len, index, base);
        let v = format!("(select {contents} {i})");
        self.typed(&v, elem);
        Some(v)
    }

    /// Element `k` of array `r` read by a for-each loop: in bounds of the
    /// array's current length (a `pop` in the loop can shrink it).
    pub fn element(&mut self, array: TExprId, r: &str, ty: &Ty, k: &str) -> String {
        let span = self.span(array);
        let elem = Self::elem(ty);
        let (contents, len) = self.contents(elem, r);
        let msg = format!("each element `{}` reads is in bounds", self.text(span));
        let goal = format!("(and (<= 0 {k}) (< {k} {len}))");
        self.goal(Check::Element(array), &goal, span, msg);
        let v = format!("(select {contents} {k})");
        self.typed(&v, elem);
        v
    }

    pub fn array_len(&self, r: &str) -> String {
        format!("(select {} {r})", self.state.lens)
    }

    /// `target[i] = v` (or `op=`): store into the heap.
    pub fn store_index(&mut self, base_ty: &Ty, r: &str, i: &str, v: &str) {
        let elem = Self::elem(base_ty);
        let h = self.heap_of(elem);
        let heap = self.state.heap[&h].clone();
        let updated = format!("(store {heap} {r} (store (select {heap} {r}) {i} {v}))");
        self.state.heap.insert(h, updated);
    }

    pub fn slice(
        &mut self,
        at: TExprId,
        base: TExprId,
        lo: Option<TExprId>,
        hi: Option<TExprId>,
        span: Span,
    ) -> Option<String> {
        let x = self.exec(base)?;
        let lo_v = match lo {
            Some(l) => self.exec(l)?,
            None => "0".into(),
        };
        let is_str = *self.ty(base) == Ty::Str;
        let len = if is_str {
            format!("(str_len {x})")
        } else {
            self.array_len(&x)
        };
        let hi_v = match hi {
            Some(h) => self.exec(h)?,
            None => len.clone(),
        };
        let what = if is_str { "string" } else { "array" };
        let msg = format!("`{}` is within the bounds of the {what}", self.text(span));
        let goal = format!("(and (<= 0 {lo_v}) (<= {lo_v} {hi_v}) (<= {hi_v} {len}))");
        self.goal(Check::Op(at), &goal, span, msg);
        let n = format!("(- {hi_v} {lo_v})");
        if is_str {
            self.boundaries(at, &x, &len, [&lo_v, &hi_v], span);
            let s = self.fresh("Str", "str");
            self.assume(format!("(= (str_len {s}) {n})"));
            self.assume(format!(
                "(forall ((k Int)) (! (=> (and (<= 0 k) (< k {n})) (= (str_byte {s} k) (str_byte {x} (+ {lo_v} k)))) :pattern ((str_byte {s} k))))"
            ));
            self.whole(&s);
            return Some(s);
        }
        let elem = Self::elem(self.ty(base)).clone();
        if !self.prog.is_copy(&elem) {
            // The elements are deep copies, which the prover does not
            // follow: the new array's contents are unknown.
            let sort = sorts::sort(self.prog, &elem);
            let contents = self.fresh(&format!("(Array Int {sort})"), "items");
            return Some(self.allocate(&elem, &n, &contents));
        }
        let (contents, _) = self.contents(&elem, &x);
        let shifted = format!("(lambda ((k Int)) (select {contents} (+ k {lo_v})))");
        Some(self.allocate(&elem, &n, &shifted))
    }

    /// The ends of a slice of the string `x` are where characters start
    /// (or its end): at a byte that continues none, or where another one
    /// ends, since text is valid UTF-8.
    fn boundaries(&mut self, at: TExprId, x: &str, len: &str, ends: [&String; 2], span: Span) {
        let mut all = Vec::new();
        for v in ends {
            if v == "0" || v == len {
                continue;
            }
            let starts = self.after_whole(x, v);
            all.push(format!("(or (= {v} 0) (= {v} {len}) {starts})"));
        }
        self.goal_or_unknown(
            Check::Op(at),
            &format!("(and true {})", all.join(" ")),
            span,
            format!("`{}` falls on character boundaries", self.text(span)),
            "no proof that a character starts at both ends (one does at and after a byte below 128, and after a whole text)",
        );
    }

    /// `x.clone()`: an array of copied elements gets a new reference with
    /// the same length and contents, one of others a new reference of which
    /// only the length is known; a struct is made of copies of its fields.
    /// The copy of a sum type is a value known only by its type.
    pub fn clone_value(&mut self, x: &str, ty: &Ty) -> String {
        if self.prog.is_copy(ty) {
            return x.to_string();
        }
        match ty {
            Ty::Array(elem) if self.prog.is_copy(elem) => {
                let (contents, len) = self.contents(elem, x);
                self.allocate(elem, &len, &contents)
            }
            Ty::Array(elem) => {
                let sort = sorts::sort(self.prog, elem);
                let contents = self.fresh(&format!("(Array Int {sort})"), "items");
                let len = self.array_len(x);
                self.allocate(elem, &len, &contents)
            }
            Ty::Distinct(_) => self.clone_value(x, &self.prog.base(ty)),
            Ty::Struct(id) => {
                let TypeDef::Struct { fields, .. } = self.prog.type_def(*id) else {
                    unreachable!("a struct type")
                };
                let (make, get) = sorts::ctor(self.prog, ty, 0);
                let mut parts = Vec::new();
                for (f, get) in fields.iter().zip(get) {
                    parts.push(self.clone_value(&format!("({get} {x})"), &f.ty));
                }
                if parts.is_empty() {
                    return x.to_string();
                }
                format!("({make} {})", parts.join(" "))
            }
            _ => self.fresh_ty(ty, "copy"),
        }
    }

    pub fn push(&mut self, arr: TExprId, v: TExprId) -> Option<String> {
        let r = self.exec(arr)?;
        let x = self.exec(v)?;
        let elem = Self::elem(self.ty(arr)).clone();
        let len = self.array_len(&r);
        self.store_index(&Ty::Array(Box::new(elem)), &r, &len, &x);
        self.state.lens = format!("(store {} {r} (+ {len} 1))", self.state.lens);
        Some("0".into())
    }

    pub fn pop(&mut self, arr: TExprId, ty: &Ty) -> Option<String> {
        let r = self.exec(arr)?;
        let elem = Self::elem(self.ty(arr)).clone();
        let (contents, len) = self.contents(&elem, &r);
        let (some, _) = sorts::ctor(self.prog, ty, 1);
        let (none, _) = sorts::ctor(self.prog, ty, 0);
        let value = format!("(ite (> {len} 0) ({some} (select {contents} (- {len} 1))) {none})");
        self.state.lens = format!(
            "(ite (> {len} 0) (store {} {r} (- {len} 1)) {})",
            self.state.lens, self.state.lens
        );
        Some(value)
    }

    /// Forget what can have changed in the arrays: those in `changed`
    /// (`None`: any array). Every other array in use keeps its length and
    /// contents, and every one that is not in `resized` its length;
    /// references in use stay in use; new ones hold anything.
    pub fn havoc_arrays(&mut self, changed: Option<&[String]>, resized: Option<&[String]>) {
        let old = self.state.clone();
        let names: Vec<String> = self.state.heap.keys().cloned().collect();
        for h in names {
            let sort = self.heap_sort(&h);
            let fresh = self.fresh(&sort, &h);
            self.state.heap.insert(h, fresh);
        }
        self.state.lens = self.fresh("(Array Int Int)", "lens");
        self.length_facts();
        let alloc = self.fresh("(Array Int Bool)", "alloc");
        self.assume(format!(
            "(forall ((r Int)) (=> (select {} r) (select {alloc} r)))",
            old.alloc
        ));
        self.state.alloc = alloc;
        let (l0, l1) = (old.lens.clone(), self.state.lens.clone());
        if let Some(resized) = resized
            && changed != Some(resized)
        {
            let mut kept = format!("(select {} r)", old.alloc);
            for r in resized {
                kept += &format!(" (not (= r {r}))");
            }
            self.assume(format!(
                "(forall ((r Int)) (=> (and {kept}) (= (select {l0} r) (select {l1} r))))"
            ));
        }
        let Some(changed) = changed else { return };
        let mut same = vec![format!("(= (select {l0} r) (select {l1} r))")];
        for (h, v) in &old.heap {
            same.push(format!(
                "(= (select {v} r) (select {} r))",
                self.state.heap[h]
            ));
        }
        let mut kept = vec![format!("(select {} r)", old.alloc)];
        kept.extend(changed.iter().map(|c| format!("(not (= r {c}))")));
        let fact = format!(
            "(forall ((r Int)) (=> (and {}) (and {})))",
            kept.join(" "),
            same.join(" ")
        );
        self.assume(fact);
    }

    /// The arrays `refs` have the length and contents they had in `before`.
    pub fn unchanged(&mut self, before: &State, refs: &[String]) {
        for r in refs {
            let mut same = vec![format!(
                "(= (select {} {r}) (select {} {r}))",
                before.lens, self.state.lens
            )];
            for (h, v) in &before.heap {
                same.push(format!(
                    "(= (select {v} {r}) (select {} {r}))",
                    self.state.heap[h]
                ));
            }
            self.assume(format!("(and {})", same.join(" ")));
        }
    }

    /// Every array length is between 0 and [`sorts::MAX_LEN`]: no machine
    /// can hold a longer one.
    pub fn length_facts(&mut self) {
        let lens = &self.state.lens;
        self.assume(format!(
            "(forall ((r Int)) (and (<= 0 (select {lens} r)) (<= (select {lens} r) {})))",
            sorts::MAX_LEN
        ));
    }

    /// The arrays a value holds directly (not those inside arrays or sum
    /// types).
    pub fn direct_refs(&self, term: &str, ty: &Ty) -> Vec<String> {
        let ty = sorts::resolve_distinct(self.prog, ty);
        match &ty {
            Ty::Array(_) => vec![term.to_string()],
            Ty::Struct(_) if sorts::reaches_array(self.prog, &ty) => {
                let (_, accessors) = sorts::ctor(self.prog, &ty, 0);
                let types = sorts::field_types(self.prog, &ty, 0);
                accessors
                    .iter()
                    .zip(types)
                    .flat_map(|(acc, fty)| self.direct_refs(&format!("({acc} {term})"), &fty))
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// The arrays a value of type `ty` can reach, or `None` if they cannot
    /// be listed (arrays of arrays, or arrays inside a sum type).
    pub fn roots_of(&self, term: &str, ty: &Ty) -> Option<Vec<String>> {
        let ty = sorts::resolve_distinct(self.prog, ty);
        if !sorts::reaches_array(self.prog, &ty) {
            return Some(Vec::new());
        }
        match &ty {
            Ty::Array(elem) if !sorts::reaches_array(self.prog, elem) => {
                Some(vec![term.to_string()])
            }
            Ty::Struct(_) => {
                let (_, accessors) = sorts::ctor(self.prog, &ty, 0);
                let mut out = Vec::new();
                for (acc, fty) in accessors.iter().zip(sorts::field_types(self.prog, &ty, 0)) {
                    out.extend(self.roots_of(&format!("({acc} {term})"), &fty)?);
                }
                Some(out)
            }
            _ => None,
        }
    }

    /// The SMT sort of heap `h`.
    pub fn heap_sort(&self, h: &str) -> String {
        format!("(Array Int (Array Int {}))", self.heap_sorts[h])
    }
}
