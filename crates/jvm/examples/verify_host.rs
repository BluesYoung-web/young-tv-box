//! Live integration check through the JVM HTTP host:
//! config -> spider jar -> jar/prepare -> site/open -> home/category/detail/search/play.
//!
//! Usage: verify_host <config-url> <csp_Api> [work-dir]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;
use tvbox_core::config::load_config_bytes;
use tvbox_core::jar::{fetch_spider_jar, get_bytes_with_ua, http_client, resolve_spec_url};
use tvbox_core::play::parse_play_sources;
use tvbox_core::{parse_category, parse_detail, parse_home, parse_player, parse_search};
use tvbox_jvm::{HostClient, HostConfig};

fn main() {
    if let Err(error) = run() {
        eprintln!("VERIFY_HOST_FAIL: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        return Err("usage: verify_host <config-url> <csp_Api> [work-dir]".to_owned());
    }
    let config_url = &args[1];
    let api = &args[2];
    let root = PathBuf::from(std::env::var("YOUNGTV_ROOT").unwrap_or_else(|_| ".".to_owned()));
    let work = args
        .get(3)
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join(".cache/verify-host"));
    std::fs::create_dir_all(&work).map_err(|e| format!("work dir: {e}"))?;
    let cache_dir = work.join("cache");
    let host_work = work.join("host");

    let http = http_client(Duration::from_secs(90)).map_err(|e| e.to_string())?;
    let config_headers: Vec<(String, String)> = Vec::new();
    let (raw, ua, _) = get_bytes_with_ua(&http, config_url, &config_headers, 8 * 1024 * 1024)
        .map_err(|e| format!("config fetch: {e}"))?;
    println!("config bytes={} ua={ua}", raw.len());
    let loaded = load_config_bytes(&raw).map_err(|e| format!("config decode: {e}"))?;
    let config = loaded.config;
    let stats = config.stats();
    println!(
        "config format={} sites={} java={} js={} xml={} remote={} other={}",
        loaded.decoded.format,
        stats.total,
        stats.java,
        stats.js,
        stats.xml,
        stats.remote_api,
        stats.other
    );
    let site = config
        .sites
        .iter()
        .find(|s| s.api == *api)
        .ok_or_else(|| format!("site api {api} not found in config"))?;
    println!(
        "site api={} name={} key={} extLen={}",
        site.api,
        site.name,
        site.key,
        site.ext.len()
    );

    let spec = site
        .jar_spec(&config)
        .ok_or_else(|| "site has no jar/spider spec".to_owned())?
        .to_owned();
    let _resolved = resolve_spec_url(spec.split(";md5;").next().unwrap_or(&spec), config_url)
        .map_err(|e| e.to_string())?;
    let header_pairs: Vec<(String, String)> = config
        .headers
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let artifact = fetch_spider_jar(
        &spec,
        config_url,
        &cache_dir,
        "1",
        &http,
        &header_pairs,
        256 * 1024 * 1024,
    )
    .map_err(|e| format!("spider jar: {e}"))?;
    println!(
        "jar cache={} fromCache={} raw={} stored={} zipOffset={} md5={} sha256={}",
        artifact.cache_path,
        artifact.from_cache,
        artifact.raw_len,
        artifact.stored_len,
        artifact.zip_offset,
        artifact.actual_md5,
        artifact.sha256
    );

    let java = std::env::var("YOUNGTV_JAVA").unwrap_or_else(|_| "java".to_owned());
    let classpath = std::env::var("YOUNGTV_HOST_CP").unwrap_or_else(|_| {
        root.join("crawler-host-java/build/install/crawler-host/lib/*")
            .to_string_lossy()
            .into_owned()
    });
    let host = HostClient::spawn(HostConfig::new(java, classpath, &host_work))
        .map_err(|e| format!("spawn host: {e}"))?;
    let health = host.health().map_err(|e| format!("health: {e}"))?;
    println!(
        "host port={} pid={} uptime={}ms",
        host.port(),
        host.pid(),
        health.uptime_ms
    );

    let prepared = host
        .prepare_jar(Path::new(&artifact.cache_path))
        .map_err(|e| format!("jar/prepare: {e}"))?;
    println!(
        "prepared jarKey={} dexes={} reused={}",
        prepared.jar_key,
        prepared.dexes.len(),
        prepared.reused
    );

    let headers: BTreeMap<String, String> = config.headers.clone();
    let handle = host
        .open_site(
            &prepared.jar_key,
            &site.api,
            &site.ext,
            &headers,
            "http://127.0.0.1:9/proxy",
        )
        .map_err(|e| format!("site/open: {e}"))?;
    println!("opened handle={handle}");

    let timeout = Duration::from_secs(40);
    let home_raw = host
        .home(&handle, false, timeout)
        .map_err(|e| format!("home: {e}"))?;
    if home_raw.trim().is_empty() {
        let (logs, _) = host.logs(0).unwrap_or_default();
        for line in logs.iter() {
            eprintln!("[hostlog {}] {}", line.seq, line.message);
        }
    }
    let home = parse_home(&home_raw).map_err(|e| format!("home parse: {e}"))?;
    println!(
        "HOME bytes={} classes={} list={}",
        home_raw.len(),
        home.class.len(),
        home.list.len()
    );
    if home.class.is_empty() && home.list.is_empty() {
        return Err("home returned neither class nor list".to_owned());
    }
    let tid = home
        .class
        .first()
        .map(|c| c.type_id.clone())
        .ok_or_else(|| "home has no classes; cannot call category".to_owned())?;
    let cat_raw = host
        .category(&handle, &tid, "1", false, json!({}), timeout)
        .map_err(|e| format!("category: {e}"))?;
    let cat = parse_category(&cat_raw).map_err(|e| format!("category parse: {e}"))?;
    println!(
        "CATEGORY tid={} bytes={} page={} pagecount={} list={}",
        tid,
        cat_raw.len(),
        cat.page,
        cat.pagecount,
        cat.list.len()
    );
    if cat.list.is_empty() {
        return Err("category list is empty".to_owned());
    }
    let vod_id = cat.list[0].vod_id.clone();
    let detail_raw = host
        .detail(&handle, &[vod_id.clone()], timeout)
        .map_err(|e| format!("detail: {e}"))?;
    let detail = match parse_detail(&detail_raw) {
        Ok(detail) => detail,
        Err(error) => {
            eprintln!(
                "detail_raw len={} prefix={:?}",
                detail_raw.len(),
                detail_raw.chars().take(300).collect::<String>()
            );
            let (logs, _) = host.logs(0).unwrap_or_default();
            for line in logs.iter() {
                eprintln!("[hostlog {}] {}", line.seq, line.message);
            }
            return Err(format!("detail parse: {error}"));
        }
    };
    let sources = parse_play_sources(&detail.vod_play_from, &detail.vod_play_url);
    println!(
        "DETAIL id={} name={} bytes={} sources={} episodes={:?}",
        detail.vod_id,
        detail.vod_name,
        detail_raw.len(),
        sources.len(),
        sources.iter().map(|s| s.episodes.len()).collect::<Vec<_>>()
    );
    if sources.is_empty() {
        return Err("detail has no play sources".to_owned());
    }
    let source = sources
        .iter()
        .find(|s| !s.episodes.is_empty())
        .ok_or_else(|| "detail sources have no episodes".to_owned())?;
    let episode = &source.episodes[0];
    let play_raw = host
        .play(&handle, &source.flag, &episode.url, &config.flags, timeout)
        .map_err(|e| format!("play: {e}"))?;
    let player = parse_player(&play_raw).map_err(|e| format!("play parse: {e}"))?;
    println!(
        "PLAY flag={} ep={} bytes={} parse={} url={} headers={} format={}",
        source.flag,
        episode.name,
        play_raw.len(),
        player.parse,
        player.url,
        player.header.len(),
        player.format
    );
    if player.url.is_empty() && player.play_url.is_empty() {
        let (logs, _) = host.logs(0).unwrap_or_default();
        for line in logs.iter() {
            eprintln!("[hostlog {}] {}", line.seq, line.message);
        }
        eprintln!("play_raw={play_raw}");
        return Err("player response has no url".to_owned());
    }
    let keyword = std::env::var("YOUNGTV_VERIFY_KEYWORD").unwrap_or_else(|_| "庆余年".to_owned());
    let search_raw = host
        .search(&handle, &keyword, false, None, timeout)
        .map_err(|e| format!("search: {e}"))?;
    let search = parse_search(&search_raw).map_err(|e| format!("search parse: {e}"))?;
    println!(
        "SEARCH key={} bytes={} list={}",
        keyword,
        search_raw.len(),
        search.len()
    );

    let _ = host.close_site(&handle);
    let (logs, _) = host.logs(0).map_err(|e| format!("logs: {e}"))?;
    println!("host logs={}", logs.len());
    println!(
        "VERIFY_HOST_OK api={} homeClass={} catList={} sources={} search={}",
        site.api,
        home.class.len(),
        cat.list.len(),
        sources.len(),
        search.len()
    );
    Ok(())
}
