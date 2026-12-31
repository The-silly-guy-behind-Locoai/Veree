//! Files, programs and the command line: what a toolchain written in
//! Veree needs from outside (P7.8). Every backend gives the same values
//! and the same messages, so a run prints the same everywhere.
//!
//! - `program_args()`: the words after the program's name on its command
//!   line, as `[Str]` (effect `io`). They come from whoever starts the
//!   program, so they are trusted, unlike its input.
//! - `read_file(path)`: the file's text as `Untrusted[Str]`, or a message
//!   (effect `fs`).
//! - `write_file(path, text)`: replaces the file's text (effect `fs`).
//! - `run_program(name, args, input)`: runs a program found on `PATH`
//!   with the arguments, gives it `input` and waits for it; `Ok` holds
//!   an [`EXIT_TYPE`] value with its exit code and what it wrote, `Err` a
//!   message when it could not start (effect `proc`). A program ended by
//!   signal `n` has exit code `128 + n`, as shells report it.
//! - `exchange(address, data)`: connects to `address` (`host:port`) over
//!   TCP, sends `data` and gives everything the other side sends until it
//!   closes, as `Untrusted[Str]`, or a message (effect `net`). It gives up
//!   after [`NET_SECONDS`] without progress. The address is trusted text:
//!   data from outside cannot choose where a program connects.
//! - `exchange_tls(address, data)`: the same over TLS (1.2 or later). The
//!   other side must show a certificate that is valid, made out to the
//!   host of the address, and signed by an authority the system trusts
//!   (or one in the file the variable [`CERTS_VAR`] names); if not,
//!   nothing is sent and the reason is `certificate not trusted`.
//! - `open_port(address)`: listens on `address` and gives the number of
//!   the port opened, 1 for the first. `next_request(port)` waits until a
//!   client has sent a whole HTTP request (its head, and as many bytes
//!   more as its `Content-Length` says) and gives the number of its
//!   connection; `read_request(conn)` is the request's text, as
//!   `Untrusted[Str]`; `send_reply(conn, text)` answers and closes the
//!   connection. A client that sends something else gets [`REFUSAL`], one
//!   that takes longer than [`NET_SECONDS`] is dropped, and neither holds
//!   up the others: all connections are read at once. Effect `net`.
//! - `open_port_tls(address, certificate, key)`: the same, over TLS (1.2
//!   or later). Both are PEM text: the server's certificate, then those of
//!   the authorities between it and one the clients trust; and its key,
//!   without a password. A client that cannot agree on keys is dropped.
//! - `eprint(x)`: prints a value and a line break on the error output, as
//!   `print` does on the output (effect `io`).
//! - `exit(code)`: ends the program with exit code `code`, which must be
//!   between 0 and 255 (effect `io`). Output printed before is kept.
//!
//! A failure is reported as `cannot VERB `WHAT`: REASON`, where the
//! reason is one of [`Reason`]'s texts, never the system's own words,
//! which differ between C, Node.js and Rust.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SysOp {
    Args,
    ReadFile,
    WriteFile,
    RunProgram,
    Exchange,
    ExchangeTls,
    OpenPort,
    OpenPortTls,
    NextRequest,
    ReadRequest,
    SendReply,
    Eprint,
    Exit,
}

impl SysOp {
    /// The function's name.
    pub fn as_str(self) -> &'static str {
        match self {
            SysOp::Args => "program_args",
            SysOp::ReadFile => "read_file",
            SysOp::WriteFile => "write_file",
            SysOp::RunProgram => "run_program",
            SysOp::Exchange => "exchange",
            SysOp::ExchangeTls => "exchange_tls",
            SysOp::OpenPort => "open_port",
            SysOp::OpenPortTls => "open_port_tls",
            SysOp::NextRequest => "next_request",
            SysOp::ReadRequest => "read_request",
            SysOp::SendReply => "send_reply",
            SysOp::Eprint => "eprint",
            SysOp::Exit => "exit",
        }
    }

    /// The effect a call has.
    pub fn effect(self) -> &'static str {
        match self {
            SysOp::Args | SysOp::Eprint | SysOp::Exit => "io",
            SysOp::ReadFile | SysOp::WriteFile => "fs",
            SysOp::RunProgram => "proc",
            SysOp::Exchange
            | SysOp::ExchangeTls
            | SysOp::OpenPort
            | SysOp::OpenPortTls
            | SysOp::NextRequest
            | SysOp::ReadRequest
            | SysOp::SendReply => "net",
        }
    }

    /// The operation a built-in function name stands for.
    pub fn from_name(name: &str) -> Option<SysOp> {
        [
            SysOp::Args,
            SysOp::ReadFile,
            SysOp::WriteFile,
            SysOp::RunProgram,
            SysOp::Exchange,
            SysOp::ExchangeTls,
            SysOp::OpenPort,
            SysOp::OpenPortTls,
            SysOp::NextRequest,
            SysOp::ReadRequest,
            SysOp::SendReply,
            SysOp::Eprint,
            SysOp::Exit,
        ]
        .into_iter()
        .find(|op| op.as_str() == name)
    }
}

/// The built-in struct `run_program` gives: `code: i64`, then
/// `out: Untrusted[Str]` and `err: Untrusted[Str]`, what the program
/// wrote to its output and its error output.
pub const EXIT_TYPE: &str = "Exit";
pub const EXIT_FIELDS: [&str; 3] = ["code", "out", "err"];

/// How long the network waits for the other side, in seconds.
pub const NET_SECONDS: u64 = 30;

/// The variable that names a file of certificates (PEM) to trust instead
/// of the system's, as OpenSSL and curl read it.
pub const CERTS_VAR: &str = "SSL_CERT_FILE";

/// The longest head and body of a request a server takes, in bytes.
pub const HEAD_MAX: usize = 65536;
pub const BODY_MAX: usize = 16_777_216;

/// What a client is told whose request is not taken.
pub const REFUSAL: &str =
    "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

/// What [`request_len`] finds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestLen {
    /// The head is not whole yet.
    Unknown,
    Bytes(usize),
    Refused,
}

/// The length of the HTTP request that starts `bytes`: unknown until
/// its head is whole, and refused for a head over [`HEAD_MAX`], a
/// length that is no number up to [`BODY_MAX`] or is given twice, a body
/// in chunks. The C and JavaScript hosts follow the same rules.
pub fn request_len(bytes: &[u8]) -> RequestLen {
    let head = &bytes[..bytes.len().min(HEAD_MAX)];
    let mut length = None;
    let mut line = 0;
    for i in 1..head.len() {
        if &head[i - 1..=i] != b"\r\n" {
            continue;
        }
        let text = &head[line..(i - 1).max(line)];
        if text.is_empty() {
            return RequestLen::Bytes(i + 1 + length.unwrap_or(0));
        }
        if line > 0 {
            let (name, value) = match text.iter().position(|b| *b == b':') {
                Some(c) => (&text[..c], &text[c + 1..]),
                None => (text, &[][..]),
            };
            if name.eq_ignore_ascii_case(b"transfer-encoding") {
                return RequestLen::Refused;
            }
            if name.eq_ignore_ascii_case(b"content-length") {
                let value = String::from_utf8_lossy(value);
                let value = value.trim_matches([' ', '\t']);
                let digits =
                    (1..=8).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit());
                let n = value.parse().ok().filter(|n| digits && *n <= BODY_MAX);
                if length.is_some() || n.is_none() {
                    return RequestLen::Refused;
                }
                length = n;
            }
        }
        line = i + 1;
    }
    if bytes.len() >= HEAD_MAX {
        RequestLen::Refused
    } else {
        RequestLen::Unknown
    }
}

/// The host and port of an address `host:port`: the host letters, digits,
/// `-`, `.` and `_`, the port 1 to 65535.
pub fn split_address(address: &str) -> Option<(&str, u16)> {
    let (host, port) = address.rsplit_once(':')?;
    let named = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_');
    let digits = (1..=5).contains(&port.len()) && port.bytes().all(|b| b.is_ascii_digit());
    let port = port.parse().ok().filter(|p| digits && *p > 0)?;
    (!host.is_empty() && host.bytes().all(named)).then_some((host, port))
}

/// Why a file could not be read or written, a program run or an address
/// reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    NotFound,
    Denied,
    Refused,
    TimedOut,
    BadAddress,
    BadCertificate,
    NoTls,
    InUse,
    NotOpen,
    BadPair,
    /// Programs and the network in a `veree test` run, which has neither.
    InTest,
    Other,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::NotFound => "not found",
            Reason::Denied => "permission denied",
            Reason::Refused => "connection refused",
            Reason::TimedOut => "timed out",
            Reason::BadAddress => "not an address like `host:80`",
            Reason::BadCertificate => "certificate not trusted",
            Reason::NoTls => "no TLS library",
            Reason::InUse => "already in use",
            Reason::NotOpen => "not open",
            Reason::BadPair => "not a certificate and its key",
            Reason::InTest => "tests have no programs or network",
            Reason::Other => "failed",
        }
    }

    /// The reason whose text is `text`; `Other` for any other text.
    pub fn from_text(text: &str) -> Reason {
        [
            Reason::NotFound,
            Reason::Denied,
            Reason::Refused,
            Reason::TimedOut,
            Reason::BadAddress,
            Reason::BadCertificate,
            Reason::NoTls,
            Reason::InUse,
            Reason::NotOpen,
            Reason::BadPair,
        ]
        .into_iter()
        .find(|r| r.as_str() == text)
        .unwrap_or(Reason::Other)
    }
}

/// The trap of `exit(code)` with a code outside 0..=255.
pub fn exit_out_of_range(code: i64) -> String {
    format!("exit code {code} is not between 0 and 255")
}

/// The message of a failure: `verb` is `read`, `write`, `run`, `reach`,
/// `listen on`, `take a request from` or `reply to`.
pub fn failure(verb: &str, what: &str, reason: Reason) -> String {
    format!("cannot {verb} `{what}`: {}", reason.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for name in [
            "program_args",
            "read_file",
            "write_file",
            "run_program",
            "exchange",
            "exchange_tls",
            "open_port",
            "open_port_tls",
            "next_request",
            "read_request",
            "send_reply",
            "eprint",
            "exit",
        ] {
            assert_eq!(SysOp::from_name(name).map(SysOp::as_str), Some(name));
        }
        assert_eq!(
            failure("read", "a.txt", Reason::NotFound),
            "cannot read `a.txt`: not found"
        );
    }

    #[test]
    fn reasons_round_trip() {
        for r in [Reason::BadPair, Reason::InUse, Reason::Other] {
            assert_eq!(Reason::from_text(r.as_str()), r);
        }
        assert_eq!(Reason::from_text("on fire"), Reason::Other);
    }

    #[test]
    fn requests_are_measured() {
        let len = |s: &str| request_len(s.as_bytes());
        assert_eq!(len("GET / HTTP/1.1\r\nHost: a\r\n"), RequestLen::Unknown);
        assert_eq!(
            len("GET / HTTP/1.1\r\nHost: a\r\n\r\nmore"),
            RequestLen::Bytes(27)
        );
        assert_eq!(
            len("P\r\nContent-length: \t12 \r\n\r\nab"),
            RequestLen::Bytes(39)
        );
        assert_eq!(len("\r\n"), RequestLen::Bytes(2));
        for bad in [
            "",
            "x",
            "-1",
            "+1",
            "1 2",
            "123456789",
            "16777217",
            "1\r\nContent-Length: 1",
        ] {
            assert_eq!(
                len(&format!("P\r\nContent-Length: {bad}\r\n\r\n")),
                RequestLen::Refused,
                "{bad}"
            );
        }
        assert_eq!(
            len("P\r\nTransfer-Encoding: chunked\r\n\r\n"),
            RequestLen::Refused
        );
        assert_eq!(len(&"a".repeat(HEAD_MAX)), RequestLen::Refused);
    }

    #[test]
    fn addresses_are_split() {
        assert_eq!(split_address("a.b:80"), Some(("a.b", 80)));
        for bad in [
            "a", ":80", "a:", "a:0", "a:65536", "a:+80", "a b:80", "a\0:80", "[::1]:80",
        ] {
            assert_eq!(split_address(bad), None, "{bad:?}");
        }
    }
}
