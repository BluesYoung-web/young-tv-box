//! App backend: config sources, spider jar cache, JVM host lifecycle, browse
//! data, playback resolution, poster cache, local media proxy and SQLite storage.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use reqwest::blocking::Client;
use sha2::{Digest, Sha256};
use tvbox_core::MediaProxy;
use tvbox_core::config::{Config, Site, SiteKind, load_config_bytes};
use tvbox_core::jar::{fetch_spider_jar, get_bytes_with_ua, split_url_headers};
use tvbox_core::models::{
    CategoryPage, Home, VideoDetail, VideoItem, parse_category, parse_detail, parse_home,
    parse_player, parse_search,
};
use tvbox_core::play::{
    PlaySource, ResolvedPlay, looks_direct_media, match_parse, merge_missing_headers,
    parse_play_sources, resolve_parse, unwrap_local_proxy,
};
use tvbox_core::search::{SearchFn, SearchState, search_parallel};
use tvbox_core::storage::{FavoriteRow, HistoryRow, ProgressRow, SourceRow, Storage};
use tvbox_jvm::{Health, HostClient, HostConfig};

const UNPACKER_VERSION: &str = "youngtv-1";

#[derive(Debug, Clone, PartialEq)]
pub struct DetailData {
    pub detail: VideoDetail,
    pub sources: Vec<PlaySource>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlayOutcome {
    pub kind: String,
    pub url: String,
    pub original_url: String,
    pub headers: BTreeMap<String, String>,
    pub proxied: bool,
    pub page_url: String,
    pub inject_js: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub source_id: i64,
    pub site_key: String,
    pub site_name: String,
    pub item: VideoItem,
}

#[derive(Debug, Clone, Default)]
pub struct PreloadSummary {
    pub jars_total: usize,
    pub jars_ready: usize,
    pub jars_cached: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Diagnostics {
    pub host_alive: bool,
    pub host_pid: Option<u32>,
    pub host_port: Option<u16>,
    pub java: String,
    pub classpath: String,
    pub data_dir: String,
    pub cache_dir: String,
    pub proxy_base: String,
    pub health: Option<Health>,
    pub logs: Vec<String>,
    pub error: Option<String>,
}

impl PartialEq for Diagnostics {
    fn eq(&self, other: &Self) -> bool {
        let health_eq = match (&self.health, &other.health) {
            (Some(a), Some(b)) => {
                a.uptime_ms == b.uptime_ms
                    && a.jars == b.jars
                    && a.sites == b.sites
                    && a.heap_used_bytes == b.heap_used_bytes
                    && a.heap_max_bytes == b.heap_max_bytes
            }
            (None, None) => true,
            _ => false,
        };
        self.host_alive == other.host_alive
            && self.host_pid == other.host_pid
            && self.host_port == other.host_port
            && self.java == other.java
            && self.classpath == other.classpath
            && self.data_dir == other.data_dir
            && self.cache_dir == other.cache_dir
            && self.proxy_base == other.proxy_base
            && health_eq
            && self.logs == other.logs
            && self.error == other.error
    }
}

/// Fallback when `parse == 1` has no matching parse definition: direct media
/// URLs (or a player format hint) still play; everything else is unsupported.
fn resolve_parse_fallback(
    input_url: &str,
    format: &str,
    headers: BTreeMap<String, String>,
) -> ResolvedPlay {
    if looks_direct_media(input_url) || !format.trim().is_empty() {
        ResolvedPlay::Direct {
            url: input_url.to_owned(),
            headers,
        }
    } else {
        ResolvedPlay::Unsupported {
            reason: "该线路需要解析接口（当前配置未提供 parses）".to_owned(),
        }
    }
}

#[derive(Clone)]
struct ActiveSite {
    handle: String,
    site: Site,
    jar_key: String,
    jar_path: String,
    headers: BTreeMap<String, String>,
}

pub struct AppBackend {
    storage: Storage,
    proxy: Option<MediaProxy>,
    http: Client,
    data_dir: PathBuf,
    cache_dir: PathBuf,
    host: Option<HostClient>,
    active: Option<ActiveSite>,
    config: Option<Config>,
    source_id: i64,
    source_url: String,
    java_cmd: String,
    classpath: String,
    host_work_dir: PathBuf,
}

fn env_or(name: &str, fallback: PathBuf) -> PathBuf {
    std::env::var(name)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or(fallback)
}

fn find_repo_root() -> PathBuf {
    if let Ok(root) = std::env::var("YOUNGTV_ROOT") {
        if !root.trim().is_empty() {
            return PathBuf::from(root);
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let mut dir = Some(cwd.as_path());
        while let Some(d) = dir {
            if d.join("crawler-host-java").is_dir() || d.join("Cargo.toml").is_file() {
                return d.to_path_buf();
            }
            dir = d.parent();
        }
    }
    PathBuf::from(".")
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
}

fn first_existing(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|p| p.exists()).cloned()
}

fn locate_java(repo_root: &Path) -> String {
    if let Ok(path) = std::env::var("YOUNGTV_JAVA") {
        if !path.trim().is_empty() {
            return path;
        }
    }
    let exe = exe_dir();
    let mut candidates = Vec::new();
    if let Some(exe) = &exe {
        candidates.push(exe.join("jre/bin/java"));
        candidates.push(exe.join("jre/bin/java.exe"));
        candidates.push(exe.join("resources/jre/bin/java"));
        candidates.push(exe.join("resources/jre/bin/java.exe"));
        candidates.push(exe.join("../Resources/jre/bin/java"));
        candidates.push(exe.join("../Resources/jre/bin/java.exe"));
    }
    candidates.push(repo_root.join("runtime/jre/bin/java"));
    candidates.push(repo_root.join("runtime/jre/bin/java.exe"));
    if let Some(found) = first_existing(&candidates) {
        return found.to_string_lossy().into_owned();
    }
    if let Ok(home) = std::env::var("JAVA_HOME") {
        for name in ["bin/java", "bin/java.exe"] {
            let p = PathBuf::from(&home).join(name);
            if p.is_file() {
                return p.to_string_lossy().into_owned();
            }
        }
    }
    "java".to_owned()
}

fn locate_classpath(repo_root: &Path) -> String {
    if let Ok(cp) = std::env::var("YOUNGTV_HOST_CP") {
        if !cp.trim().is_empty() {
            return cp;
        }
    }
    let exe = exe_dir();
    let mut dirs = Vec::new();
    if let Some(exe) = &exe {
        dirs.push(exe.join("host/lib"));
        dirs.push(exe.join("resources/host/lib"));
        dirs.push(exe.join("../Resources/host/lib"));
    }
    dirs.push(repo_root.join("crawler-host-java/build/install/crawler-host/lib"));
    dirs.push(repo_root.join("runtime/host/lib"));
    for dir in &dirs {
        if dir.is_dir() {
            if dir.join("crawler-host.jar").is_file()
                || dir.join("crawler-host-0.1.0.jar").is_file()
            {
                let sep = if cfg!(target_os = "windows") {
                    ";"
                } else {
                    ":"
                };
                return format!(
                    "{}{sep}{}",
                    dir.join("*").display(),
                    dir.join("*").display()
                );
            }
        }
    }
    // Return the conventional dev path so the diagnostics surface says where
    // the classpath was expected.
    let sep = if cfg!(target_os = "windows") {
        ";"
    } else {
        ":"
    };
    let d = repo_root.join("crawler-host-java/build/install/crawler-host/lib");
    format!("{}{sep}{}", d.join("*").display(), d.join("*").display())
}

fn cache_poster(client: &Client, cache_dir: &Path, raw_url: &str) -> String {
    let (mut url, mut headers) = split_url_headers(raw_url);
    if let Some(unwrapped) = unwrap_local_proxy(&url) {
        url = unwrapped.url;
        for (key, value) in unwrapped.headers {
            if !headers
                .iter()
                .any(|(existing, _)| existing.eq_ignore_ascii_case(&key))
            {
                headers.push((key, value));
            }
        }
    }
    if url.is_empty() {
        return String::new();
    }
    if url.starts_with("file://") || Path::new(&url).is_file() {
        return url;
    }
    let ext = url
        .split(['?', '#'])
        .next()
        .unwrap_or(&url)
        .rsplit('.')
        .next()
        .filter(|e| e.len() <= 4 && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .map(|e| format!(".{}", e.to_ascii_lowercase()))
        .unwrap_or_else(|| ".jpg".to_owned());
    let mut hasher = Sha256::new();
    hasher.update(url.as_bytes());
    let hash = hex::encode(hasher.finalize());
    let dir = cache_dir.join("posters");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        log::warn!("poster cache dir: {e}");
        return url;
    }
    let path = dir.join(format!("{hash}{ext}"));
    if path.is_file() {
        return path.to_string_lossy().into_owned();
    }
    match get_bytes_with_ua(client, &url, &headers, 8 * 1024 * 1024) {
        Ok((bytes, _ua, _)) if !bytes.is_empty() => {
            if let Err(e) = std::fs::write(&path, &bytes) {
                log::warn!("poster cache write: {e}");
                return url;
            }
            path.to_string_lossy().into_owned()
        }
        Ok(_) => url,
        Err(e) => {
            log::warn!("poster fetch failed for {url}: {e}");
            url
        }
    }
}

impl AppBackend {
    pub fn open() -> Result<Self, String> {
        let repo_root = find_repo_root();
        let fallback_data = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(".cache/youngtv");
        let data_dir = env_or(
            "YOUNGTV_DATA_DIR",
            nsh_core::data_dir().unwrap_or(fallback_data),
        );
        let cache_dir = env_or(
            "YOUNGTV_CACHE_DIR",
            nsh_core::cache_dir().unwrap_or_else(|| data_dir.join("cache")),
        );
        std::fs::create_dir_all(&data_dir).map_err(|e| format!("create data dir: {e}"))?;
        std::fs::create_dir_all(&cache_dir).map_err(|e| format!("create cache dir: {e}"))?;
        let storage = Storage::open(data_dir.join("youngtv.db"))
            .map_err(|e| format!("open database: {e}"))?;
        let proxy = match MediaProxy::start() {
            Ok(proxy) => Some(proxy),
            Err(e) => {
                log::warn!("media proxy failed to start: {e}");
                None
            }
        };
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| format!("http client: {e}"))?;
        let java_cmd = locate_java(&repo_root);
        let classpath = locate_classpath(&repo_root);
        let host_work_dir = data_dir.join("host");
        Ok(Self {
            storage,
            proxy,
            http,
            data_dir,
            cache_dir,
            host: None,
            active: None,
            config: None,
            source_id: 0,
            source_url: String::new(),
            java_cmd,
            classpath,
            host_work_dir,
        })
    }

    fn proxy_base(&self) -> String {
        self.proxy
            .as_ref()
            .map(|p| p.base_url().to_owned())
            .unwrap_or_else(|| "http://127.0.0.1:0".to_owned())
    }

    fn spawn_host(&self) -> Result<HostClient, String> {
        let config = HostConfig::new(
            self.java_cmd.clone(),
            self.classpath.clone(),
            self.host_work_dir.clone(),
        );
        HostClient::spawn(config).map_err(|e| {
            format!(
                "启动 JVM host 失败（java={}, cp={}）: {e}。请先运行 ./scripts/build-host.sh 或设置 YOUNGTV_HOST_CP",
                self.java_cmd, self.classpath
            )
        })
    }

    fn ensure_host_ready(&mut self) -> Result<(), String> {
        if self.host.is_none() {
            let host = self.spawn_host()?;
            self.host = Some(host);
            return Ok(());
        }
        let alive = self.host.as_mut().map(|h| h.is_alive()).unwrap_or(false);
        if alive {
            return Ok(());
        }
        let active = self.active.clone();
        let proxy_base = self.proxy_base();
        let host = self.host.as_mut().expect("host checked above");
        host.restart().map_err(|e| format!("重启 JVM host: {e}"))?;
        if let Some(active) = active {
            let prepared = host
                .prepare_jar(Path::new(&active.jar_path))
                .map_err(|e| format!("重载 spider jar: {e}"))?;
            let handle = host
                .open_site(
                    &prepared.jar_key,
                    &active.site.api,
                    &active.site.ext,
                    &active.headers,
                    &proxy_base,
                )
                .map_err(|e| format!("重开站点: {e}"))?;
            if let Some(current) = self.active.as_mut() {
                current.handle = handle;
                current.jar_key = prepared.jar_key;
            }
        }
        Ok(())
    }

    // ---- sources / config ----

    pub fn list_sources(&self) -> Result<Vec<SourceRow>, String> {
        self.storage.list_sources().map_err(|e| e.to_string())
    }

    pub fn add_source(&mut self, url: &str, name: &str) -> Result<SourceRow, String> {
        let url = url.trim();
        if url.is_empty() {
            return Err("请输入配置地址".to_owned());
        }
        let url = if url.starts_with("http://")
            || url.starts_with("https://")
            || url.starts_with("file://")
        {
            url.to_owned()
        } else {
            format!("http://{url}")
        };
        let (bytes, _ua, _) = get_bytes_with_ua(&self.http, &url, &[], 20 * 1024 * 1024)
            .map_err(|e| format!("下载配置失败: {e}"))?;
        let loaded = load_config_bytes(&bytes).map_err(|e| format!("解析配置失败: {e}"))?;
        let sites_count = loaded.config.sites.len() as i64;
        let display_name = if name.trim().is_empty() {
            let host = url
                .split("://")
                .nth(1)
                .and_then(|rest| rest.split('/').next())
                .unwrap_or("配置源");
            format!("{host} ({sites_count} 站点)")
        } else {
            name.trim().to_owned()
        };
        let id = self
            .storage
            .upsert_source(
                &display_name,
                &url,
                &loaded.decoded.format.to_string(),
                &loaded.decoded.text,
                sites_count,
            )
            .map_err(|e| e.to_string())?;
        let row = self
            .storage
            .list_sources()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| "源写入后未找到".to_owned())?;
        Ok(row)
    }

    fn source_config_snapshot(&self, source_id: i64) -> Result<(String, Config), String> {
        let raw = self
            .storage
            .get_source_config(source_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "源不存在".to_owned())?;
        let loaded = load_config_bytes(raw.as_bytes()).map_err(|e| format!("配置解析失败: {e}"))?;
        let source_url = self
            .storage
            .list_sources()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|s| s.id == source_id)
            .map(|s| s.url)
            .unwrap_or_default();
        Ok((source_url, loaded.config))
    }

    /// Preloads every unique Java spider jar referenced by the source: download
    /// + md5/zip validation into the jar cache, then convert plain class/dex
    /// jars into the JVM host's persistent prepared-jar cache.
    pub fn preload_source(&mut self, source_id: i64) -> Result<PreloadSummary, String> {
        let (source_url, config) = self.source_config_snapshot(source_id)?;
        let specs = config.java_jar_specs();
        let mut summary = PreloadSummary {
            jars_total: specs.len(),
            ..Default::default()
        };
        if specs.is_empty() {
            return Ok(summary);
        }
        let header_vec: Vec<(String, String)> = config
            .headers
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if let Err(e) = self.ensure_host_ready() {
            summary.errors.push(format!("启动 JVM host: {e}"));
            return Ok(summary);
        }
        for spec in &specs {
            let artifact = match fetch_spider_jar(
                spec,
                &source_url,
                &self.cache_dir,
                UNPACKER_VERSION,
                &self.http,
                &header_vec,
                96 * 1024 * 1024,
            ) {
                Ok(artifact) => artifact,
                Err(e) => {
                    summary.errors.push(format!("{spec}: 下载/校验失败: {e}"));
                    continue;
                }
            };
            let Some(host) = self.host.as_ref() else {
                summary.errors.push(format!("{spec}: JVM host 未启动"));
                continue;
            };
            match host.prepare_jar(Path::new(&artifact.cache_path)) {
                Ok(prepared) => {
                    if artifact.from_cache && prepared.reused {
                        summary.jars_cached += 1;
                    }
                    summary.jars_ready += 1;
                }
                Err(e) => summary
                    .errors
                    .push(format!("{spec}: 准备 spider jar 失败: {e}")),
            }
        }
        for error in &summary.errors {
            log::warn!("preload source {source_id}: {error}");
        }
        Ok(summary)
    }

    pub fn activate_source(&mut self, source_id: i64) -> Result<Vec<Site>, String> {
        if self.source_id != source_id {
            if let Some(old) = self.active.take() {
                if let Some(host) = self.host.as_ref() {
                    let _ = host.close_site(&old.handle);
                }
            }
        }
        let (source_url, config) = self.source_config_snapshot(source_id)?;
        let sites: Vec<Site> = config
            .sites
            .iter()
            .filter(|s| s.site_kind() == SiteKind::JavaSpider)
            .filter(|s| !s.key.trim().is_empty())
            .cloned()
            .collect();
        self.config = Some(config);
        self.source_id = source_id;
        self.source_url = source_url;
        self.storage
            .touch_source(source_id)
            .map_err(|e| e.to_string())?;
        Ok(sites)
    }

    pub fn remove_source(&mut self, source_id: i64) -> Result<(), String> {
        self.storage
            .remove_source(source_id)
            .map_err(|e| e.to_string())?;
        if self.source_id == source_id {
            self.source_id = 0;
            self.config = None;
            self.active = None;
        }
        Ok(())
    }

    pub fn active_source_id(&self) -> i64 {
        self.source_id
    }

    pub fn select_site(&mut self, site_key: &str) -> Result<Site, String> {
        let config = self
            .config
            .clone()
            .ok_or_else(|| "请先选择配置源".to_owned())?;
        let site = config
            .sites
            .iter()
            .find(|s| s.key == site_key)
            .cloned()
            .ok_or_else(|| format!("站点不存在: {site_key}"))?;
        let spec = site
            .jar_spec(&config)
            .map(str::to_owned)
            .ok_or_else(|| format!("站点 {} 没有配置 spider jar", site.name))?;
        self.ensure_host_ready()?;
        if let Some(old) = self.active.take() {
            if let Some(host) = self.host.as_ref() {
                let _ = host.close_site(&old.handle);
            }
        }
        let headers = config.headers.clone();
        let header_vec: Vec<(String, String)> = headers
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let artifact = fetch_spider_jar(
            &spec,
            &self.source_url,
            &self.cache_dir,
            UNPACKER_VERSION,
            &self.http,
            &header_vec,
            96 * 1024 * 1024,
        )
        .map_err(|e| format!("下载 spider jar 失败: {e}"))?;
        let proxy_base = self.proxy_base();
        let host = self
            .host
            .as_ref()
            .ok_or_else(|| "JVM host 未启动".to_owned())?;
        let prepared = host
            .prepare_jar(Path::new(&artifact.cache_path))
            .map_err(|e| format!("准备 spider jar: {e}"))?;
        let handle = host
            .open_site(
                &prepared.jar_key,
                &site.api,
                &site.ext,
                &headers,
                &proxy_base,
            )
            .map_err(|e| format!("打开站点失败: {e}"))?;
        self.active = Some(ActiveSite {
            handle,
            site: site.clone(),
            jar_key: prepared.jar_key,
            jar_path: artifact.cache_path.clone(),
            headers,
        });
        if self.source_id > 0 {
            let _ = self.storage.touch_source(self.source_id);
        }
        Ok(site)
    }

    pub fn activate_site_for(
        &mut self,
        source_id: i64,
        site_key: &str,
    ) -> Result<(Vec<Site>, Site), String> {
        let needs_activate = self.source_id != source_id || self.config.is_none();
        let sites = if needs_activate {
            self.activate_source(source_id)?
        } else {
            self.config
                .as_ref()
                .map(|c| {
                    c.sites
                        .iter()
                        .filter(|s| s.site_kind() == SiteKind::JavaSpider)
                        .filter(|s| !s.key.trim().is_empty())
                        .cloned()
                        .collect()
                })
                .unwrap_or_default()
        };
        let host_alive = self.host.as_mut().map(|h| h.is_alive()).unwrap_or(false);
        let current_ok = host_alive
            && self
                .active
                .as_ref()
                .map(|a| a.site.key == site_key)
                .unwrap_or(false);
        let site = if current_ok {
            self.active
                .as_ref()
                .map(|a| a.site.clone())
                .ok_or_else(|| "站点未打开".to_owned())?
        } else {
            self.select_site(site_key)?
        };
        Ok((sites, site))
    }

    pub fn active_site(&self) -> Option<&Site> {
        self.active.as_ref().map(|a| &a.site)
    }

    fn active_handle(&self) -> Result<String, String> {
        self.active
            .as_ref()
            .map(|a| a.handle.clone())
            .ok_or_else(|| "请先在浏览页选择站点".to_owned())
    }

    // ---- poster cache ----

    fn cache_poster_one(&self, url: &str) -> String {
        cache_poster(&self.http, &self.cache_dir, url)
    }

    fn enrich_poster(&self, url: &str) -> String {
        self.cache_poster_one(url)
    }

    fn enrich_hits(&self, hits: &mut [SearchHit]) {
        let client = self.http.clone();
        let cache_dir = self.cache_dir.clone();
        std::thread::scope(|scope| {
            for chunk in hits.chunks_mut(8) {
                let client = client.clone();
                let cache_dir = cache_dir.clone();
                scope.spawn(move || {
                    for hit in chunk {
                        hit.item.vod_pic = cache_poster(&client, &cache_dir, &hit.item.vod_pic);
                    }
                });
            }
        });
    }

    fn enrich_items(&self, items: &mut [VideoItem]) {
        let client = self.http.clone();
        let cache_dir = self.cache_dir.clone();
        std::thread::scope(|scope| {
            for chunk in items.chunks_mut(4) {
                let client = client.clone();
                let cache_dir = cache_dir.clone();
                scope.spawn(move || {
                    for item in chunk {
                        item.vod_pic = cache_poster(&client, &cache_dir, &item.vod_pic);
                    }
                });
            }
        });
    }

    // ---- browse / detail / search ----

    pub fn home(&mut self) -> Result<Home, String> {
        let handle = self.active_handle()?;
        self.ensure_host_ready()?;
        let host = self
            .host
            .as_ref()
            .ok_or_else(|| "JVM host 未启动".to_owned())?;
        let raw = host
            .home(&handle, false, Duration::from_secs(25))
            .map_err(|e| format!("获取首页失败: {e}"))?;
        let mut home = parse_home(&raw)?;
        self.enrich_items(&mut home.list);
        Ok(home)
    }

    pub fn category(
        &mut self,
        tid: &str,
        pg: i64,
        filter: bool,
        extend: serde_json::Value,
    ) -> Result<CategoryPage, String> {
        let handle = self.active_handle()?;
        self.ensure_host_ready()?;
        let host = self
            .host
            .as_ref()
            .ok_or_else(|| "JVM host 未启动".to_owned())?;
        let raw = host
            .category(
                &handle,
                tid,
                &pg.to_string(),
                filter,
                extend,
                Duration::from_secs(25),
            )
            .map_err(|e| format!("获取分类失败: {e}"))?;
        let mut page = parse_category(&raw)?;
        self.enrich_items(&mut page.list);
        Ok(page)
    }

    pub fn detail(&mut self, id: &str) -> Result<DetailData, String> {
        let handle = self.active_handle()?;
        self.ensure_host_ready()?;
        let host = self
            .host
            .as_ref()
            .ok_or_else(|| "JVM host 未启动".to_owned())?;
        let raw = host
            .detail(&handle, &[id.to_owned()], Duration::from_secs(25))
            .map_err(|e| format!("获取详情失败: {e}"))?;
        let mut detail = parse_detail(&raw)?;
        detail.vod_pic = self.enrich_poster(&detail.vod_pic);
        let sources = parse_play_sources(&detail.vod_play_from, &detail.vod_play_url);
        Ok(DetailData { detail, sources })
    }

    pub fn search(&mut self, key: &str) -> Result<Vec<VideoItem>, String> {
        let key = key.trim();
        if key.is_empty() {
            return Err("请输入搜索关键词".to_owned());
        }
        let handle = self.active_handle()?;
        self.ensure_host_ready()?;
        let host = self
            .host
            .as_ref()
            .ok_or_else(|| "JVM host 未启动".to_owned())?;
        let raw = host
            .search(&handle, key, false, None, Duration::from_secs(25))
            .map_err(|e| format!("搜索失败: {e}"))?;
        let mut items = parse_search(&raw)?;
        self.enrich_items(&mut items);
        Ok(items)
    }

    /// Searches every searchable Java site of the active source in parallel.
    /// Used for TVBox `msearch:` listing entries and the global-search action.
    pub fn search_all(&mut self, key: &str) -> Result<Vec<SearchHit>, String> {
        let key = key.trim();
        if key.is_empty() {
            return Err("请输入搜索关键词".to_owned());
        }
        let config = self
            .config
            .clone()
            .ok_or_else(|| "请先选择配置源".to_owned())?;
        let source_id = self.source_id;
        let sites: Vec<Site> = config
            .sites
            .iter()
            .filter(|site| {
                site.is_java()
                    && !site.key.trim().is_empty()
                    && (site.searchable != 0 || site.quick_search)
            })
            .cloned()
            .collect();
        if sites.is_empty() {
            return Err("当前配置源没有可搜索的 Java 站点".to_owned());
        }

        self.ensure_host_ready()?;
        let headers = config.headers.clone();
        let header_vec: Vec<(String, String)> = headers
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let specs: Vec<String> = {
            let mut seen = BTreeSet::new();
            let mut out = Vec::new();
            for site in &sites {
                if let Some(spec) = site.jar_spec(&config) {
                    let spec = spec.trim();
                    if !spec.is_empty() && seen.insert(spec.to_owned()) {
                        out.push(spec.to_owned());
                    }
                }
            }
            out
        };
        let mut jar_keys: BTreeMap<String, String> = BTreeMap::new();
        let mut prep_errors = Vec::new();
        for spec in &specs {
            let artifact = match fetch_spider_jar(
                spec,
                &self.source_url,
                &self.cache_dir,
                UNPACKER_VERSION,
                &self.http,
                &header_vec,
                96 * 1024 * 1024,
            ) {
                Ok(artifact) => artifact,
                Err(e) => {
                    prep_errors.push(format!("{spec}: {e}"));
                    continue;
                }
            };
            let Some(host) = self.host.as_ref() else {
                return Err("JVM host 未启动".to_owned());
            };
            match host.prepare_jar(Path::new(&artifact.cache_path)) {
                Ok(prepared) => {
                    jar_keys.insert(spec.clone(), prepared.jar_key);
                }
                Err(e) => prep_errors.push(format!("{spec}: {e}")),
            }
        }
        if jar_keys.is_empty() {
            return Err(format!("没有可用的 spider jar: {}", prep_errors.join("; ")));
        }

        let proxy_base = self.proxy_base();
        let host = self
            .host
            .as_ref()
            .ok_or_else(|| "JVM host 未启动".to_owned())?;
        let rpc = host.rpc_handle();
        let mut meta: BTreeMap<String, String> = BTreeMap::new();
        let mut tasks: Vec<(String, SearchFn)> = Vec::new();
        for site in &sites {
            let Some(spec) = site.jar_spec(&config) else {
                continue;
            };
            let Some(jar_key) = jar_keys.get(spec.trim()).cloned() else {
                continue;
            };
            meta.insert(site.key.clone(), site.name.clone());
            let site = site.clone();
            let rpc = rpc.clone();
            let headers = headers.clone();
            let proxy_base = proxy_base.clone();
            let query = key.to_owned();
            tasks.push((
                site.key.clone(),
                Box::new(move || {
                    let handle = rpc
                        .open_site(&jar_key, &site.api, &site.ext, &headers, &proxy_base)
                        .map_err(|e| format!("打开站点失败: {e}"))?;
                    let searched = rpc
                        .search(&handle, &query, false, None, Duration::from_secs(12))
                        .map_err(|e| format!("搜索失败: {e}"));
                    let _ = rpc.close_site(&handle);
                    let raw = searched?;
                    parse_search(&raw)
                }),
            ));
        }
        if tasks.is_empty() {
            return Err(format!(
                "没有可搜索的站点（jar 准备失败: {}）",
                prep_errors.join("; ")
            ));
        }
        let results = search_parallel(
            tasks,
            Duration::from_secs(18),
            Arc::new(AtomicBool::new(false)),
        );
        let mut hits = Vec::new();
        for result in results {
            let SearchState::Done(items) = result.state else {
                continue;
            };
            let Some(site_name) = meta.get(&result.site_key) else {
                continue;
            };
            for item in items {
                if hits.len() >= 120 {
                    break;
                }
                hits.push(SearchHit {
                    source_id,
                    site_key: result.site_key.clone(),
                    site_name: site_name.clone(),
                    item,
                });
            }
        }
        self.enrich_hits(&mut hits);
        Ok(hits)
    }

    pub fn play(&mut self, flag: &str, id: &str) -> Result<PlayOutcome, String> {
        let handle = self.active_handle()?;
        let config = self.config.clone().unwrap_or_default();
        self.ensure_host_ready()?;
        let host = self
            .host
            .as_ref()
            .ok_or_else(|| "JVM host 未启动".to_owned())?;
        let raw = host
            .play(&handle, flag, id, &config.flags, Duration::from_secs(25))
            .map_err(|e| format!("获取播放地址失败: {e}"))?;
        let player = parse_player(&raw)?;
        let input_url = if !player.url.trim().is_empty() {
            player.url.clone()
        } else {
            player.play_url.clone()
        };
        if input_url.trim().is_empty() {
            return Ok(PlayOutcome {
                kind: "unsupported".to_owned(),
                url: String::new(),
                original_url: String::new(),
                headers: BTreeMap::new(),
                proxied: false,
                page_url: String::new(),
                inject_js: String::new(),
                reason: "播放接口没有返回地址".to_owned(),
            });
        }
        let mut headers = config.headers.clone();
        for (k, v) in &player.header {
            headers.insert(k.clone(), v.clone());
        }
        let resolved = if let Some(unwrapped) = unwrap_local_proxy(&input_url) {
            merge_missing_headers(&mut headers, &unwrapped.headers);
            ResolvedPlay::Direct {
                url: unwrapped.url,
                headers,
            }
        } else if player.parse == 1 {
            let parse_flag = if player.flag.trim().is_empty() {
                flag
            } else {
                player.flag.as_str()
            };
            match match_parse(parse_flag, &config.parses) {
                Some(parse) => resolve_parse(parse, &input_url, &self.http)
                    .map_err(|e| format!("解析播放地址失败: {e}"))?,
                None => resolve_parse_fallback(&input_url, &player.format, headers),
            }
        } else {
            ResolvedPlay::Direct {
                url: input_url.clone(),
                headers,
            }
        };
        self.to_outcome(input_url, resolved)
    }

    fn to_outcome(
        &self,
        original_url: String,
        resolved: ResolvedPlay,
    ) -> Result<PlayOutcome, String> {
        match resolved {
            ResolvedPlay::Direct {
                mut url,
                mut headers,
            } => {
                if let Some(unwrapped) = unwrap_local_proxy(&url) {
                    url = unwrapped.url;
                    merge_missing_headers(&mut headers, &unwrapped.headers);
                }
                if url.starts_with("proxy://") {
                    return Ok(PlayOutcome {
                        kind: "unsupported".to_owned(),
                        url: String::new(),
                        original_url: original_url.clone(),
                        headers,
                        proxied: false,
                        page_url: String::new(),
                        inject_js: String::new(),
                        reason: "proxy:// 本地代理回调不在 v1 播放范围内".to_owned(),
                    });
                }
                let mut all_headers = BTreeMap::new();
                for (k, v) in &self.config.clone().unwrap_or_default().headers {
                    all_headers.insert(k.clone(), v.clone());
                }
                for (k, v) in headers {
                    all_headers.insert(k, v);
                }
                match self.proxy.as_ref() {
                    Some(proxy) => {
                        let proxied = proxy.proxy_url(&url, all_headers.clone());
                        Ok(PlayOutcome {
                            kind: "direct".to_owned(),
                            url: proxied,
                            original_url: url,
                            headers: all_headers,
                            proxied: true,
                            page_url: String::new(),
                            inject_js: String::new(),
                            reason: String::new(),
                        })
                    }
                    None => Ok(PlayOutcome {
                        kind: "direct".to_owned(),
                        url,
                        original_url: original_url.clone(),
                        headers: all_headers,
                        proxied: false,
                        page_url: String::new(),
                        inject_js: String::new(),
                        reason: "本地媒体代理未启动，已直接播放".to_owned(),
                    }),
                }
            }
            ResolvedPlay::WebView {
                page_url,
                inject_js,
            } => Ok(PlayOutcome {
                kind: "webview".to_owned(),
                url: String::new(),
                original_url: original_url.clone(),
                headers: BTreeMap::new(),
                proxied: false,
                page_url,
                inject_js,
                reason: "类型 0：使用 WebView 嗅探".to_owned(),
            }),
            ResolvedPlay::Unsupported { reason } => Ok(PlayOutcome {
                kind: "unsupported".to_owned(),
                url: String::new(),
                original_url,
                headers: BTreeMap::new(),
                proxied: false,
                page_url: String::new(),
                inject_js: String::new(),
                reason,
            }),
        }
    }

    // ---- favorites / history / progress ----

    pub fn list_favorites(&self) -> Result<Vec<FavoriteRow>, String> {
        let mut rows = self.storage.list_favorites().map_err(|e| e.to_string())?;
        for row in &mut rows {
            row.vod_pic = self.cache_poster_one(&row.vod_pic);
        }
        Ok(rows)
    }

    pub fn is_favorite(
        &self,
        source_id: i64,
        site_key: &str,
        vod_id: &str,
    ) -> Result<bool, String> {
        self.storage
            .is_favorite(source_id, site_key, vod_id)
            .map_err(|e| e.to_string())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_favorite(
        &self,
        source_id: i64,
        site_key: &str,
        vod_id: &str,
        vod_name: &str,
        vod_pic: &str,
        flag: &str,
        remarks: &str,
    ) -> Result<(), String> {
        self.storage
            .add_favorite(
                source_id, site_key, vod_id, vod_name, vod_pic, flag, remarks,
            )
            .map_err(|e| e.to_string())
    }

    pub fn remove_favorite(
        &self,
        source_id: i64,
        site_key: &str,
        vod_id: &str,
    ) -> Result<(), String> {
        self.storage
            .remove_favorite(source_id, site_key, vod_id)
            .map_err(|e| e.to_string())
    }

    pub fn list_history(&self) -> Result<Vec<HistoryRow>, String> {
        let mut rows = self.storage.list_history(100).map_err(|e| e.to_string())?;
        for row in &mut rows {
            row.vod_pic = self.cache_poster_one(&row.vod_pic);
        }
        Ok(rows)
    }

    pub fn remove_history(&self, id: i64) -> Result<(), String> {
        self.storage.remove_history(id).map_err(|e| e.to_string())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_progress(
        &self,
        source_id: i64,
        site_key: &str,
        vod_id: &str,
        vod_name: &str,
        vod_pic: &str,
        episode_index: i64,
        episode_name: &str,
        position_ms: i64,
        duration_ms: i64,
    ) -> Result<(), String> {
        self.storage
            .record_history(
                source_id,
                site_key,
                vod_id,
                vod_name,
                vod_pic,
                episode_index,
                episode_name,
                position_ms,
                duration_ms,
            )
            .map_err(|e| e.to_string())
    }

    pub fn load_progress(
        &self,
        source_id: i64,
        site_key: &str,
        vod_id: &str,
        episode_index: i64,
    ) -> Result<Option<ProgressRow>, String> {
        self.storage
            .load_progress(source_id, site_key, vod_id, episode_index)
            .map_err(|e| e.to_string())
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>, String> {
        self.storage.get_setting(key).map_err(|e| e.to_string())
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), String> {
        self.storage
            .set_setting(key, value)
            .map_err(|e| e.to_string())
    }

    // ---- diagnostics ----

    pub fn diagnostics(&mut self) -> Diagnostics {
        let mut error = None;
        if self.host.is_none() {
            match self.spawn_host() {
                Ok(host) => self.host = Some(host),
                Err(e) => error = Some(e),
            }
        } else if let Err(e) = self.ensure_host_ready() {
            error = Some(e);
        }
        let mut health = None;
        let mut logs = Vec::new();
        let mut host_pid = None;
        let mut host_port = None;
        let mut host_alive = false;
        if let Some(host) = self.host.as_mut() {
            host_alive = host.is_alive();
            host_pid = Some(host.pid());
            host_port = Some(host.port());
            if host_alive {
                match host.health() {
                    Ok(h) => health = Some(h),
                    Err(e) => error = Some(format!("health: {e}")),
                }
                match host.logs(0) {
                    Ok((lines, _next)) => {
                        logs = lines
                            .into_iter()
                            .rev()
                            .take(80)
                            .collect::<Vec<_>>()
                            .into_iter()
                            .rev()
                            .map(|l| format!("[{}] {}", l.seq, l.message))
                            .collect();
                    }
                    Err(e) => {
                        if error.is_none() {
                            error = Some(format!("logs: {e}"));
                        }
                    }
                }
            }
        }
        Diagnostics {
            host_alive,
            host_pid,
            host_port,
            java: self.java_cmd.clone(),
            classpath: self.classpath.clone(),
            data_dir: self.data_dir.to_string_lossy().into_owned(),
            cache_dir: self.cache_dir.to_string_lossy().into_owned(),
            proxy_base: self.proxy_base(),
            health,
            logs,
            error,
        }
    }

    pub fn clear_cache(&self) -> Result<(), String> {
        for sub in ["posters", "spider-jars"] {
            let dir = self.cache_dir.join(sub);
            if dir.is_dir() {
                std::fs::remove_dir_all(&dir).map_err(|e| format!("清理 {sub}: {e}"))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod play_fallback_tests {
    use super::*;

    #[test]
    fn parse_one_without_parse_config_plays_direct_media() {
        let mut headers = BTreeMap::new();
        headers.insert("Referer".to_owned(), "http://ref.test/".to_owned());
        let resolved = resolve_parse_fallback(
            "https://cdn.test/path/master.m3u8?token=1",
            "",
            headers.clone(),
        );
        match resolved {
            ResolvedPlay::Direct { url, headers: h } => {
                assert_eq!(url, "https://cdn.test/path/master.m3u8?token=1");
                assert_eq!(h, headers);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn parse_one_without_parse_config_and_non_direct_url_is_unsupported() {
        let resolved = resolve_parse_fallback("https://site.test/watch/123", "", BTreeMap::new());
        match resolved {
            ResolvedPlay::Unsupported { reason } => {
                assert_eq!(reason, "该线路需要解析接口（当前配置未提供 parses）");
            }
            other => panic!("unexpected {other:?}"),
        }
        // A non-empty player format still counts as playable direct media.
        match resolve_parse_fallback("https://site.test/watch/123", "mp4", BTreeMap::new()) {
            ResolvedPlay::Direct { .. } => {}
            other => panic!("unexpected {other:?}"),
        }
    }
}
