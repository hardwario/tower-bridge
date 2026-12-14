//! Minimal blocking HTTP/1.1 client for the API server.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct HttpResponse<B = Vec<u8>> {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: B,
}

/// A response body read as it arrives.
pub type Body = Box<dyn Read + Send>;

impl<B> HttpResponse<B> {
    pub fn header(&self, name: &str) -> Option<&str> {
        find_header(&self.headers, name)
    }
}

fn find_header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// Largest response body and header line accepted: the answer comes from
/// whatever listens on the port, maybe not the app.
const MAX_BODY: usize = 64 * 1024 * 1024;
const MAX_LINE: u64 = 16 * 1024;
/// Header (or trailer) lines accepted in a response.
const MAX_HEADERS: usize = 100;

/// Read one line of at most `MAX_LINE` bytes.
pub fn read_line(reader: &mut impl BufRead, line: &mut String) -> std::io::Result<usize> {
    let n = reader.take(MAX_LINE).read_line(line)?;
    if n as u64 == MAX_LINE && !line.ends_with('\n') {
        return Err(invalid("line too long"));
    }
    Ok(n)
}

fn invalid(msg: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, msg.to_string())
}

/// Send one request (`Connection: close`) and read the whole response.
pub fn request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    timeout: Duration,
) -> std::io::Result<HttpResponse> {
    let stream = TcpStream::connect_timeout(&addr, timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    let host = addr.to_string();
    let mut headers = headers.to_vec();
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
        headers.push(("Host", &host));
    }
    let r = send(stream, method, path, &headers, body)?;
    Ok(HttpResponse {
        status: r.status,
        headers: r.headers,
        body: read_body(r.body)?,
    })
}

/// Send one request (`Connection: close`) on `stream` and read the response
/// up to its body, which the caller reads as it arrives. `headers` must
/// include `Host`.
pub fn send<S: Read + Write + Send + 'static>(
    mut stream: S,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> std::io::Result<HttpResponse<Body>> {
    // A line break in a header value would start a header of its own: the
    // MCP stdio bridge copies the client's method and version into headers.
    let unsafe_text = |t: &str| t.bytes().any(|b| matches!(b, b'\r' | b'\n' | 0));
    if unsafe_text(method)
        || unsafe_text(path)
        || headers
            .iter()
            .any(|(k, v)| unsafe_text(k) || unsafe_text(v))
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "line break in the request line or a header",
        ));
    }
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()?;

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    read_line(&mut reader, &mut status_line)?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| invalid("bad status line"))?;

    let mut headers = Vec::new();
    // Every line counts, with a colon or without.
    let mut lines = 0;
    loop {
        let mut line = String::new();
        if read_line(&mut reader, &mut line)? == 0 {
            break;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        lines += 1;
        if lines > MAX_HEADERS {
            return Err(invalid("too many header lines"));
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    let chunked = find_header(&headers, "transfer-encoding")
        .is_some_and(|v| v.eq_ignore_ascii_case("chunked"));
    let body: Body = if chunked {
        Box::new(Chunked {
            inner: reader,
            left: 0,
            done: false,
        })
    } else if let Some(len) =
        find_header(&headers, "content-length").and_then(|v| v.parse::<u64>().ok())
    {
        Box::new(reader.take(len))
    } else {
        Box::new(reader)
    };
    Ok(HttpResponse {
        status,
        headers,
        body,
    })
}

/// Read a whole response body, up to `MAX_BODY`.
pub fn read_body(body: impl Read) -> std::io::Result<Vec<u8>> {
    let mut b = Vec::new();
    body.take(MAX_BODY as u64 + 1).read_to_end(&mut b)?;
    if b.len() > MAX_BODY {
        return Err(invalid("response too large"));
    }
    Ok(b)
}

struct Chunked<R> {
    inner: R,
    left: u64,
    done: bool,
}

impl<R: BufRead> Read for Chunked<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.left == 0 {
            if self.done || buf.is_empty() {
                return Ok(0);
            }
            let mut size_line = String::new();
            if read_line(&mut self.inner, &mut size_line)? == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            let size_hex = size_line.trim().split(';').next().unwrap_or("");
            let size = u64::from_str_radix(size_hex, 16).map_err(|_| invalid("bad chunk size"))?;
            if size == 0 {
                // Trailer section ends with an empty line.
                let mut line = String::new();
                let mut lines = 0;
                while read_line(&mut self.inner, &mut line)? > 0 && !line.trim().is_empty() {
                    lines += 1;
                    if lines > MAX_HEADERS {
                        return Err(invalid("too many trailer lines"));
                    }
                    line.clear();
                }
                self.done = true;
                return Ok(0);
            }
            self.left = size;
        }
        let max = buf
            .len()
            .min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let n = self.inner.read(&mut buf[..max])?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        self.left -= n as u64;
        if self.left == 0 {
            let mut crlf = [0u8; 2];
            self.inner.read_exact(&mut crlf)?;
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunked(data: &[u8]) -> Chunked<BufReader<&[u8]>> {
        Chunked {
            inner: BufReader::new(data),
            left: 0,
            done: false,
        }
    }

    #[test]
    fn decodes_chunked_body() -> std::io::Result<()> {
        let data = b"4\r\nWiki\r\n6;ext=1\r\npedia \r\n0\r\nX-Trailer: 1\r\n\r\n";
        assert_eq!(read_body(chunked(data))?, b"Wikipedia ");
        Ok(())
    }

    #[test]
    fn refuses_line_breaks_in_headers() -> std::io::Result<()> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let t = Duration::from_millis(100);
        for (method, header) in [
            ("GET\r\nX: 1", "a"),
            ("GET", "tools/list\r\nX-Injected: yes"),
        ] {
            let e = request(addr, method, "/", &[("Mcp-Method", header)], b"", t);
            assert_eq!(
                e.map(|_| ()).map_err(|e| e.kind()),
                Err(std::io::ErrorKind::InvalidInput)
            );
        }
        Ok(())
    }

    #[test]
    fn endless_trailers_are_refused() {
        let mut data = b"0\r\n".to_vec();
        for _ in 0..200 {
            data.extend_from_slice(b"X: 1\r\n");
        }
        assert!(read_body(chunked(&data)).is_err());
    }
}
