//! Loopback media proxy with random path tokens. Forwards Range/206, HEAD,
//! redirects (rewritten through the proxy) and request headers while streaming
//! bodies without buffering.

use std::collections::BTreeMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use reqwest::blocking::Client;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tiny_http::{Header, Response, Server};

use crate::play::{merge_missing_headers, unwrap_local_proxy};
use crate::{CoreError, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyTarget {
    pub url: String,
    pub headers: BTreeMap<String, String>,
}

struct State {
    token: String,
    targets: Mutex<BTreeMap<String, ProxyTarget>>,
    next_id: AtomicU64,
    client: Client,
    stop: AtomicBool,
    base: String,
}

/// A running loopback proxy. Dropping it stops the accept loop.
pub struct MediaProxy {
    state: Arc<State>,
    server: Arc<Server>,
    join: Option<JoinHandle<()>>,
    addr: std::net::SocketAddr,
}

fn random_token() -> String {
    let mut hasher = Sha256::new();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    hasher.update(nanos.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    let stack = &nanos as *const u128 as usize;
    hasher.update(stack.to_le_bytes());
    let mut out = hex::encode(hasher.finalize());
    out.truncate(32);
    out
}

impl MediaProxy {
    /// Starts the proxy on `127.0.0.1` with an OS-assigned port.
    pub fn start() -> Result<Self> {
        let server = Arc::new(
            Server::http("127.0.0.1:0")
                .map_err(|e| CoreError::Message(format!("proxy bind failed: {e}")))?,
        );
        let addr = server
            .server_addr()
            .to_ip()
            .ok_or_else(|| CoreError::Message("proxy did not bind an IP address".to_owned()))?;
        let token = random_token();
        let client = Client::builder()
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .build()?;
        let state = Arc::new(State {
            token: token.clone(),
            targets: Mutex::new(BTreeMap::new()),
            next_id: AtomicU64::new(1),
            client,
            stop: AtomicBool::new(false),
            base: format!("http://127.0.0.1:{}/{}", addr.port(), token),
        });
        let state_thread = state.clone();
        let server_thread = server.clone();
        let join = std::thread::Builder::new()
            .name("tvbox-media-proxy".to_owned())
            .spawn(move || {
                loop {
                    if state_thread.stop.load(Ordering::Relaxed) {
                        break;
                    }
                    match server_thread.recv_timeout(Duration::from_millis(100)) {
                        Ok(Some(request)) => {
                            if state_thread.stop.load(Ordering::Relaxed) {
                                break;
                            }
                            let st = state_thread.clone();
                            std::thread::spawn(move || handle_request(request, st));
                        }
                        Ok(None) => {}
                        Err(_) => break,
                    }
                }
            })
            .map_err(|e| CoreError::Message(format!("proxy thread: {e}")))?;
        Ok(Self {
            state,
            server,
            join: Some(join),
            addr,
        })
    }

    pub fn addr(&self) -> std::net::SocketAddr {
        self.addr
    }

    pub fn token(&self) -> &str {
        &self.state.token
    }

    pub fn base_url(&self) -> &str {
        &self.state.base
    }

    /// Registers a target URL + headers and returns its token-protected proxy URL.
    pub fn register(&self, target: ProxyTarget) -> String {
        let id = self.state.next_id.fetch_add(1, Ordering::Relaxed);
        let key = format!("{id}");
        self.state
            .targets
            .lock()
            .unwrap()
            .insert(key.clone(), target);
        format!("{}/media/{}", self.state.base, key)
    }

    pub fn proxy_url(&self, url: &str, mut headers: BTreeMap<String, String>) -> String {
        let mut target_url = url.to_owned();
        if let Some(unwrapped) = unwrap_local_proxy(url) {
            target_url = unwrapped.url;
            merge_missing_headers(&mut headers, &unwrapped.headers);
        }
        self.register(ProxyTarget {
            url: target_url,
            headers,
        })
    }

    pub fn target_count(&self) -> usize {
        self.state.targets.lock().unwrap().len()
    }
}

impl Drop for MediaProxy {
    fn drop(&mut self) {
        self.state.stop.store(true, Ordering::Relaxed);
        self.server.unblock();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn header_value(map: &HeaderMap, name: &str) -> Option<String> {
    map.get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

fn request_header(headers: &[Header], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|h| h.field.to_string().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str().to_owned())
}

fn forward_headers(target: &ProxyTarget, range: Option<&str>, accept: Option<&str>) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (k, v) in &target.headers {
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(v),
        ) {
            map.insert(name, value);
        }
    }
    if let Some(range) = range {
        if let Ok(value) = HeaderValue::from_str(range) {
            map.insert(reqwest::header::RANGE, value);
        }
    }
    if let Some(accept) = accept {
        if let Ok(value) = HeaderValue::from_str(accept) {
            map.insert(reqwest::header::ACCEPT, value);
        }
    }
    if !map.contains_key(reqwest::header::USER_AGENT) {
        map.insert(
            reqwest::header::USER_AGENT,
            HeaderValue::from_static("youngtv-media-proxy/1.0"),
        );
    }
    if !map.contains_key(reqwest::header::ACCEPT_ENCODING) {
        map.insert(
            reqwest::header::ACCEPT_ENCODING,
            HeaderValue::from_static("identity"),
        );
    }
    map
}

const MAX_PLAYLIST_BYTES: usize = 8 * 1024 * 1024;

fn looks_like_playlist_url(url: &str) -> bool {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    path.ends_with(".m3u8")
}

fn is_playlist_content_type(headers: &HeaderMap) -> bool {
    header_value(headers, "content-type")
        .map(|v| v.to_ascii_lowercase().contains("mpegurl"))
        .unwrap_or(false)
}

fn register_proxy_target(
    state: &State,
    base_url: &str,
    raw: &str,
    headers: &BTreeMap<String, String>,
) -> Option<String> {
    let abs = url::Url::parse(base_url).ok()?.join(raw).ok()?;
    let new_target = ProxyTarget {
        url: abs.to_string(),
        headers: headers.clone(),
    };
    let new_id = state.next_id.fetch_add(1, Ordering::Relaxed).to_string();
    state
        .targets
        .lock()
        .unwrap()
        .insert(new_id.clone(), new_target);
    Some(format!("{}/media/{}", state.base, new_id))
}

fn rewrite_uri(
    raw: &str,
    base_url: &str,
    headers: &BTreeMap<String, String>,
    state: &State,
) -> String {
    if let Some(unwrapped) = unwrap_local_proxy(raw) {
        let mut merged = headers.clone();
        merge_missing_headers(&mut merged, &unwrapped.headers);
        return register_proxy_target(state, base_url, &unwrapped.url, &merged)
            .unwrap_or_else(|| raw.to_owned());
    }
    register_proxy_target(state, base_url, raw, headers).unwrap_or_else(|| raw.to_owned())
}

fn rewrite_tag_line(
    line: &str,
    base_url: &str,
    headers: &BTreeMap<String, String>,
    state: &State,
) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(idx) = rest.find("URI=\"") {
        let marker_len = 5;
        let (before, after_marker) = rest.split_at(idx + marker_len);
        out.push_str(before);
        if let Some(end) = after_marker.find('"') {
            let raw = &after_marker[..end];
            out.push_str(&rewrite_uri(raw, base_url, headers, state));
            out.push('"');
            rest = &after_marker[end + 1..];
        } else {
            out.push_str(after_marker);
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

fn rewrite_playlist(
    body: &str,
    base_url: &str,
    headers: &BTreeMap<String, String>,
    state: &State,
) -> Vec<u8> {
    let mut out = String::with_capacity(body.len());
    for (i, raw_line) in body.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let (line, cr) = match raw_line.strip_suffix('\r') {
            Some(l) => (l, true),
            None => (raw_line, false),
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            out.push_str(line);
        } else if trimmed.starts_with('#') {
            out.push_str(&rewrite_tag_line(line, base_url, headers, state));
        } else {
            out.push_str(&rewrite_uri(trimmed, base_url, headers, state));
        }
        if cr {
            out.push('\r');
        }
    }
    out.into_bytes()
}

fn read_limited(
    prefix: &[u8],
    upstream: &mut ChunkReader,
    content_length: Option<usize>,
) -> std::result::Result<Vec<u8>, ()> {
    if content_length.is_some_and(|len| len > MAX_PLAYLIST_BYTES) {
        return Err(());
    }
    let mut buf = prefix.to_vec();
    if buf.len() > MAX_PLAYLIST_BYTES {
        return Err(());
    }
    let remaining = (MAX_PLAYLIST_BYTES - buf.len()) as u64 + 1;
    let mut rest = Vec::new();
    upstream
        .take(remaining)
        .read_to_end(&mut rest)
        .map_err(|_| ())?;
    if rest.len() as u64 >= remaining {
        return Err(());
    }
    buf.extend_from_slice(&rest);
    Ok(buf)
}

fn handle_request(request: tiny_http::Request, state: Arc<State>) {
    let url = request.url().to_owned();
    let method = request.method().clone();
    let is_head = method == tiny_http::Method::Head;
    let is_get = method == tiny_http::Method::Get;
    if !is_get && !is_head {
        let _ = request.respond(Response::from_string("method not allowed").with_status_code(405));
        return;
    }
    let path = url.split('?').next().unwrap_or("");
    let rest = path.strip_prefix('/').unwrap_or(path);
    let mut parts = rest.splitn(3, '/');
    let token = parts.next().unwrap_or("");
    let kind = parts.next().unwrap_or("");
    let id = parts.next().unwrap_or("");
    if token != state.token {
        let _ = request.respond(Response::from_string("not found").with_status_code(404));
        return;
    }
    if kind != "media" || id.is_empty() {
        let _ = request.respond(Response::from_string("not found").with_status_code(404));
        return;
    }
    let target = {
        let targets = state.targets.lock().unwrap();
        targets.get(id).cloned()
    };
    let Some(target) = target else {
        let _ = request.respond(Response::from_string("unknown media").with_status_code(404));
        return;
    };

    let range = request_header(request.headers(), "Range");
    let accept = request_header(request.headers(), "Accept");
    let req_method = if is_head {
        reqwest::Method::HEAD
    } else {
        reqwest::Method::GET
    };
    let headers = forward_headers(&target, range.as_deref(), accept.as_deref());
    let upstream = match state
        .client
        .request(req_method.clone(), &target.url)
        .headers(headers)
        .send()
    {
        Ok(resp) => resp,
        Err(error) => {
            log::warn!("proxy upstream error for {}: {error}", target.url);
            let body = format!("upstream error: {error}");
            let _ = request.respond(Response::from_string(body).with_status_code(502));
            return;
        }
    };
    let status = upstream.status();
    let upstream_headers = upstream.headers().clone();

    // Redirects keep going through the proxy so stored headers stay attached.
    if status.is_redirection() {
        let location = header_value(&upstream_headers, "location");
        let mut response = Response::empty(tiny_http::StatusCode::from(status.as_u16() as u16));
        if let Some(location) = location {
            let rewritten = register_proxy_target(&state, &target.url, &location, &target.headers)
                .unwrap_or(location);
            if let Ok(value) = HeaderValue::from_str(&rewritten) {
                response = response.with_header(
                    Header::from_bytes("Location", value.as_bytes()).expect("valid header"),
                );
            }
        }
        let _ = request.respond(response);
        return;
    }

    // HLS playlists: read (bounded) and rewrite every URI through the proxy.
    if is_get {
        let mut prefix = [0u8; 16];
        let mut filled = 0usize;
        let mut stream = ChunkReader(upstream);
        while filled < prefix.len() {
            match stream.read(&mut prefix[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(error) => {
                    let body = format!("upstream read error: {error}");
                    let _ = request.respond(Response::from_string(body).with_status_code(502));
                    return;
                }
            }
        }
        let prefix_bytes = prefix[..filled].to_vec();
        let playlist = is_playlist_content_type(&upstream_headers)
            || looks_like_playlist_url(&target.url)
            || prefix_bytes.starts_with(b"#EXTM3U");
        let code = tiny_http::StatusCode::from(status.as_u16() as u16);
        if playlist {
            let original_length = header_value(&upstream_headers, "content-length")
                .and_then(|v| v.parse::<usize>().ok());
            let bytes = match read_limited(&prefix_bytes, &mut stream, original_length) {
                Ok(bytes) => bytes,
                Err(()) => {
                    let _ = request
                        .respond(Response::from_string("playlist too large").with_status_code(502));
                    return;
                }
            };
            let text = String::from_utf8_lossy(&bytes);
            let rewritten = rewrite_playlist(&text, &target.url, &target.headers, &state);
            let mut response = Response::from_data(rewritten).with_status_code(code);
            if let Some(ct) = header_value(&upstream_headers, "content-type")
                && let Ok(header) = Header::from_bytes("Content-Type", ct.as_bytes())
            {
                response = response.with_header(header);
            }
            let _ = request.respond(response);
            return;
        }
        let mut out_headers: Vec<Header> = Vec::new();
        let passthrough = [
            "content-type",
            "content-length",
            "content-range",
            "accept-ranges",
            "last-modified",
            "etag",
            "cache-control",
            "content-disposition",
        ];
        for name in passthrough {
            if let Some(value) = header_value(&upstream_headers, name) {
                if let Ok(header) = Header::from_bytes(name.as_bytes(), value.as_bytes()) {
                    out_headers.push(header);
                }
            }
        }
        if !out_headers.iter().any(|h| h.field.equiv("Accept-Ranges")) {
            if let Ok(header) = Header::from_bytes("Accept-Ranges", "bytes") {
                out_headers.push(header);
            }
        }
        let content_length = header_value(&upstream_headers, "content-length")
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|_| status == StatusCode::OK || status == StatusCode::PARTIAL_CONTENT);
        let reader = PrefixedReader {
            prefix: std::io::Cursor::new(prefix_bytes),
            rest: stream,
        };
        let response = if let Some(len) = content_length {
            Response::new(code, out_headers, reader, Some(len), None)
        } else {
            Response::new(code, out_headers, reader, None, None)
        };
        let _ = request.respond(response);
        return;
    }

    let mut out_headers: Vec<Header> = Vec::new();
    let passthrough = [
        "content-type",
        "content-length",
        "content-range",
        "accept-ranges",
        "last-modified",
        "etag",
        "cache-control",
        "content-disposition",
    ];
    for name in passthrough {
        if let Some(value) = header_value(&upstream_headers, name) {
            if let Ok(header) = Header::from_bytes(name.as_bytes(), value.as_bytes()) {
                out_headers.push(header);
            }
        }
    }
    if !out_headers.iter().any(|h| h.field.equiv("Accept-Ranges")) {
        if let Ok(header) = Header::from_bytes("Accept-Ranges", "bytes") {
            out_headers.push(header);
        }
    }
    let code = tiny_http::StatusCode::from(status.as_u16() as u16);
    let _ = request.respond(Response::new(
        code,
        out_headers,
        std::io::empty(),
        Some(0),
        None,
    ));
}

/// Wraps a blocking reqwest response as a `Read` for tiny_http streaming.
struct ChunkReader(reqwest::blocking::Response);

impl Read for ChunkReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

/// Streams already-read prefix bytes, then the rest of the upstream body.
struct PrefixedReader {
    prefix: std::io::Cursor<Vec<u8>>,
    rest: ChunkReader,
}

impl Read for PrefixedReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.prefix.read(buf)?;
        if n > 0 {
            return Ok(n);
        }
        self.rest.read(buf)
    }
}
