//! TVBox configuration decoding and parsing.
//!
//! Decode order: direct JSON/JSON5, comment-stripped JSON, base64 segments
//! (longest, then last), JPEG-tail base64 after `**`, and plain hex. Every
//! failure reports content kind, size and a head preview.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as B64, STANDARD_NO_PAD as B64_NO_PAD};
use serde::Serialize;
use serde_json::Value;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("unrecognized config payload ({format}): {diagnostic}")]
    Unrecognized { format: String, diagnostic: String },
    #[error("invalid config JSON: {0}")]
    Json(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConfigFormat {
    Json,
    Json5,
    JsonWithComments,
    Base64,
    JpegTailBase64,
    Hex,
}

impl fmt::Display for ConfigFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Json => "json",
            Self::Json5 => "json5",
            Self::JsonWithComments => "json-comments",
            Self::Base64 => "base64",
            Self::JpegTailBase64 => "jpeg-tail-base64",
            Self::Hex => "hex",
        })
    }
}

/// Result of decoding a config payload before JSON parsing.
#[derive(Debug, Clone)]
pub struct DecodedConfig {
    pub text: String,
    pub format: ConfigFormat,
}

/// Diagnostic snapshot attached to parse failures and shown in the UI.
#[derive(Debug, Clone, Serialize)]
pub struct ConfigDiagnostics {
    pub format: String,
    pub size: usize,
    pub head_hex: String,
    pub head_preview: String,
    pub detail: String,
}

fn head_hex(bytes: &[u8], n: usize) -> String {
    hex::encode(&bytes[..bytes.len().min(n)])
}

fn head_preview(bytes: &[u8], n: usize) -> String {
    let slice = &bytes[..bytes.len().min(n)];
    String::from_utf8_lossy(slice)
        .chars()
        .map(|c| if c.is_control() { '.' } else { c })
        .collect()
}

pub fn sniff_content_type(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.starts_with(b"PK\x03\x04") {
        "application/zip"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)])
            .trim_start()
            .to_ascii_lowercase();
        if head.starts_with("<!doctype html") || head.starts_with("<html") || head.contains("<html")
        {
            "text/html"
        } else if head.starts_with('{') || head.starts_with('[') {
            "application/json?"
        } else {
            "application/octet-stream"
        }
    }
}

fn diagnostic(bytes: &[u8], detail: impl Into<String>) -> ConfigDiagnostics {
    ConfigDiagnostics {
        format: sniff_content_type(bytes).to_owned(),
        size: bytes.len(),
        head_hex: head_hex(bytes, 80),
        head_preview: head_preview(bytes, 80),
        detail: detail.into(),
    }
}

fn bytes_to_text(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    text.to_owned()
}

/// Tries `serde_json`, then JSON5 (which also accepts comments and trailing commas).
fn parse_object(text: &str) -> std::result::Result<(Value, ConfigFormat), ConfigError> {
    let trimmed = text.trim();
    if !trimmed.starts_with('{') {
        return Err(ConfigError::Json(format!(
            "payload does not start with '{{': {:?}",
            trimmed.chars().take(40).collect::<String>()
        )));
    }
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        if value.is_object() {
            return Ok((value, ConfigFormat::Json));
        }
    }
    if let Ok(value) = json5::from_str::<Value>(trimmed) {
        if value.is_object() {
            let format =
                if trimmed.contains("//") || trimmed.contains("/*") || trimmed.contains(',') {
                    ConfigFormat::Json5
                } else {
                    ConfigFormat::Json5
                };
            return Ok((value, format));
        }
    }
    Err(ConfigError::Json(format!(
        "not valid JSON/JSON5: {:?}",
        trimmed.chars().take(80).collect::<String>()
    )))
}

/// String-aware removal of `//` and `/* */` comments.
pub fn strip_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut quote: Option<char> = None;
    let mut escape = false;
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            out.push(c);
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
            out.push(c);
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

fn decode_base64_loose(s: &str) -> Option<Vec<u8>> {
    let compact: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        return None;
    }
    if let Ok(bytes) = B64.decode(&compact) {
        return Some(bytes);
    }
    let unpadded = compact.trim_end_matches('=');
    B64_NO_PAD.decode(unpadded).ok()
}

fn try_base64_json(segment: &str) -> Option<(Value, String)> {
    let bytes = decode_base64_loose(segment)?;
    let text = bytes_to_text(&bytes);
    let trimmed = text.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    parse_object(trimmed)
        .ok()
        .map(|(value, _)| (value, trimmed.to_owned()))
}

fn base64_runs(raw: &str) -> Vec<(usize, &str)> {
    let bytes = raw.as_bytes();
    let mut runs = Vec::new();
    let mut start = None;
    for (i, &b) in bytes.iter().enumerate() {
        let is_b64 = b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=');
        if is_b64 {
            if start.is_none() {
                start = Some(i);
            }
        } else if let Some(s) = start.take() {
            if i - s >= 32 {
                runs.push((s, &raw[s..i]));
            }
        }
    }
    if let Some(s) = start {
        if bytes.len() - s >= 32 {
            runs.push((s, &raw[s..]));
        }
    }
    runs
}

fn try_jpeg_tail(raw: &str) -> Option<(Value, String)> {
    let marker = raw.rfind("**")?;
    let tail = &raw[marker + 2..];
    let cleaned: String = tail
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))
        .collect();
    if cleaned.len() < 16 {
        return None;
    }
    try_base64_json(&cleaned)
}

fn try_hex(raw: &str) -> Option<(Value, String)> {
    let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.len() < 64
        || compact.len() % 2 != 0
        || !compact.chars().all(|c| c.is_ascii_hexdigit())
    {
        return None;
    }
    let bytes = hex::decode(&compact).ok()?;
    let text = bytes_to_text(&bytes);
    let trimmed = text.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    parse_object(trimmed)
        .ok()
        .map(|(value, _)| (value, trimmed.to_owned()))
}

/// Decodes a config payload into a JSON object using the documented fallback chain.
pub fn decode_value(bytes: &[u8]) -> std::result::Result<(Value, DecodedConfig), ConfigError> {
    let raw = bytes_to_text(bytes);
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ConfigError::Unrecognized {
            format: "empty".to_owned(),
            diagnostic: serde_json::to_string(&diagnostic(bytes, "empty payload"))
                .unwrap_or_default(),
        });
    }

    // 1. Direct JSON/JSON5.
    if trimmed.starts_with('{') {
        if let Ok((value, format)) = parse_object(trimmed) {
            return Ok((
                value,
                DecodedConfig {
                    text: trimmed.to_owned(),
                    format,
                },
            ));
        }
    }

    // 2. Comments stripped (and JSON5 fallback).
    if raw.contains("//") || raw.contains("/*") {
        let stripped = strip_comments(&raw);
        if let Ok((value, _)) = parse_object(&stripped) {
            return Ok((
                value,
                DecodedConfig {
                    text: stripped.trim().to_owned(),
                    format: ConfigFormat::JsonWithComments,
                },
            ));
        }
    }

    // 3. JPEG tail after `**` (reported distinctly from a bare base64 body).
    if raw.contains("**") {
        if let Some((value, text)) = try_jpeg_tail(&raw) {
            return Ok((
                value,
                DecodedConfig {
                    text,
                    format: ConfigFormat::JpegTailBase64,
                },
            ));
        }
    }

    // 4. Base64 segments: longest first, then last.
    let mut runs = base64_runs(&raw);
    runs.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(b.0.cmp(&a.0)));
    for (_, run) in runs {
        if let Some((value, text)) = try_base64_json(run) {
            return Ok((
                value,
                DecodedConfig {
                    text,
                    format: ConfigFormat::Base64,
                },
            ));
        }
    }

    // 5. Plain hex.
    if let Some((value, text)) = try_hex(&raw) {
        return Ok((
            value,
            DecodedConfig {
                text,
                format: ConfigFormat::Hex,
            },
        ));
    }

    let diag = diagnostic(
        bytes,
        format!(
            "no decode path produced a JSON object (head={:?})",
            head_preview(bytes, 48)
        ),
    );
    Err(ConfigError::Unrecognized {
        format: diag.format.clone(),
        diagnostic: serde_json::to_string(&diag).unwrap_or_default(),
    })
}

/// Decodes a config payload without requiring any particular schema.
pub fn decode_config(bytes: &[u8]) -> std::result::Result<DecodedConfig, ConfigError> {
    decode_value(bytes).map(|(_, decoded)| decoded)
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Site {
    pub key: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: u32,
    pub api: String,
    pub searchable: u32,
    #[serde(rename = "quickSearch")]
    pub quick_search: bool,
    pub filter: bool,
    pub ext: String,
    pub jar: Option<String>,
    #[serde(rename = "playerType")]
    pub player_type: u32,
    pub hide: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SiteKind {
    JavaSpider,
    JsSpider,
    Xml,
    RemoteApi,
    Other,
}

impl Site {
    pub fn site_kind(&self) -> SiteKind {
        if self.api.starts_with("csp_") {
            return SiteKind::JavaSpider;
        }
        if self.api.starts_with("js_") || self.api.contains("drpy") {
            return SiteKind::JsSpider;
        }
        if self.kind == 3 && (self.jar.is_some() || !self.api.is_empty()) {
            return SiteKind::JavaSpider;
        }
        if self.kind == 1 {
            return SiteKind::Xml;
        }
        if self.kind == 2 {
            return SiteKind::RemoteApi;
        }
        SiteKind::Other
    }

    pub fn is_java(&self) -> bool {
        self.site_kind() == SiteKind::JavaSpider && self.api.starts_with("csp_")
    }

    pub fn is_js(&self) -> bool {
        self.site_kind() == SiteKind::JsSpider
    }

    /// Jar spec for this site: its own `jar`, else the config's global `spider`.
    pub fn jar_spec<'a>(&'a self, config: &'a Config) -> Option<&'a str> {
        match self.jar.as_deref() {
            Some(j) if !j.trim().is_empty() => Some(j),
            _ => config.spider.as_deref().filter(|s| !s.trim().is_empty()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Parse {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: u32,
    pub url: String,
    pub ext: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Rule {
    pub name: String,
    pub hosts: Vec<String>,
    pub regex: Vec<String>,
    pub filter: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct SiteStats {
    pub total: usize,
    pub java: usize,
    pub js: usize,
    pub xml: usize,
    pub remote_api: usize,
    pub other: usize,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Config {
    pub sites: Vec<Site>,
    pub parses: Vec<Parse>,
    pub flags: Vec<String>,
    pub rules: Vec<Rule>,
    pub headers: BTreeMap<String, String>,
    pub spider: Option<String>,
}

impl Config {
    pub fn from_text(text: &str) -> std::result::Result<Self, ConfigError> {
        let (value, _) = parse_object(text)?;
        Ok(Self::from_value(&value))
    }

    pub fn from_value(value: &Value) -> Self {
        let mut config = Config::default();
        if let Some(arr) = value.get("sites").and_then(|v| v.as_array()) {
            for (index, item) in arr.iter().enumerate() {
                let Some(obj) = item.as_object() else {
                    continue;
                };
                let get_str = |key: &str| -> Option<String> {
                    match obj.get(key) {
                        Some(Value::String(s)) => Some(s.clone()),
                        Some(Value::Number(n)) => Some(n.to_string()),
                        _ => None,
                    }
                };
                let get_u32 = |key: &str, default: u32| -> u32 {
                    match obj.get(key) {
                        Some(Value::Number(n)) => n.as_u64().map(|v| v as u32).unwrap_or(default),
                        Some(Value::String(s)) => s.parse().unwrap_or(default),
                        Some(Value::Bool(b)) => u32::from(*b),
                        _ => default,
                    }
                };
                let get_bool = |key: &str| -> bool {
                    match obj.get(key) {
                        Some(Value::Bool(b)) => *b,
                        Some(Value::Number(n)) => n.as_u64().unwrap_or(0) != 0,
                        Some(Value::String(s)) => matches!(s.as_str(), "1" | "true" | "yes"),
                        _ => false,
                    }
                };
                let ext = match obj.get("ext") {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Null) | None => String::new(),
                    Some(other) => other.to_string(),
                };
                let jar = match obj.get("jar") {
                    Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
                    _ => None,
                };
                let kind = match obj.get("type") {
                    Some(Value::Number(n)) => n.as_u64().unwrap_or(0) as u32,
                    Some(Value::String(s)) => s.parse().unwrap_or(0),
                    _ => 0,
                };
                config.sites.push(Site {
                    key: get_str("key").unwrap_or_else(|| format!("site_{index}")),
                    name: get_str("name").unwrap_or_default(),
                    kind,
                    api: get_str("api").unwrap_or_default(),
                    searchable: get_u32("searchable", 0),
                    quick_search: get_bool("quickSearch"),
                    filter: get_bool("filter"),
                    ext,
                    jar,
                    player_type: get_u32("playerType", 0),
                    hide: get_bool("hide"),
                });
            }
        }
        if let Some(arr) = value.get("parses").and_then(|v| v.as_array()) {
            for item in arr {
                let Some(obj) = item.as_object() else {
                    continue;
                };
                let ext = match obj.get("ext") {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Null) | None => String::new(),
                    Some(other) => other.to_string(),
                };
                config.parses.push(Parse {
                    name: obj
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_owned(),
                    kind: obj.get("type").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                    url: obj
                        .get("url")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_owned(),
                    ext,
                });
            }
        }
        if let Some(arr) = value.get("flags").and_then(|v| v.as_array()) {
            config.flags = arr
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
        }
        if let Some(arr) = value.get("rules").and_then(|v| v.as_array()) {
            for item in arr {
                let Some(obj) = item.as_object() else {
                    continue;
                };
                let list = |key: &str| -> Vec<String> {
                    obj.get(key)
                        .and_then(|v| v.as_array())
                        .map(|a| {
                            a.iter()
                                .filter_map(|v| v.as_str().map(str::to_owned))
                                .collect()
                        })
                        .unwrap_or_default()
                };
                config.rules.push(Rule {
                    name: obj
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_owned(),
                    hosts: list("hosts"),
                    regex: list("regex"),
                    filter: list("filter"),
                });
            }
        }
        if let Some(obj) = value.get("headers").and_then(|v| v.as_object()) {
            for (k, v) in obj {
                let s = match v {
                    Value::String(s) => s.clone(),
                    Value::Null => continue,
                    other => other.to_string(),
                };
                config.headers.insert(k.clone(), s);
            }
        }
        config.spider = value
            .get("spider")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        config
    }

    /// Unique spider jar specs needed by Java sites, in config order.
    /// Sites without their own `jar` fall back to the global `spider`.
    pub fn java_jar_specs(&self) -> Vec<String> {
        let mut seen = BTreeSet::new();
        let mut specs = Vec::new();
        for site in &self.sites {
            if site.site_kind() != SiteKind::JavaSpider {
                continue;
            }
            let Some(spec) = site.jar_spec(self) else {
                continue;
            };
            let spec = spec.trim();
            if !spec.is_empty() && seen.insert(spec.to_owned()) {
                specs.push(spec.to_owned());
            }
        }
        specs
    }

    pub fn stats(&self) -> SiteStats {
        let mut stats = SiteStats {
            total: self.sites.len(),
            ..Default::default()
        };
        for site in &self.sites {
            match site.site_kind() {
                SiteKind::JavaSpider => stats.java += 1,
                SiteKind::JsSpider => stats.js += 1,
                SiteKind::Xml => stats.xml += 1,
                SiteKind::RemoteApi => stats.remote_api += 1,
                SiteKind::Other => stats.other += 1,
            }
        }
        stats
    }

    pub fn parse_by_name(&self, name: &str) -> Option<&Parse> {
        self.parses
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name) || p.name == name)
    }
}

/// Full config load result with decode metadata.
#[derive(Debug, Clone)]
pub struct LoadedConfig {
    pub decoded: DecodedConfig,
    pub config: Config,
}

/// Decodes raw bytes and parses the TVBox config schema.
pub fn load_config_bytes(bytes: &[u8]) -> std::result::Result<LoadedConfig, CoreConfigError> {
    match decode_value(bytes) {
        Ok((value, decoded)) => Ok(LoadedConfig {
            config: Config::from_value(&value),
            decoded,
        }),
        Err(e) => Err(e),
    }
}

pub type CoreConfigError = ConfigError;
