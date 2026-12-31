//! The app `veree new --web` writes, served to a real client on this
//! computer, on each way to run a program: the whole flow through the form
//! and the database, and hostile requests that must not stop the server.
//! Needs `sqlite3`; a way whose tool is missing is left out.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const VEREE: &str = env!("CARGO_BIN_EXE_veree");

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").output().is_ok()
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .expect("a free port")
        .port()
}

/// The server process, stopped when the test ends.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn ways(dir: &Path) -> Vec<(&'static str, Vec<String>)> {
    let mut ways = vec![(
        "interpreter",
        vec![VEREE.to_string(), "run".into(), "main.vr".into()],
    )];
    let mut targets = vec!["c"];
    if have("node") {
        targets.extend(["js", "wasm"]);
    }
    if cfg!(any(target_arch = "aarch64", target_arch = "x86_64")) {
        targets.push("native");
    }
    for target in targets {
        let built = Command::new(VEREE)
            .args(["build", "--target", target, "main.vr"])
            .current_dir(dir)
            .output()
            .expect("veree runs");
        assert!(
            built.status.success(),
            "{target}: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        let keep = dir.join(format!("app_{target}"));
        let program: Vec<String> = match target {
            "js" => vec!["node".into(), "main.mjs".into()],
            "wasm" => vec!["node".into(), "main.wasm.mjs".into()],
            _ => {
                std::fs::rename(dir.join("main"), &keep).expect("the built program");
                vec![keep.display().to_string()]
            }
        };
        ways.push((target, program));
    }
    ways
}

fn start(dir: &Path, way: &[String], port: u16) -> Server {
    let child = Command::new(&way[0])
        .args(&way[1..])
        .arg(format!("127.0.0.1:{port}"))
        .current_dir(dir)
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("the server starts");
    let server = Server(child);
    let began = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(began.elapsed() < Duration::from_secs(90), "no server");
        std::thread::sleep(Duration::from_millis(50));
    }
    server
}

/// What the server answers to `request`; empty if it closes without one.
fn send(port: u16, request: &[u8]) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the server listens");
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .expect("a timeout");
    let _ = stream.write_all(request);
    let _ = stream.shutdown(Shutdown::Write);
    let mut reply = Vec::new();
    let _ = stream.read_to_end(&mut reply);
    String::from_utf8_lossy(&reply).into_owned()
}

fn status(reply: &str) -> u16 {
    reply
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

fn get(port: u16, path: &str, cookie: &str) -> String {
    send(
        port,
        format!("GET {path} HTTP/1.1\r\nHost: x\r\nCookie: {cookie}\r\n\r\n").as_bytes(),
    )
}

fn post(port: u16, path: &str, cookie: &str, body: &str) -> String {
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: x\r\nCookie: {cookie}\r\nContent-Type: \
         application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    send(port, request.as_bytes())
}

fn between<'a>(text: &'a str, from: &str, to: &str) -> &'a str {
    let start = text.find(from).map_or(text.len(), |i| i + from.len());
    let rest = &text[start..];
    &rest[..rest.find(to).unwrap_or(rest.len())]
}

/// Add a note through the form and remove it, as a browser would.
fn flow(port: u16, name: &str) {
    let first = get(port, "/", "");
    assert_eq!(status(&first), 200, "{name}: {first}");
    for header in [
        "Content-Security-Policy: default-src 'self'",
        "X-Content-Type-Options: nosniff",
        "X-Frame-Options: DENY",
        "Referrer-Policy: same-origin",
        "Cache-Control: no-store",
    ] {
        assert!(first.contains(header), "{name}: no {header}: {first}");
    }
    let line = between(&first, "Set-Cookie: ", "\r\n");
    for part in ["HttpOnly", "SameSite=Lax", "Secure"] {
        assert!(line.contains(part), "{name}: {line}");
    }
    let cookie = between(&first, "Set-Cookie: ", ";");
    let token = between(&first, "name=\"_csrf\" value=\"", "\"");
    let body = format!("_csrf={token}&title=%3Cscript%3Ealert(1)%3C%2Fscript%3E+%26+%C3%A9");
    let added = post(port, "/notes", cookie, &body);
    assert_eq!(status(&added), 303, "{name}: {added}");
    let list = get(port, "/", cookie);
    assert!(
        list.contains("&lt;script&gt;alert(1)&lt;/script&gt; &amp; é"),
        "{name}: {list}"
    );
    assert!(!list.contains("<script>"), "{name}: {list}");
    let forged = post(port, "/notes", cookie, "title=x");
    assert_eq!(status(&forged), 403, "{name}");
    let head = send(port, b"HEAD / HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(status(&head), 200, "{name}: {head}");
    assert!(head.contains("Content-Security-Policy"), "{name}: {head}");
    assert!(
        head.ends_with("\r\n\r\n"),
        "{name}: a body after HEAD: {head}"
    );
    let length: u64 = between(&head, "Content-Length: ", "\r\n")
        .parse()
        .expect("a length");
    assert!(length > 100, "{name}: {head}");
    let stolen = post(port, "/notes", "", &body);
    assert_eq!(status(&stolen), 403, "{name}");
    let empty = post(port, "/notes", cookie, &format!("_csrf={token}&title="));
    assert_eq!(status(&empty), 422, "{name}");
    let id = between(&list, "action=\"/notes/", "/delete");
    let removed = post(
        port,
        &format!("/notes/{id}/delete"),
        cookie,
        &format!("_csrf={token}"),
    );
    assert_eq!(status(&removed), 303, "{name}: {removed}");
    assert!(get(port, "/", cookie).contains("No notes yet."), "{name}");
}

/// Requests made of pieces of requests and random bytes. Each gets no
/// answer or a refusal, and the server goes on.
fn hostile(port: u16, name: &str, rounds: u64) {
    let pieces: [&[u8]; 22] = [
        b"GET ",
        b"POST ",
        b"/",
        b"notes",
        b"?",
        b"&",
        b"=",
        b"%",
        b"%0",
        b"%00",
        b"%ff",
        b" HTTP/1.1",
        b"\r\n",
        b"\n",
        b"Cookie: session=",
        b".",
        b";",
        b"\0",
        b"\xff\xfe",
        b"Content-Length: ",
        b"-1",
        b"99999999999",
    ];
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for round in 0..rounds {
        let mut request = Vec::new();
        if round % 3 == 0 {
            request.extend_from_slice(b"POST /notes HTTP/1.1\r\n");
        }
        for _ in 0..next(30) {
            if next(4) == 0 {
                request.push(next(256) as u8);
            } else {
                request.extend_from_slice(pieces[next(pieces.len())]);
            }
        }
        if round % 2 == 0 {
            request.extend_from_slice(b"\r\n\r\n");
        }
        let reply = send(port, &request);
        let code = status(&reply);
        assert!(
            reply.is_empty() || (200..500).contains(&code),
            "{name}: {reply:?} for {:?}",
            String::from_utf8_lossy(&request)
        );
    }
    let big = post(port, "/notes", "", &"a=1&".repeat(400_000));
    assert!(matches!(status(&big), 0 | 413), "{name}: {big:.100}");
    let many = post(port, "/notes", "", &"a=1&".repeat(1001));
    assert_eq!(status(&many), 413, "{name}");
    let long = get(port, &format!("/{}", "a".repeat(9000)), "");
    assert_eq!(status(&long), 414, "{name}");
    assert_eq!(
        status(&get(port, "/", "")),
        200,
        "{name}: the server stopped"
    );
}

#[test]
fn the_new_web_app_serves_on_every_target() {
    if !have("sqlite3") {
        return;
    }
    let root = std::env::temp_dir().join(format!("veree-web-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("a temporary folder");
    let dir: PathBuf = root.join("site");
    let made = veree_cli::new_web_package(&dir);
    assert_eq!(made.code, 0, "{}", made.stderr);
    for (name, way) in ways(&dir) {
        let port = free_port();
        let _server = start(&dir, &way, port);
        flow(port, name);
        hostile(port, name, if name == "interpreter" { 40 } else { 200 });
    }
    let key = std::fs::metadata(dir.join("session.key")).expect("a key was made");
    assert_eq!(key.len(), 65);
    let _ = std::fs::remove_dir_all(&root);
}

/// The key file is made closed to other users, kept from then on, and a
/// file that cannot be read is an error, not a reason for a new key.
#[test]
#[cfg(unix)]
fn the_key_file_is_closed_and_kept() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("veree-key-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("a folder");
    let program = "\
use std.web_session

fn main():
    match web_session.key_file(\"session.key\"):
        Ok(key): print(key)
        Err: print(\"no key\")
";
    std::fs::write(root.join("main.vr"), program).expect("a program");
    let run = || {
        let out = Command::new(VEREE)
            .args(["run", "main.vr"])
            .current_dir(&root)
            .output()
            .expect("veree runs");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let key = root.join("session.key");
    let mode = |m: u32| std::fs::set_permissions(&key, std::fs::Permissions::from_mode(m));
    let first = run();
    assert_eq!(first.len(), 64, "{first}");
    let made = std::fs::metadata(&key).expect("a key file");
    assert_eq!(made.permissions().mode() & 0o777, 0o600);
    assert_eq!(run(), first);
    mode(0o000).expect("closed");
    // The superuser reads it anyway.
    if std::fs::read(&key).is_err() {
        assert_eq!(run(), "no key");
    }
    mode(0o600).expect("opened");
    assert_eq!(run(), first);
    std::fs::write(&key, "").expect("emptied");
    let again = run();
    assert_eq!(again.len(), 64);
    assert_ne!(again, first);
    let _ = std::fs::remove_dir_all(&root);
}

/// The example app checks without warnings and passes its tests.
#[test]
fn the_example_app_checks() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/web_notes");
    for (command, file) in [
        ("check", "main.vr"),
        ("check", "theme.vr"),
        ("test", "main.vr"),
        ("test", "theme.vr"),
    ] {
        let out = Command::new(VEREE)
            .args([command, file])
            .current_dir(&dir)
            .output()
            .expect("veree runs");
        let errors = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{command} {file}: {errors}");
        assert_eq!(errors, "", "{command} {file}");
    }
}

/// Static files cannot be taken from outside their folder, and links are
/// refused unless the program says it follows them.
#[test]
#[cfg(unix)]
fn static_files_stay_in_their_folder() {
    let root = std::env::temp_dir().join(format!("veree-static-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("static/sub")).expect("a folder");
    std::fs::create_dir_all(root.join("outside")).expect("a folder");
    std::fs::write(root.join("static/a.css"), "body{}").expect("a file");
    std::fs::write(root.join("outside/secret.txt"), "secret").expect("a file");
    std::os::unix::fs::symlink("../outside/secret.txt", root.join("static/l.txt")).expect("a link");
    std::os::unix::fs::symlink("../../outside", root.join("static/sub/dir")).expect("a link");
    let program = "\
use std.web_static

fn main():
    for name in [\"a.css\", \"l.txt\", \"sub/dir/secret.txt\", \"../outside/secret.txt\", \"%2e%2e/x\"]:
        let kept = web_static.file(\"static\", Untrusted(name)).status
        let followed = web_static.file_following_links(\"static\", Untrusted(name)).status
        print(\"{name} {kept} {followed}\")
";
    std::fs::write(root.join("main.vr"), program).expect("a program");
    let run = Command::new(VEREE)
        .args(["run", "main.vr"])
        .current_dir(&root)
        .output()
        .expect("veree runs");
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "a.css 200 200\nl.txt 404 200\nsub/dir/secret.txt 404 200\n\
         ../outside/secret.txt 404 404\n%2e%2e/x 404 404\n",
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let _ = std::fs::remove_dir_all(&root);
}
