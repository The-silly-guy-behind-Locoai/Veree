//! Expressions. [`FnGen::expr`] emits any statements an expression needs
//! and returns a C expression for its value. The returned C expression has
//! no side effects and cannot trap, so it is safe to use later.

use crate::{FnGen, bare, c_string};
use veri_ast::tast::*;

impl FnGen<'_> {
    pub fn expr(&mut self, id: TExprId) -> String {
        let e = self.prog.expr(id);
        let ty = e.ty.clone();
        let span = e.span;
        match &e.kind {
            TExprKind::Int(i) => int_literal(*i, &ty),
            TExprKind::Float(f) => format!("{f:?}"),
            TExprKind::Bool(b) => b.to_string(),
            TExprKind::Str(s) => format!("((veri_str){{{}, {}}})", c_string(s), s.len()),
            TExprKind::Unit => "0".into(),
            TExprKind::Interp(parts) => self.interp(parts),
            TExprKind::Local(l) => self.local(*l),
            TExprKind::Call(f, args) => {
                let mut values = vec![self.loc(span)];
                let modes = self.prog.func(*f).modes.clone();
                for (a, mode) in args.iter().zip(modes) {
                    if mode == ParamMode::Mut {
                        // A local or a field of one: no checks to run.
                        let place = match self.prog.expr(*a).kind {
                            TExprKind::Unwrap(inner) => inner,
                            _ => *a,
                        };
                        let lvalue = self.place(place, &mut Vec::new());
                        values.push(format!("&{lvalue}"));
                    } else {
                        values.push(self.expr(*a));
                    }
                }
                let call = format!(
                    "v_{}({})",
                    crate::fn_c_name(self.prog, *f),
                    values.join(", ")
                );
                self.bind(&ty, &call)
            }
            TExprKind::Print(v) => {
                let vty = self.prog.expr(*v).ty.clone();
                let s = self.expr(*v);
                let func = match vty {
                    Ty::F64 => "veri_print_f64",
                    Ty::Bool => "veri_print_bool",
                    Ty::Str => "veri_print_str",
                    _ => "veri_print_i64",
                };
                self.line(&format!("{func}({s});"));
                "0".into()
            }
            TExprKind::Neg(v) => {
                let s = self.expr(*v);
                match ty {
                    Ty::F64 => format!("(-{s})"),
                    _ if !self.keeps(Check::Op(id)) => {
                        let cty = self.cty(&ty);
                        self.bind(&ty, &format!("({cty})(-{s})"))
                    }
                    _ => {
                        let call = format!("veri_neg_{}({s}, {})", int_suffix(&ty), self.loc(span));
                        self.bind(&ty, &call)
                    }
                }
            }
            TExprKind::Not(v) => format!("(!{})", self.expr(*v)),
            TExprKind::Arith(op, l, r) => {
                let ls = self.expr(*l);
                let rs = self.expr(*r);
                if ty == Ty::F64 {
                    return match op {
                        ArithOp::Rem => format!("fmod({ls}, {rs})"),
                        _ => format!("({ls} {} {rs})", arith_symbol(*op)),
                    };
                }
                if !self.keeps(Check::Op(id)) {
                    // Proved in range: plain C arithmetic has no undefined
                    // behavior here.
                    let cty = self.cty(&ty);
                    let value = format!("({cty})({ls} {} {rs})", arith_symbol(*op));
                    return self.bind(&ty, &value);
                }
                let name = match op {
                    ArithOp::Add => "add",
                    ArithOp::Sub => "sub",
                    ArithOp::Mul => "mul",
                    ArithOp::Div => "div",
                    ArithOp::Rem => "rem",
                };
                let call = format!(
                    "veri_{name}_{}({ls}, {rs}, {})",
                    int_suffix(&ty),
                    self.loc(span)
                );
                self.bind(&ty, &call)
            }
            TExprKind::Compare(op, l, r) => {
                let operand_ty = self.prog.expr(*l).ty.clone();
                let ls = self.expr(*l);
                let rs = self.expr(*r);
                self.compare(*op, &operand_ty, &ls, &rs)
            }
            TExprKind::Chain(operands, ops) => self.chain(operands, ops),
            TExprKind::And(l, r) => self.logic(*l, *r, true),
            TExprKind::Or(l, r) => self.logic(*l, *r, false),
            TExprKind::Array(items) => {
                let Ty::Array(elem) = &ty else {
                    unreachable!("array literal has an array type")
                };
                let values: Vec<String> = items.iter().map(|i| self.expr(*i)).collect();
                let a = self.new_array(&ty, elem, &values.len().to_string());
                for (i, v) in values.iter().enumerate() {
                    self.line(&format!("{a}->ptr[{i}] = {v};"));
                }
                a
            }
            TExprKind::Index(base, index) => {
                let b = self.expr(*base);
                let i = self.expr(*index);
                let value = if self.keeps(Check::Op(id)) {
                    format!("{b}->ptr[veri_index({i}, {b}->len, {})]", self.loc(span))
                } else {
                    format!("{b}->ptr[{i}]")
                };
                self.bind(&ty, &value)
            }
            TExprKind::Len(base) => {
                let b = self.expr(*base);
                if self.prog.expr(*base).ty == Ty::Str {
                    format!("{b}.len")
                } else {
                    format!("{b}->len")
                }
            }
            TExprKind::Slice(base, lo, hi) => self.slice(id, *base, *lo, *hi, &ty, span),
            TExprKind::Push(arr, v) => self.push(*arr, *v),
            TExprKind::Pop(arr) => {
                let a = self.expr(*arr);
                let t = self.temp();
                let oty = self.cty(&ty);
                self.line(&format!("{oty} {t} = {{0}};"));
                self.line(&format!("if ({a}->len > 0) {{"));
                self.line(&format!("    {t}.tag = 1;"));
                self.line(&format!("    {t}.value = {a}->ptr[--{a}->len];"));
                self.line("}");
                t
            }
            TExprKind::Join(parts, sep) => {
                let p = self.expr(*parts);
                let s = self.expr(*sep);
                self.bind(&Ty::Str, &format!("veri_join({p}->ptr, {p}->len, {s})"))
            }
            TExprKind::Is(v, tag) => format!("({}.tag == {tag})", self.expr(*v)),
            TExprKind::Implies(l, r) => self.implies(*l, *r),
            TExprKind::Field(base, i) => {
                let base_ty = self.prog.expr(*base).ty.clone();
                let b = self.expr(*base);
                format!("{b}.f_{}", self.field_name(&base_ty, *i))
            }
            TExprKind::Struct(fields) => {
                let values: Vec<String> = fields.iter().map(|f| self.expr(*f)).collect();
                let inits: Vec<String> = values
                    .iter()
                    .enumerate()
                    .map(|(i, v)| format!(".f_{} = {v}", self.field_name(&ty, i as u32)))
                    .collect();
                let value = format!("{{{}}}", inits.join(", "));
                self.bind(&ty, &value)
            }
            TExprKind::Variant(tag, fields) => {
                let values: Vec<String> = fields.iter().map(|f| self.expr(*f)).collect();
                let value = self.variant_init(&ty, *tag, &values);
                self.bind(&ty, &value)
            }
            TExprKind::Wrap(v) | TExprKind::Unwrap(v) => self.expr(*v),
            TExprKind::Near(a, b, tol) => self.near(*a, *b, *tol),
            TExprKind::CtEq(a, b) => self.ct_eq(*a, *b),
            TExprKind::Steps => "(veri_steps - veri_start)".into(),
            TExprKind::Random(lo, hi) => {
                let (lo, hi) = (self.expr(*lo), self.expr(*hi));
                let call = format!("veri_random({lo}, {hi}, {})", self.loc(span));
                self.bind(&Ty::I64, &call)
            }
            TExprKind::Now => self.bind(&Ty::I64, "veri_now()"),
            TExprKind::Byte(s, i) => {
                let (s, i) = (self.expr(*s), self.expr(*i));
                let value = if self.keeps(Check::Op(id)) {
                    format!("veri_byte({s}, {i}, {})", self.loc(span))
                } else {
                    format!("((int64_t)(unsigned char){s}.ptr[{i}])")
                };
                self.bind(&Ty::I64, &value)
            }
            TExprKind::ReadLine | TExprKind::Text(..) => self.text(id),
            TExprKind::System(..) => self.system(id),
            TExprKind::Task(op, args) => self.task_op(*op, args, &ty, span),
            TExprKind::Clone(v) => self.clone_value(*v, &ty),
            TExprKind::Refine(v) => {
                let s = self.expr(*v);
                if self.keeps(Check::Refine(id)) {
                    let t = self.bind(&ty, &s);
                    self.refine_check(&ty, &t, span);
                    t
                } else {
                    s
                }
            }
            TExprKind::Convert(v) => {
                let s = self.expr(*v);
                format!("(({}){s})", self.cty(&ty))
            }
            TExprKind::TryInto(v) => {
                let s = self.expr(*v);
                let fits = match &ty {
                    Ty::Option(t) if **t == Ty::I32 => {
                        format!("{s} >= INT32_MIN && {s} <= INT32_MAX")
                    }
                    _ => "true".into(),
                };
                let Ty::Option(inner) = &ty else {
                    unreachable!("try_into returns an Option")
                };
                let (oty, ity) = (self.cty(&ty), self.cty(inner));
                let value = format!(
                    "({fits}) ? ({oty}){{.tag = 1, .value = ({ity}){s}}} : ({oty}){{.tag = 0}}"
                );
                self.bind(&ty, &value)
            }
            TExprKind::Quantified { .. } => self.quantified(id),
            TExprKind::Error => unreachable!("checked programs contain no errors"),
            _ => {
                // Statements and block expressions.
                if matches!(ty, Ty::Unit | Ty::Never) {
                    self.emit_into(id, None);
                    return "0".into();
                }
                let t = self.temp();
                let cty = self.cty(&ty);
                self.line(&format!("{cty} {t};"));
                self.emit_into(id, Some(&t));
                t
            }
        }
    }

    pub fn field_name(&self, ty: &Ty, index: u32) -> String {
        match ty {
            Ty::Struct(id) => match self.prog.type_def(*id) {
                TypeDef::Struct { fields, .. } => fields[index as usize].name.clone(),
                _ => unreachable!("struct id"),
            },
            _ => unreachable!("field of a struct"),
        }
    }

    /// A designated initializer for a variant of a sum type, Option or Result.
    fn variant_init(&self, ty: &Ty, tag: u32, values: &[String]) -> String {
        match ty {
            Ty::Option(_) if tag == 1 => format!("{{.tag = 1, .value = {}}}", values[0]),
            Ty::Result(..) if tag == 0 => format!("{{.tag = 0, .ok = {}}}", values[0]),
            Ty::Result(..) => format!("{{.tag = 1, .err = {}}}", values[0]),
            Ty::Sum(id) if !values.is_empty() => {
                let TypeDef::Sum { variants, .. } = self.prog.type_def(*id) else {
                    unreachable!("sum id")
                };
                let inits: Vec<String> = variants[tag as usize]
                    .fields
                    .iter()
                    .zip(values)
                    .map(|(f, v)| format!(".f_{} = {v}", f.name))
                    .collect();
                format!("{{.tag = {tag}, .u.v{tag} = {{{}}}}}", inits.join(", "))
            }
            _ => format!("{{.tag = {tag}}}"),
        }
    }

    fn compare(&self, op: CmpOp, operand_ty: &Ty, ls: &str, rs: &str) -> String {
        let base = match operand_ty {
            Ty::Distinct(id) => match self.prog.type_def(*id) {
                TypeDef::Distinct { base, .. } => base.clone(),
                _ => unreachable!("distinct id"),
            },
            t => t.clone(),
        };
        // Numbers, bool and () compare with C operators; everything else
        // structurally, with the type's equality function.
        if !matches!(base, Ty::I32 | Ty::I64 | Ty::F64 | Ty::Bool | Ty::Unit) {
            let eq = format!("{}({ls}, {rs})", crate::types::eq_fn(self.prog, operand_ty));
            return if op == CmpOp::Eq {
                eq
            } else {
                format!("(!{eq})")
            };
        }
        let sym = match op {
            CmpOp::Eq => "==",
            CmpOp::Ne => "!=",
            CmpOp::Lt => "<",
            CmpOp::Le => "<=",
            CmpOp::Gt => ">",
            CmpOp::Ge => ">=",
        };
        format!("({ls} {sym} {rs})")
    }

    /// `a < b <= c`: later operands are evaluated only while the chain
    /// holds, and each operand only once.
    fn chain(&mut self, operands: &[TExprId], ops: &[CmpOp]) -> String {
        let result = self.temp();
        self.line(&format!("bool {result} = false;"));
        let operand_ty = self.prog.expr(operands[0]).ty.clone();
        let first = self.expr(operands[0]);
        let mut left = self.bind(&operand_ty, &first);
        let opened = self.indent;
        for (op, next) in ops.iter().zip(&operands[1..]) {
            let r = self.expr(*next);
            let right = self.bind(&operand_ty, &r);
            let test = self.compare(*op, &operand_ty, &left, &right);
            self.line(&format!("if ({}) {{", bare(&test)));
            self.indent += 1;
            left = right;
        }
        self.line(&format!("{result} = true;"));
        while self.indent > opened {
            self.indent -= 1;
            self.line("}");
        }
        result
    }

    /// `and` / `or`: the right side is evaluated only when needed.
    fn logic(&mut self, l: TExprId, r: TExprId, is_and: bool) -> String {
        let ls = self.expr(l);
        let saved = std::mem::take(&mut self.out);
        self.indent += 1;
        let rs = self.expr(r);
        self.indent -= 1;
        let rhs_code = std::mem::replace(&mut self.out, saved);
        if rhs_code.is_empty() {
            let sym = if is_and { "&&" } else { "||" };
            return format!("({ls} {sym} {rs})");
        }
        let t = self.bind(&Ty::Bool, &ls);
        let test = if is_and { t.clone() } else { format!("!{t}") };
        self.line(&format!("if ({}) {{", bare(&test)));
        self.out.push_str(&rhs_code);
        self.indent += 1;
        self.line(&format!("{t} = {rs};"));
        self.indent -= 1;
        self.line("}");
        t
    }

    fn interp(&mut self, parts: &[TInterp]) -> String {
        let values: Vec<(String, Ty)> = parts
            .iter()
            .filter_map(|p| match p {
                TInterp::Value(v) => Some((self.expr(*v), self.prog.expr(*v).ty.clone())),
                TInterp::Text(_) => None,
            })
            .collect();
        let sb = self.temp();
        self.line(&format!("veri_sb {sb} = {{0}};"));
        let mut values = values.into_iter();
        for p in parts {
            match p {
                TInterp::Text(t) => {
                    let lit = c_string(t);
                    self.line(&format!("veri_sb_push(&{sb}, {lit}, {});", t.len()));
                }
                TInterp::Value(_) => {
                    let (v, ty) = values.next().expect("one value per part");
                    let func = match ty {
                        Ty::F64 => "veri_sb_f64",
                        Ty::Bool => "veri_sb_bool",
                        Ty::Str => "veri_sb_str",
                        _ => "veri_sb_i64",
                    };
                    self.line(&format!("{func}(&{sb}, {v});"));
                }
            }
        }
        self.bind(&Ty::Str, &format!("veri_sb_done(&{sb})"))
    }
}

fn int_literal(i: i64, ty: &Ty) -> String {
    match ty {
        Ty::I32 if i == i32::MIN as i64 => "INT32_MIN".into(),
        Ty::I32 => i.to_string(),
        _ if i == i64::MIN => "INT64_MIN".into(),
        _ => format!("INT64_C({i})"),
    }
}

pub(crate) fn int_suffix(ty: &Ty) -> &'static str {
    if *ty == Ty::I32 { "i32" } else { "i64" }
}

pub(crate) fn arith_symbol(op: ArithOp) -> &'static str {
    match op {
        ArithOp::Add => "+",
        ArithOp::Sub => "-",
        ArithOp::Mul => "*",
        ArithOp::Div => "/",
        ArithOp::Rem => "%",
    }
}
