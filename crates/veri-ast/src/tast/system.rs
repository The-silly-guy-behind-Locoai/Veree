//! Files, programs and the command line: what a toolchain written in
//! Veri needs from outside (P7.8). Every backend gives the same values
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
            SysOp::Exchange => "net",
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

/// How long `exchange` waits for the other side, in seconds.
pub const NET_SECONDS: u64 = 30;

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
            Reason::Other => "failed",
        }
    }
}

/// The trap of `exit(code)` with a code outside 0..=255.
pub fn exit_out_of_range(code: i64) -> String {
    format!("exit code {code} is not between 0 and 255")
}

/// The message of a failure: `verb` is `read`, `write`, `run` or `reach`.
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
    fn addresses_are_split() {
        assert_eq!(split_address("a.b:80"), Some(("a.b", 80)));
        for bad in [
            "a", ":80", "a:", "a:0", "a:65536", "a:+80", "a b:80", "a\0:80", "[::1]:80",
        ] {
            assert_eq!(split_address(bad), None, "{bad:?}");
        }
    }
}
