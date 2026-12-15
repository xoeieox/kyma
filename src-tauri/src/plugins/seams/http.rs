//! A tiny HTTP/1.1 client for one thing: talking JSON to a Seams node on this
//! machine. It refuses any host that is not loopback, so "loopback only" is
//! a property of the code and not a promise in a setting. No TLS, no proxy, no
//! redirects, one request per connection. Synchronous, so the Seams trait does
//! not depend on an async runtime.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub body: String,
}

/// `http://127.0.0.1:18080` -> (host, port). Only loopback hosts pass.
pub fn loopback(base: &str) -> Result<(String, u16), String> {
    let rest = base.trim().strip_prefix("http://").ok_or("A Seams node address starts with http:// (loopback only; no TLS, no public hosts).")?;
    let hostport = rest.trim_end_matches('/');
    if hostport.contains('/') {
        return Err("Give the node's address without a path, like http://127.0.0.1:18080.".into());
    }
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') || p.chars().all(|c| c.is_ascii_digit()) => (h.trim_matches(['[', ']']), p.parse::<u16>().map_err(|_| "The port is not a number.".to_string())?),
        _ => (hostport.trim_matches(['[', ']']), 80),
    };
    if !matches!(host, "127.0.0.1" | "localhost" | "::1") {
        return Err(format!("{host} is not on this machine. Kyma talks to a Seams node on loopback only (127.0.0.1); a public node is not in this build."));
    }
    Ok((if host == "localhost" { "127.0.0.1".into() } else { host.to_string() }, port))
}

pub fn request(base: &str, method: &str, path: &str, body: Option<&str>) -> Result<Reply, String> {
    let (host, port) = loopback(base)?;
    let addr: SocketAddr = (host.as_str(), port).to_socket_addrs().map_err(|e| e.to_string())?.next().ok_or("no address")?;
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(|e| format!("No Seams node answered at {base}: {e}"))?;
    s.set_read_timeout(Some(Duration::from_secs(20))).ok();
    s.set_write_timeout(Some(Duration::from_secs(10))).ok();
    let payload = body.unwrap_or("");
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}:{port}\r\nAccept: application/json\r\nConnection: close\r\nUser-Agent: kyma-seams/1\r\n");
    if body.is_some() {
        req.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", payload.len()));
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes()).and_then(|_| s.write_all(payload.as_bytes())).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).map_err(|e| format!("The node's answer was cut off: {e}"))?;
    parse(&raw)
}

fn parse(raw: &[u8]) -> Result<Reply, String> {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("The node's answer had no header end.")?;
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let rest = &raw[split + 4..];
    let mut lines = head.lines();
    let status: u16 = lines.next().and_then(|l| l.split_whitespace().nth(1)).and_then(|c| c.parse().ok()).ok_or("The node's status line was not HTTP.")?;
    let headers: Vec<(String, String)> = lines.filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string()))).collect();
    let get = |k: &str| headers.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let bytes = if get("transfer-encoding").is_some_and(|t| t.contains("chunked")) {
        dechunk(rest)?
    } else if let Some(n) = get("content-length").and_then(|n| n.parse::<usize>().ok()) {
        rest[..n.min(rest.len())].to_vec()
    } else {
        rest.to_vec()
    };
    Ok(Reply { status, body: String::from_utf8_lossy(&bytes).to_string() })
}

fn dechunk(mut b: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let nl = b.windows(2).position(|w| w == b"\r\n").ok_or("bad chunk")?;
        let size = usize::from_str_radix(String::from_utf8_lossy(&b[..nl]).split(';').next().unwrap_or("").trim(), 16).map_err(|_| "bad chunk size")?;
        b = &b[nl + 2..];
        if size == 0 {
            return Ok(out);
        }
        if b.len() < size + 2 {
            return Err("short chunk".into());
        }
        out.extend_from_slice(&b[..size]);
        b = &b[size + 2..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_passes() {
        assert_eq!(loopback("http://127.0.0.1:18080").unwrap(), ("127.0.0.1".into(), 18080));
        assert_eq!(loopback("http://localhost:9/").unwrap(), ("127.0.0.1".into(), 9));
        assert!(loopback("http://192.168.1.4:8080").is_err());
        assert!(loopback("http://example.com").is_err());
        assert!(loopback("https://127.0.0.1:8443").is_err());
        assert!(loopback("http://127.0.0.1:8080/api").is_err());
    }

    #[test]
    fn parses_length_and_chunked_bodies() {
        let a = parse(b"HTTP/1.1 501 Not Implemented\r\nContent-Length: 5\r\n\r\nhello-extra").unwrap();
        assert_eq!((a.status, a.body.as_str()), (501, "hello"));
        let b = parse(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n").unwrap();
        assert_eq!(b.body, "abcde");
    }
}
