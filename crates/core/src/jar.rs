//! Spider jar spec parsing, download, md5 verification, zip-offset detection
//! and content-addressed cache keyed by sha256 + unpacker version.

use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use md5::{Digest as _, Md5};
use reqwest::blocking::Client;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::{CoreError, Result};

/// User-Agent ladder; the first entry is the fixed starting point.
pub const UA_LADDER: &[&str] = &[
    "okhttp/3.12.0",
    "Dalvik/2.1.0 (Linux; U; Android 11; Pixel 5 Build/RQ3A.210805.001.A1)",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Safari/537.36",
];

/// Builds the shared blocking HTTP client used for config and spider fetches.
pub fn http_client(timeout: Duration) -> Result<Client> {
    Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::limited(8))
        .build()
        .map_err(CoreError::from)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpiderSpec {
    pub url: String,
    pub md5: Option<String>,
}

/// Splits `url[;md5;hash]` into its URL and optional expected md5.
pub fn parse_spider_spec(spec: &str) -> SpiderSpec {
    let spec = spec.trim();
    if let Some((url, rest)) = spec.split_once(";md5;") {
        SpiderSpec {
            url: url.trim().to_owned(),
            md5: Some(rest.trim().to_ascii_lowercase()),
        }
    } else {
        SpiderSpec {
            url: spec.to_owned(),
            md5: None,
        }
    }
}

/// Resolves a possibly relative spider/config jar URL against the config URL.
pub fn resolve_spec_url(url: &str, base_url: &str) -> Result<String> {
    let url = url.trim();
    if url.starts_with("http://") || url.starts_with("https://") {
        return Ok(url.to_owned());
    }
    if let Some(rest) = url.strip_prefix("//") {
        return Ok(format!("https://{rest}"));
    }
    let base = url::Url::parse(base_url)?;
    let joined = base.join(url)?;
    Ok(joined.to_string())
}

/// Finds the first offset where a valid ZIP archive starts (skips JPEG/other prefixes).
pub fn find_zip_offset(bytes: &[u8]) -> Option<usize> {
    let sig = [b'P', b'K', 0x03, 0x04];
    let mut from = 0usize;
    while let Some(pos) = find_bytes(&bytes[from..], &sig) {
        let offset = from + pos;
        if zip::ZipArchive::new(Cursor::new(&bytes[offset..])).is_ok() {
            return Some(offset);
        }
        from = offset + 4;
        if from >= bytes.len() {
            break;
        }
    }
    None
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

pub fn md5_hex(bytes: &[u8]) -> String {
    let mut hasher = Md5::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub fn zip_entries(bytes: &[u8]) -> std::result::Result<Vec<String>, zip::result::ZipError> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut names = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        names.push(archive.by_index(i)?.name().to_owned());
    }
    Ok(names)
}

pub fn is_zip(bytes: &[u8]) -> bool {
    find_zip_offset(bytes).is_some()
}

/// Reads a whole ZIP entry by name (returns None if missing).
pub fn read_zip_entry(bytes: &[u8], name: &str) -> Result<Option<Vec<u8>>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.name() == name {
            let mut out = Vec::new();
            entry.read_to_end(&mut out)?;
            return Ok(Some(out));
        }
    }
    Ok(None)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JarArtifact {
    pub requested: String,
    pub resolved_url: String,
    pub expected_md5: Option<String>,
    pub actual_md5: String,
    pub raw_len: usize,
    pub stored_len: usize,
    pub zip_offset: usize,
    pub sha256: String,
    pub cache_path: String,
    pub from_cache: bool,
    pub fetched_at: u64,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn build_headers(headers: &[(String, String)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (k, v) in headers {
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(v),
        ) {
            map.insert(name, value);
        }
    }
    map
}

fn canonical_header_name(name: &str) -> Option<&'static str> {
    if name.eq_ignore_ascii_case("referer") || name.eq_ignore_ascii_case("referrer") {
        Some("Referer")
    } else if name.eq_ignore_ascii_case("user-agent") {
        Some("User-Agent")
    } else if name.eq_ignore_ascii_case("origin") {
        Some("Origin")
    } else if name.eq_ignore_ascii_case("cookie") {
        Some("Cookie")
    } else if name.eq_ignore_ascii_case("accept") {
        Some("Accept")
    } else if name.eq_ignore_ascii_case("accept-language") {
        Some("Accept-Language")
    } else {
        None
    }
}

fn header_suffix_at(raw: &str, at: usize) -> Option<(usize, &'static str)> {
    if !raw[at..].starts_with('@') {
        return None;
    }
    let rest = &raw[at + 1..];
    let eq = rest.find('=')?;
    let name = canonical_header_name(&rest[..eq])?;
    Some((eq, name))
}

/// Splits TVBox's decorated media URL form
/// `https://host/pic.jpg@Referer=https://ref/@User-Agent=...` into the real
/// URL and headers. Plain URLs (including `@` in paths or userinfo) are left
/// alone unless a known header key follows the `@`.
pub fn split_url_headers(raw: &str) -> (String, Vec<(String, String)>) {
    let raw = raw.trim();
    let mut first = None;
    let mut cursor = 0;
    while let Some(rel) = raw[cursor..].find('@') {
        let at = cursor + rel;
        if header_suffix_at(raw, at).is_some() {
            first = Some(at);
            break;
        }
        cursor = at + 1;
    }
    let Some(start) = first else {
        return (raw.to_owned(), Vec::new());
    };

    let mut headers = Vec::new();
    let mut pos = start;
    while pos < raw.len() {
        let Some((eq, name)) = header_suffix_at(raw, pos) else {
            break;
        };
        let value_start = pos + 1 + eq + 1;
        let mut next = None;
        let mut scan = value_start;
        while let Some(rel) = raw[scan..].find('@') {
            let at = scan + rel;
            if header_suffix_at(raw, at).is_some() {
                next = Some(at);
                break;
            }
            scan = at + 1;
        }
        let end = next.unwrap_or(raw.len());
        headers.push((name.to_owned(), raw[value_start..end].trim().to_owned()));
        pos = end;
    }
    (raw[..start].trim().to_owned(), headers)
}

/// Fetches a URL, trying the UA ladder when the first UA is refused (400/403/406/429).
/// An explicit `User-Agent` in `headers` takes precedence over the ladder.
pub fn get_bytes_with_ua(
    client: &Client,
    url: &str,
    headers: &[(String, String)],
    max_bytes: usize,
) -> Result<(Vec<u8>, String, Option<String>)> {
    let explicit_ua = headers
        .iter()
        .rev()
        .find(|(k, _)| k.eq_ignore_ascii_case("user-agent"))
        .map(|(_, v)| v.clone());
    let attempts = if explicit_ua.is_some() {
        &UA_LADDER[..1]
    } else {
        UA_LADDER
    };
    let mut last_error = None;
    for ua in attempts {
        let effective_ua = explicit_ua.as_deref().unwrap_or(ua);
        let mut map = build_headers(headers);
        map.insert(
            reqwest::header::USER_AGENT,
            HeaderValue::from_str(effective_ua)
                .unwrap_or_else(|_| HeaderValue::from_str(ua).expect("static UA header")),
        );
        let response = client.get(url).headers(map).send();
        match response {
            Ok(resp) => {
                let status = resp.status();
                if status.is_success() {
                    let mut body = Vec::new();
                    resp.take(max_bytes as u64 + 1).read_to_end(&mut body)?;
                    if body.len() > max_bytes {
                        return Err(CoreError::Message(format!(
                            "response exceeds max size {max_bytes} bytes for {url}"
                        )));
                    }
                    return Ok((body, effective_ua.to_owned(), None));
                }
                let content_type = resp
                    .headers()
                    .get(reqwest::header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned);
                let retryable = matches!(status.as_u16(), 400 | 403 | 406 | 429);
                last_error = Some(format!(
                    "HTTP {} for {url} (UA {effective_ua}{})",
                    status.as_u16(),
                    content_type
                        .as_deref()
                        .map(|c| format!(", content-type {c}"))
                        .unwrap_or_default()
                ));
                if !retryable {
                    break;
                }
            }
            Err(e) => {
                last_error = Some(format!("request {url} failed: {e}"));
            }
        }
    }
    Err(CoreError::Message(
        last_error.unwrap_or_else(|| format!("request failed: {url}")),
    ))
}

/// Downloads (or reuses cached) spider jar; verifies `;md5;` and normalizes ZIP offset.
pub fn fetch_spider_jar(
    spec: &str,
    base_url: &str,
    cache_dir: &Path,
    unpacker_version: &str,
    client: &Client,
    headers: &[(String, String)],
    max_bytes: usize,
) -> Result<JarArtifact> {
    let parsed = parse_spider_spec(spec);
    let resolved_url = resolve_spec_url(&parsed.url, base_url)?;
    let jars_dir = cache_dir.join("spider-jars");
    fs::create_dir_all(&jars_dir)?;

    // md5-addressed cache can be reused before any network request.
    if let Some(md5) = &parsed.md5 {
        let cached = jars_dir.join(format!("md5-{md5}-{unpacker_version}.zip"));
        let meta_path = jars_dir.join(format!("md5-{md5}-{unpacker_version}.json"));
        if cached.is_file() {
            let bytes = fs::read(&cached)?;
            let sha = sha256_hex(&bytes);
            let meta: Option<JarArtifact> = fs::read_to_string(&meta_path)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok());
            if let Some(mut meta) = meta {
                if meta.sha256 == sha && is_zip(&bytes) {
                    meta.cache_path = cached.to_string_lossy().into_owned();
                    meta.from_cache = true;
                    meta.requested = spec.to_owned();
                    meta.resolved_url = resolved_url.clone();
                    return Ok(meta);
                }
            }
        }
    }

    let (raw, _ua, _) = get_bytes_with_ua(client, &resolved_url, headers, max_bytes)?;
    let actual_md5 = md5_hex(&raw);
    if let Some(expected) = &parsed.md5 {
        if *expected != actual_md5 {
            return Err(CoreError::Message(format!(
                "spider md5 mismatch for {resolved_url}: expected {expected}, got {actual_md5} ({} bytes)",
                raw.len()
            )));
        }
    }
    let zip_offset = find_zip_offset(&raw).ok_or_else(|| {
        CoreError::Message(format!(
            "downloaded spider is not a zip archive: {resolved_url} ({} bytes, head={})",
            raw.len(),
            hex::encode(&raw[..raw.len().min(16)])
        ))
    })?;
    let stored = &raw[zip_offset..];
    let sha256 = sha256_hex(stored);
    let cache_path = if let Some(md5) = &parsed.md5 {
        jars_dir.join(format!("md5-{md5}-{unpacker_version}.zip"))
    } else {
        jars_dir.join(format!("sha256-{sha256}-{unpacker_version}.zip"))
    };
    fs::write(&cache_path, stored)?;
    let artifact = JarArtifact {
        requested: spec.to_owned(),
        resolved_url,
        expected_md5: parsed.md5.clone(),
        actual_md5,
        raw_len: raw.len(),
        stored_len: stored.len(),
        zip_offset,
        sha256,
        cache_path: cache_path.to_string_lossy().into_owned(),
        from_cache: false,
        fetched_at: now_secs(),
    };
    if let Some(md5) = &parsed.md5 {
        let meta_path = jars_dir.join(format!("md5-{md5}-{unpacker_version}.json"));
        let _ = fs::write(
            &meta_path,
            serde_json::to_string_pretty(&artifact).unwrap_or_default(),
        );
    }
    Ok(artifact)
}

/// Returns cached artifact metadata path for diagnostics/tests.
pub fn jar_cache_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join("spider-jars")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn splits_tvbox_decorated_url_headers() {
        let raw = "https://img.example.test/poster.jpg@Referer=https://api.example.test/@User-Agent=Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/110.0.0.0 Safari/537.36";
        let (url, headers) = split_url_headers(raw);
        assert_eq!(url, "https://img.example.test/poster.jpg");
        assert_eq!(headers.len(), 2);
        assert_eq!(
            headers[0],
            ("Referer".to_owned(), "https://api.example.test/".to_owned())
        );
        assert!(
            headers[1].0 == "User-Agent" && headers[1].1.contains("Chrome/110.0.0.0 Safari/537.36")
        );
    }

    #[test]
    fn leaves_plain_urls_and_referrer_alias_alone_or_canonical() {
        let (url, headers) = split_url_headers("https://cdn.test/a@2x.jpg?x=1");
        assert_eq!(url, "https://cdn.test/a@2x.jpg?x=1");
        assert!(headers.is_empty());

        let (url, headers) = split_url_headers("https://cdn.test/a.jpg@Referrer=https://ref.test/");
        assert_eq!(url, "https://cdn.test/a.jpg");
        assert_eq!(
            headers,
            vec![("Referer".to_owned(), "https://ref.test/".to_owned())]
        );
    }

    #[test]
    fn explicit_user_agent_is_not_overwritten_by_ladder() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = server.server_addr().to_ip().unwrap();
        let handle = thread::spawn(move || {
            let request = server.recv().unwrap();
            let header = |name: &str| {
                request
                    .headers()
                    .iter()
                    .find(|h| h.field.to_string().eq_ignore_ascii_case(name))
                    .map(|h| h.value.as_str().to_owned())
                    .unwrap_or_default()
            };
            let ua = header("User-Agent");
            let referer = header("Referer");
            let ok = ua == "CustomUA/1.0" && referer == "https://api.example.test/";
            let response = if ok {
                tiny_http::Response::from_string("poster")
            } else {
                tiny_http::Response::from_string("bad").with_status_code(418)
            };
            let _ = request.respond(response);
            (ua, referer)
        });

        let client = http_client(Duration::from_secs(5)).unwrap();
        let headers = vec![
            ("Referer".to_owned(), "https://api.example.test/".to_owned()),
            ("User-Agent".to_owned(), "CustomUA/1.0".to_owned()),
        ];
        let (bytes, ua, _) =
            get_bytes_with_ua(&client, &format!("http://{addr}/pic.jpg"), &headers, 1024).unwrap();
        assert_eq!(bytes, b"poster");
        assert_eq!(ua, "CustomUA/1.0");
        assert_eq!(
            handle.join().unwrap(),
            (
                "CustomUA/1.0".to_owned(),
                "https://api.example.test/".to_owned()
            )
        );
    }
}
