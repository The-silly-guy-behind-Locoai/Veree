//! `exchange_tls` and `open_port_tls` for the interpreter. Rust's library has no TLS and the
//! compiler uses no other for it, so the work is done by the C runtime
//! that compiled programs carry (veree-codegen-c src/runtime_tls.c), built
//! once into a small program in the cache (`~/.cache/veree/tls-KEY`).
//! Without a C compiler the reason is `no TLS library`.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use veree_ast::tast::system::{Reason, failure};
use veree_interp::{Listening, SecurePort, Tls};

pub(crate) const TLS: Tls = Tls {
    exchange: exchange_tls,
    listen,
};

/// Send `data` to `address` over TLS: the reply, or a message.
fn exchange_tls(address: &str, data: &[u8]) -> Result<String, String> {
    let none = || failure("reach", address, Reason::NoTls);
    let child = Command::new(helper().ok_or_else(none)?)
        .arg(address)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn();
    let mut child = child.map_err(|_| none())?;
    if let Some(mut to) = child.stdin.take() {
        // It reads all its input before it writes anything.
        let _ = to.write_all(data);
    }
    let out = child.wait_with_output().map_err(|_| none())?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    match out.status.code() {
        Some(0) => Ok(text),
        Some(1) => Err(text),
        _ => Err(failure("reach", address, Reason::Other)),
    }
}

/// A helper that serves a port: it does what it is told on its input, and
/// ends with it.
struct Served {
    child: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
}

fn listen(address: &str, cert: &[u8], key: &[u8]) -> Listening {
    let mut child = Command::new(helper().ok_or(Reason::NoTls)?)
        .args(["serve", address])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| Reason::NoTls)?;
    let to = child.stdin.take().ok_or(Reason::Other)?;
    let from = BufReader::new(child.stdout.take().ok_or(Reason::Other)?);
    let mut port = Served { child, to, from };
    let head = format!("{} {}", cert.len(), key.len());
    port.ask(&head, &[cert, key].concat())?;
    Ok(Box::new(port))
}

impl Served {
    /// Give the helper a line and the bytes that follow it. It answers with
    /// a line `ok NUMBER LENGTH` and as many bytes, or `no REASON`.
    fn ask(&mut self, line: &str, more: &[u8]) -> Result<(i64, Vec<u8>), Reason> {
        let gone = |_| Reason::Other;
        self.to
            .write_all(&[line.as_bytes(), b"\n", more].concat())
            .map_err(gone)?;
        self.to.flush().map_err(gone)?;
        let mut head = String::new();
        self.from.read_line(&mut head).map_err(gone)?;
        let head = head.trim_end_matches('\n');
        if let Some(why) = head.strip_prefix("no ") {
            return Err(Reason::from_text(why));
        }
        let mut words = head.split(' ').skip(1).map(str::parse::<i64>);
        let (Some(Ok(number)), Some(Ok(length))) = (words.next(), words.next()) else {
            return Err(Reason::Other);
        };
        let mut text = vec![0; usize::try_from(length).map_err(|_| Reason::Other)?];
        self.from.read_exact(&mut text).map_err(gone)?;
        Ok((number, text))
    }
}

impl SecurePort for Served {
    fn next(&mut self) -> Result<(i64, Vec<u8>), Reason> {
        self.ask("next", b"")
    }

    fn reply(&mut self, conn: i64, text: &[u8]) -> Result<(), Reason> {
        self.ask(&format!("reply {conn} {}", text.len()), text)
            .map(|_| ())
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The helper: from the cache, or built into it now.
fn helper() -> Option<PathBuf> {
    let code = [
        veree_codegen_c::RUNTIME,
        veree_codegen_c::RUNTIME_TEXT,
        veree_codegen_c::RUNTIME_OUTSIDE,
        include_str!("tls_helper.c"),
    ]
    .concat();
    let mut key = DefaultHasher::new();
    code.hash(&mut key);
    let cache = crate::launch::cache_dir().ok()?;
    let exe = cache.join(format!("tls-{:016x}", key.finish()));
    if exe.is_file() {
        return Some(exe);
    }
    std::fs::create_dir_all(&cache).ok()?;
    // Built beside the final name and renamed, so a program that runs
    // meanwhile never starts one that is half written.
    let partial = cache.join(format!("tls-{}.new", std::process::id()));
    let c_path = partial.with_extension("c");
    let built = crate::cc::compile_generated(&code, &c_path, &partial);
    let _ = std::fs::remove_file(&c_path);
    built.ok()?;
    std::fs::rename(&partial, &exe).ok()?;
    Some(exe)
}
