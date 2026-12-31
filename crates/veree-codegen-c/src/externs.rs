//! Calls of C libraries (`extern` blocks). Memory given to C is a copy
//! or an array of the caller's, and lives until the call returns; text
//! that C gives back is copied at once, before the copies are freed.

use crate::{FnGen, c_string, types};
use std::collections::BTreeSet;
use std::fmt::Write;
use veree_ast::tast::*;

/// The headers, and the prototypes of the functions that no header
/// declares. Those are named by their number, and tied to the C symbol by
/// `__asm__`, so that they can clash with nothing the runtime declares.
pub(crate) fn declarations(prog: &TProgram, out: &mut String) {
    if prog.externs.is_empty() {
        return;
    }
    out.push_str("\n/* ---- C libraries ---- */\n\n");
    let mut headers = BTreeSet::new();
    for e in prog.externs.values() {
        if let Some(h) = &e.header
            && headers.insert(h.as_str())
        {
            // The checker allows only a plain relative name here.
            let _ = writeln!(out, "#include <{h}>");
        }
    }
    out.push_str(
        "#define VEREE_STRING2(x) #x\n#define VEREE_STRING(x) VEREE_STRING2(x)\n\
         #define VEREE_SYMBOL(name) __asm__(VEREE_STRING(__USER_LABEL_PREFIX__) name)\n",
    );
    for (id, e) in &prog.externs {
        if e.header.is_some() {
            continue;
        }
        let f = prog.func(*id);
        let params: Vec<String> = f
            .params
            .iter()
            .zip(&f.modes)
            .map(|(p, mode)| param_type(prog, &f.locals[p.0 as usize].ty, *mode))
            .collect();
        let params = if params.is_empty() {
            "void".into()
        } else {
            params.join(", ")
        };
        let _ = writeln!(
            out,
            "extern {} veree_ffi_{}({params}) VEREE_SYMBOL({});",
            result_type(prog, &f.ret),
            id.0,
            c_string(&e.symbol)
        );
    }
}

/// What C is given for a parameter.
fn param_type(prog: &TProgram, ty: &Ty, mode: ParamMode) -> String {
    match ty {
        Ty::Str => "const char *".into(),
        Ty::Array(elem) => {
            let elem = types::c_type(prog, elem);
            match mode {
                ParamMode::Mut => format!("{elem} *"),
                _ => format!("const {elem} *"),
            }
        }
        Ty::Struct(_) | Ty::Option(_) => "void *".into(),
        _ => types::c_type(prog, ty),
    }
}

/// What C gives back.
fn result_type(prog: &TProgram, ty: &Ty) -> String {
    match ty {
        Ty::Unit => "void".into(),
        Ty::Struct(_) => "void *".into(),
        // The checker has erased `Untrusted`.
        Ty::Option(t) if **t == Ty::Str => "const char *".into(),
        Ty::Option(_) => "void *".into(),
        _ => types::c_type(prog, ty),
    }
}

impl FnGen<'_> {
    /// The body of the extern function `id`: give C the parameters, call
    /// it, and make its answer a value.
    pub(crate) fn extern_call(&mut self, id: FnId) -> String {
        let prog = self.prog;
        let e = &prog.externs[&id];
        let f = prog.func(id);
        let loc = self.loc(f.span);
        let mut args = Vec::new();
        let mut copies = Vec::new();
        for (p, mode) in f.params.iter().zip(&f.modes) {
            let ty = &f.locals[p.0 as usize].ty;
            let value = self.local(*p);
            let arg = match ty {
                Ty::Str => {
                    let t = self.temp();
                    let msg = c_string(&format!(
                        "text given to `{}` holds a zero character",
                        f.name
                    ));
                    self.line(&format!(
                        "if (veree_holds_nul({value})) veree_trap({loc}, {msg});"
                    ));
                    self.line(&format!("char *{t} = veree_cstr({value});"));
                    copies.push(t.clone());
                    // To `void *`, so that the header's own type decides.
                    format!("(void *){t}")
                }
                Ty::Array(elem) => {
                    let elem = types::c_type(prog, elem);
                    // An empty array may have no memory; C is given one
                    // byte that it may not use.
                    let empty = self.temp();
                    self.line(&format!("{elem} {empty}[1] = {{0}};"));
                    let _ = mode;
                    format!("(void *)({value}->len > 0 ? {value}->ptr : {empty})")
                }
                Ty::Struct(_) => format!("(void *)(intptr_t){value}.f_addr"),
                Ty::Option(_) => {
                    format!("(void *)({value}.tag == 1 ? (intptr_t){value}.value.f_addr : 0)")
                }
                _ => value,
            };
            args.push(arg);
        }
        let callee = if e.header.is_some() {
            e.symbol.clone()
        } else {
            format!("veree_ffi_{}", id.0)
        };
        let call = format!("{callee}({})", args.join(", "));
        let ret = f.ret.clone();
        let out = match &ret {
            Ty::Unit => {
                self.line(&format!("{call};"));
                "0".to_string()
            }
            Ty::Struct(_) => {
                let p = self.temp();
                self.line(&format!("void *{p} = (void *){call};"));
                let msg = c_string(&format!(
                    "`{}` returned NULL, but its type says it cannot: write `Option[...]`",
                    f.name
                ));
                self.line(&format!("if ({p} == NULL) veree_trap({loc}, {msg});"));
                let oty = self.cty(&ret);
                self.bind(
                    &ret,
                    &format!("({oty}){{.f_addr = (int64_t)(intptr_t){p}}}"),
                )
            }
            Ty::Option(inner) if **inner == Ty::Str => {
                let p = self.temp();
                let r = self.temp();
                let oty = self.cty(&ret);
                self.line(&format!("const char *{p} = (const char *){call};"));
                self.line(&format!("{oty} {r} = {{.tag = 0}};"));
                self.line(&format!("if ({p} != NULL) {{"));
                self.line(&format!("    veree_sb {r}_sb = {{0}};"));
                self.line(&format!(
                    "    veree_sb_push(&{r}_sb, {p}, (int64_t)strlen({p}));"
                ));
                self.line(&format!("    {r}.tag = 1;"));
                self.line(&format!("    {r}.value = veree_sb_text(&{r}_sb);"));
                self.line("}");
                self.made(&ret, &r)
            }
            Ty::Option(inner) => {
                let p = self.temp();
                self.line(&format!("void *{p} = (void *){call};"));
                let oty = self.cty(&ret);
                let ity = self.cty(inner);
                self.bind(
                    &ret,
                    &format!(
                        "{p} != NULL ? ({oty}){{.tag = 1, .value = ({ity}){{.f_addr = (int64_t)(intptr_t){p}}}}} : ({oty}){{.tag = 0}}"
                    ),
                )
            }
            _ => self.bind(&ret, &call),
        };
        for t in copies {
            self.line(&format!("veree_dispose({t});"));
        }
        out
    }
}
