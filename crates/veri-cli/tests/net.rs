//! `exchange` and `std.http` against a server started by the test: the
//! same program prints the same in the interpreter and on every target.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;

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

#[test]
fn talks_to_a_server_on_every_target() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let address = listener.local_addr().expect("an address").to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || answer(stream));
        }
    });
    let dir = std::env::temp_dir().join(format!("veri-net-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let file = dir.join("net.vr");
    let program = veri_fmt::format_source(PROGRAM).expect("parses");
    std::fs::write(&file, program).expect("written");
    let veri = env!("CARGO_BIN_EXE_veri");
    let expected = printed(Command::new(veri).arg("run").arg(&file).arg(&address));
    for part in [
        "get: 200 1 10  from Host",
        "post: 200 1 16 héllo from Host",
        "GET /a?b=1 HTTP/1.0",
        "bytes: 200 1 8 a\u{fffd}b\u{fffd}",
        "large: 200 1 300000",
        "not http: `127.0.0.1:",
        "silent: `127.0.0.1:",
    ] {
        assert!(expected.contains(part), "no {part:?} in {expected}");
    }
    let run = |path: &Path| {
        if path.extension().is_some() {
            let mut c = Command::new("node");
            c.arg(path);
            c
        } else {
            Command::new(path)
        }
    };
    let native =
        cfg!(any(target_os = "macos", target_os = "linux")) && cfg!(target_arch = "aarch64");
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
        printed(
            Command::new(veri)
                .args(["build", "--target", target])
                .arg(&file),
        );
        let got = printed(run(&dir.join(output)).arg(&address));
        assert!(
            got == expected,
            "{target} prints\n{got:.600}\nnot\n{expected:.600}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
