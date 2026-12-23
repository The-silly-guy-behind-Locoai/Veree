//! Expressions without control flow: literals, arithmetic, comparisons,
//! datatypes and conversions.

use crate::exec::{Exec, merge};
use crate::sorts::{self, float_literal, int_literal, int_range};
use veri_ast::tast::*;
use veri_diagnostics::Span;

impl Exec<'_> {
    /// The value of a contract's expression: work done there (calls) is
    /// not counted in `steps`.
    pub fn spec_exec(&mut self, id: TExprId) -> Option<String> {
        self.spec += 1;
        let v = self.exec(id);
        self.spec -= 1;
        v
    }

    /// The value of expression `id`, or `None` if no path gets past it
    /// (it returned, broke out of a loop, or cannot be reached).
    pub fn exec(&mut self, id: TExprId) -> Option<String> {
        let e = self.prog.expr(id);
        let (ty, span) = (&e.ty, e.span);
        match &e.kind {
            TExprKind::Int(n) => Some(int_literal(*n)),
            TExprKind::Float(x) => Some(float_literal(*x)),
            TExprKind::Bool(b) => Some(b.to_string()),
            TExprKind::Str(s) => Some(self.str_literal(s)),
            TExprKind::Unit | TExprKind::Error => Some("0".into()),
            TExprKind::Steps => Some(format!("(- {} {})", self.state.steps, self.steps_base)),
            TExprKind::Interp(parts) => {
                for p in parts {
                    if let TInterp::Value(v) = p {
                        self.exec(*v)?;
                    }
                }
                Some(self.fresh("Str", "str"))
            }
            TExprKind::Local(l) => Some(self.local(*l)),
            TExprKind::Call(f, args) => self.call(*f, args, span),
            TExprKind::Print(v) => {
                self.exec(*v)?;
                Some("0".into())
            }
            TExprKind::Neg(v) => {
                let x = self.exec(*v)?;
                if *ty == Ty::F64 {
                    return Some(format!("(fp.neg {x})"));
                }
                let r = format!("(- {x})");
                self.range_goal(Check::Op(id), &r, ty, span);
                Some(r)
            }
            TExprKind::Not(v) => Some(format!("(not {})", self.exec(*v)?)),
            TExprKind::Arith(op, a, b) => {
                let (x, y) = (self.exec(*a)?, self.exec(*b)?);
                Some(self.arith(Check::Op(id), *op, &x, &y, ty, span, *b))
            }
            TExprKind::CtEq(a, b) => {
                let operand_ty = self.ty(*a);
                let (x, y) = (self.exec(*a)?, self.exec(*b)?);
                Some(self.compare(CmpOp::Eq, &x, &y, operand_ty))
            }
            TExprKind::Compare(op, a, b) => {
                let operand_ty = self.ty(*a);
                let (x, y) = (self.exec(*a)?, self.exec(*b)?);
                Some(self.compare(*op, &x, &y, operand_ty))
            }
            TExprKind::Chain(items, ops) => self.chain(items, ops),
            TExprKind::And(a, b) => {
                let x = self.exec(*a)?;
                let y = self.guarded(&x, *b)?;
                Some(format!("(and {x} {y})"))
            }
            TExprKind::Or(a, b) => {
                let x = self.exec(*a)?;
                let y = self.guarded(&format!("(not {x})"), *b)?;
                Some(format!("(or {x} {y})"))
            }
            TExprKind::Implies(a, b) => {
                let x = self.exec(*a)?;
                let y = self.guarded(&x, *b)?;
                Some(format!("(=> {x} {y})"))
            }
            TExprKind::Array(items) => self.array_literal(items, ty),
            TExprKind::Index(base, i) => self.index(id, *base, *i, span),
            TExprKind::Len(v) => {
                let x = self.exec(*v)?;
                Some(match self.ty(*v) {
                    Ty::Str => format!("(str_len {x})"),
                    _ => format!("(select {} {x})", self.state.lens),
                })
            }
            TExprKind::Slice(base, lo, hi) => self.slice(id, *base, *lo, *hi, span),
            TExprKind::Push(arr, v) => self.push(*arr, *v),
            TExprKind::Pop(arr) => self.pop(*arr, ty),
            TExprKind::Join(parts, sep) => {
                self.exec(*parts)?;
                self.exec(*sep)?;
                Some(self.fresh("Str", "str"))
            }
            TExprKind::Is(v, tag) => {
                let vty = self.ty(*v);
                let x = self.exec(*v)?;
                let (c, _) = sorts::ctor(self.prog, vty, *tag);
                Some(format!("((_ is {c}) {x})"))
            }
            TExprKind::Field(v, i) => {
                let vty = self.ty(*v);
                let x = self.exec(*v)?;
                let (_, fields) = sorts::ctor(self.prog, vty, 0);
                let v = format!("({} {x})", fields[*i as usize]);
                self.typed(&v, ty);
                Some(v)
            }
            TExprKind::Struct(fields) => self.construct(ty, 0, fields),
            TExprKind::Variant(tag, fields) => self.construct(ty, *tag, fields),
            TExprKind::Wrap(v) | TExprKind::Unwrap(v) => self.exec(*v),
            TExprKind::Near(a, b, tol) => {
                let a = self.exec(*a)?;
                let b = self.exec(*b)?;
                let tol = self.exec(*tol)?;
                Some(format!("(fp.leq (fp.abs (fp.sub RNE {a} {b})) {tol})"))
            }
            TExprKind::Clone(v) => {
                let x = self.exec(*v)?;
                Some(self.clone_value(&x, ty))
            }
            TExprKind::Refine(v) => {
                let x = self.exec(*v)?;
                self.refine_goal(Check::Refine(id), ty, &x, span);
                Some(x)
            }
            TExprKind::Convert(v) => {
                let from = sorts::resolve_distinct(self.prog, self.ty(*v));
                let x = self.exec(*v)?;
                Some(if *ty == Ty::F64 && from != Ty::F64 {
                    format!("((_ to_fp 11 53) RNE (to_real {x}))")
                } else {
                    x
                })
            }
            // Input and text functions: values the prover knows nothing about.
            TExprKind::ReadLine => Some(self.fresh_ty(ty, "line")),
            // A random number: any in its range, once the range is not empty.
            TExprKind::Random(lo, hi) => {
                let lo = self.exec(*lo)?;
                let hi = self.exec(*hi)?;
                let msg = "the range of `random` is not empty".to_string();
                self.goal(Check::Op(id), &format!("(< {lo} {hi})"), span, msg);
                let r = self.fresh_ty(ty, "random");
                self.assume(format!("(and (<= {lo} {r}) (< {r} {hi}))"));
                Some(r)
            }
            TExprKind::Now => Some(self.fresh_ty(ty, "now")),
            // `exit(code)`: the code is in range, and the path ends there,
            // owing nothing (the function never returns).
            TExprKind::System(SysOp::Exit, args) => {
                let code = self.exec(args[0])?;
                let msg = "the exit code is between 0 and 255".to_string();
                self.goal(
                    Check::Op(id),
                    &format!("(and (<= 0 {code}) (<= {code} 255))"),
                    span,
                    msg,
                );
                None
            }
            // Files, programs and the command line: unknown values too.
            TExprKind::System(op, args) => {
                for a in args {
                    self.exec(*a)?;
                }
                Some(self.fresh_ty(ty, op.as_str()))
            }
            TExprKind::Byte(s, i) => {
                let (sv, iv) = (self.exec(*s)?, self.exec(*i)?);
                let msg = format!(
                    "byte `{}` is within the bounds of `{}`",
                    self.text(self.span(*i)),
                    self.text(self.span(*s))
                );
                let goal = format!("(and (<= 0 {iv}) (< {iv} (str_len {sv})))");
                self.goal(Check::Op(id), &goal, span, msg);
                Some(format!("(str_byte {sv} {iv})"))
            }
            TExprKind::Text(_, v) => {
                self.exec(*v)?;
                Some(self.fresh_ty(ty, "text"))
            }
            TExprKind::TryInto(v) => {
                let x = self.exec(*v)?;
                let Ty::Option(target) = ty else {
                    return Some(self.fresh_ty(ty, "try"));
                };
                let (lo, hi) = int_range(target);
                let (some, _) = sorts::ctor(self.prog, ty, 1);
                let (none, _) = sorts::ctor(self.prog, ty, 0);
                Some(format!(
                    "(ite (and (<= {} {x}) (<= {x} {})) ({some} {x}) {none})",
                    int_literal(lo),
                    int_literal(hi)
                ))
            }
            _ => self.control(id),
        }
    }

    /// Run `id` only on paths where `cond` holds (the right operand of
    /// `and`, `or`, `implies`). Its effects on the state count only there.
    pub fn guarded(&mut self, cond: &str, id: TExprId) -> Option<String> {
        let before = self.state.clone();
        let depth = self.scopes.len();
        self.assume(cond.to_string());
        let value = self.exec(id);
        let facts = self.facts_since(depth);
        self.scopes.truncate(depth);
        self.state = merge(cond, &self.state, &before);
        self.assume(format!("(=> {cond} {facts})"));
        value
    }

    fn chain(&mut self, items: &[TExprId], ops: &[CmpOp]) -> Option<String> {
        let ty = self.ty(items[0]);
        let mut prev = self.exec(items[0])?;
        let mut conj: Vec<String> = Vec::new();
        for (item, op) in items[1..].iter().zip(ops) {
            let next = if conj.is_empty() {
                self.exec(*item)?
            } else {
                let all = format!("(and {})", conj.join(" "));
                self.guarded(&all, *item)?
            };
            conj.push(self.compare(*op, &prev, &next, ty));
            prev = next;
        }
        Some(format!("(and {})", conj.join(" ")))
    }

    pub fn str_literal(&mut self, s: &str) -> String {
        if let Some(name) = self.strings.get(s) {
            return name.clone();
        }
        let name = format!("strlit_{}", self.strings.len());
        self.smt.send(&format!("(declare-const {name} Str)"));
        self.smt
            .send(&format!("(assert (= (str_len {name}) {}))", s.len()));
        for (k, b) in s.bytes().enumerate().take(64) {
            self.smt
                .send(&format!("(assert (= (str_byte {name} {k}) {b}))"));
        }
        for other in self.strings.values() {
            self.smt.send(&format!("(assert (not (= {name} {other})))"));
        }
        self.strings.insert(s.to_string(), name.clone());
        name
    }

    /// Goal: integer `r` fits its type.
    pub fn range_goal(&mut self, check: Check, r: &str, ty: &Ty, span: Span) {
        let ty = sorts::resolve_distinct(self.prog, ty);
        let (lo, hi) = self.int_range(&ty);
        let name = if ty == Ty::I32 { "i32" } else { "i64" };
        let goal = format!(
            "(and (<= {} {r}) (<= {r} {}))",
            int_literal(lo),
            int_literal(hi)
        );
        let msg = format!("`{}` stays within {name}", self.text(span));
        self.goal(check, &goal, span, msg);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn arith(
        &mut self,
        check: Check,
        op: ArithOp,
        x: &str,
        y: &str,
        ty: &Ty,
        span: Span,
        rhs: TExprId,
    ) -> String {
        if sorts::resolve_distinct(self.prog, ty) == Ty::F64 {
            return match op {
                ArithOp::Add => format!("(fp.add RNE {x} {y})"),
                ArithOp::Sub => format!("(fp.sub RNE {x} {y})"),
                ArithOp::Mul => format!("(fp.mul RNE {x} {y})"),
                ArithOp::Div => format!("(fp.div RNE {x} {y})"),
                // Veri's `%` truncates like C's fmod, which is not IEEE
                // `fp.rem`; its value is left unknown.
                ArithOp::Rem => self.fresh("Float64", "frem"),
            };
        }
        let r = match op {
            ArithOp::Add => format!("(+ {x} {y})"),
            ArithOp::Sub => format!("(- {x} {y})"),
            ArithOp::Mul => format!("(* {x} {y})"),
            ArithOp::Div | ArithOp::Rem => {
                let msg = format!("the divisor `{}` is not zero", self.text(self.span(rhs)));
                self.goal(check, &format!("(not (= {y} 0))"), span, msg);
                // Truncating division, as in C and Rust.
                let q = format!(
                    "(ite (= (< {x} 0) (< {y} 0)) (div (abs {x}) (abs {y})) (- (div (abs {x}) (abs {y}))))"
                );
                if op == ArithOp::Div {
                    q
                } else {
                    if sorts::resolve_distinct(self.prog, ty) == Ty::I64 {
                        // i64::MIN % -1 traps, though its value would be 0.
                        let msg = format!("`{}` stays within i64", self.text(span));
                        let goal = format!(
                            "(not (and (= {x} {}) (= {y} (- 1))))",
                            int_literal(i64::MIN)
                        );
                        self.goal(check, &goal, span, msg);
                    }
                    format!("(- {x} (* {y} {q}))")
                }
            }
        };
        if op != ArithOp::Rem {
            self.range_goal(check, &r, ty, span);
        }
        r
    }

    /// A comparison of two values of type `ty`.
    pub fn compare(&mut self, op: CmpOp, x: &str, y: &str, ty: &Ty) -> String {
        let ty = sorts::resolve_distinct(self.prog, ty);
        if ty == Ty::F64 {
            return match op {
                CmpOp::Eq => format!("(fp.eq {x} {y})"),
                CmpOp::Ne => format!("(not (fp.eq {x} {y}))"),
                CmpOp::Lt => format!("(fp.lt {x} {y})"),
                CmpOp::Le => format!("(fp.leq {x} {y})"),
                CmpOp::Gt => format!("(fp.gt {x} {y})"),
                CmpOp::Ge => format!("(fp.geq {x} {y})"),
            };
        }
        match op {
            CmpOp::Eq => self.equal(x, y, &ty),
            CmpOp::Ne => format!("(not {})", self.equal(x, y, &ty)),
            CmpOp::Lt => format!("(< {x} {y})"),
            CmpOp::Le => format!("(<= {x} {y})"),
            CmpOp::Gt => format!("(> {x} {y})"),
            CmpOp::Ge => format!("(>= {x} {y})"),
        }
    }

    /// Veri's structural `==`.
    fn equal(&mut self, x: &str, y: &str, ty: &Ty) -> String {
        match ty {
            Ty::Array(elem) if !sorts::needs_deep_eq(self.prog, elem) => {
                let heap = &self.state.heap[&sorts::heap_name(self.prog, elem)];
                let lens = &self.state.lens;
                format!(
                    "(and (= (select {lens} {x}) (select {lens} {y})) (forall ((k Int)) (=> (and (<= 0 k) (< k (select {lens} {x}))) (= (select (select {heap} {x}) k) (select (select {heap} {y}) k)))))"
                )
            }
            // Arrays inside values, and floats (where `==` is not
            // identity), are not modeled: the answer is left unknown.
            _ if sorts::needs_deep_eq(self.prog, ty) => self.fresh("Bool", "eq"),
            _ => format!("(= {x} {y})"),
        }
    }

    /// A struct or variant value.
    fn construct(&mut self, ty: &Ty, tag: u32, fields: &[TExprId]) -> Option<String> {
        let mut values = Vec::new();
        for f in fields {
            values.push(self.exec(*f)?);
        }
        let (c, _) = sorts::ctor(self.prog, ty, tag);
        Some(if values.is_empty() {
            c
        } else {
            format!("({c} {})", values.join(" "))
        })
    }
}
