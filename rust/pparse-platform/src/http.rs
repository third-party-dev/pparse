//! A resource on a web server read in byte ranges (`Range: bytes=A-B`), with std only: plain `http:`, one connection per
//! read. The length is asked for once. A server that does not serve ranges, or a redirect elsewhere than `http:`, is an
//! error; `https:` needs TLS, which this host has not.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::ReadAt;

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REDIRECTS: usize = 5;
const MAX_HEADER: usize = 64 << 10;

pub struct Http {
    url: String,
    length: u64,
}

fn err(m: impl Into<String>) -> io::Error {
    io::Error::other(m.into())
}

struct Url {
    host: String,
    port: u16,
    path: String,
}

fn parse(url: &str) -> io::Result<Url> {
    if url.starts_with("https://") {
        return Err(err("https: needs TLS, which this host has not: use a copy of the file, or the Python host"));
    }
    let rest = url.strip_prefix("http://").ok_or_else(|| err("not an http: URL"))?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if authority.contains('@') {
        return Err(err("a URL with a user name is not read"));
    }
    // `[::1]:8080` for an IPv6 address; the port is what follows the last colon after it.
    let (host, port) = match authority.strip_prefix('[') {
        Some(v6) => {
            let (h, rest) = v6.split_once(']').ok_or_else(|| err("the host of the URL is not closed with ]"))?;
            (h, rest.strip_prefix(':'))
        }
        None => match authority.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        },
    };
    let port = match port {
        Some(p) => p.parse().map_err(|_| err("the port of the URL is not a number"))?,
        None => 80,
    };
    if host.is_empty() {
        return Err(err("the URL has no host"));
    }
    Ok(Url { host: host.to_string(), port, path: path.to_string() })
}

struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// One GET of a range; `most` bounds the body that is read.
fn get(url: &str, first: u64, last: u64, most: u64) -> io::Result<Response> {
    let mut url = url.to_string();
    for _ in 0..=MAX_REDIRECTS {
        let u = parse(&url)?;
        let addr = (u.host.as_str(), u.port).to_socket_addrs()?.next().ok_or_else(|| err("the host has no address"))?;
        let mut s = TcpStream::connect_timeout(&addr, TIMEOUT)?;
        s.set_read_timeout(Some(TIMEOUT))?;
        s.set_write_timeout(Some(TIMEOUT))?;
        let host = if u.port == 80 { u.host.clone() } else { format!("{}:{}", u.host, u.port) };
        write!(s, "GET {} HTTP/1.1\r\nHost: {host}\r\nRange: bytes={first}-{last}\r\nAccept-Encoding: identity\r\nUser-Agent: pparse\r\nConnection: close\r\n\r\n", u.path)?;
        let mut r = BufReader::new(s);
        let mut line = String::new();
        let mut seen = 0usize;
        let mut read_line = |r: &mut BufReader<TcpStream>, line: &mut String| -> io::Result<()> {
            line.clear();
            let n = r.by_ref().take((MAX_HEADER - seen.min(MAX_HEADER)) as u64).read_line(line)?;
            seen += n;
            if n == 0 || !line.ends_with('\n') {
                return Err(err("the server's answer ends in its header"));
            }
            Ok(())
        };
        read_line(&mut r, &mut line)?;
        let status: u16 = line.split_whitespace().nth(1).and_then(|c| c.parse().ok()).ok_or_else(|| err("the server's answer is not HTTP"))?;
        let mut headers = Vec::new();
        loop {
            read_line(&mut r, &mut line)?;
            let l = line.trim_end();
            if l.is_empty() {
                break;
            }
            if let Some((k, v)) = l.split_once(':') {
                headers.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
        let resp = Response { status, headers, body: Vec::new() };
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let to = resp.header("Location").ok_or_else(|| err("the server redirects to nowhere"))?;
            url = if to.starts_with("http://") || to.starts_with("https://") {
                to.to_string()
            } else if to.starts_with('/') {
                format!("http://{host}{to}")
            } else {
                return Err(err("the server redirects to a relative place"));
            };
            continue;
        }
        let mut body = Vec::new();
        if resp.header("Transfer-Encoding").is_some_and(|t| t.to_ascii_lowercase().contains("chunked")) {
            loop {
                read_line(&mut r, &mut line)?;
                let size = u64::from_str_radix(line.trim().split(';').next().unwrap_or(""), 16).map_err(|_| err("a chunk of the answer has no size"))?;
                if size == 0 {
                    break;
                }
                if body.len() as u64 + size > most {
                    return Err(err("the server sends more than was asked for"));
                }
                let at = body.len();
                body.resize(at + size as usize, 0);
                r.read_exact(&mut body[at..])?;
                read_line(&mut r, &mut line)?;
            }
        } else {
            let length = resp.header("Content-Length").and_then(|v| v.parse::<u64>().ok());
            let want = length.unwrap_or(most).min(most);
            r.take(want).read_to_end(&mut body)?;
        }
        return Ok(Response { body, ..resp });
    }
    Err(err("the server redirects more than 5 times"))
}

impl Http {
    pub fn open(url: &str) -> io::Result<Http> {
        let r = get(url, 0, 0, 1)?;
        let total = match (r.status, r.header("Content-Range")) {
            (206 | 416, Some(range)) => range.rsplit('/').next().and_then(|t| t.trim().parse::<u64>().ok()).ok_or_else(|| err("the server does not say how long it is"))?,
            (200, _) => return Err(err("the server does not serve byte ranges")),
            (code, _) if code >= 400 => return Err(err(format!("the server answers {code}"))),
            _ => return Err(err("the server does not serve byte ranges")),
        };
        Ok(Http { url: url.to_string(), length: total })
    }
}

impl ReadAt for Http {
    fn len(&self) -> io::Result<u64> {
        Ok(self.length)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let length = (buf.len() as u64).min(self.length.saturating_sub(offset));
        if length == 0 {
            return Ok(0);
        }
        let r = get(&self.url, offset, offset + length - 1, length)?;
        if r.status != 206 {
            return Err(err(if r.status >= 400 { format!("the server answers {}", r.status) } else { String::from("the server does not serve byte ranges") }));
        }
        let n = r.body.len().min(length as usize);
        buf[..n].copy_from_slice(&r.body[..n]);
        Ok(n)
    }
}
