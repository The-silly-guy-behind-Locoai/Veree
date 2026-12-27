//! Files, programs and the command line (veri-ast tast/system.rs), with
//! the messages every backend gives.

use crate::eval::{Interp, R};
use crate::value::Value;
use std::cell::RefCell;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::Duration;
use veri_ast::tast::SysOp;
use veri_ast::tast::system::{NET_SECONDS, Reason, exit_out_of_range, failure, split_address};
use veri_diagnostics::Span;

impl Interp<'_> {
    pub(crate) fn system(&mut self, op: SysOp, args: Vec<Value>, span: Span) -> R {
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

/// Send `data` to `address` and take what comes back until the other side
/// closes.
fn exchange(address: &str, data: &[u8]) -> Result<Vec<u8>, Reason> {
    let target = split_address(address).ok_or(Reason::BadAddress)?;
    let limit = Duration::from_secs(NET_SECONDS);
    let mut last = Reason::NotFound;
    for addr in target.to_socket_addrs().map_err(|_| Reason::NotFound)? {
        match TcpStream::connect_timeout(&addr, limit) {
            Ok(stream) => return talk(stream, data, limit).map_err(|e| reason(e.kind())),
            Err(e) => last = reason(e.kind()),
        }
    }
    Err(last)
}

fn talk(mut stream: TcpStream, data: &[u8], limit: Duration) -> std::io::Result<Vec<u8>> {
    stream.set_read_timeout(Some(limit))?;
    stream.set_write_timeout(Some(limit))?;
    // Sent from another thread, so a side that answers before it has read
    // everything cannot block both.
    let mut to = stream.try_clone()?;
    let data = data.to_vec();
    let sender = std::thread::spawn(move || {
        let _ = to.write_all(&data);
    });
    let mut reply = Vec::new();
    let read = stream.read_to_end(&mut reply);
    let _ = stream.shutdown(std::net::Shutdown::Both);
    let _ = sender.join();
    read.map(|_| reply)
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

fn reason(kind: ErrorKind) -> Reason {
    match kind {
        ErrorKind::NotFound => Reason::NotFound,
        ErrorKind::PermissionDenied => Reason::Denied,
        ErrorKind::ConnectionRefused => Reason::Refused,
        // A read past its time limit is `WouldBlock` on Unix.
        ErrorKind::TimedOut | ErrorKind::WouldBlock => Reason::TimedOut,
        _ => Reason::Other,
    }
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
