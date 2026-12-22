//! Host HTTP protocol tests against a synthetic compiled spider jar.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::json;
use tvbox_core::play::parse_play_sources;
use tvbox_core::{parse_category, parse_detail, parse_home, parse_player, parse_search};
use tvbox_jvm::{HostClient, HostConfig, HostError};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn lib_dir() -> PathBuf {
    repo_root().join("crawler-host-java/build/install/crawler-host/lib")
}

fn wildcard_classpath() -> String {
    format!("{}/*", lib_dir().display())
}

fn javac_classpath() -> String {
    let mut parts = Vec::new();
    for entry in
        std::fs::read_dir(lib_dir()).expect("crawler-host lib dir (run scripts/build-host.sh)")
    {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) == Some("jar") {
            parts.push(path.to_string_lossy().into_owned());
        }
    }
    parts.join(if cfg!(windows) { ";" } else { ":" })
}

const SYNTHETIC_JAVA: &str = r#"
package com.github.catvod.spider;

import android.content.Context;
import com.github.catvod.crawler.Spider;

import java.util.HashMap;
import java.util.List;
import java.util.Map;

public class Synthetic extends Spider {
    private String ext = "";

    @Override
    public void init(Context context, String ext) {
        this.ext = ext == null ? "" : ext;
    }

    @Override
    public String homeContent(boolean filter) {
        return "{\"class\":[{\"type_id\":\"1\",\"type_name\":\"电影\"}],\"list\":[{\"vod_id\":\"v1\",\"vod_name\":\"合成影片\",\"vod_pic\":\"http://pic.test/1.jpg\"}]}";
    }

    @Override
    public String categoryContent(String tid, String pg, boolean filter, HashMap<String, String> extend) {
        return "{\"page\":" + pg + ",\"pagecount\":2,\"limit\":20,\"total\":21,\"list\":[{\"vod_id\":\"v1\",\"vod_name\":\"合成影片\",\"vod_remarks\":\"更新至2集\"}]}";
    }

    @Override
    public String detailContent(List<String> ids) {
        String safe = ext.replace("\\", "\\\\").replace("\"", "\\\"");
        return "{\"list\":[{\"vod_id\":\"" + ids.get(0) + "\",\"vod_name\":\"合成影片\",\"vod_content\":\"ext=" + safe + "\",\"vod_play_from\":\"线路A$$$线路B\",\"vod_play_url\":\"第1集$http://cdn.test/1.m3u8#第2集$http://cdn.test/2.m3u8$$$正片$http://cdn.test/m.m3u8\"}]}";
    }

    @Override
    public String searchContent(String key, boolean quick) {
        return "{\"list\":[{\"vod_id\":\"v1\",\"vod_name\":\"合成影片 " + key + "\"}]}";
    }

    @Override
    public String playerContent(String flag, String id, List<String> vipFlags) {
        return "{\"parse\":0,\"url\":\"" + id + "\",\"header\":{\"User-Agent\":\"synthetic-UA\",\"Referer\":\"http://ref.test/\"}}";
    }

    @Override
    public Object[] proxyLocal(HashMap<String, String> params) {
        String marker = "proxy:" + params.getOrDefault("do", "");
        if (!"test".equals(params.get("do"))) marker = "bad";
        return new Object[]{200, Map.of("Content-Type", "audio/mpeg"), "audio/mpeg", marker.equals("proxy:test") ? new byte[]{1, 2, 3} : new byte[]{9}};
    }
}
"#;

const SLOW_JAVA: &str = r#"
package com.github.catvod.spider;

import com.github.catvod.crawler.Spider;

public class Slow extends Spider {
    @Override
    public String homeContent(boolean filter) {
        try {
            Thread.sleep(5000);
        } catch (InterruptedException ignored) {
        }
        return "{\"list\":[]}";
    }
}
"#;

struct Fixture {
    dir: PathBuf,
    jar: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn build_synthetic_jar() -> Fixture {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir =
        std::env::temp_dir().join(format!("tvbox-jvm-fixture-{}-{nanos}", std::process::id()));
    let src = dir.join("src/com/github/catvod/spider");
    let classes = dir.join("classes");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::create_dir_all(&classes).unwrap();
    std::fs::write(src.join("Synthetic.java"), SYNTHETIC_JAVA).unwrap();
    std::fs::write(src.join("Slow.java"), SLOW_JAVA).unwrap();
    let cp = javac_classpath();
    let compile = Command::new("javac")
        .arg("-encoding")
        .arg("UTF-8")
        .arg("-cp")
        .arg(&cp)
        .arg("-d")
        .arg(&classes)
        .arg(src.join("Synthetic.java"))
        .arg(src.join("Slow.java"))
        .output()
        .expect("javac must be on PATH");
    assert!(
        compile.status.success(),
        "javac failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let jar = dir.join("synthetic-spider.jar");
    let package = Command::new("jar")
        .arg("--create")
        .arg("--file")
        .arg(&jar)
        .arg("-C")
        .arg(&classes)
        .arg(".")
        .output()
        .expect("jar must be on PATH");
    assert!(
        package.status.success(),
        "jar failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&package.stdout),
        String::from_utf8_lossy(&package.stderr)
    );
    Fixture { dir, jar }
}

fn spawn_host(fixture: &Fixture) -> HostClient {
    let work = fixture.dir.join("host-work");
    HostClient::spawn(HostConfig::new("java", wildcard_classpath(), work)).expect("spawn JVM host")
}

#[test]
fn rejects_guarded_spider_jar() {
    let fixture = build_synthetic_jar();
    let asset_root = fixture.dir.join("guard-root");
    let assets = asset_root.join("assets");
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(assets.join("demo.guard"), b"guard-bytes").unwrap();
    let update = Command::new("jar")
        .arg("--update")
        .arg("--file")
        .arg(&fixture.jar)
        .arg("-C")
        .arg(&asset_root)
        .arg("assets")
        .output()
        .expect("jar must be on PATH");
    assert!(
        update.status.success(),
        "jar update failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&update.stdout),
        String::from_utf8_lossy(&update.stderr)
    );
    let client = spawn_host(&fixture);
    let error = client
        .prepare_jar(&fixture.jar)
        .expect_err("guarded jar must be rejected");
    assert!(
        error
            .to_string()
            .contains("guarded spider jars are not supported"),
        "unexpected error: {error}"
    );
}

fn headers() -> BTreeMap<String, String> {
    let mut h = BTreeMap::new();
    h.insert("User-Agent".to_owned(), "okhttp/3.12.0".to_owned());
    h
}

const TIMEOUT: Duration = Duration::from_secs(10);

#[test]
fn jar_prepare_open_calls_and_model_parsing() {
    let fixture = build_synthetic_jar();
    let client = spawn_host(&fixture);

    let health = client.health().expect("health");
    assert_eq!(health.jars, 0);
    assert_eq!(health.sites, 0);

    let prepared = client.prepare_jar(&fixture.jar).expect("prepare jar");
    assert!(!prepared.reused);
    assert!(!prepared.jar_key.is_empty());
    assert!(Path::new(&prepared.converted_jar).is_file());

    let handle = client
        .open_site(
            &prepared.jar_key,
            "csp_Synthetic",
            r#"{"k":"v"}"#,
            &headers(),
            "http://127.0.0.1:9/proxy",
        )
        .expect("open site");

    let home = parse_home(&client.home(&handle, false, TIMEOUT).expect("home")).expect("home json");
    assert_eq!(home.class[0].type_name, "电影");
    assert_eq!(home.list[0].vod_name, "合成影片");

    let category = parse_category(
        &client
            .category(&handle, "1", "1", false, json!({}), TIMEOUT)
            .expect("category"),
    )
    .expect("category json");
    assert_eq!(category.page, 1);
    assert_eq!(category.pagecount, 2);
    assert_eq!(category.list.len(), 1);

    let detail = parse_detail(
        &client
            .detail(&handle, &["v1".to_owned()], TIMEOUT)
            .expect("detail"),
    )
    .expect("detail json");
    assert_eq!(detail.vod_id, "v1");
    assert_eq!(detail.vod_content, r#"ext={"k":"v"}"#);
    let sources = parse_play_sources(&detail.vod_play_from, &detail.vod_play_url);
    assert_eq!(sources.len(), 2);
    assert_eq!(sources[0].episodes[1].url, "http://cdn.test/2.m3u8");

    let search = parse_search(
        &client
            .search(&handle, "关键词", false, None, TIMEOUT)
            .expect("search"),
    )
    .expect("search json");
    assert_eq!(search[0].vod_name, "合成影片 关键词");

    let player = parse_player(
        &client
            .play(&handle, "线路A", "http://cdn.test/1.m3u8", &[], TIMEOUT)
            .expect("play"),
    )
    .expect("player json");
    assert_eq!(player.url, "http://cdn.test/1.m3u8");
    assert_eq!(player.parse, 0);
    assert_eq!(
        player.header.get("User-Agent").map(String::as_str),
        Some("synthetic-UA")
    );

    let mut params = BTreeMap::new();
    params.insert("do".to_owned(), "test".to_owned());
    let proxy = client
        .proxy_local(&handle, &params, TIMEOUT)
        .expect("proxyLocal");
    assert_eq!(proxy[0], json!(200));
    assert_eq!(proxy[2], json!("audio/mpeg"));
    assert_eq!(proxy[3]["__base64"], json!("AQID"));

    let (logs, next) = client.logs(0).expect("logs");
    assert!(next > 0);
    assert!(
        !logs.is_empty(),
        "host logs should include prepare/open entries"
    );
    let (_, next2) = client.logs(next).expect("logs since next");
    assert!(next2 >= next);

    client.close_site(&handle).expect("close site");
    let health = client.health().expect("health after close");
    assert_eq!(health.sites, 0);
    assert_eq!(health.jars, 1);
}

#[test]
fn request_timeout_and_site_failures_stay_isolated() {
    let fixture = build_synthetic_jar();
    let client = spawn_host(&fixture);
    let prepared = client.prepare_jar(&fixture.jar).expect("prepare jar");
    let fast = client
        .open_site(
            &prepared.jar_key,
            "csp_Synthetic",
            "",
            &headers(),
            "http://127.0.0.1:9/proxy",
        )
        .expect("open Synthetic");
    let slow = client
        .open_site(
            &prepared.jar_key,
            "csp_Slow",
            "",
            &headers(),
            "http://127.0.0.1:9/proxy",
        )
        .expect("open Slow");

    let started = Instant::now();
    let err = client
        .home(&slow, false, Duration::from_millis(500))
        .expect_err("slow site must time out");
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "timeout should be prompt"
    );
    match &err {
        HostError::Remote { code, error, .. } => {
            assert_eq!(code.as_deref(), Some("timeout"), "error={error}");
            assert!(error.contains("timeout"), "{error}");
        }
        other => panic!("unexpected error {other:?}"),
    }

    // Another site keeps working while the slow one timed out.
    let home = parse_home(
        &client
            .home(&fast, false, TIMEOUT)
            .expect("fast site still works"),
    )
    .expect("home");
    assert!(!home.list.is_empty());

    // Unknown method fails with a reason and leaves the host healthy.
    let err = client
        .call_site(&fast, "doesNotExist", json!({}), Duration::from_secs(5))
        .expect_err("unknown method should fail");
    match &err {
        HostError::Remote { error, .. } => assert!(error.contains("unknown method"), "{error}"),
        other => panic!("unexpected error {other:?}"),
    }
    assert!(
        !client
            .home(&fast, false, TIMEOUT)
            .expect("site works after failed call")
            .is_empty()
    );
    let health = client.health().expect("host healthy after failures");
    assert_eq!(health.sites, 2);
}

#[test]
fn killed_host_is_restarted_and_jar_cache_reused() {
    let fixture = build_synthetic_jar();
    let mut client = spawn_host(&fixture);
    let first = client.prepare_jar(&fixture.jar).expect("prepare jar");
    let handle = client
        .open_site(
            &first.jar_key,
            "csp_Synthetic",
            "",
            &headers(),
            "http://127.0.0.1:9/proxy",
        )
        .expect("open site");
    assert!(
        !client
            .home(&handle, false, TIMEOUT)
            .expect("home before crash")
            .is_empty()
    );

    let old_pid = client.pid();
    client.kill_process().expect("kill host");
    std::thread::sleep(Duration::from_millis(150));
    assert!(!client.is_alive());

    let health = client.ensure_healthy().expect("restart host");
    assert_eq!(health.sites, 0);
    assert_ne!(client.pid(), old_pid);

    let again = client
        .prepare_jar(&fixture.jar)
        .expect("prepare after restart");
    assert!(again.reused, "prepared jar should come from disk cache");
    assert_eq!(again.jar_key, first.jar_key);
    let handle2 = client
        .open_site(
            &again.jar_key,
            "csp_Synthetic",
            "",
            &headers(),
            "http://127.0.0.1:9/proxy",
        )
        .expect("reopen site");
    let home = parse_home(
        &client
            .home(&handle2, false, TIMEOUT)
            .expect("home after restart"),
    )
    .expect("home");
    assert!(!home.list.is_empty());
}
