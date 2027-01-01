//! Values: arrays, strings, structs and variants; interpolation; input
//! and the functions on text from outside.

use crate::FnGen;
use veree_ast::tast::*;

impl FnGen<'_, '_> {
    /// An expression that makes or reads a value (see [`FnGen::expr`]).
    pub fn value(&mut self, id: TExprId) -> String {
        let e = self.prog.expr(id);
        let ty = e.ty.clone();
        let span = e.span;
        match &e.kind {
            TExprKind::Array(items) => {
                let values = self.exprs(items);
                self.bind(&format!("[{}]", values.join(", ")))
            }
            TExprKind::Index(base, index) => {
                let b = self.expr(*base);
                let i = self.expr(*index);
                let value = if self.keeps(Check::Op(id)) {
                    format!("{b}[veree_index({i}, {b}.length, {})]", self.loc(span))
                } else {
                    format!("{b}[Number({i})]")
                };
                self.bind(&value)
            }
            TExprKind::Slice(base, lo, hi) => {
                let b = self.expr(*base);
                let lo = match lo {
                    Some(e) => self.expr(*e),
                    None => "0n".into(),
                };
                let lo = self.bind(&lo);
                let hi = match hi {
                    Some(e) => self.expr(*e),
                    None => format!("BigInt({b}.length)"),
                };
                let hi = self.bind(&hi);
                let loc = self.loc(span);
                let Ty::Array(elem) = &ty else {
                    return self.bind(&format!("veree_str_slice({b}, {lo}, {hi}, {loc})"));
                };
                if self.keeps(Check::Op(id)) {
                    self.line(&format!(
                        "veree_slice_check({lo}, {hi}, {b}.length, 'an array', {loc});"
                    ));
                }
                let part = format!("{b}.slice(Number({lo}), Number({hi}))");
                if self.prog.is_copy(elem) {
                    self.bind(&part)
                } else {
                    // Elements that hold arrays are copied: each has one owner.
                    self.bind(&format!("{part}.map(veree_clone)"))
                }
            }
            TExprKind::Push(arr, v) => {
                let a = self.expr(*arr);
                let v = self.expr(*v);
                self.line(&format!("{a}.push({v});"));
                "0".into()
            }
            TExprKind::Pop(arr) => {
                let a = self.expr(*arr);
                self.bind(&format!("{a}.length > 0 ? [1, {a}.pop()] : [0]"))
            }
            TExprKind::Join(parts, sep) => {
                let p = self.expr(*parts);
                let s = self.expr(*sep);
                self.bind(&format!("veree_join({p}, {s})"))
            }
            TExprKind::Struct(fields) => {
                let values = self.exprs(fields);
                self.bind(&format!("[{}]", values.join(", ")))
            }
            TExprKind::Variant(tag, fields) => {
                let mut values = vec![tag.to_string()];
                values.extend(self.exprs(fields));
                self.bind(&format!("[{}]", values.join(", ")))
            }
            TExprKind::CtEq(a, b) => {
                let a = self.expr(*a);
                let b = self.expr(*b);
                self.bind(&format!("veree_ct_eq({a}, {b})"))
            }
            TExprKind::Clone(v) => {
                let v = self.expr(*v);
                self.bind(&format!("veree_clone({v})"))
            }
            TExprKind::ReadLine => self.bind("veree_read_line()"),
            TExprKind::Random(lo, hi) => {
                let (lo, hi) = (self.expr(*lo), self.expr(*hi));
                let loc = self.loc(span);
                let msg = crate::js_string(veree_ast::tast::outside::RANDOM_EMPTY);
                self.line(&format!("veree_check({lo} < {hi}, {loc}, {msg});"));
                self.bind(&format!("vereeDraw({lo}, {hi})"))
            }
            TExprKind::Now => self.bind("vereeNow()"),
            TExprKind::TableKey => self.bind("vereeTableKey()"),
            TExprKind::System(op, args) => {
                let values = self.exprs(args);
                let call = match op {
                    SysOp::Args => "vereeArgs()".to_string(),
                    SysOp::ReadFile => format!("vereeReadFile({})", values[0]),
                    SysOp::WriteFile => format!("vereeWriteFile({}, {})", values[0], values[1]),
                    SysOp::RunProgram => format!(
                        "vereeRunProgram({}, {}, {})",
                        values[0], values[1], values[2]
                    ),
                    SysOp::Exchange => format!("vereeExchange({}, {})", values[0], values[1]),
                    SysOp::ExchangeTls => {
                        format!("vereeExchangeTls({}, {})", values[0], values[1])
                    }
                    SysOp::OpenPort => format!("vereeOpenPort({})", values[0]),
                    SysOp::OpenPortTls => format!("vereeOpenPortTls({})", values.join(", ")),
                    SysOp::NextRequest => format!("vereeNextRequest({})", values[0]),
                    SysOp::ReadRequest => format!("vereeReadRequest({})", values[0]),
                    SysOp::SendReply => format!("vereeSendReply({}, {})", values[0], values[1]),
                    SysOp::Eprint => format!("vereeEprint({})", values[0]),
                    SysOp::Exit => format!("vereeExit({}, {})", values[0], self.loc(span)),
                };
                self.bind(&call)
            }
            TExprKind::Bits(op, a, b) => self.bits(id, *op, *a, *b),
            TExprKind::Byte(s, i) => {
                let (s, i) = (self.expr(*s), self.expr(*i));
                let value = if self.keeps(Check::Op(id)) {
                    format!("veree_byte({s}, {i}, {})", self.loc(span))
                } else {
                    format!("BigInt({s}[Number({i})])")
                };
                self.bind(&value)
            }
            TExprKind::Text(op, v) => {
                let s = self.expr(*v);
                let value = match op {
                    TextOp::EscapeHtml => format!("escapeHtml({s})"),
                    TextOp::QuoteSql => format!("quote({s}, false)"),
                    TextOp::QuoteShell => format!("quote({s}, true)"),
                    TextOp::CheckPath => format!("veree_check_path({s})"),
                    TextOp::ParseInt => format!("veree_parse_i64({s})"),
                    TextOp::FromBytes => format!("veree_from_bytes({s})"),
                };
                self.bind(&value)
            }
            _ => unreachable!("a value expression"),
        }
    }

    /// Several expressions, evaluated in order.
    pub fn exprs(&mut self, ids: &[TExprId]) -> Vec<String> {
        ids.iter().map(|i| self.expr(*i)).collect()
    }

    /// The text of a printable value, as bytes.
    pub fn text_of(&mut self, v: TExprId) -> String {
        let ty = self.prog.base(&self.prog.expr(v).ty);
        let s = self.expr(v);
        match ty {
            Ty::Str => s,
            Ty::F64 => format!("veree_text_f64({s})"),
            Ty::Bool => format!("veree_text_bool({s})"),
            _ => format!("veree_text_int({s})"),
        }
    }

    /// `"a {x} b"`: the values in order, then the bytes joined.
    pub fn interp(&mut self, parts: &[TInterp]) -> String {
        let mut pieces = Vec::new();
        for p in parts {
            match p {
                TInterp::Text(t) => pieces.push(self.lit(t)),
                TInterp::Value(v) => {
                    let text = self.text_of(*v);
                    pieces.push(self.bind(&text));
                }
            }
        }
        self.bind(&format!("veree_cat([{}])", pieces.join(", ")))
    }
}
