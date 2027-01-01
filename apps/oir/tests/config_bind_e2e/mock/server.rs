//! Mock HTTP/SSE server for the config-bind e2e fixtures.
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
#[derive(Debug, Clone)]
pub struct Captured {
    pub path: String,
    pub body: String,
    pub headers: Vec<(String, String)>,
}
impl Captured {
    pub fn header(&self, name: &str) -> Option<String> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    }
}
type Handler = Box<dyn Fn(usize, &str, &str) -> String + Send + Sync>;
pub struct MockServer {
    port: u16,
    captured: Arc<Mutex<Vec<Captured>>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}
impl MockServer {
    pub fn start(handler: impl Fn(usize, &str, &str) -> String + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("addr").port();
        let captured = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_captured = captured.clone();
        let thread_stop = stop.clone();
        let handler: Handler = Box::new(handler);
        let handle = std::thread::spawn(move || {
            let mut n = 0usize;
            while !thread_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        n += 1;
                        handle_conn(stream, n, &thread_captured, &handler);
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Self {
            port,
            captured,
            stop,
            handle: Some(handle),
        }
    }
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port)
    }
    pub fn requests(&self) -> Vec<Captured> {
        self.captured.lock().expect("captured").clone()
    }
    pub fn request_count(&self) -> usize {
        self.captured.lock().expect("captured").len()
    }
    pub fn last_header(&self, name: &str) -> Option<String> {
        self.requests().last().and_then(|c| c.header(name))
    }
    pub fn last_request(&self) -> Captured {
        self.requests().last().cloned().expect("a request")
    }
    pub fn last_body(&self) -> Option<String> {
        self.captured
            .lock()
            .expect("captured")
            .last()
            .map(|c| c.body.clone())
    }
}
impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
fn handle_conn(
    mut stream: TcpStream,
    n: usize,
    captured: &Arc<Mutex<Vec<Captured>>>,
    handler: &Handler,
) {
    // Accepted sockets inherit the listener nonblocking flag on macOS;
    // clear it so large request bodies do not fail with EAGAIN (OIR-72).
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut reader = match stream.try_clone() {
        Ok(s) => BufReader::new(s),
        Err(_) => return,
    };
    let mut path = String::new();
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut content_length: usize = 0;
    let mut first = true;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            break;
        }
        if first {
            path = trimmed.split_whitespace().nth(1).unwrap_or("").to_owned();
            first = false;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            headers.push((name.trim().to_owned(), value.trim().to_owned()));
            if name.eq_ignore_ascii_case("content-length") {
                content_length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut body = vec![0u8; content_length];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    let body_s = String::from_utf8_lossy(&body).into_owned();
    captured.lock().expect("captured").push(Captured {
        path: path.clone(),
        body: body_s.clone(),
        headers,
    });
    let payload = handler(n, &path, &body_s);
    let response = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection:
    close\r\n\r\n{}",
        payload.len(),
        payload
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}
