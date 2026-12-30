//! The network: `std.http` against a server started by the test, over TCP
//! and over TLS, and servers in Veree against clients of the test. The same
//! program prints the same in the interpreter and on every target.

#[path = "net/https.rs"]
mod https;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU16, Ordering};

const PROGRAM: &str = r#"use std.http

fn show(what: Str, reply: Result[http.Reply, Str]):
    match reply:
        Err(why): print("{what}: {why}")
        Ok(r):
            let kind = http.header(&r, "x-seen")
            print("{what}: {r.status} {r.head.len} {r.body.len} {r.body}")
            match kind:
                Some(seen): print(seen)
                None: print("no header")

fn main():
    let address = program_args()[0]
    show("get", http.get("http://{address}/a?b=1"))
    show("post", http.post("http://{address}/p", "text/plain", Untrusted("héllo")))
    show("bytes", http.get("http://{address}/bytes"))
    show("large", http.get("http://{address}/large"))
    show("not http", http.get("http://{address}/other"))
    show("silent", http.get("http://{address}/silent"))
    show("short", http.get("http://{address}/short"))
"#;

/// Answer one request, by its path.
fn answer(mut stream: TcpStream) {
    let mut request = Vec::new();
    let mut byte = [0];
    while !request.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).unwrap_or(0) == 0 {
            return;
        }
        request.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&request).to_string();
    let length = head
        .lines()
        .find_map(|l| l.strip_prefix("Content-Length: "))
        .map_or(0, |n| n.parse().expect("a number"));
    let mut body = vec![0; length];
    stream.read_exact(&mut body).expect("the body");
    let first = head.lines().next().unwrap_or("").to_string();
    let mut reply = format!("HTTP/1.0 200 OK\r\nX-Seen:  {first}\r\n\r\n").into_bytes();
    match first.split(' ').nth(1).unwrap_or("") {
        "/bytes" => reply.extend(b"a\xffb\xe2\x82"),
        "/large" => reply.extend(vec![b'x'; 300_000]),
        "/other" => reply = "HTTPé is not what this is\n\n".into(),
        "/silent" => reply.clear(),
        "/short" => reply = "HTTP/1.0 200 OK\r\ncontent-length: 9\r\n\r\nshort".into(),
        _ => {
            reply.extend(body);
            reply.extend(b" from ");
            reply.extend(
                head.lines()
                    .nth(1)
                    .unwrap_or("")
                    .split(':')
                    .next()
                    .unwrap_or("")
                    .bytes(),
            );
        }
    }
    let _ = stream.write_all(&reply);
}

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").output().is_ok()
}

fn printed(command: &mut Command) -> String {
    let out = command.output().expect("runs");
    let errors = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{errors}");
    String::from_utf8(out.stdout).expect("UTF-8")
}

/// A new folder for one test, with `program` in it as `net.vr`.
fn folder(test: &str, program: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("veree-net-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let file = dir.join("net.vr");
    let program = veree_fmt::format_source(program).expect("parses");
    std::fs::write(&file, program).expect("written");
    (dir, file)
}

/// selfhost/veree.vr built once for all tests: its interpreter is one more
/// way to run a program.
fn driver() -> PathBuf {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    let build = || {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("net");
        std::fs::create_dir_all(&dir).expect("a folder");
        let main = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../selfhost/veree.vr");
        let text = std::fs::read_to_string(&main).expect("the driver's source");
        let source = veree_diagnostics::SourceFile::new("veree.vr", text).at(&main);
        let (c, exe) = (dir.join("veree.c"), dir.join("veree"));
        if let Err(o) = veree_cli::compile_c_deep(&source, &c, &exe, false, Some(1_000_000)) {
            panic!("selfhost/veree.vr does not build:\n{}", o.stderr);
        }
        exe
    };
    EXE.get_or_init(build).clone()
}

/// The C program in `dir` built to use OpenSSL, as on Linux, where a Mac
/// has it too.
fn with_openssl(dir: &Path) -> Option<(&'static str, Vec<PathBuf>)> {
    let brew = "/opt/homebrew/opt/openssl@3/lib/libssl.3.dylib";
    if !cfg!(target_os = "macos") || !Path::new(brew).exists() {
        return None;
    }
    let program = dir.join("with_openssl");
    printed(
        Command::new("cc")
            .args(["-std=c11", "-O1", "-fsanitize=address,undefined"])
            .arg(format!("-DVEREE_LIBSSL=\"{brew}\""))
            .arg(dir.join("c/net.c"))
            .arg("-o")
            .arg(&program),
    );
    Some(("c with OpenSSL", vec![program]))
}

/// How to run `file` in both interpreters and built for each target, by
/// name; the interpreter in Rust first.
fn ways(dir: &Path, file: &Path) -> Vec<(&'static str, Vec<PathBuf>)> {
    let veree = PathBuf::from(env!("CARGO_BIN_EXE_veree"));
    let native =
        cfg!(any(target_os = "macos", target_os = "linux")) && cfg!(target_arch = "aarch64");
    let mut ways = vec![("run", vec![veree.clone(), "run".into(), file.to_path_buf()])];
    if have("cc") {
        let run = vec![driver(), "run".into(), file.to_path_buf()];
        ways.push(("run in Veree", run));
    }
    for (target, output, able) in [
        ("c", "net", have("cc")),
        ("js", "net.mjs", have("node")),
        ("wasm", "net.wasm.mjs", have("node")),
        ("native", "net", native && have("cc")),
    ] {
        if !able {
            eprintln!("skipping {target}");
            continue;
        }
        // Each in a folder of its own: C and native code have one name.
        let own = dir.join(target);
        std::fs::create_dir_all(&own).expect("a folder");
        let copy = own.join("net.vr");
        std::fs::copy(file, &copy).expect("copied");
        printed(
            Command::new(&veree)
                .args(["build", "--target", target])
                .arg(&copy),
        );
        let program = own.join(output);
        ways.push(if output.ends_with("mjs") {
            (target, vec!["node".into(), program])
        } else {
            (target, vec![program])
        });
    }
    ways
}

/// A port for a server started next. Systems give outgoing connections
/// ports from 32768 up, so no other test's client takes it before.
fn free_port() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let start = std::process::id() as u16 % 10_000;
    loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let port = 20_000 + (start + n) % 12_000;
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

fn command(way: &[PathBuf]) -> Command {
    let mut c = Command::new(&way[0]);
    c.args(&way[1..]);
    c
}

/// Run `file` every way with the word `address`, requiring one output.
fn same_everywhere(ways: &[(&str, Vec<PathBuf>)], address: &str, certs: Option<&Path>) -> String {
    let mut expected: Option<String> = None;
    for (name, way) in ways {
        let mut c = command(way);
        c.arg(address);
        if let Some(certs) = certs {
            c.env("SSL_CERT_FILE", certs);
        }
        let got = printed(&mut c);
        let expected = expected.get_or_insert_with(|| got.clone());
        assert!(
            got == *expected,
            "{name} prints\n{got:.900}\nnot\n{expected:.900}"
        );
    }
    expected.expect("the interpreter ran")
}

#[test]
fn talks_to_a_server_on_every_target() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let address = listener.local_addr().expect("an address").to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || answer(stream));
        }
    });
    let (dir, file) = folder("client", PROGRAM);
    let expected = same_everywhere(&ways(&dir, &file), &address, None);
    for part in [
        "get: 200 1 10  from Host",
        "post: 200 1 16 héllo from Host",
        "GET /a?b=1 HTTP/1.0",
        "bytes: 200 1 8 a\u{fffd}b\u{fffd}",
        "large: 200 1 300000",
        "not http: `127.0.0.1:",
        "silent: `127.0.0.1:",
        "short: the answer of `127.0.0.1:",
    ] {
        assert!(expected.contains(part), "no {part:?} in {expected}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

const SECURE: &str = r#"use std.http

fn main():
    let port = program_args()[0]
    for url in [
        "https://localhost:{port}/name",
        "https://127.0.0.1:{port}/number",
        "https://localhost:{port}/large",
        "https://localhost:{port}/short",
        "https://localhost:{port}1/wrong",
        "https://localhost:{port}2/old",
        "http://localhost:{port}/plain",
    ]:
        match http.post(url, "text/plain", Untrusted("héllo")):
            Err(why): print(why)
            Ok(r): print("{r.status} {r.body.len} {r.body}")
"#;

/// Servers with a good certificate, one made out to another host, and one
/// that knows only an old TLS, on PORT, PORT1 and PORT2: it looks for a
/// number for which all three are free, and prints it.
const SECURE_SERVER: &str = r#"
const tls = require('node:tls');
const { readFileSync } = require('node:fs');
process.chdir(process.argv[1]);
const serve = (name, port, more) => new Promise((ok, no) => {
  const options = { key: readFileSync(name + '.key'), cert: readFileSync(name + '.pem'), ...more };
  const s = tls.createServer(options, (c) => {
    let got = '';
    c.on('error', () => {});
    c.on('data', (d) => {
      got += d.toString('latin1');
      if (!got.endsWith('llo')) return;
      const path = got.split(' ')[1];
      const body = path === '/large' ? 'x'.repeat(300000) : 'saw ' + path;
      const length = path === '/short' ? 999 : body.length;
      c.end('HTTP/1.0 200 OK\r\nContent-Length: ' + length + '\r\n\r\n' + body);
    });
  });
  s.on('tlsClientError', () => {});
  s.on('error', no);
  s.listen(port, '127.0.0.1', () => ok(s));
});
const old = { minVersion: 'TLSv1.1', maxVersion: 'TLSv1.1', ciphers: 'ALL:@SECLEVEL=0' };
(async () => {
  for (let port = 2000 + (process.pid % 4000); port < 6500; port++) {
    const up = [];
    try {
      up.push(await serve('good', port, {}));
      up.push(await serve('wrong', port * 10 + 1, {}));
      up.push(await serve('good', port * 10 + 2, old));
      console.log(port);
      return;
    } catch {
      up.forEach((s) => s.close());
    }
  }
})();
"#;

/// An authority of our own, `ca.pem`, and the certificates it signed.
fn certificates(dir: &Path) {
    let config = "[ca]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign\n\
        subjectKeyIdentifier=hash\n\
        [good]\nsubjectAltName=DNS:localhost,IP:127.0.0.1\nextendedKeyUsage=serverAuth\n\
        [wrong]\nsubjectAltName=DNS:other.test\nextendedKeyUsage=serverAuth\n\
        [req]\ndistinguished_name=dn\n[dn]\n";
    std::fs::write(dir.join("x.cnf"), config).expect("written");
    let openssl = |line: &str| {
        let words = line.split(' ');
        printed(Command::new("openssl").current_dir(dir).args(words));
    };
    for name in ["ca", "good", "wrong"] {
        openssl(&format!(
            "req -new -newkey rsa:2048 -nodes -keyout {name}.key -subj /CN={name} -config x.cnf -out {name}.csr"
        ));
        let signer = if name == "ca" {
            "-signkey ca.key"
        } else {
            "-CA ca.pem -CAkey ca.key -CAcreateserial"
        };
        openssl(&format!(
            "x509 -req -in {name}.csr {signer} -days 30 -extfile x.cnf -extensions {name} -out {name}.pem"
        ));
    }
}

#[test]
fn checks_certificates_on_every_target() {
    if !have("node") || Command::new("openssl").arg("version").output().is_err() {
        eprintln!("skipping: no node or openssl");
        return;
    }
    let (dir, file) = folder("tls", SECURE);
    certificates(&dir);
    let mut server = Command::new("node")
        .args(["-e", SECURE_SERVER, "--"])
        .arg(&dir)
        .stdout(Stdio::piped())
        .spawn()
        .expect("starts");
    let mut port = String::new();
    let mut out = std::io::BufReader::new(server.stdout.take().expect("piped"));
    std::io::BufRead::read_line(&mut out, &mut port).expect("a port");
    let port = port.trim();
    let mut ways = ways(&dir, &file);
    ways.extend(with_openssl(&dir));
    let trusted = same_everywhere(&ways, port, Some(&dir.join("ca.pem")));
    let refused = same_everywhere(&ways, port, None);
    let _ = server.kill();
    let _ = server.wait();
    let trusted: Vec<&str> = trusted.lines().collect();
    let large = format!("200 300000 {}", "x".repeat(300_000));
    let expected = [
        "200 9 saw /name".to_string(),
        "200 11 saw /number".into(),
        large,
        format!("the answer of `localhost:{port}` was cut short"),
        format!("cannot reach `localhost:{port}1`: certificate not trusted"),
        format!("cannot reach `localhost:{port}2`: failed"),
    ];
    assert_eq!(&trusted[..6], expected);
    // Nobody but us knows the authority.
    for line in refused.lines().take(5) {
        assert!(line.ends_with("certificate not trusted"), "{line}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Send `request` to `address`; what comes back.
fn ask(address: &str, request: &[u8]) -> String {
    let mut stream = TcpStream::connect(address).expect("connects");
    stream.write_all(request).expect("sent");
    told(stream)
}

fn told(mut stream: TcpStream) -> String {
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).expect("an answer");
    String::from_utf8(reply).expect("UTF-8")
}

/// What the clients of `examples/notes_server.vr` see.
fn conversation(address: &str) -> String {
    let mut seen = String::new();
    let mut note = |what: &str, reply: String| {
        seen += &format!("{what}: {reply}\n");
    };
    // It sends half its request, and the rest once others are answered.
    let mut slow = TcpStream::connect(address).expect("connects");
    slow.write_all(b"GET /slow HTTP/1.1\r\nHo").expect("sent");
    let post = |path: &str, body: &[u8]| {
        let head = format!(
            "POST {path} HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        ask(address, &[head.as_bytes(), body].concat())
    };
    note(
        "no length",
        ask(address, b"POST / HTTP/1.1\r\nContent-Length: x\r\n\r\n"),
    );
    note(
        "chunks",
        ask(
            address,
            b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
        ),
    );
    note("long head", ask(address, &[b'a'; 70_000]));
    note("note", post("/notes", b"<script>alert(1)</script>"));
    note("bytes", post("/notes", b"\xc3\xa9\xff"));
    note("large", post("/notes", &[b'&'; 200_000]));
    note("page", ask(address, b"GET / HTTP/1.1\r\n\r\n"));
    note("head", ask(address, b"HEAD / HTTP/1.1\r\n\r\n"));
    note("empty", ask(address, b"\r\n"));
    slow.write_all(b"st: a\r\n\r\n").expect("sent");
    note("slow", told(slow));
    note("stop", post("/stop", b""));
    seen
}

#[test]
fn serves_clients_on_every_target() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/notes_server.vr");
    let program = std::fs::read_to_string(example).expect("the example");
    let (dir, file) = folder("server", &program);
    let mut expected: Option<(String, String)> = None;
    for (name, way) in ways(&dir, &file) {
        let address = format!("127.0.0.1:{}", free_port());
        let mut server = command(&way)
            .arg(&address)
            .stdout(Stdio::piped())
            .spawn()
            .expect("starts");
        let mut out = std::io::BufReader::new(server.stdout.take().expect("piped"));
        let mut line = String::new();
        // Written out before it waits for the first request.
        std::io::BufRead::read_line(&mut out, &mut line).expect("a line");
        assert_eq!(line, format!("listening on {address}\n"), "{name}");
        let seen = conversation(&address);
        let mut log = String::new();
        out.read_to_string(&mut log).expect("UTF-8");
        assert!(server.wait().expect("ends").success(), "{name}");
        let (first, first_log) = expected.get_or_insert_with(|| (seen.clone(), log.clone()));
        assert!(
            seen == *first,
            "{name} gives\n{seen:.3000}\nnot\n{first:.3000}"
        );
        assert_eq!(log, *first_log, "{name}");
    }
    let (seen, log) = expected.expect("the interpreter ran");
    let refused = "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n\n";
    for part in [
        format!("no length: {refused}"),
        format!("chunks: {refused}"),
        format!("long head: {refused}"),
        "note: HTTP/1.1 201 \r\nContent-Type: application/json; charset=utf-8\r\n".into(),
        "\r\n\r\n{\"notes\": 3}".into(),
        "<li>&lt;script&gt;alert(1)&lt;/script&gt;</li><li>é\u{fffd}</li><li>&amp;&amp;".into(),
        "slow: HTTP/1.1 404 ".into(),
        "nothing at /slow\n".into(),
        "goodbye".into(),
    ] {
        assert!(seen.contains(&part), "no {part:?} in {seen:.3000}");
    }
    assert!(log.starts_with("POST /notes\nPOST /notes\n"), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}
