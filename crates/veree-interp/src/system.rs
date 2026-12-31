//! Files, programs and the command line (veree-ast tast/system.rs), with
//! the messages every backend gives.

use crate::eval::{Interp, R};
use crate::net::{Port, exchange, reason};
use crate::value::Value;
use std::cell::RefCell;
use std::io::Write;
use std::process::{Command, Stdio};
use std::rc::Rc;
use veree_ast::tast::SysOp;
use veree_ast::tast::system::{Reason, exit_out_of_range, failure, split_address};
use veree_diagnostics::Span;

impl Interp<'_> {
    pub(crate) fn system(&mut self, op: SysOp, args: Vec<Value>, span: Span) -> R {
        if self.outside.sandbox.is_some()
            && let Some(done) = self.sandboxed(op, &args)
        {
            return Ok(done);
        }
        Ok(match op {
            SysOp::Args => {
                let words = self.outside.args.iter().map(|a| str_value(a)).collect();
                Value::Array(Rc::new(RefCell::new(words)))
            }
            SysOp::ReadFile => {
                let path = args[0].text();
                match std::fs::read(&*path) {
                    Ok(bytes) => ok(str_value(&String::from_utf8_lossy(&bytes))),
                    Err(e) => err(failure("read", &path, reason(e.kind()))),
                }
            }
            SysOp::WriteFile => {
                let path = args[0].text();
                match std::fs::write(&*path, args[1].text().as_bytes()) {
                    Ok(()) => ok(Value::Unit),
                    Err(e) => err(failure("write", &path, reason(e.kind()))),
                }
            }
            SysOp::RunProgram => {
                let name = args[0].text();
                let words: Vec<String> = match &args[1] {
                    Value::Array(items) => items
                        .borrow()
                        .iter()
                        .map(|w| w.text().to_string())
                        .collect(),
                    _ => unreachable!("checked: an array"),
                };
                run(&name, &words, args[2].text().as_bytes())
            }
            SysOp::Exchange => {
                let address = args[0].text();
                match exchange(&address, args[1].text().as_bytes()) {
                    Ok(reply) => ok(str_value(&String::from_utf8_lossy(&reply))),
                    Err(why) => err(failure("reach", &address, why)),
                }
            }
            SysOp::ExchangeTls => {
                let address = args[0].text();
                let reached = match (split_address(&address), self.outside.tls) {
                    (None, _) => Err(failure("reach", &address, Reason::BadAddress)),
                    (_, None) => Err(failure("reach", &address, Reason::NoTls)),
                    (_, Some(tls)) => (tls.exchange)(&address, args[1].text().as_bytes()),
                };
                match reached {
                    Ok(reply) => ok(str_value(&reply)),
                    Err(message) => err(message),
                }
            }
            SysOp::OpenPort => {
                let address = args[0].text();
                match self.net.open(&address) {
                    Ok(port) => ok(Value::Int(port)),
                    Err(why) => err(failure("listen on", &address, why)),
                }
            }
            SysOp::OpenPortTls => {
                let address = args[0].text();
                let opened = match (split_address(&address), self.outside.tls) {
                    (None, _) => Err(Reason::BadAddress),
                    (_, None) => Err(Reason::NoTls),
                    (_, Some(tls)) => {
                        let (cert, key) = (args[1].text(), args[2].text());
                        (tls.listen)(&address, cert.as_bytes(), key.as_bytes())
                    }
                };
                match opened {
                    Ok(port) => ok(Value::Int(self.net.add(Port::Secure(port)))),
                    Err(why) => err(failure("listen on", &address, why)),
                }
            }
            SysOp::NextRequest => {
                let _ = self.out.flush();
                let port = args[0].int();
                match self.net.next(port) {
                    Ok(conn) => ok(Value::Int(conn)),
                    Err(why) => err(failure("take a request from", &port.to_string(), why)),
                }
            }
            SysOp::ReadRequest => str_value(&self.net.request(args[0].int())),
            SysOp::SendReply => {
                let conn = args[0].int();
                match self.net.reply(conn, args[1].text().as_bytes()) {
                    Ok(()) => ok(Value::Unit),
                    Err(why) => err(failure("reply to", &conn.to_string(), why)),
                }
            }
            SysOp::Eprint => {
                let line = format!("{}\n", args[0].text());
                if self.outside.echo_errors {
                    let _ = self.out.flush();
                    eprint!("{line}");
                }
                self.outside.errors.extend_from_slice(line.as_bytes());
                Value::Unit
            }
            SysOp::Exit => {
                let code = args[0].int();
                if !(0..=255).contains(&code) {
                    return Err(self.trap(span, exit_out_of_range(code)));
                }
                return Err(crate::eval::Flow::Exit(code as i32));
            }
        })
    }
}

impl Interp<'_> {
    /// What a test does in place of `op`, if it does not do the real one.
    fn sandboxed(&mut self, op: SysOp, args: &[Value]) -> Option<Value> {
        let files = self.outside.sandbox.as_mut()?;
        let refused = |verb: &str, what: &str| err(failure(verb, what, Reason::InTest));
        Some(match op {
            SysOp::ReadFile => {
                let path = args[0].text();
                match files.get(&*path) {
                    Some(bytes) => ok(str_value(&String::from_utf8_lossy(bytes))),
                    None => err(failure("read", &path, Reason::NotFound)),
                }
            }
            SysOp::WriteFile => {
                let path = args[0].text();
                if path.is_empty() {
                    err(failure("write", &path, Reason::NotFound))
                } else {
                    files.insert(path.to_string(), args[1].text().as_bytes().to_vec());
                    ok(Value::Unit)
                }
            }
            SysOp::RunProgram => refused("run", &args[0].text()),
            SysOp::Exchange | SysOp::ExchangeTls => refused("reach", &args[0].text()),
            SysOp::OpenPort | SysOp::OpenPortTls => refused("listen on", &args[0].text()),
            // With what a test prints, shown if it fails.
            SysOp::Eprint => {
                let _ = writeln!(self.out, "{}", args[0].text());
                Value::Unit
            }
            _ => return None,
        })
    }
}

/// Run a program, giving it `input` and taking what it writes.
fn run(name: &str, words: &[String], input: &[u8]) -> Value {
    let child = Command::new(name)
        .args(words)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return err(failure("run", name, reason(e.kind()))),
    };
    // Written from another thread, so a program that writes before it
    // reads all its input cannot block both sides.
    let feeder = child.stdin.take().map(|mut stdin| {
        let input = input.to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&input);
        })
    });
    let output = match child.wait_with_output() {
        Ok(o) => o,
        Err(e) => return err(failure("run", name, reason(e.kind()))),
    };
    if let Some(f) = feeder {
        let _ = f.join();
    }
    let code = exit_code(&output.status);
    let text = |b: &[u8]| str_value(&String::from_utf8_lossy(b));
    ok(Value::Struct(vec![
        Value::Int(code),
        text(&output.stdout),
        text(&output.stderr),
    ]))
}

#[cfg(unix)]
fn exit_code(status: &std::process::ExitStatus) -> i64 {
    use std::os::unix::process::ExitStatusExt;
    match (status.code(), status.signal()) {
        (Some(c), _) => c as i64,
        (None, Some(s)) => 128 + s as i64,
        (None, None) => -1,
    }
}

#[cfg(not(unix))]
fn exit_code(status: &std::process::ExitStatus) -> i64 {
    status.code().map_or(-1, |c| c as i64)
}

fn str_value(s: &str) -> Value {
    Value::Str(Rc::from(s))
}

fn ok(v: Value) -> Value {
    Value::Variant(0, vec![v])
}

fn err(message: String) -> Value {
    Value::Variant(1, vec![str_value(&message)])
}
