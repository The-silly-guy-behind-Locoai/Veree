//! Servers over HTTPS, and clients that try to hold a server up.

use crate::{certificates, command, folder, free_port, have, printed, ways, with_openssl};
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// A server over HTTPS that also tells what it cannot listen with.
const SECURE_NOTES: &str = r#"use std.http

fn main():
    let args = program_args()
    let address = args[0]
    let cert = file("{args[1]}/good.pem")
    let key = file("{args[1]}/good.key")
    show(http.Server.listen_tls("nowhere", cert, key))
    show(http.Server.listen_tls(address, cert, file("{args[1]}/wrong.key")))
    show(http.Server.listen_tls(address, file("{args[1]}/ec.pem"), key))
    show(http.Server.listen_tls(address, key, cert))
    show(http.Server.listen_tls(address, Untrusted(""), Untrusted("")))
    serve(args[2], file("{args[1]}/ec.pem"), file("{args[1]}/ec.key"))
    serve(address, cert, key)

fn show(r: Result[http.Server, Str]):
    match r:
        Err(why): print(why)
        Ok: print("listening")

fn serve(address: Str, cert: Untrusted[Str], key: Untrusted[Str]):
    match http.Server.listen_tls(address, cert, key):
        Err(why): print(why)
        Ok(server):
            print("ready")
            var going = true
            for going:
                match server.next():
                    Err(why): print(why)
                    Ok(r):
                        print("{r.verb} {r.path} {r.body.len}")
                        if r.path == "/stop": going = false
                        var said = "you said {r.body}"
                        if r.path == "/large": said = large()
                        match http.Request.text(r, 200, said):
                            Err(why): print(why)
                            Ok: print("answered")

fn large() -> Untrusted[Str]:
    var text = "0123456789abcdef"
    for i in 0..16: text = "{text}{text}"
    Untrusted(text)

fn file(path: Str) -> Untrusted[Str]:
    match read_file(path):
        Ok(text): text
        Err(why): Untrusted(why)
"#;

/// Clients of [`SECURE_NOTES`] at PORT (arguments: folder, PORT). Some
/// say nothing, too little, no TLS or go away: none may hold up another.
const CLIENTS: &str = r#"
const tls = require('node:tls');
const net = require('node:net');
const { readFileSync } = require('node:fs');
const [, dir, port] = process.argv;
const ca = readFileSync(dir + '/ca.pem');
const secure = (ready) => tls.connect({ host: 'localhost', port, ca, servername: 'localhost' }, ready);
const ended = (s, how) => new Promise((done) => {
  const got = [];
  s.on('data', (d) => got.push(d));
  s.on('error', () => {});
  s.on('close', () => {
    const text = Buffer.concat(got).toString();
    const [head, body = ''] = text.split('\r\n\r\n');
    const short = body.length > 60 ? body.length + ' ' + body.slice(-16) : body;
    console.log(how + ': ' + head.split('\r\n')[0] + ' [' + short + ']');
    done();
  });
});
const ask = (how, path, body = '') => {
  const s = secure(() => s.write('POST ' + path + ' HTTP/1.1\r\nContent-Length: ' + Buffer.byteLength(body) + '\r\n\r\n' + body));
  return ended(s, how);
};
(async () => {
  // Connected and silent, in the middle of a request, and with half a hello.
  const silent = net.connect(port, 'localhost');
  const middle = secure(() => middle.write('GET /never HTTP/1.1\r\nHost'));
  const half = net.connect(port, 'localhost', () => half.write(Buffer.from([22, 3, 1, 2, 0, 1])));
  for (const s of [silent, middle, half]) s.on('error', () => {});
  await ask('first', '/first', 'h\u00e9llo');
  const plain = net.connect(port, 'localhost', () => plain.write('GET /plain HTTP/1.1\r\n\r\n'));
  await new Promise((done) => plain.on('error', () => {}).on('close', done));
  await ask('large', '/large');
  await ask('body', '/body', 'x'.repeat(200000));
  const refused = secure(() => refused.write('POST /a HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n'));
  await ended(refused, 'chunks');
  // In pieces, with a pause.
  const slow = secure(() => {
    slow.write('POST /slow HTTP/1.1\r\nContent-Le');
    setTimeout(() => slow.write('ngth: 3\r\n\r\na'), 100);
    setTimeout(() => slow.write('bc'), 200);
  });
  await ended(slow, 'slow');
  const old = tls.connect({ host: 'localhost', port, ca, maxVersion: 'TLSv1.1', minVersion: 'TLSv1.1', ciphers: 'ALL:@SECLEVEL=0' });
  await ended(old, 'old');
  await ask('last', '/stop', 'bye');
  for (const s of [silent, middle, half]) s.destroy();
})();
"#;

/// A server with a large answer, over TLS or not (arguments: address, `tls`
/// or `plain`, folder).
const LARGE: &str = r#"use std.http

fn main():
    let args = program_args()
    if args[1] == "tls":
        let cert = file("{args[2]}/good.pem")
        serve(http.Server.listen_tls(args[0], cert, file("{args[2]}/good.key")))
    else:
        serve(http.Server.listen(args[0]))

fn serve(opened: Result[http.Server, Str]):
    match opened:
        Err(why): print(why)
        Ok(server):
            print("ready")
            var going = true
            for going:
                match server.next():
                    Err(why): print(why)
                    Ok(r):
                        if r.path == "/stop": going = false
                        var said = Untrusted("bye")
                        if r.path == "/large": said = large()
                        match http.Request.text(r, 200, said):
                            Err: print("not taken")
                            Ok: print("answered")

fn large() -> Untrusted[Str]:
    var text = "0123456789abcdef"
    for i in 0..20: text = "{text}{text}"
    Untrusted(text)

fn file(path: Str) -> Untrusted[Str]:
    match read_file(path):
        Ok(text): text
        Err(why): Untrusted(why)
"#;

/// A client that asks for the large answer, never reads it and goes on
/// sending, then another one; prints when that one has its answer
/// (arguments: folder, PORT, `tls` or `plain`).
const GREEDY: &str = r#"
const { readFileSync } = require('node:fs');
const [, dir, port, how] = process.argv;
const connect = (ready) => how === 'tls'
  ? require('node:tls').connect({ host: 'localhost', port, ca: readFileSync(dir + '/ca.pem'), servername: 'localhost' }, ready)
  : require('node:net').connect(port, '127.0.0.1', ready);
const greedy = connect(() => {
  greedy.pause();
  greedy.write('GET /large HTTP/1.1\r\n\r\n');
  const more = setInterval(() => greedy.write('x'), 1000);
  greedy.on('close', () => clearInterval(more));
  setTimeout(() => {
    const start = Date.now();
    const other = connect(() => other.write('GET /stop HTTP/1.1\r\n\r\n'));
    other.on('data', (d) => {
      const time = Date.now() - start;
      console.log(d.toString().split('\r\n')[0] + (time < 50000 ? '' : ' after ' + time + ' ms'));
      process.exit();
    });
  }, 2000);
});
greedy.on('error', () => {});
setTimeout(() => { console.log('not answered'); process.exit(); }, 100000);
"#;

#[test]
fn serves_clients_over_tls_on_every_target() {
    if !have("node") || Command::new("openssl").arg("version").output().is_err() {
        eprintln!("skipping: no node or openssl");
        return;
    }
    let (dir, file) = folder("serve-tls", SECURE_NOTES);
    certificates(&dir);
    // A key as certbot writes it: of an elliptic curve, in PKCS#8.
    for line in [
        "genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -out ec.key",
        "req -new -key ec.key -subj /CN=ec -config x.cnf -out ec.csr",
        "x509 -req -in ec.csr -CA ca.pem -CAkey ca.key -CAcreateserial -days 30 -extfile x.cnf -extensions good -out ec.pem",
    ] {
        printed(
            Command::new("openssl")
                .current_dir(&dir)
                .args(line.split(' ')),
        );
    }
    let mut ways = ways(&dir, &file);
    ways.extend(with_openssl(&dir));
    let mut expected: Option<(String, String)> = None;
    for (name, way) in ways {
        let ports = [free_port(), free_port()];
        let mut server = command(&way)
            .arg(format!("127.0.0.1:{}", ports[0]))
            .arg(&dir)
            .arg(format!("127.0.0.1:{}", ports[1]))
            .stdout(Stdio::piped())
            .spawn()
            .expect("starts");
        let mut out = BufReader::new(server.stdout.take().expect("piped"));
        let (mut log, mut seen) = (String::new(), String::new());
        // The program waits on one port, then on the other.
        for port in [ports[1], ports[0]] {
            let mut line = String::new();
            while line != "ready\n" {
                line.clear();
                let n = out.read_line(&mut line).expect("a line");
                assert!(n > 0, "{name} ended:\n{log}");
                log += &line;
            }
            seen += &printed(
                Command::new("node")
                    .args(["-e", CLIENTS])
                    .arg(&dir)
                    .arg(port.to_string()),
            );
        }
        out.read_to_string(&mut log).expect("UTF-8");
        assert!(server.wait().expect("ends").success(), "{name}");
        let log = log.replace(&ports[0].to_string(), "PORT");
        let first = expected.get_or_insert_with(|| (seen.clone(), log.clone()));
        assert_eq!((&seen, &log), (&first.0, &first.1), "{name}");
    }
    let (seen, log) = expected.expect("the interpreter ran");
    for part in [
        "first: HTTP/1.1 200  [you said héllo]\n",
        "large: HTTP/1.1 200  [1048576 0123456789abcdef]\n",
        "chunks: HTTP/1.1 400 Bad Request []\n",
        "slow: HTTP/1.1 200  [you said abc]\n",
        "old:  []\n",
        "last: HTTP/1.1 200  [you said bye]\n",
    ] {
        assert_eq!(seen.matches(part).count(), 2, "{part:?} in {seen}");
    }
    let refused = "cannot listen on `127.0.0.1:PORT`: not a certificate and its key\n";
    let start = format!(
        "cannot listen on `nowhere`: not an address like `host:80`\n{}ready\nPOST /first 6\nanswered\n",
        refused.repeat(4)
    );
    assert!(log.starts_with(&start), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_client_that_takes_nothing_holds_up_no_target() {
    if !have("node") || Command::new("openssl").arg("version").output().is_err() {
        eprintln!("skipping: no node or openssl");
        return;
    }
    let (dir, file) = folder("greedy", LARGE);
    certificates(&dir);
    let mut ways = ways(&dir, &file);
    ways.extend(with_openssl(&dir));
    let run = |name: &str, way: &[PathBuf], how: &str| {
        let start = |port: u16| {
            let mut server = command(way)
                .args([&format!("127.0.0.1:{port}"), how])
                .arg(&dir)
                .stdout(Stdio::piped())
                .spawn()
                .expect("starts");
            let mut out = BufReader::new(server.stdout.take().expect("piped"));
            let mut log = String::new();
            out.read_line(&mut log).expect("a line");
            (port, server, out, log)
        };
        let (mut port, mut server, mut out, mut log) = start(free_port());
        // Another program may have taken the port since it was free.
        for _ in 0..3 {
            if log.contains("already in use") {
                let _ = server.wait();
                (port, server, out, log) = start(free_port());
            }
        }
        assert_eq!(log, "ready\n", "{name}, {how}");
        let seen = printed(
            Command::new("node")
                .args(["-e", GREEDY])
                .arg(&dir)
                .args([&port.to_string(), how]),
        );
        let _ = server.kill();
        out.read_to_string(&mut log).expect("UTF-8");
        let _ = server.wait();
        assert_eq!(seen, "HTTP/1.1 200 \n", "{name}, {how}");
        assert!(
            log.starts_with("ready\nnot taken\n"),
            "{name}, {how}: {log}"
        );
    };
    // Nearly all of the time is spent waiting.
    std::thread::scope(|s| {
        for (name, way) in &ways {
            for how in ["plain", "tls"] {
                s.spawn(move || run(name, way, how));
            }
        }
    });
    let _ = std::fs::remove_dir_all(&dir);
}
