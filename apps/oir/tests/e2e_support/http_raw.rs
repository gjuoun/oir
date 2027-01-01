//! Shared blocking raw-TCP HTTP/1.1 request helper (daemon e2e + daemon unit
//! HTTP tests): connect, write the request, read until the Content-Length
//! framed response is complete.
#![allow(dead_code)]
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};
pub(crate) fn http_raw(port: u16, raw: &str, timeout: Duration) -> (String, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect http");
    s.set_read_timeout(Some(timeout)).expect("read timeout");
    s.write_all(raw.as_bytes()).expect("write request");
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let deadline = Instant::now() + timeout;
    loop {
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).into_owned();
                if let Some(pos) = text.find("\r\n\r\n") {
                    let len = text[..pos]
                        .lines()
                        .find_map(|l| {
                            let low = l.to_ascii_lowercase();
                            let v = low.strip_prefix("content-length:")?;
                            Some(v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if text.len() >= pos + 4 + len {
                        break;
                    }
                }
            }
        }
        if Instant::now() > deadline {
            break;
        }
    }
    let text = String::from_utf8_lossy(&buf).into_owned();
    match text.find("\r\n\r\n") {
        Some(pos) => (text[..pos].to_owned(), text[pos + 4..].to_owned()),
        None => (text, String::new()),
    }
}
