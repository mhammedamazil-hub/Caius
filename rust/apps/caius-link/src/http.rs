//! A very small HTTP server and client for this computer only. Every exchange uses its own
//! connection, which keeps streaming simple.
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

const HEAD_LIMIT: u64 = 64 * 1024;
const BODY_LIMIT: usize = 16 * 1024 * 1024;

pub struct Request {
    pub method: String,
    /// Path and query.
    pub target: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

pub fn find<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|h| h.0.eq_ignore_ascii_case(name)).map(|h| h.1.as_str())
}

/// The first line and the headers of a message.
fn head(r: &mut impl BufRead) -> io::Result<(String, Vec<(String, String)>)> {
    let mut r = r.take(HEAD_LIMIT);
    let mut line = String::new();
    r.read_line(&mut line)?;
    let first = line.trim_end().to_string();
    let mut headers = vec![];
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let l = line.trim_end();
        if l.is_empty() {
            return Ok((first, headers));
        }
        if let Some((k, v)) = l.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
}

impl Request {
    pub fn read(s: &TcpStream) -> io::Result<Request> {
        s.set_read_timeout(Some(Duration::from_secs(30)))?;
        let mut r = BufReader::new(s);
        let (first, headers) = head(&mut r)?;
        let mut words = first.split(' ');
        let (method, target) = (words.next().unwrap_or("").to_string(), words.next().unwrap_or("/").to_string());
        let size: usize = find(&headers, "content-length").and_then(|l| l.parse().ok()).unwrap_or(0);
        if size > BODY_LIMIT {
            return Err(io::Error::other("body too large"));
        }
        let mut body = vec![0; size];
        r.read_exact(&mut body)?;
        Ok(Request { method, target, headers, body })
    }
    pub fn header(&self, name: &str) -> &str {
        find(&self.headers, name).unwrap_or("")
    }
}

/// Start an answer. The body follows and ends with the connection.
pub fn begin(s: &mut TcpStream, status: u16, headers: &[(&str, String)]) -> io::Result<()> {
    let word = match status {
        200 => "OK",
        204 => "No Content",
        302 => "Found",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Error",
    };
    let mut out = format!("HTTP/1.1 {status} {word}\r\nConnection: close\r\nCache-Control: no-store\r\n");
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    s.write_all(format!("{out}\r\n").as_bytes())
}

pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: BufReader<TcpStream>,
}

/// Send a request to a server on this computer. `version` 1.0 asks for a body without chunks.
pub fn send(
    port: u16,
    version: &str,
    method: &str,
    target: &str,
    headers: &[(String, String)],
    body: &[u8],
) -> io::Result<Answer> {
    let to = ("127.0.0.1", port).to_socket_addrs()?.next().ok_or(io::ErrorKind::NotFound)?;
    let mut s = TcpStream::connect_timeout(&to, Duration::from_millis(1500))?;
    s.set_read_timeout(Some(Duration::from_secs(600)))?;
    let mut out = format!("{method} {target} HTTP/{version}\r\n");
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    if !body.is_empty() || method == "POST" {
        out.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    s.write_all(format!("{out}\r\n").as_bytes())?;
    s.write_all(body)?;
    let mut r = BufReader::new(s);
    let (first, headers) = head(&mut r)?;
    let status = first.split(' ').nth(1).and_then(|s| s.parse().ok()).ok_or(io::ErrorKind::InvalidData)?;
    Ok(Answer { status, headers, body: r })
}

/// (status, headers, text)
pub type Short = (u16, Vec<(String, String)>, String);

/// A short request to a server on this computer: (status, headers, text).
pub fn quick(port: u16, method: &str, target: &str, headers: &[(String, String)], body: &[u8]) -> io::Result<Short> {
    let mut h = vec![("Host".to_string(), format!("127.0.0.1:{port}")), ("Connection".into(), "close".into())];
    h.extend_from_slice(headers);
    let mut a = send(port, "1.0", method, target, &h, body)?;
    a.body.get_ref().set_read_timeout(Some(Duration::from_secs(20)))?;
    let mut text = vec![];
    a.body.by_ref().take(4 * 1024 * 1024).read_to_end(&mut text)?;
    Ok((a.status, a.headers, String::from_utf8_lossy(&text).into_owned()))
}

/// Copy a body as it arrives.
pub fn pour(from: &mut impl Read, to: &mut TcpStream) -> io::Result<()> {
    let mut buf = [0; 16 * 1024];
    loop {
        match from.read(&mut buf)? {
            0 => return Ok(()),
            n => to.write_all(&buf[..n])?,
        }
    }
}
