//! `i64` as JavaScript numbers. A function over `i64` and `bool` that
//! calls nothing and holds no array, text or struct is a candidate
//! ([`candidates`]); when the prover shows that, given arguments within
//! ±(2^53 - 1), every value it computes stays in that range and none of
//! its checks can fail (`veree_prove::fits_numbers`), its body gets a copy
//! `vn_<name>` on numbers, which compute such integers exactly. The body
//! `vb_<name>` calls it when the arguments fit, so the result is the same
//! as with `BigInt`, only sooner.

use crate::{fn_name, local_name};
use veree_ast::tast::*;

/// What the generated module needs once some function runs on numbers:
/// whether a `BigInt` fits, and division that truncates as `i64` does
/// (`a - a % b` is an exact multiple of `b`, so dividing it is exact).
pub(crate) const HELPERS: &str = "\
function veree_small(x) {
  return x >= -9007199254740991n && x <= 9007199254740991n;
}
function veree_ndiv(a, b) {
  return (a - (a % b)) / b;
}

";

/// The functions whose bodies could run on numbers, if the prover agrees.
pub fn candidates(prog: &TProgram) -> Vec<FnId> {
    // Where `steps` is read, every loop iteration is counted.
    if prog
        .exprs
        .iter()
        .any(|e| matches!(e.kind, TExprKind::Steps))
    {
        return Vec::new();
    }
    let skip = prog.not_compiled();
    (0..prog.fns.len())
        .filter(|&i| !skip.contains(&i) && Some(FnId(i as u32)) != prog.main)
        .filter(|&i| candidate(prog, &prog.fns[i]))
        .map(|i| FnId(i as u32))
        .collect()
}

fn candidate(prog: &TProgram, f: &TFn) -> bool {
    let scalar = |t: &Ty| matches!(t, Ty::I64 | Ty::Bool);
    !f.params.is_empty()
        && f.modes.iter().all(|m| *m == ParamMode::Owned)
        && (scalar(&f.ret) || f.ret == Ty::Unit)
        && f.locals.iter().all(|l| scalar(&l.ty) || l.ty == Ty::Unit)
        && allowed(prog, f.body)
}

/// Whether `id` and everything in it has a meaning on numbers here.
fn allowed(prog: &TProgram, id: TExprId) -> bool {
    let e = prog.expr(id);
    let all = |xs: &[TExprId]| xs.iter().all(|x| allowed(prog, *x));
    let typed = matches!(e.ty, Ty::I64 | Ty::Bool | Ty::Unit | Ty::Never);
    typed
        && match &e.kind {
            TExprKind::Int(n) => n.unsigned_abs() <= NUMBER_MAX as u64,
            TExprKind::Bool(_) | TExprKind::Local(_) | TExprKind::Unit => true,
            TExprKind::Break | TExprKind::Continue | TExprKind::Assert(_) => true,
            TExprKind::Neg(a) | TExprKind::Not(a) => allowed(prog, *a),
            TExprKind::Arith(_, a, b)
            | TExprKind::And(a, b)
            | TExprKind::Or(a, b)
            | TExprKind::Implies(a, b) => all(&[*a, *b]),
            TExprKind::Compare(_, a, b) => {
                let operand = &prog.expr(*a).ty;
                matches!(operand, Ty::I64 | Ty::Bool) && all(&[*a, *b])
            }
            TExprKind::Chain(xs, _) => all(xs),
            TExprKind::Block(xs) => all(xs),
            TExprKind::If(branches, otherwise) => {
                branches.iter().all(|(c, b)| pure(prog, *c) && all(&[*b]))
                    && otherwise.is_none_or(|o| allowed(prog, o))
            }
            TExprKind::Loop { kind, body, .. } => {
                allowed(prog, *body)
                    && match kind {
                        TLoop::Forever => true,
                        TLoop::While(c) => pure(prog, *c),
                        TLoop::Range { lo, hi, .. } => pure(prog, *lo) && pure(prog, *hi),
                        TLoop::Each { .. } => false,
                    }
            }
            TExprKind::Let(_, v) => allowed(prog, *v),
            TExprKind::Assign(place, _, v) => {
                matches!(prog.expr(*place).kind, TExprKind::Local(_)) && allowed(prog, *v)
            }
            TExprKind::Return(v) => v.is_none_or(|v| allowed(prog, v)),
            _ => false,
        }
}

/// Whether `id` is an expression with no statement in it, written as one
/// JavaScript expression.
fn pure(prog: &TProgram, id: TExprId) -> bool {
    let e = prog.expr(id);
    let all = |xs: &[TExprId]| xs.iter().all(|x| pure(prog, *x));
    match &e.kind {
        TExprKind::Int(n) => n.unsigned_abs() <= NUMBER_MAX as u64,
        TExprKind::Bool(_) | TExprKind::Local(_) => true,
        TExprKind::Neg(a) | TExprKind::Not(a) => pure(prog, *a),
        TExprKind::Arith(_, a, b)
        | TExprKind::Compare(_, a, b)
        | TExprKind::And(a, b)
        | TExprKind::Or(a, b)
        | TExprKind::Implies(a, b) => all(&[*a, *b]),
        TExprKind::Chain(xs, _) => all(xs),
        TExprKind::Block(xs) => xs.len() == 1 && pure(prog, xs[0]),
        TExprKind::If(branches, Some(o)) => {
            branches
                .iter()
                .all(|(c, b)| pure(prog, *c) && pure(prog, *b))
                && pure(prog, *o)
        }
        _ => false,
    }
}

const NUMBER_MAX: i64 = (1 << 53) - 1;

/// The first lines of `vb_<name>`: on arguments that fit, the result of
/// `vn_<name>`.
pub(crate) fn dispatch(prog: &TProgram, id: FnId) -> String {
    let f = prog.func(id);
    let name = fn_name(prog, id);
    let ints: Vec<String> = f
        .params
        .iter()
        .filter(|p| f.locals[p.0 as usize].ty == Ty::I64)
        .map(|p| format!("veree_small({})", local_name(f, *p)))
        .collect();
    let args: Vec<String> = f
        .params
        .iter()
        .map(|p| match f.locals[p.0 as usize].ty {
            Ty::I64 => format!("Number({})", local_name(f, *p)),
            _ => local_name(f, *p),
        })
        .collect();
    let call = format!("vn_{name}({})", args.join(", "));
    let result = match f.ret {
        Ty::I64 => format!("return BigInt({call});"),
        Ty::Bool => format!("return {call};"),
        _ => format!("{{ {call}; return 0; }}"),
    };
    let test = if ints.is_empty() {
        "true".to_string()
    } else {
        ints.join(" && ")
    };
    format!("  if ({test}) {result}\n")
}

/// `vn_<name>`: the body on numbers, with no checks (each is proved).
pub(crate) fn body(prog: &TProgram, id: FnId) -> String {
    let f = prog.func(id);
    let mut w = Writer {
        prog,
        f,
        out: String::new(),
        depth: 1,
        temps: 0,
    };
    let params: Vec<String> = f.params.iter().map(|p| local_name(f, *p)).collect();
    if matches!(f.ret, Ty::Unit) {
        w.stmt(f.body, None);
    } else {
        w.line("let r;");
        w.stmt(f.body, Some("r"));
        w.line("return r;");
    }
    format!(
        "function vn_{}({}) {{\n{}}}\n\n",
        fn_name(prog, id),
        params.join(", "),
        w.out
    )
}

struct Writer<'a> {
    prog: &'a TProgram,
    f: &'a TFn,
    out: String,
    depth: usize,
    temps: usize,
}

impl Writer<'_> {
    fn line(&mut self, s: &str) {
        self.out.push_str(&"  ".repeat(self.depth));
        self.out.push_str(s);
        self.out.push('\n');
    }

    fn local(&self, l: LocalId) -> String {
        local_name(self.f, l)
    }

    /// `id` as statements; its value, if `target` is given, into it.
    fn stmt(&mut self, id: TExprId, target: Option<&str>) {
        let prog = self.prog;
        let e = prog.expr(id);
        match &e.kind {
            TExprKind::Block(items) => {
                for (i, item) in items.iter().enumerate() {
                    let last = i + 1 == items.len();
                    self.stmt(*item, if last { target } else { None });
                }
            }
            TExprKind::Let(l, v) => {
                let name = self.local(*l);
                if pure(prog, *v) {
                    let v = self.expr(*v);
                    self.line(&format!("let {name} = {v};"));
                } else {
                    self.line(&format!("let {name};"));
                    self.stmt(*v, Some(&name));
                }
            }
            TExprKind::Assign(place, op, v) => {
                let TExprKind::Local(l) = prog.expr(*place).kind else {
                    unreachable!("only locals are assigned on numbers");
                };
                let name = self.local(l);
                let value = self.value(*v);
                let value = match op {
                    Some(op) => arith(*op, &name, &value),
                    None => value,
                };
                self.line(&format!("{name} = {value};"));
            }
            TExprKind::If(branches, otherwise) => {
                for (i, (c, b)) in branches.iter().enumerate() {
                    let c = self.expr(*c);
                    let head = if i == 0 { "if" } else { "} else if" };
                    self.line(&format!("{head} ({c}) {{"));
                    self.nested(*b, target);
                }
                if let Some(o) = otherwise {
                    self.line("} else {");
                    self.nested(*o, target);
                }
                self.line("}");
            }
            TExprKind::Loop { kind, body, .. } => match kind {
                TLoop::Forever => self.looped("for (;;) {", *body),
                TLoop::While(c) => {
                    let c = self.expr(*c);
                    self.looped(&format!("while ({c}) {{"), *body);
                }
                TLoop::Range { var, lo, hi } => {
                    let (lo, hi) = (self.expr(*lo), self.expr(*hi));
                    let h = self.temp();
                    self.line(&format!("const {h} = {hi};"));
                    let i = self.local(*var);
                    self.looped(&format!("for (let {i} = {lo}; {i} < {h}; {i}++) {{"), *body);
                }
                TLoop::Each { .. } => unreachable!("arrays are not on numbers"),
            },
            TExprKind::Return(v) => match v {
                Some(v) => {
                    let v = self.value(*v);
                    self.line(&format!("return {v};"));
                }
                None => self.line("return;"),
            },
            TExprKind::Break => self.line("break;"),
            TExprKind::Continue => self.line("continue;"),
            // Proved, so it holds.
            TExprKind::Assert(_) | TExprKind::Unit => {}
            _ => {
                let v = self.value(id);
                if let Some(t) = target {
                    self.line(&format!("{t} = {v};"));
                }
            }
        }
    }

    fn nested(&mut self, id: TExprId, target: Option<&str>) {
        self.depth += 1;
        self.stmt(id, target);
        self.depth -= 1;
    }

    fn looped(&mut self, head: &str, body: TExprId) {
        self.line(head);
        self.nested(body, None);
        self.line("}");
    }

    fn temp(&mut self) -> String {
        self.temps += 1;
        format!("n{}", self.temps)
    }

    /// The value of `id` as an expression, through a temporary when it
    /// holds statements.
    fn value(&mut self, id: TExprId) -> String {
        if pure(self.prog, id) {
            return self.expr(id);
        }
        let t = self.temp();
        self.line(&format!("let {t};"));
        self.stmt(id, Some(&t));
        t
    }

    fn expr(&self, id: TExprId) -> String {
        let e = self.prog.expr(id);
        match &e.kind {
            TExprKind::Int(n) => n.to_string(),
            TExprKind::Bool(b) => b.to_string(),
            TExprKind::Local(l) => self.local(*l),
            TExprKind::Neg(a) => format!("(-{})", self.expr(*a)),
            TExprKind::Not(a) => format!("(!{})", self.expr(*a)),
            TExprKind::Arith(op, a, b) => arith(*op, &self.expr(*a), &self.expr(*b)),
            TExprKind::Compare(op, a, b) => compare(*op, &self.expr(*a), &self.expr(*b)),
            TExprKind::Chain(xs, ops) => {
                let parts: Vec<String> = ops
                    .iter()
                    .enumerate()
                    .map(|(i, op)| compare(*op, &self.expr(xs[i]), &self.expr(xs[i + 1])))
                    .collect();
                format!("({})", parts.join(" && "))
            }
            TExprKind::And(a, b) => format!("({} && {})", self.expr(*a), self.expr(*b)),
            TExprKind::Or(a, b) => format!("({} || {})", self.expr(*a), self.expr(*b)),
            TExprKind::Implies(a, b) => format!("(!{} || {})", self.expr(*a), self.expr(*b)),
            TExprKind::Block(xs) => self.expr(xs[0]),
            TExprKind::If(branches, Some(o)) => {
                let mut out = self.expr(*o);
                for (c, b) in branches.iter().rev() {
                    out = format!("({} ? {} : {out})", self.expr(*c), self.expr(*b));
                }
                out
            }
            _ => unreachable!("only pure expressions are written inline"),
        }
    }
}

fn arith(op: ArithOp, a: &str, b: &str) -> String {
    match op {
        ArithOp::Add => format!("({a} + {b})"),
        ArithOp::Sub => format!("({a} - {b})"),
        ArithOp::Mul => format!("({a} * {b})"),
        ArithOp::Div => format!("veree_ndiv({a}, {b})"),
        ArithOp::Rem => format!("({a} % {b})"),
    }
}

fn compare(op: CmpOp, a: &str, b: &str) -> String {
    let op = match op {
        CmpOp::Eq => "===",
        CmpOp::Ne => "!==",
        CmpOp::Lt => "<",
        CmpOp::Le => "<=",
        CmpOp::Gt => ">",
        CmpOp::Ge => ">=",
    };
    format!("({a} {op} {b})")
}
