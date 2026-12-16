//! Single-use HTTP/1.1 connections to our own child. Check the established
//! socket, not just the listening port, before sending credentials or prompts.
use super::Result;
use serde_json::Value;
use std::{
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
    let Ok(table) = fs::read_to_string("/proc/net/tcp") else {
        return false;
    };
    let Some(inode) = table.lines().find_map(|line| {
        let mut cols = line.split_ascii_whitespace();
        if cols.nth(1)? == local && cols.next()? == peer && cols.next()? == "01" {
            return cols.nth(5).filter(|v| *v != "0");
        }
        None
    }) else {
        return false;
    };
    let socket = format!("socket:[{inode}]");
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

impl Read for Connection<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.cancel.load(Ordering::Acquire) {
                return Err(io::Error::other("cancelled"));
            }
            if Instant::now() >= self.deadline {
                return Err(io::Error::other("timeout"));
            }
            match self.stream.read(buf) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    continue
                }
                other => return other,
            }
        }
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
                self.done = true;
                return Ok(0);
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
    pub fn request<'a>(
        &self,
        route: &str,
        body: Value,
        cancel: &'a AtomicBool,
        timeout: u64,
        auth: bool,
    ) -> Result<Response<'a>> {
        self.request_sent(route, body, cancel, timeout, auth, || {})
    }

    pub fn request_sent<'a>(
        &self,
        route: &str,
        body: Value,
        cancel: &'a AtomicBool,
        timeout: u64,
        auth: bool,
        sent: impl FnOnce(),
    ) -> Result<Response<'a>> {
        let (method, path) = route.split_once(' ').ok_or("invalid_route")?;
        let mut stream = TcpStream::connect_timeout(
            &(Ipv4Addr::LOCALHOST, self.port).into(),
            Duration::from_secs(1),
        )
        .map_err(|_| "not_listening")?;
        let client = stream.local_addr().map_err(|e| e.to_string())?.port();
        let until = Instant::now() + Duration::from_secs(1);
        while !owns_connection(self.pid, self.port, client) {
            if Instant::now() >= until {
                return Err("ownership_mismatch".into());
            }
            thread::sleep(Duration::from_millis(10))
        }
        if cancel.load(Ordering::Acquire) {
            return Err("cancelled".into());
        }
        stream
            .set_read_timeout(Some(Duration::from_millis(100)))
            .map_err(|e| e.to_string())?;
        stream
            .set_write_timeout(Some(Duration::from_secs(3)))
            .map_err(|e| e.to_string())?;
        let token = if auth {
            format!("Authorization: Bearer {}\r\n", self.key)
        } else {
            String::new()
        };
        let content = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        let req=format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{token}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{content}",self.port,content.len());
        stream
            .write_all(req.as_bytes())
            .map_err(|e| e.to_string())?;
        sent();
        let mut reader = BufReader::new(Connection {
            stream,
            cancel,
            deadline: Instant::now() + Duration::from_secs(timeout),
        });
        let status = line(&mut reader).map_err(|e| e.to_string())?;
        let code = status
            .split_whitespace()
            .nth(1)
            .and_then(|v| v.parse().ok())
            .ok_or("malformed_status")?;
        let (mut chunked, mut event_stream, mut len) = (false, false, 32 * 1024 * 1024);
        for _ in 0..128 {
            let header = line(&mut reader)
                .map_err(|e| e.to_string())?
                .to_ascii_lowercase();
            if header.is_empty() {
                let body: Box<dyn Read + 'a> = if chunked {
                    Box::new(
                        Chunked {
                            inner: reader,
                            pending: 0,
                            done: false,
                        }
                        .take(len),
                    )
                } else {
                    Box::new(reader.take(len))
                };
                return Ok(Response {
                    code,
                    stream: event_stream,
                    body: BufReader::new(body),
                });
            }
            if let Some((name, data)) = header.split_once(':') {
                match name {
                    "transfer-encoding" => chunked = data.trim() == "chunked",
                    "content-type" => event_stream = data.trim().starts_with("text/event-stream"),
                    "content-length" => {
                        len = len.min(data.trim().parse().map_err(|_| "malformed_length")?)
                    }
                    _ => {}
                }
            }
        }
        Err("malformed_header".into())
    }

    pub fn json(&self, route: &str, data: Value, cancel: &AtomicBool) -> Result<Value> {
        self.request(route, data, cancel, 10, true)?.json()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
