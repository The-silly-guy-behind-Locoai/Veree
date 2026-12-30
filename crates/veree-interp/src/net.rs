//! The network (veree-ast tast/system.rs): `exchange` as a client, and the
//! ports, connections and requests of a server. A thread takes the
//! connections of each port and one more reads each of them, so a client
//! that is slow holds up no other.

use crate::outside::SecurePort;
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use veree_ast::tast::system::{
    NET_SECONDS, REFUSAL, Reason, RequestLen, request_len, split_address,
};

const LIMIT: Duration = Duration::from_secs(NET_SECONDS);

/// A client whose request is whole, and the request.
type Asked = (TcpStream, Vec<u8>);

/// A port the program listens on.
pub(crate) enum Port {
    Plain(Receiver<Asked>),
    Secure(Box<dyn SecurePort>),
}

/// Who is to be answered: a client, or, over TLS, the connection of that
/// number on the port at an index.
enum Client {
    Plain(TcpStream),
    Secure(usize, i64),
}

/// What a run has open.
#[derive(Default)]
pub(crate) struct Net {
    ports: Vec<Port>,
    /// By number; numbers are not used again.
    conns: BTreeMap<i64, (Client, Vec<u8>)>,
    count: i64,
}

impl Net {
    /// Listen on `address`: the port's number, 1 for the first.
    pub(crate) fn open(&mut self, address: &str) -> Result<i64, Reason> {
        let target = split_address(address).ok_or(Reason::BadAddress)?;
        let addrs: Vec<_> = target
            .to_socket_addrs()
            .map_err(|_| Reason::NotFound)?
            .collect();
        let listener = TcpListener::bind(&addrs[..]).map_err(|e| reason(e.kind()))?;
        let (to, from) = channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let to = to.clone();
                std::thread::spawn(move || take(stream, &to));
            }
        });
        Ok(self.add(Port::Plain(from)))
    }

    /// A new port's number, 1 for the first.
    pub(crate) fn add(&mut self, port: Port) -> i64 {
        self.ports.push(port);
        self.ports.len() as i64
    }

    /// Wait for a whole request on a port: its connection's number.
    pub(crate) fn next(&mut self, port: i64) -> Result<i64, Reason> {
        let i = usize::try_from(port - 1).map_err(|_| Reason::NotOpen)?;
        let asked = match self.ports.get_mut(i).ok_or(Reason::NotOpen)? {
            Port::Plain(from) => {
                let (stream, text) = from.recv().map_err(|_| Reason::Other)?;
                (Client::Plain(stream), text)
            }
            Port::Secure(port) => {
                let (conn, text) = port.next()?;
                (Client::Secure(i, conn), text)
            }
        };
        self.count += 1;
        self.conns.insert(self.count, asked);
        Ok(self.count)
    }

    /// The text of a request that is not answered yet, else nothing.
    pub(crate) fn request(&self, conn: i64) -> String {
        self.conns.get(&conn).map_or(String::new(), |(_, text)| {
            String::from_utf8_lossy(text).into_owned()
        })
    }

    /// Answer a request and close its connection.
    pub(crate) fn reply(&mut self, conn: i64, text: &[u8]) -> Result<(), Reason> {
        let (client, _) = self.conns.remove(&conn).ok_or(Reason::NotOpen)?;
        let mut stream = match client {
            Client::Plain(stream) => stream,
            Client::Secure(i, conn) => {
                let Port::Secure(port) = &mut self.ports[i] else {
                    unreachable!("the connection came from a port with TLS")
                };
                return port.reply(conn, text);
            }
        };
        let sent = send(&mut stream, text);
        close(stream);
        sent
    }
}

/// Send all of `text` to a client that goes on taking it.
fn send(stream: &mut TcpStream, text: &[u8]) -> Result<(), Reason> {
    let mut at = 0;
    while at < text.len() {
        let start = Instant::now();
        match stream.write(&text[at..]) {
            Ok(0) => return Err(Reason::Other),
            // When the time is up, the system says how much was taken
            // before, not that it is up.
            Ok(n) if at + n < text.len() && start.elapsed() >= LIMIT => {
                return Err(Reason::TimedOut);
            }
            Ok(n) => at += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(reason(e.kind())),
        }
    }
    Ok(())
}

/// Read one client's request, and hand it on once it is whole.
fn take(mut stream: TcpStream, to: &Sender<Asked>) {
    let until = Instant::now() + LIMIT;
    let _ = stream.set_write_timeout(Some(LIMIT));
    let mut got = Vec::new();
    let mut buf = [0; 16384];
    loop {
        let left = until.saturating_duration_since(Instant::now());
        // A time limit of zero is an error, and then there is none left.
        if stream.set_read_timeout(Some(left)).is_err() {
            return;
        }
        match stream.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => got.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return,
        }
        match request_len(&got) {
            RequestLen::Refused => {
                let _ = stream.write_all(REFUSAL.as_bytes());
                close(stream);
                return;
            }
            RequestLen::Bytes(n) if got.len() >= n => {
                got.truncate(n);
                let _ = to.send((stream, got));
                return;
            }
            RequestLen::Bytes(_) | RequestLen::Unknown => {}
        }
    }
}

/// Close a connection. With something unread, the system would throw away
/// what the other side has not read yet, so that is read first.
fn close(mut stream: TcpStream) {
    let _ = stream.shutdown(Shutdown::Write);
    if stream.set_nonblocking(true).is_ok() {
        let mut buf = [0; 4096];
        for _ in 0..64 {
            if !matches!(stream.read(&mut buf), Ok(1..)) {
                break;
            }
        }
    }
}

/// Send `data` to `address` and take what comes back until the other side
/// closes.
pub(crate) fn exchange(address: &str, data: &[u8]) -> Result<Vec<u8>, Reason> {
    let target = split_address(address).ok_or(Reason::BadAddress)?;
    let mut last = Reason::NotFound;
    for addr in target.to_socket_addrs().map_err(|_| Reason::NotFound)? {
        match TcpStream::connect_timeout(&addr, LIMIT) {
            Ok(stream) => return talk(stream, data).map_err(|e| reason(e.kind())),
            Err(e) => last = reason(e.kind()),
        }
    }
    Err(last)
}

fn talk(mut stream: TcpStream, data: &[u8]) -> std::io::Result<Vec<u8>> {
    stream.set_read_timeout(Some(LIMIT))?;
    stream.set_write_timeout(Some(LIMIT))?;
    // Sent from another thread, so a side that answers before it has read
    // everything cannot block both.
    let mut to = stream.try_clone()?;
    let data = data.to_vec();
    let sender = std::thread::spawn(move || {
        let _ = to.write_all(&data);
    });
    let mut reply = Vec::new();
    let read = stream.read_to_end(&mut reply);
    let _ = stream.shutdown(Shutdown::Both);
    let _ = sender.join();
    read.map(|_| reply)
}

/// Why the system refused.
pub(crate) fn reason(kind: ErrorKind) -> Reason {
    match kind {
        ErrorKind::NotFound => Reason::NotFound,
        ErrorKind::PermissionDenied => Reason::Denied,
        ErrorKind::ConnectionRefused => Reason::Refused,
        ErrorKind::AddrInUse => Reason::InUse,
        // A read past its time limit is `WouldBlock` on Unix.
        ErrorKind::TimedOut | ErrorKind::WouldBlock => Reason::TimedOut,
        _ => Reason::Other,
    }
}
