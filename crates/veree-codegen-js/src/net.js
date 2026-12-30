
// ---- The network. Node.js has no synchronous sockets, so the main thread,
// which otherwise only waits for the program's, does the work (`netMain`):
// the program sends it an order and sleeps until the answer is there. An
// answer is [0, value] or [1, reason].
function netAsk(...order) {
  const { port, signal } = threads.workerData;
  Atomics.store(signal, 0, 0);
  port.postMessage(order);
  Atomics.wait(signal, 0, 0);
  return threads.receiveMessageOnPort(port).message;
}

// The host and port of `host:port`, or null.
function netAddress(address) {
  const m = /^([A-Za-z0-9._-]+):([0-9]{1,5})$/.exec(dec.decode(address));
  const port = m ? Number(m[2]) : 0;
  return port < 1 || port > 65535 ? null : [m[1], port];
}

const NO_ADDRESS = 'not an address like `host:80`';

function netReach(address, data, secure) {
  const to = netAddress(address);
  const [tag, v] = to === null ? [1, NO_ADDRESS] : netAsk('reach', to, data, secure);
  return tag === 0 ? [0, lossy(v)] : [1, vereeFailure('reach', address, { reason: v })];
}

function vereeExchange(address, data) {
  return netReach(address, data, false);
}

function vereeExchangeTls(address, data) {
  return netReach(address, data, true);
}

function vereeOpenPort(address, pair = null) {
  const at = netAddress(address);
  const [tag, v] = at === null ? [1, NO_ADDRESS] : netAsk('open', at, pair);
  return tag === 0 ? [0, v] : [1, vereeFailure('listen on', address, { reason: v })];
}

function vereeOpenPortTls(address, cert, key) {
  return vereeOpenPort(address, [dec.decode(cert), dec.decode(key)]);
}

function netFailure(verb, id, reason) {
  return [1, vereeFailure(verb, enc.encode(String(id)), { reason })];
}

function vereeNextRequest(id) {
  flush();
  const [tag, v] = netAsk('next', id);
  return tag === 0 ? [0, v] : netFailure('take a request from', id, v);
}

function vereeReadRequest(id) {
  return lossy(netAsk('read', id)[1]);
}

function vereeSendReply(id, text) {
  const [tag, v] = netAsk('reply', id, text);
  return tag === 0 ? [0, 0] : netFailure('reply to', id, v);
}

// The length of the HTTP request that starts `b`: 0 until its head is
// whole, -1 if it is refused. The rules are those of `request_len`
// (veree-ast tast/system.rs).
function requestLen(b) {
  const head = b.subarray(0, 65536);
  let length = null;
  let line = 0;
  for (let end; (end = head.indexOf('\r\n', line)) >= 0; line = end + 2) {
    if (end === line) return end + 2 + (length ?? 0);
    if (line === 0) continue;
    const text = b.toString('latin1', line, end);
    const name = text.split(':', 1)[0].toLowerCase();
    if (name === 'transfer-encoding') return -1;
    if (name !== 'content-length') continue;
    const m = /^[ \t]*([0-9]{1,8})[ \t]*$/.exec(text.slice(name.length + 1));
    if (m === null || length !== null || Number(m[1]) > 16777216) return -1;
    length = Number(m[1]);
  }
  return b.length >= 65536 ? -1 : 0;
}

// The main thread's side.
function netMain(port, signal) {
  const REFUSAL = 'HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n';
  const LIMIT = 30000;
  const ports = new Map();
  const conns = new Map();
  const REASONS = {
    ECONNREFUSED: 'connection refused',
    ETIMEDOUT: 'timed out',
    EADDRINUSE: 'already in use',
    EACCES: 'permission denied',
    EPERM: 'permission denied',
  };
  const why = (e) => {
    const last = e.errors ? e.errors[e.errors.length - 1] : e;
    return last.syscall === 'getaddrinfo' ? 'not found' : (REASONS[last.code] ?? 'failed');
  };

  async function reach([host, number], data, secure) {
    const net = await import('node:net');
    const options = { host, port: number };
    if (secure) {
      options.rejectUnauthorized = true;
      options.minVersion = 'TLSv1.2';
      if (net.isIP(host) === 0) options.servername = host;
      if (process.env.SSL_CERT_FILE) {
        try {
          options.ca = readFileSync(process.env.SSL_CERT_FILE);
        } catch {
          return [1, 'certificate not trusted'];
        }
      }
    }
    const { connect } = secure ? await import('node:tls') : net;
    return new Promise((resolve) => {
      const chunks = [];
      let s;
      const end = (answer) => {
        resolve(answer);
        s?.destroy();
      };
      try {
        s = connect(options);
      } catch {
        return end([1, secure ? 'certificate not trusted' : 'failed']);
      }
      s.setTimeout(LIMIT, () => end([1, 'timed out']));
      s.on(secure ? 'secureConnect' : 'connect', () => s.write(data));
      s.on('data', (c) => chunks.push(c));
      s.on('end', () => end([0, Buffer.concat(chunks)]));
      s.on('error', (e) => {
        // A side that takes no more may have answered already.
        if (e.code === 'EPIPE') end([0, Buffer.concat(chunks)]);
        else end([1, s.authorizationError ? 'certificate not trusted' : why(e)]);
      });
    });
  }

  // Read one connection of `at` until its request is whole.
  function take(at, s) {
    let got = Buffer.alloc(0);
    const timer = setTimeout(() => s.destroy(), LIMIT);
    s.on('error', () => s.destroy());
    s.on('close', () => clearTimeout(timer));
    s.on('end', () => s.destroy());
    s.on('data', (c) => {
      got = got.length === 0 ? c : Buffer.concat([got, c]);
      const len = requestLen(got);
      if (len === 0 || got.length < len) return;
      s.removeAllListeners('data');
      s.removeAllListeners('end');
      s.resume();
      clearTimeout(timer);
      if (len < 0) {
        s.end(REFUSAL, () => s.destroy());
        return;
      }
      at.ready.push({ s, text: got.subarray(0, len) });
      at.wake?.();
    });
  }

  async function open([host, number], pair) {
    const { createServer } = await import(pair === null ? 'node:net' : 'node:tls');
    const options = { allowHalfOpen: true };
    if (pair !== null) {
      const [cert, key] = pair;
      Object.assign(options, { cert, key, minVersion: 'TLSv1.2', handshakeTimeout: LIMIT });
    }
    const at = { ready: [], wake: null };
    let server;
    try {
      if (pair !== null) {
        // A key of another kind than the certificate's goes unnoticed.
        const { X509Certificate, createPrivateKey } = await import('node:crypto');
        const own = new X509Certificate(pair[0]).checkPrivateKey(createPrivateKey(pair[1]));
        if (!own) throw new Error('not a pair');
      }
      server = createServer(options, (s) => take(at, s));
    } catch {
      return [1, 'not a certificate and its key'];
    }
    return new Promise((resolve) => {
      server.on('error', (e) => resolve([1, why(e)]));
      server.listen({ host, port: number, backlog: 128 }, () => {
        const id = BigInt(ports.size + 1);
        ports.set(id, at);
        resolve([0, id]);
      });
    });
  }

  let count = 0n;
  async function next(id) {
    const at = ports.get(id);
    if (at === undefined) return [1, 'not open'];
    while (at.ready.length === 0) await new Promise((wake) => (at.wake = wake));
    count += 1n;
    conns.set(count, at.ready.shift());
    return [0, count];
  }

  function reply(id, text) {
    const conn = conns.get(id);
    if (conn === undefined) return [1, 'not open'];
    conns.delete(id);
    const { s } = conn;
    return new Promise((resolve) => {
      let timer;
      const end = (answer) => {
        clearTimeout(timer);
        resolve(answer);
        s.destroy();
      };
      if (s.destroyed) return end([1, 'failed']);
      s.on('error', () => end([1, 'failed']));
      s.on('close', () => end([1, 'failed']));
      // In pieces: each one the client takes gives it more time. (A
      // socket's own limit would start again with whatever it sends.)
      let at = 0;
      const send = () => {
        clearTimeout(timer);
        timer = setTimeout(() => end([1, 'timed out']), LIMIT);
        const piece = text.subarray(at, (at += 65536));
        if (at < text.length) s.write(piece, (e) => (e ? end([1, 'failed']) : send()));
        else s.end(piece, (e) => end(e ? [1, 'failed'] : [0, 0]));
      };
      send();
    });
  }

  const read = (id) => [0, conns.get(id)?.text ?? Buffer.alloc(0)];
  const orders = { reach, open, next, read, reply };
  port.on('message', async ([name, ...rest]) => {
    let answer = [1, 'failed'];
    try {
      answer = await orders[name](...rest);
    } catch {
      // Something no rule above foresees: a failure like any other.
    }
    port.postMessage(answer);
    Atomics.store(signal, 0, 1);
    Atomics.notify(signal, 0);
  });
}
