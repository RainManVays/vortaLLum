//! Single-use HTTP/1.1 connections to our own child. Check the established
//! socket, not just the listening port, before sending credentials or prompts.
use super::Result;
use serde_json::Value;
use std::{
    borrow::Borrow,
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpStream},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

fn owns_connection(pid: u32, port: u16, client: u16) -> bool {
    let local = format!("0100007F:{port:04X}");
    let peer = format!("0100007F:{client:04X}");
    // A long session can leave thousands of TIME_WAIT entries. Scan rows
    // incrementally and stop at our live socket; never copy the whole table.
    let Ok(table) = fs::File::open("/proc/net/tcp") else {
        return false;
    };
    let mut table = BufReader::new(table);
    let mut row = String::new();
    let socket = loop {
        row.clear();
        if !matches!(table.read_line(&mut row),Ok(n) if n>0) {
            return false;
        }
        let mut cols = row.split_ascii_whitespace();
        if cols.nth(1) == Some(local.as_str())
            && cols.next() == Some(peer.as_str())
            && cols.next() == Some("01")
        {
            if let Some(inode) = cols.nth(5).filter(|v| *v != "0") {
                break format!("socket:[{inode}]");
            }
        }
    };
    let Ok(fds) = fs::read_dir(format!("/proc/{pid}/fd")) else {
        return false;
    };
    fds.flatten()
        .any(|entry| fs::read_link(entry.path()).is_ok_and(|f| f.as_os_str() == socket.as_str()))
}

struct Connection<'a> {
    stream: TcpStream,
    cancel: &'a AtomicBool,
    deadline: Instant,
}

impl Connection<'_> {
    fn check(&self) -> io::Result<()> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(io::Error::other("cancelled"));
        }
        if Instant::now() >= self.deadline {
            return Err(io::Error::other("timeout"));
        }
        Ok(())
    }

    fn send(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            self.check()?;
            match self.stream.write(&bytes[..bytes.len().min(65536)]) {
                Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero)),
                Ok(n) => bytes = &bytes[n..],
                Err(e) if retry(&e) => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

fn retry(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    )
}

impl Read for Connection<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            self.check()?;
            match self.stream.read(buf) {
                Err(e) if retry(&e) => continue,
                other => return other,
            }
        }
    }
}

const MAX_BODY: u64 = 32 * 1024 * 1024;

// Read::take treats an early EOF as success. A short HTTP body, including a
// syntactically complete JSON prefix, must never authorize a tool call.
struct Body<R> {
    inner: R,
    remaining: u64,
    exact: bool,
}
impl<R: Read> Read for Body<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.remaining == 0 {
            if !self.exact && self.inner.read(&mut [0])? > 0 {
                return Err(io::Error::other("response_too_large"));
            }
            return Ok(0);
        }
        let n = self.inner.by_ref().take(self.remaining).read(buf)?;
        if n == 0 && self.exact {
            return Err(io::Error::other("short_response"));
        }
        self.remaining -= n as u64;
        Ok(n)
    }
}

fn line(reader: &mut impl BufRead) -> io::Result<String> {
    let mut s = String::new();
    reader.take(8192).read_line(&mut s)?;
    if !s.ends_with('\n') {
        return Err(io::Error::other("malformed_header"));
    }
    Ok(s.trim_end().into())
}

struct Chunked<R> {
    inner: R,
    pending: u64,
    done: bool,
}
impl<R: BufRead> Read for Chunked<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.done || buf.is_empty() {
            return Ok(0);
        }
        if self.pending == 0 {
            let size = line(&mut self.inner)?;
            self.pending = u64::from_str_radix(size.split(';').next().unwrap_or_default(), 16)
                .map_err(|_| io::Error::other("malformed_chunk"))?;
            if self.pending == 0 {
                for _ in 0..128 {
                    if line(&mut self.inner)?.is_empty() {
                        self.done = true;
                        return Ok(0);
                    }
                }
                return Err(io::Error::other("malformed_trailer"));
            }
        }
        let n = self.inner.by_ref().take(self.pending).read(buf)?;
        if n == 0 {
            return Err(io::Error::other("short_chunk"));
        }
        self.pending -= n as u64;
        if self.pending == 0 && !line(&mut self.inner)?.is_empty() {
            return Err(io::Error::other("malformed_chunk"));
        }
        Ok(n)
    }
}

pub(super) struct Response<'a> {
    pub code: u16,
    pub stream: bool,
    pub body: BufReader<Box<dyn Read + 'a>>,
}

impl Response<'_> {
    pub fn json(self) -> Result<Value> {
        let parsed = serde_json::from_reader(self.body);
        if !(200..300).contains(&self.code) {
            return Err(super::engine_error(&parsed.unwrap_or_default(), self.code));
        }
        parsed.map_err(|e| format!("malformed_response: {e}"))
    }
}

pub(super) struct Api {
    pub pid: u32,
    pub port: u16,
    pub key: String,
}

impl Api {
    pub fn version(&self, value: &Value) -> Value {
        value
            .as_str()
            .filter(|s| s.len() <= 256 && !s.contains(&self.key))
            .map_or(Value::Null, |s| Value::String(s.to_owned()))
    }

    pub fn request<'a>(
        &self,
        route: &str,
        body: impl Borrow<Value>,
        cancel: &'a AtomicBool,
        timeout: u64,
        auth: bool,
    ) -> Result<Response<'a>> {
        self.request_sent(route, body, cancel, timeout, auth, || {})
    }

    pub fn request_sent<'a>(
        &self,
        route: &str,
        body: impl Borrow<Value>,
        cancel: &'a AtomicBool,
        timeout: u64,
        auth: bool,
        sent: impl FnOnce(),
    ) -> Result<Response<'a>> {
        super::check(cancel)?;
        let (method, path) = route.split_once(' ').ok_or("invalid_route")?;
        let stream = TcpStream::connect_timeout(
            &(Ipv4Addr::LOCALHOST, self.port).into(),
            Duration::from_millis(250),
        )
        .map_err(|_| "not_listening")?;
        let client = stream.local_addr().map_err(|e| e.to_string())?.port();
        let until = Instant::now() + Duration::from_secs(1);
        while !owns_connection(self.pid, self.port, client) {
            super::check(cancel)?;
            if Instant::now() >= until {
                return Err("ownership_mismatch".into());
            }
            thread::sleep(Duration::from_millis(10))
        }
        if cancel.load(Ordering::Acquire) {
            return Err("cancelled".into());
        }
        stream.set_nodelay(true).map_err(|e| e.to_string())?;
        stream
            .set_read_timeout(Some(Duration::from_millis(100)))
            .map_err(|e| e.to_string())?;
        stream
            .set_write_timeout(Some(Duration::from_millis(100)))
            .map_err(|e| e.to_string())?;
        let token = if auth {
            format!("Authorization: Bearer {}\r\n", self.key)
        } else {
            String::new()
        };
        let content = if body.borrow().is_null() {
            String::new()
        } else {
            body.borrow().to_string()
        };
        let header=format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{token}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",self.port,content.len());
        let mut connection = Connection {
            stream,
            cancel,
            deadline: Instant::now() + Duration::from_secs(timeout.min(10)),
        };
        connection
            .send(header.as_bytes())
            .and_then(|_| connection.send(content.as_bytes()))
            .map_err(|e| e.to_string())?;
        drop(content);
        sent();
        connection.deadline = Instant::now() + Duration::from_secs(timeout);
        let mut reader = BufReader::new(connection);
        let status = line(&mut reader).map_err(|e| e.to_string())?;
        let mut parts = status.split_ascii_whitespace();
        if !matches!(parts.next(), Some("HTTP/1.0" | "HTTP/1.1")) {
            return Err("malformed_status".into());
        }
        let code = parts
            .next()
            .and_then(|v| v.parse::<u16>().ok())
            .filter(|v| (100..=599).contains(v))
            .ok_or("malformed_status")?;
        let (mut chunked, mut event_stream, mut len) = (false, false, None);
        for _ in 0..128 {
            let header = line(&mut reader)
                .map_err(|e| e.to_string())?
                .to_ascii_lowercase();
            if header.is_empty() {
                if chunked && len.is_some() {
                    return Err("ambiguous_length".into());
                }
                let inner: Box<dyn Read + 'a> = if chunked {
                    Box::new(Chunked {
                        inner: reader,
                        pending: 0,
                        done: false,
                    })
                } else {
                    Box::new(reader)
                };
                let body = Body {
                    inner,
                    remaining: len.unwrap_or(MAX_BODY),
                    exact: len.is_some(),
                };
                return Ok(Response {
                    code,
                    stream: event_stream,
                    body: BufReader::new(Box::new(body)),
                });
            }
            let (name, data) = header.split_once(':').ok_or("malformed_header")?;
            match name {
                "transfer-encoding" if data.trim() == "chunked" && !chunked => chunked = true,
                "transfer-encoding" => return Err("unsupported_encoding".into()),
                "content-type" => event_stream = data.trim().starts_with("text/event-stream"),
                "content-length" => {
                    let n = data.trim().parse::<u64>().map_err(|_| "malformed_length")?;
                    if n > MAX_BODY {
                        return Err("response_too_large".into());
                    }
                    if len.replace(n).is_some_and(|old| old != n) {
                        return Err("ambiguous_length".into());
                    }
                }
                _ => (),
            }
        }
        Err("malformed_header".into())
    }

    pub fn json(
        &self,
        route: &str,
        data: impl Borrow<Value>,
        cancel: &AtomicBool,
    ) -> Result<Value> {
        self.request(route, data, cancel, 10, true)?.json()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_short_or_over_limit_responses_even_if_prefix_is_valid_json() {
        for (exact, remaining) in [(true, 4), (false, 1)] {
            let body = Body {
                inner: &b"{}"[..],
                remaining,
                exact,
            };
            assert!(serde_json::from_reader::<_, Value>(body).is_err());
        }
        let body = Body {
            inner: &b"{}"[..],
            remaining: 2,
            exact: true,
        };
        assert_eq!(
            serde_json::from_reader::<_, Value>(body).unwrap(),
            serde_json::json!({})
        );
    }

    #[test]
    fn rejects_incomplete_chunk() {
        let mut input = Chunked {
            inner: &b"5\r\nabc"[..],
            pending: 0,
            done: false,
        };
        assert!(input.read_to_end(&mut vec![]).is_err());
    }

    #[test]
    fn assembles_chunks() {
        let mut input = Chunked {
            inner: &b"3\r\nabc\r\n1\r\nd\r\n0\r\n\r\n"[..],
            pending: 0,
            done: false,
        };
        let mut s = String::new();
        input.read_to_string(&mut s).unwrap();
        assert_eq!(s, "abcd");
    }
}
