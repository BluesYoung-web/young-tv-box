//! Play URL splitting and parse resolution (`type 1` JSON interface and
//! `type 0` WebView sniffing placeholder).

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::Result;
use crate::config::Parse;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Episode {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PlaySource {
    pub flag: String,
    pub episodes: Vec<Episode>,
}

/// Splits `vod_play_from`/`vod_play_url` into sources and episodes.
///
/// Sources are separated by `$$$`, episodes by `#`, and each episode is
/// `name$url` (a missing `$` keeps the whole item as the URL).
pub fn parse_play_sources(vod_play_from: &str, vod_play_url: &str) -> Vec<PlaySource> {
    let flags: Vec<&str> = vod_play_from.split("$$$").collect();
    let groups: Vec<&str> = vod_play_url.split("$$$").collect();
    let count = flags.len().max(groups.len());
    let mut sources = Vec::new();
    for i in 0..count {
        let flag = flags
            .get(i)
            .map(|s| s.trim().to_owned())
            .unwrap_or_default();
        let group = groups.get(i).copied().unwrap_or("").trim();
        let mut episodes = Vec::new();
        for raw in group.split('#') {
            let raw = raw.trim();
            if raw.is_empty() {
                continue;
            }
            let (name, url) = match raw.split_once('$') {
                Some((name, url)) => (name.trim().to_owned(), url.trim().to_owned()),
                None => (String::new(), raw.to_owned()),
            };
            if url.is_empty() {
                continue;
            }
            episodes.push(Episode { name, url });
        }
        if !flag.is_empty() || !episodes.is_empty() {
            sources.push(PlaySource { flag, episodes });
        }
    }
    sources
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParseKind {
    WebView = 0,
    Json = 1,
}

impl ParseKind {
    pub fn from_u32(v: u32) -> Self {
        if v == 1 { Self::Json } else { Self::WebView }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum ResolvedPlay {
    Direct {
        url: String,
        headers: BTreeMap<String, String>,
    },
    WebView {
        page_url: String,
        inject_js: String,
    },
    Unsupported {
        reason: String,
    },
}

/// Deterministic suffix check: does `url` point directly at a media path?
/// Ignores query and fragment, case-insensitively.
pub fn looks_direct_media(url: &str) -> bool {
    const EXTENSIONS: &[&str] = &[
        ".m3u8", ".m3u", ".mp4", ".flv", ".mkv", ".ts", ".mov", ".m4v",
    ];
    let lower = url.to_ascii_lowercase();
    let path = lower.split(['?', '#']).next().unwrap_or("");
    EXTENSIONS.iter().any(|ext| path.ends_with(ext))
}

pub fn match_parse<'a>(flag: &str, parses: &'a [Parse]) -> Option<&'a Parse> {
    let flag = flag.trim();
    if flag.is_empty() {
        return None;
    }
    parses
        .iter()
        .find(|p| p.name.trim().eq_ignore_ascii_case(flag))
}

fn build_parse_url(parse_url: &str, input: &str) -> String {
    let parse_url = parse_url.trim();
    if parse_url.contains("$url") {
        return parse_url.replace("$url", input);
    }
    if parse_url.contains("{url}") {
        return parse_url.replace("{url}", input);
    }
    if parse_url.ends_with('=') || parse_url.ends_with('?') || parse_url.ends_with('/') {
        format!("{parse_url}{input}")
    } else if parse_url.contains("?") {
        format!("{parse_url}&url={input}")
    } else {
        format!("{parse_url}{input}")
    }
}

fn headers_from_value(value: Option<&serde_json::Value>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    match value {
        Some(serde_json::Value::Object(obj)) => {
            for (k, v) in obj {
                let s = match v {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Null => continue,
                    other => other.to_string(),
                };
                out.insert(k.clone(), s);
            }
        }
        Some(serde_json::Value::String(s)) => {
            if let Ok(serde_json::Value::Object(obj)) = serde_json::from_str::<serde_json::Value>(s)
            {
                for (k, v) in obj {
                    if let serde_json::Value::String(s) = v {
                        out.insert(k, s);
                    }
                }
            }
        }
        _ => {}
    }
    out
}

fn parse_ext_headers(raw: &str) -> BTreeMap<String, String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return BTreeMap::new();
    };
    if value.get("header").is_some() {
        headers_from_value(value.get("header"))
    } else {
        headers_from_value(Some(&value))
    }
}

/// Resolves a play URL through a matched parse definition.
///
/// `type == 1` calls the JSON interface; `type == 0` returns a WebView sniff
/// request for the UI (with a small inject script).
pub fn resolve_parse(parse: &Parse, input_url: &str, client: &Client) -> Result<ResolvedPlay> {
    match ParseKind::from_u32(parse.kind) {
        ParseKind::WebView => Ok(ResolvedPlay::WebView {
            page_url: input_url.to_owned(),
            inject_js: r#"
(function () {
  function report(url) {
    if (window.nsh && window.nsh.postMessage) window.nsh.postMessage(JSON.stringify({type: "media", url: url}));
  }
  const origOpen = XMLHttpRequest.prototype.open;
  const origSend = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.open = function (method, url) { this.__youngtvUrl = url; return origOpen.apply(this, arguments); };
  XMLHttpRequest.prototype.send = function () {
    this.addEventListener("load", function () {
      try {
        const data = JSON.parse(this.responseText);
        const url = data && (data.url || data.data && data.data.url);
        if (url) report(url);
      } catch (e) {}
    });
    return origSend.apply(this, arguments);
  };
  const origFetch = window.fetch;
  if (origFetch) {
    window.fetch = function () {
      return origFetch.apply(this, arguments).then(function (resp) {
        resp.clone().text().then(function (text) {
          try { const d = JSON.parse(text); if (d && d.url) report(d.url); } catch (e) {}
        }).catch(function () {});
        return resp;
      });
    };
  }
})();
"#
            .to_owned(),
        }),
        ParseKind::Json => {
            if parse.url.trim().is_empty() {
                return Ok(ResolvedPlay::Unsupported {
                    reason: "parse has empty url".to_owned(),
                });
            }
            let request_url = build_parse_url(&parse.url, input_url);
            let mut headers = parse_ext_headers(&parse.ext);
            headers.entry("User-Agent".to_owned()).or_insert_with(|| "okhttp/3.12.0".to_owned());
            let mut req = client.get(&request_url);
            for (k, v) in &headers {
                req = req.header(k, v);
            }
            let response = req.send()?;
            let status = response.status();
            let body = response.text()?;
            if !status.is_success() {
                return Ok(ResolvedPlay::Unsupported {
                    reason: format!("parse JSON HTTP {}: {}", status.as_u16(), body.chars().take(160).collect::<String>()),
                });
            }
            let trimmed = body.trim();
            let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) else {
                return Ok(ResolvedPlay::Unsupported {
                    reason: format!("parse JSON invalid: {}", trimmed.chars().take(160).collect::<String>()),
                });
            };
            let url = value
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            let nested_parse = value
                .get("parse")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            if url.is_empty() {
                return Ok(ResolvedPlay::Unsupported {
                    reason: "parse JSON has no url".to_owned(),
                });
            }
            if nested_parse == 1 {
                return Ok(ResolvedPlay::Unsupported {
                    reason: "parse returned parse=1 (nested parse chain)".to_owned(),
                });
            }
            Ok(ResolvedPlay::Direct {
                url,
                headers: headers_from_value(value.get("header")),
            })
        }
    }
}

/// Result of unwrapping a spider's loopback proxy URL.
///
/// TVBox spiders append proxy requests such as
/// `http://127.0.0.1:-1/proxy?do=m3u8&url=<encoded>&seg=1` or a poster wrapper
/// with `do=dnsPic&url=<encoded>&referer=<encoded>`. The loopback port is only
/// meaningful inside the Android app; here the inner URL is the real media and
/// query parameters carry any required headers.
pub struct UnwrappedProxy {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

fn strip_http_scheme(raw: &str) -> Option<&str> {
    if raw
        .get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
    {
        return raw.get(7..);
    }
    if raw
        .get(..8)
        .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
    {
        return raw.get(8..);
    }
    None
}

fn parse_local_proxy_wrapper(raw: &str) -> Option<UnwrappedProxy> {
    let rest = strip_http_scheme(raw.trim())?;
    let slash = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..slash];
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = if host_port.starts_with('[') {
        host_port
            .strip_prefix('[')
            .and_then(|s| s.split_once(']'))
            .map(|(h, _)| h)
            .unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    if !(host.eq_ignore_ascii_case("127.0.0.1")
        || host.eq_ignore_ascii_case("localhost")
        || host == "::1")
    {
        return None;
    }
    let remainder = &rest[slash..];
    let query_start = remainder.find('?');
    let path_end = query_start.unwrap_or_else(|| remainder.find('#').unwrap_or(remainder.len()));
    let path = &remainder[..path_end];
    if path != "/proxy" && !path.trim_end_matches('/').ends_with("/proxy") {
        return None;
    }
    let query = query_start.map(|i| &remainder[i + 1..]).unwrap_or("");
    let query = query.split('#').next().unwrap_or(query);
    if query.is_empty() {
        return None;
    }
    let mut inner = None;
    let mut headers = Vec::new();
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match key.to_ascii_lowercase().as_str() {
            "url" => {
                if inner.is_none() && !value.trim().is_empty() {
                    inner = Some(value.trim().to_owned());
                }
            }
            "referer" | "referrer" => {
                if !value.trim().is_empty() {
                    headers.push(("Referer".to_owned(), value.trim().to_owned()));
                }
            }
            "ua" | "user-agent" => {
                if !value.trim().is_empty() {
                    headers.push(("User-Agent".to_owned(), value.trim().to_owned()));
                }
            }
            "header" | "headers" => {
                if let Ok(serde_json::Value::Object(obj)) =
                    serde_json::from_str::<serde_json::Value>(&value)
                {
                    for (k, v) in obj {
                        if let serde_json::Value::String(v) = v {
                            headers.push((k, v));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let url = inner?;
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return None;
    }
    Some(UnwrappedProxy { url, headers })
}

/// Unwraps a loopback spider proxy URL to its inner media URL and query headers.
/// Nested wrappers are followed a bounded number of times.
pub fn unwrap_local_proxy(raw: &str) -> Option<UnwrappedProxy> {
    let mut current = raw.trim().to_owned();
    let mut headers = Vec::new();
    let mut changed = false;
    for _ in 0..4 {
        let Some(parsed) = parse_local_proxy_wrapper(&current) else {
            break;
        };
        changed = true;
        headers.extend(parsed.headers);
        current = parsed.url;
    }
    if changed {
        Some(UnwrappedProxy {
            url: current,
            headers,
        })
    } else {
        None
    }
}

/// Inserts query-derived headers only when the target headers do not already
/// define that header case-insensitively.
pub fn merge_missing_headers(dst: &mut BTreeMap<String, String>, src: &[(String, String)]) {
    for (key, value) in src {
        if !dst
            .keys()
            .any(|existing| existing.eq_ignore_ascii_case(key))
        {
            dst.insert(key.clone(), value.clone());
        }
    }
}
