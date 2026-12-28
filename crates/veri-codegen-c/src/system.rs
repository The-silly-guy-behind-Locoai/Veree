//! Files, programs and the command line (veri-ast tast/system.rs), on
//! the runtime's functions in runtime_system.c.

use crate::FnGen;
use veri_ast::tast::*;

impl FnGen<'_> {
    pub fn system(&mut self, id: TExprId) -> String {
        let e = self.prog.expr(id);
        let ty = e.ty.clone();
        let span = e.span;
        let TExprKind::System(op, args) = &e.kind else {
            unreachable!("a system call")
        };
        let op = op.to_owned();
        let values: Vec<String> = args.clone().iter().map(|a| self.expr(*a)).collect();
        let oty = self.cty(&ty);
        match op {
            SysOp::Args => {
                let Ty::Array(elem) = &ty else {
                    unreachable!("program_args gives an array")
                };
                let n = "(int64_t)(veri_argc > 0 ? veri_argc - 1 : 0)";
                let a = self.new_array(&ty, elem, n);
                self.line(&format!(
                    "for (int64_t i = 0; i < {a}->len; i++) {a}->ptr[i] = veri_from_c(veri_argv[i + 1]);"
                ));
                a
            }
            SysOp::ReadRequest => self.made(&ty, &format!("veri_read_request({})", values[0])),
            SysOp::OpenPort | SysOp::OpenPortTls | SysOp::NextRequest => {
                let (n, t) = (self.temp(), self.temp());
                self.line(&format!("int64_t {n} = 0;"));
                self.line(&format!("veri_str {t};"));
                let call = format!("veri_{}({}, &{n}, &{t})", op.as_str(), values.join(", "));
                let value = format!(
                    "{call} ? ({oty}){{.tag = 0, .ok = {n}}} : ({oty}){{.tag = 1, .err = {t}}}"
                );
                self.made(&ty, &value)
            }
            SysOp::ReadFile | SysOp::Exchange | SysOp::ExchangeTls => {
                let call = format!("veri_{}", op.as_str());
                let t = self.temp();
                self.line(&format!("veri_str {t};"));
                let value = format!(
                    "{call}({}, &{t}) ? ({oty}){{.tag = 0, .ok = {t}}} : ({oty}){{.tag = 1, .err = {t}}}",
                    values.join(", ")
                );
                self.made(&ty, &value)
            }
            SysOp::WriteFile | SysOp::SendReply => {
                let t = self.temp();
                self.line(&format!("veri_str {t};"));
                let value = format!(
                    "veri_{}({}, {}, &{t}) ? ({oty}){{.tag = 0, .ok = 0}} : ({oty}){{.tag = 1, .err = {t}}}",
                    op.as_str(),
                    values[0],
                    values[1]
                );
                self.made(&ty, &value)
            }
            SysOp::RunProgram => {
                let Ty::Result(exit, _) = &ty else {
                    unreachable!("run_program gives a Result")
                };
                let ety = self.cty(exit);
                let (code, out, err) = (self.temp(), self.temp(), self.temp());
                self.line(&format!("int64_t {code} = 0;"));
                self.line(&format!("veri_str {out}, {err};"));
                let (name, list, input) = (&values[0], &values[1], &values[2]);
                let call = format!(
                    "veri_run_program({name}, {list}->ptr, {list}->len, {input}, &{code}, &{out}, &{err})"
                );
                let exit = format!("({ety}){{.f_code = {code}, .f_out = {out}, .f_err = {err}}}");
                let value = format!(
                    "{call} ? ({oty}){{.tag = 0, .ok = {exit}}} : ({oty}){{.tag = 1, .err = {err}}}"
                );
                self.made(&ty, &value)
            }
            SysOp::Eprint => {
                self.line(&format!("veri_eprint({});", values[0]));
                "0".into()
            }
            SysOp::Exit => {
                let loc = self.loc(span);
                self.line(&format!("veri_exit({}, {loc});", values[0]));
                "0".into()
            }
        }
    }
}
