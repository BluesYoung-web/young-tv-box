//! Offline fixture tests for tvbox-core.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use base64::Engine as _;
use serde_json::json;
use tvbox_core::config::{ConfigFormat, decode_value, load_config_bytes};
use tvbox_core::jar::{
    fetch_spider_jar, find_zip_offset, is_zip, md5_hex, parse_spider_spec, read_zip_entry,
    resolve_spec_url,
};
use tvbox_core::play::{
    ParseKind, ResolvedPlay, looks_direct_media, parse_play_sources, resolve_parse,
    unwrap_local_proxy,
};
use tvbox_core::{
    CoreError, MediaProxy, Storage, parse_category, parse_detail, parse_home, parse_player,
    parse_search,
};

fn sample_config_value() -> serde_json::Value {
    json!({
        "sites": [
            {"key": "a", "name": "站点A", "type": 3, "api": "csp_Demo", "ext": "{}", "jar": "https://example.test/a.jar;md5;abc"},
            {"key": "b", "name": "drpy站", "type": 3, "api": "drpy2", "ext": ""},
            {"key": "c", "name": "XML站", "type": 1, "api": "https://example.test/xml"},
            {"key": "d", "name": "远程API", "type": 2, "api": "https://example.test/api"}
        ],
        "parses": [
            {"name": "解析1", "type": 1, "url": "http://parse.test/api"},
            {"name": "解析0", "type": 0, "url": ""}
        ],
        "flags": ["youku", "qq"],
        "rules": [{"name": "rule1", "hosts": ["a.test"], "regex": ["x"], "filter": ["y"]}],
        "headers": {"User-Agent": "okhttp/3.12.0"},
        "spider": "https://example.test/global_spider.jar;md5;deadbeef"
    })
}

#[test]
fn decodes_plain_and_json5_and_comments() {
    let text = serde_json::to_string(&sample_config_value()).unwrap();
    let decoded = load_config_bytes(text.as_bytes()).unwrap();
    assert_eq!(decoded.decoded.format, ConfigFormat::Json);
    assert_eq!(decoded.config.sites.len(), 4);
    assert_eq!(decoded.config.stats().java, 1);
    assert_eq!(decoded.config.stats().js, 1);
    assert_eq!(decoded.config.stats().xml, 1);
    assert_eq!(decoded.config.stats().remote_api, 1);

    let commented = r#"{
      // line comment
      "sites": [
        {"name": "A", "api": "csp_A", "type": 3, /* inline */ "ext": "{}"},
      ],
      "spider": "http://x/s.jar",
    }"#;
    let decoded = load_config_bytes(commented.as_bytes()).unwrap();
    assert!(matches!(
        decoded.decoded.format,
        ConfigFormat::Json5 | ConfigFormat::JsonWithComments
    ));
    assert_eq!(decoded.config.sites.len(), 1);
    assert_eq!(decoded.config.sites[0].api, "csp_A");
}

#[test]
fn decodes_base64_and_hex_with_garbage_prefix() {
    let text = serde_json::to_string(&sample_config_value()).unwrap();
    let b64 = base64::engine::general_purpose::STANDARD.encode(text.as_bytes());
    let payload = format!("prefix some text {b64} suffix");
    let decoded = load_config_bytes(payload.as_bytes()).unwrap();
    assert_eq!(decoded.decoded.format, ConfigFormat::Base64);
    assert_eq!(decoded.config.sites.len(), 4);

    let hex = hex::encode(text.as_bytes());
    let decoded = load_config_bytes(hex.as_bytes()).unwrap();
    assert_eq!(decoded.decoded.format, ConfigFormat::Hex);
    assert_eq!(decoded.config.sites.len(), 4);
}

#[test]
fn decodes_jpeg_tail_base64_config() {
    let payload = json!({
        "sites": [{"key": "sample", "name": "示例站点", "type": 3, "api": "csp_Demo"}],
        "spider": "https://example.test/global_spider.jar;md5;deadbeef"
    });
    let encoded =
        base64::engine::general_purpose::STANDARD.encode(serde_json::to_string(&payload).unwrap());
    let raw = format!("JPEG-FIXTURE**{encoded}");
    let decoded = load_config_bytes(raw.as_bytes()).unwrap();
    assert_eq!(decoded.decoded.format, ConfigFormat::JpegTailBase64);
    let config = decoded.config;
    assert_eq!(config.sites.len(), 1);
    assert_eq!(config.stats().java, 1);
    let spider = config.spider.clone().unwrap();
    let spec = parse_spider_spec(&spider);
    assert_eq!(spec.md5.as_deref(), Some("deadbeef"));
    assert!(spec.url.ends_with(".jar"));
    // Global spider jar applies to sites without their own jar.
    let site_without_jar = config
        .sites
        .iter()
        .find(|s| s.is_java() && s.jar.is_none())
        .unwrap();
    assert_eq!(site_without_jar.jar_spec(&config), Some(spider.as_str()));
    assert_eq!(config.java_jar_specs(), vec![spider]);
}

#[test]
fn collects_unique_java_jar_specs_in_config_order() {
    let text = r#"{
      "spider": "https://example.test/global.jar;md5;aaa",
      "sites": [
        {"key": "a", "name": "A", "type": 3, "api": "csp_A"},
        {"key": "b", "name": "B", "type": 3, "api": "csp_B", "jar": "https://example.test/custom.jar;md5;bbb"},
        {"key": "c", "name": "C", "type": 3, "api": "csp_C", "jar": "https://example.test/custom.jar;md5;bbb"},
        {"key": "d", "name": "D", "type": 3, "api": "csp_D"},
        {"key": "xml", "name": "XML", "type": 1, "api": "https://example.test/api.php/provide/vod/"}
      ]
    }"#;
    let config = load_config_bytes(text.as_bytes()).unwrap().config;
    assert_eq!(
        config.java_jar_specs(),
        vec![
            "https://example.test/global.jar;md5;aaa".to_owned(),
            "https://example.test/custom.jar;md5;bbb".to_owned(),
        ]
    );
}

#[test]
fn decodes_synthetic_site_config() {
    let text = r#"{
      "spider": "https://example.test/synthetic.jar;md5;abc",
      "sites": [
        {"key": "a", "name": "站点 A", "type": 3, "api": "csp_A"},
        {"key": "b", "name": "站点 B", "type": 3, "api": "csp_B", "jar": "https://example.test/synthetic.jar;md5;abc"}
      ]
    }"#;
    let decoded = load_config_bytes(text.as_bytes()).unwrap();
    assert_eq!(decoded.config.sites.len(), 2);
    assert_eq!(decoded.config.stats().java, 2);
    let spec = parse_spider_spec(decoded.config.spider.as_deref().unwrap());
    assert!(spec.md5.is_some());
}

#[test]
fn invalid_payload_reports_content_type_size_and_head() {
    let html = b"<html><body>400 Bad Request</body></html>";
    let err = decode_value(html).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("text/html"), "{msg}");
    assert!(msg.contains(&format!("{}", html.len())), "{msg}");
    assert!(msg.contains("head_hex"), "{msg}");
    assert!(msg.contains("3c68746d6c"), "{msg}");
}

#[test]
fn spider_spec_and_relative_urls() {
    let spec = parse_spider_spec(" http://a.test/s.jpg;md5;ABC123 ");
    assert_eq!(spec.url, "http://a.test/s.jpg");
    assert_eq!(spec.md5.as_deref(), Some("abc123"));
    let plain = parse_spider_spec("https://a.test/s.jar");
    assert!(plain.md5.is_none());
    assert_eq!(
        resolve_spec_url("spider.jar", "https://cfg.test/tv/list.json").unwrap(),
        "https://cfg.test/tv/spider.jar"
    );
    assert_eq!(
        resolve_spec_url("//cdn.test/s.jar", "https://cfg.test/tv").unwrap(),
        "https://cdn.test/s.jar"
    );
    assert_eq!(
        resolve_spec_url("http://cdn.test/s.jar", "https://cfg.test/tv").unwrap(),
        "http://cdn.test/s.jar"
    );
}

fn synthetic_zip() -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer.start_file("classes.dex", options).unwrap();
        writer.write_all(b"dex-bytes").unwrap();
        writer.start_file("assets/sample.bin", options).unwrap();
        writer.write_all(b"asset-bytes").unwrap();
        writer.finish().unwrap();
    }
    cursor.into_inner()
}

#[test]
fn finds_zip_offset_inside_jpeg_wrapper() {
    let zip = synthetic_zip();
    let mut wrapped = b"\xff\xd8\xff\xe0JFIF-prefix".to_vec();
    wrapped.extend_from_slice(&zip);
    let offset = find_zip_offset(&wrapped).unwrap();
    assert_eq!(offset, b"\xff\xd8\xff\xe0JFIF-prefix".len());
    assert!(is_zip(&wrapped));
    let stored = &wrapped[offset..];
    assert_eq!(
        read_zip_entry(stored, "classes.dex").unwrap().as_deref(),
        Some(&b"dex-bytes"[..])
    );
}

#[test]
fn downloads_verifies_caches_and_unwraps_spider_jar() {
    let zip = synthetic_zip();
    // Prepend a JPEG header to exercise zip-offset detection.
    let mut served = b"\xff\xd8\xff\xe0prefix".to_vec();
    served.extend_from_slice(&zip);
    let expected_md5 = md5_hex(&served);

    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let addr = server.server_addr().to_ip().unwrap();
    let expected_md5_thread = expected_md5.clone();
    let handle = std::thread::spawn(move || {
        let mut seen = 0;
        for request in server.incoming_requests() {
            let ua = request
                .headers()
                .iter()
                .find(|h| h.field.to_string().eq_ignore_ascii_case("user-agent"))
                .map(|h| h.value.as_str().to_owned());
            if ua.as_deref() != Some("okhttp/3.12.0") {
                let _ = request
                    .respond(tiny_http::Response::from_string("forbidden").with_status_code(403));
                continue;
            }
            seen += 1;
            let _ = &expected_md5_thread;
            let _ = request.respond(tiny_http::Response::from_data(served.clone()));
            // first download + mismatched-md5 attempt
            if seen >= 2 {
                break;
            }
        }
        seen
    });

    let cache = std::env::temp_dir().join(format!("tvbox-jar-cache-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache);
    let client = tvbox_core::jar::http_client(Duration::from_secs(10)).unwrap();
    let spec = format!("http://{addr}/spider.jpg;md5;{expected_md5}");
    let first = fetch_spider_jar(
        &spec,
        &format!("http://{addr}/config"),
        &cache,
        "v1",
        &client,
        &[],
        8 * 1024 * 1024,
    )
    .unwrap();
    assert!(!first.from_cache);
    assert_eq!(first.zip_offset, 10);
    assert_eq!(first.stored_len, zip.len());
    assert_eq!(first.actual_md5, expected_md5);
    let bytes = std::fs::read(&first.cache_path).unwrap();
    assert_eq!(
        read_zip_entry(&bytes, "assets/sample.bin")
            .unwrap()
            .unwrap(),
        b"asset-bytes"
    );

    let second = fetch_spider_jar(
        &spec,
        &format!("http://{addr}/config"),
        &cache,
        "v1",
        &client,
        &[],
        8 * 1024 * 1024,
    )
    .unwrap();
    assert!(second.from_cache);
    assert_eq!(second.cache_path, first.cache_path);

    // md5 mismatch is rejected before caching.
    let bad_spec = format!("http://{addr}/spider.jpg;md5;{}", "0".repeat(32));
    let err = fetch_spider_jar(
        &bad_spec,
        &format!("http://{addr}/config"),
        &cache,
        "v1",
        &client,
        &[],
        8 * 1024 * 1024,
    )
    .unwrap_err();
    assert!(
        matches!(err, CoreError::Message(ref m) if m.contains("md5 mismatch")),
        "{err}"
    );

    drop(client);
    // Ask the accept loop to end by connecting once; tiny_http has no shutdown.
    let _ = std::net::TcpStream::connect(addr);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn looks_direct_media_matches_media_suffixes_only() {
    assert!(looks_direct_media("https://cdn.test/a.M3U8?token=1"));
    assert!(looks_direct_media("https://cdn.test/a.mp4#frag"));
    assert!(looks_direct_media("HTTP://CDN.TEST/Movie.MKV"));
    assert!(looks_direct_media("http://cdn.test/live/01.ts?t=9"));
    assert!(looks_direct_media("http://cdn.test/x.m3u"));
    assert!(looks_direct_media("http://cdn.test/x.flv"));
    assert!(looks_direct_media("http://cdn.test/x.mov"));
    assert!(looks_direct_media("http://cdn.test/x.m4v"));
    assert!(!looks_direct_media("https://cdn.test/page"));
    assert!(!looks_direct_media("https://cdn.test/page?next=.m3u8"));
    assert!(!looks_direct_media("https://cdn.test/page#x.mp4"));
    assert!(!looks_direct_media("https://cdn.test/watch/123"));
    assert!(!looks_direct_media(""));
}

#[test]
fn unwraps_loopback_spider_proxy_urls() {
    let m3u8 = "http://127.0.0.1:-1/proxy?do=m3u8&url=https%3A%2F%2Fcdn.test%2Findex.m3u8&seg=1";
    let unwrapped = unwrap_local_proxy(m3u8).expect("local proxy should unwrap");
    assert_eq!(unwrapped.url, "https://cdn.test/index.m3u8");
    assert!(unwrapped.headers.is_empty());

    let pic = "http://127.0.0.1:-1/proxy?do=dnsPic&url=https%3A%2F%2Fimg.test%2Fa.webp&referer=https%3A%2F%2Fref.test%2F";
    let unwrapped = unwrap_local_proxy(pic).expect("poster proxy should unwrap");
    assert_eq!(unwrapped.url, "https://img.test/a.webp");
    assert_eq!(
        unwrapped.headers,
        vec![("Referer".to_owned(), "https://ref.test/".to_owned())]
    );

    let nested = "http://localhost:9978/proxy?do=m3u8&url=http%3A%2F%2F127.0.0.1%3A-1%2Fproxy%3Fdo%3Dm3u8%26url%3Dhttps%253A%252F%252Fcdn.test%252Fmaster.m3u8%26seg%3D1";
    let unwrapped = unwrap_local_proxy(nested).expect("nested local proxy should unwrap");
    assert_eq!(unwrapped.url, "https://cdn.test/master.m3u8");

    assert!(unwrap_local_proxy("https://cdn.test/index.m3u8").is_none());
    assert!(
        unwrap_local_proxy("http://127.0.0.1:9978/not-proxy?url=https%3A%2F%2Fcdn.test%2Fa.m3u8")
            .is_none()
    );
}

#[test]
fn media_proxy_unwraps_spider_local_proxy_playlists() {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let addr = server.server_addr().to_ip().unwrap();
    let encoded_seg =
        url::form_urlencoded::byte_serialize(format!("http://{addr}/seg.ts").as_bytes())
            .collect::<String>();
    let playlist = format!(
        "#EXTM3U\n#EXTINF:4,\nhttp://127.0.0.1:-1/proxy?do=seg&url={encoded_seg}&referer=https%3A%2F%2Fref.test%2F\n"
    );
    let playlist_thread = playlist.clone();
    let upstream = std::thread::spawn(move || {
        for request in server.incoming_requests() {
            let url = request.url().to_owned();
            if url == "/index.m3u8" {
                let _ = request.respond(
                    tiny_http::Response::from_string(playlist_thread.clone()).with_header(
                        tiny_http::Header::from_bytes(
                            "Content-Type",
                            "application/vnd.apple.mpegurl",
                        )
                        .unwrap(),
                    ),
                );
                continue;
            }
            if url == "/seg.ts" {
                let referer = request
                    .headers()
                    .iter()
                    .find(|h| h.field.to_string().eq_ignore_ascii_case("referer"))
                    .map(|h| h.value.as_str().to_owned());
                assert_eq!(referer.as_deref(), Some("https://ref.test/"));
                let body = b"segment-bytes".to_vec();
                let _ = request.respond(tiny_http::Response::from_data(body));
                break;
            }
            let _ = request
                .respond(tiny_http::Response::from_string("not found").with_status_code(404));
        }
    });

    let proxy = MediaProxy::start().unwrap();
    let target = format!("http://{addr}/index.m3u8");
    let encoded_target =
        url::form_urlencoded::byte_serialize(target.as_bytes()).collect::<String>();
    let wrapper = format!("http://127.0.0.1:-1/proxy?do=m3u8&url={encoded_target}&seg=1");
    let proxied = proxy.proxy_url(&wrapper, BTreeMap::new());
    let client = reqwest::blocking::Client::new();
    let playlist_body = client.get(&proxied).send().unwrap().text().unwrap();
    let seg_url = playlist_body
        .lines()
        .find(|line| !line.trim().is_empty() && !line.trim().starts_with('#'))
        .map(str::trim)
        .unwrap()
        .to_owned();
    assert!(seg_url.contains(proxy.token()), "{seg_url}");
    let seg = client.get(&seg_url).send().unwrap();
    assert_eq!(seg.status().as_u16(), 200);
    assert_eq!(seg.bytes().unwrap().as_ref(), b"segment-bytes");
    drop(proxy);
    upstream.join().unwrap();
}

#[test]
fn splits_play_sources_and_resolves_parses() {
    let sources = parse_play_sources(
        "线路A$$$线路B",
        "第1集$http://cdn.test/1.m3u8#第2集$http://cdn.test/2.m3u8$$$正片$http://cdn.test/movie.m3u8",
    );
    assert_eq!(sources.len(), 2);
    assert_eq!(sources[0].flag, "线路A");
    assert_eq!(sources[0].episodes.len(), 2);
    assert_eq!(sources[0].episodes[0].name, "第1集");
    assert_eq!(sources[0].episodes[0].url, "http://cdn.test/1.m3u8");
    assert_eq!(sources[1].episodes[0].name, "正片");

    // Missing `$` keeps the URL.
    let plain = parse_play_sources("A", "#http://cdn.test/direct.m3u8");
    assert_eq!(plain[0].episodes[0].url, "http://cdn.test/direct.m3u8");

    // Parse type 0 -> WebView sniff with injection script.
    let web_parse = tvbox_core::config::Parse {
        name: "解析0".to_owned(),
        kind: 0,
        url: String::new(),
        ext: String::new(),
    };
    assert_eq!(ParseKind::from_u32(0), ParseKind::WebView);
    let client = reqwest::blocking::Client::new();
    let resolved = resolve_parse(&web_parse, "http://page.test/watch", &client).unwrap();
    match resolved {
        ResolvedPlay::WebView {
            page_url,
            inject_js,
        } => {
            assert_eq!(page_url, "http://page.test/watch");
            assert!(inject_js.contains("postMessage"));
        }
        other => panic!("unexpected {other:?}"),
    }

    // Parse type 1 -> JSON interface returning direct URL + headers.
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let addr = server.server_addr().to_ip().unwrap();
    let handle = std::thread::spawn(move || {
        for request in server.incoming_requests() {
            assert!(request.url().contains("http://page.test/watch"));
            let body = json!({
                "parse": 0,
                "url": "http://cdn.test/real.m3u8",
                "header": {"User-Agent": "parse-UA", "Referer": "http://ref.test/"}
            })
            .to_string();
            let _ = request.respond(tiny_http::Response::from_string(body).with_header(
                tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap(),
            ));
            break;
        }
    });
    let json_parse = tvbox_core::config::Parse {
        name: "解析1".to_owned(),
        kind: 1,
        url: format!("http://{addr}/api?url="),
        ext: "{}".to_owned(),
    };
    let resolved = resolve_parse(&json_parse, "http://page.test/watch", &client).unwrap();
    match resolved {
        ResolvedPlay::Direct { url, headers } => {
            assert_eq!(url, "http://cdn.test/real.m3u8");
            assert_eq!(
                headers.get("User-Agent").map(String::as_str),
                Some("parse-UA")
            );
            assert_eq!(
                headers.get("Referer").map(String::as_str),
                Some("http://ref.test/")
            );
        }
        other => panic!("unexpected {other:?}"),
    }
    let _ = handle.join();
}

#[test]
fn parses_home_category_and_synthetic_detail_search_player() {
    let home = parse_home(
        r#"{
          "class": [{"type_id": "1", "type_name": "电影"}],
          "list": [{"vod_id": "1", "vod_name": "示例影片", "vod_pic": "https://example.test/poster.jpg", "vod_remarks": "测试"}]
        }"#,
    )
    .unwrap();
    assert!(!home.class.is_empty());
    assert!(!home.list.is_empty());
    let category = parse_category(
        r#"{
          "page": 1, "pagecount": 1, "limit": "20", "total": 1,
          "list": [{"vod_id": "1", "vod_name": "示例影片", "vod_pic": "https://example.test/poster.jpg"}]
        }"#,
    )
    .unwrap();
    assert!(!category.list.is_empty());
    assert!(category.page >= 1);

    let detail = parse_detail(
        r#"{"list":[{"vod_id":"123","vod_name":"示例","vod_pic":"http://p","vod_content":"简介","vod_play_from":"A$$$B","vod_play_url":"第1集$http://u/1#第2集$http://u/2$$$正片$http://u/m"}]}"#,
    )
    .unwrap();
    assert_eq!(detail.vod_id, "123");
    assert_eq!(
        parse_play_sources(&detail.vod_play_from, &detail.vod_play_url).len(),
        2
    );

    let search = parse_search(r#"{"list":[{"vod_id":7,"vod_name":"搜到"}]}"#).unwrap();
    assert_eq!(search[0].vod_id, "7");

    let player = parse_player(
        r#"{"parse":0,"url":"http://cdn/x.m3u8","header":{"User-Agent":"UA","Referer":"R"}}"#,
    )
    .unwrap();
    assert_eq!(player.parse, 0);
    assert_eq!(player.url, "http://cdn/x.m3u8");
    assert_eq!(
        player.header.get("User-Agent").map(String::as_str),
        Some("UA")
    );
}

#[test]
fn proxy_forwards_headers_range_head_redirects_and_streams() {
    // Upstream server: requires custom header and UA, supports Range/HEAD/302.
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let addr = server.server_addr().to_ip().unwrap();
    let payload: Vec<u8> = (0..4096u32).map(|i| (i % 251) as u8).collect();
    let payload_thread = payload.clone();
    let upstream = std::thread::spawn(move || {
        let mut served = 0;
        for request in server.incoming_requests() {
            served += 1;
            eprintln!(
                "[upstream] #{} {} {}",
                served,
                request.method(),
                request.url()
            );
            let get_header = |name: &str| {
                request
                    .headers()
                    .iter()
                    .find(|h| h.field.to_string().eq_ignore_ascii_case(name))
                    .map(|h| h.value.as_str().to_owned())
            };
            if get_header("X-Test").as_deref() != Some("yes")
                || get_header("User-Agent").as_deref() != Some("tvbox-test/1.0")
            {
                let _ = request
                    .respond(tiny_http::Response::from_string("bad headers").with_status_code(400));
                if served >= 9 {
                    break;
                }
                continue;
            }
            let path = request.url().split('?').next().unwrap_or("").to_owned();
            if path == "/redirect" {
                let _ = request.respond(
                    tiny_http::Response::empty(tiny_http::StatusCode::from(302u16))
                        .with_header(tiny_http::Header::from_bytes("Location", "/file").unwrap()),
                );
                continue;
            }
            let is_head = request.method() == &tiny_http::Method::Head;
            if path == "/master.m3u8" {
                let body = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-STREAM-INF:BANDWIDTH=1280000\nvariant.m3u8\n";
                let _ = request.respond(
                    tiny_http::Response::from_string(body).with_header(
                        tiny_http::Header::from_bytes(
                            "Content-Type",
                            "application/vnd.apple.mpegurl",
                        )
                        .unwrap(),
                    ),
                );
                if served >= 9 {
                    break;
                }
                continue;
            }
            if path == "/variant.m3u8" {
                let body = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\",IV=0x1\n#EXTINF:4.0,\nseg.ts\n#EXT-X-ENDLIST\n";
                let _ = request.respond(
                    tiny_http::Response::from_string(body).with_header(
                        tiny_http::Header::from_bytes(
                            "Content-Type",
                            "application/vnd.apple.mpegurl",
                        )
                        .unwrap(),
                    ),
                );
                if served >= 9 {
                    break;
                }
                continue;
            }
            if path == "/seg.ts" {
                let _ = request.respond(
                    tiny_http::Response::from_data(b"segment-bytes".to_vec()).with_header(
                        tiny_http::Header::from_bytes("Content-Type", "video/mp2t").unwrap(),
                    ),
                );
                if served >= 9 {
                    break;
                }
                continue;
            }
            if path == "/key.bin" {
                let _ = request.respond(tiny_http::Response::from_data(
                    b"KEY0123456789ABCD".to_vec(),
                ));
                if served >= 9 {
                    break;
                }
                continue;
            }
            if let Some(range) = get_header("Range") {
                let Some(spec) = range.strip_prefix("bytes=") else {
                    let _ = request.respond(
                        tiny_http::Response::from_string("bad range").with_status_code(400),
                    );
                    if served >= 9 {
                        break;
                    }
                    continue;
                };
                let Some((start_raw, end_raw)) = spec.split_once('-') else {
                    let _ = request.respond(
                        tiny_http::Response::from_string("bad range").with_status_code(400),
                    );
                    if served >= 9 {
                        break;
                    }
                    continue;
                };
                let start: usize = if start_raw.is_empty() {
                    0
                } else {
                    start_raw.parse().unwrap_or(0)
                };
                let end: usize = if end_raw.is_empty() {
                    payload_thread.len() - 1
                } else {
                    end_raw.parse().unwrap_or(payload_thread.len() - 1)
                };
                let end = end.min(payload_thread.len() - 1);
                if start > end || start >= payload_thread.len() {
                    let _ = request
                        .respond(tiny_http::Response::from_string("range").with_status_code(416));
                    if served >= 9 {
                        break;
                    }
                    continue;
                }
                let body = payload_thread[start..=end].to_vec();
                let headers = vec![
                    tiny_http::Header::from_bytes(
                        "Content-Range",
                        format!("bytes {start}-{end}/{}", payload_thread.len()),
                    )
                    .unwrap(),
                    tiny_http::Header::from_bytes("Accept-Ranges", "bytes").unwrap(),
                    tiny_http::Header::from_bytes("Content-Type", "video/mp2t").unwrap(),
                ];
                let _ = request.respond(tiny_http::Response::new(
                    tiny_http::StatusCode::from(206u16),
                    headers,
                    Cursor::new(body.clone()),
                    Some(body.len()),
                    None,
                ));
                if served >= 9 {
                    break;
                }
                continue;
            }
            if is_head {
                let _ = request.respond(tiny_http::Response::new(
                    tiny_http::StatusCode::from(200u16),
                    vec![
                        tiny_http::Header::from_bytes(
                            "Content-Length",
                            payload_thread.len().to_string().as_bytes().to_vec(),
                        )
                        .unwrap(),
                        tiny_http::Header::from_bytes("Content-Type", "video/mp2t").unwrap(),
                    ],
                    Cursor::new(Vec::new()),
                    Some(0),
                    None,
                ));
                if served >= 9 {
                    break;
                }
                continue;
            }
            let _ = request.respond(
                tiny_http::Response::from_data(payload_thread.clone()).with_header(
                    tiny_http::Header::from_bytes("Content-Type", "video/mp2t").unwrap(),
                ),
            );
            if served >= 9 {
                break;
            }
        }
    });

    let proxy = MediaProxy::start().unwrap();
    let mut headers = BTreeMap::new();
    headers.insert("X-Test".to_owned(), "yes".to_owned());
    headers.insert("User-Agent".to_owned(), "tvbox-test/1.0".to_owned());
    let url = proxy.proxy_url(&format!("http://{addr}/file"), headers.clone());
    assert!(url.contains(proxy.token()));
    let client = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();

    // Range/206
    let resp = client
        .get(&url)
        .header("Range", "bytes=10-19")
        .send()
        .unwrap();
    assert_eq!(resp.status().as_u16(), 206);
    assert_eq!(
        resp.headers()
            .get("accept-ranges")
            .and_then(|v| v.to_str().ok()),
        Some("bytes")
    );
    assert_eq!(
        resp.headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok()),
        Some("bytes 10-19/4096")
    );
    assert_eq!(resp.bytes().unwrap().as_ref(), &payload[10..=19]);

    // Full 200 stream
    let resp = client
        .get(&url)
        .header("Range", "bytes=4090-")
        .send()
        .unwrap();
    assert_eq!(resp.status().as_u16(), 206);
    assert_eq!(resp.bytes().unwrap().as_ref(), &payload[4090..]);

    // HEAD
    let resp = client.head(&url).send().unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    assert_eq!(
        resp.headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok()),
        Some("4096")
    );

    // Redirect rewritten through proxy
    let redirect_url = proxy.proxy_url(&format!("http://{addr}/redirect"), headers.clone());
    let resp = client.get(&redirect_url).send().unwrap();
    assert_eq!(resp.status().as_u16(), 302);
    let location = resp
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .to_owned();
    assert!(location.contains(proxy.token()), "{location}");
    let followed = client.get(&location).send().unwrap();
    assert_eq!(followed.status().as_u16(), 200);
    assert_eq!(followed.bytes().unwrap().len(), payload.len());

    // HLS playlist rewriting: master -> variant -> segment + key, all proxied.
    let master_url = proxy.proxy_url(&format!("http://{addr}/master.m3u8"), headers.clone());
    let master = client.get(&master_url).send().unwrap();
    assert_eq!(master.status().as_u16(), 200);
    assert_eq!(
        master
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok()),
        Some("application/vnd.apple.mpegurl")
    );
    let master_len = master
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let master_body = master.text().unwrap();
    assert_eq!(
        master_len.as_deref(),
        Some(master_body.len().to_string().as_str())
    );
    assert!(master_body.contains("#EXTM3U"), "{master_body}");
    let variant_url = master_body
        .lines()
        .find(|line| !line.trim().is_empty() && !line.trim().starts_with('#'))
        .map(str::trim)
        .unwrap()
        .to_owned();
    assert!(variant_url.contains(proxy.token()), "{variant_url}");

    let variant = client.get(&variant_url).send().unwrap();
    assert_eq!(variant.status().as_u16(), 200);
    let variant_body = variant.text().unwrap();
    assert!(variant_body.contains("#EXT-X-KEY"), "{variant_body}");
    let key_url = variant_body
        .split("URI=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_owned();
    assert!(key_url.contains(proxy.token()), "{key_url}");
    let seg_url = variant_body
        .lines()
        .find(|line| !line.trim().is_empty() && !line.trim().starts_with('#'))
        .map(str::trim)
        .unwrap()
        .to_owned();
    assert!(seg_url.contains(proxy.token()), "{seg_url}");

    let seg = client.get(&seg_url).send().unwrap();
    assert_eq!(seg.status().as_u16(), 200);
    assert_eq!(seg.bytes().unwrap().as_ref(), b"segment-bytes");
    let key = client.get(&key_url).send().unwrap();
    assert_eq!(key.status().as_u16(), 200);
    assert_eq!(key.bytes().unwrap().as_ref(), b"KEY0123456789ABCD");

    // Wrong token and unknown id fail closed.
    let bad = url.replace(proxy.token(), "nope");
    assert_eq!(client.get(&bad).send().unwrap().status().as_u16(), 404);
    let unknown = format!("{}/media/999999", proxy.base_url());
    assert_eq!(client.get(&unknown).send().unwrap().status().as_u16(), 404);
    drop(proxy);
    let _ = upstream.join();
}

#[test]
fn storage_and_search_cancel_smoke() {
    let storage = Storage::open_in_memory().unwrap();
    assert!(storage.list_sources().unwrap().is_empty());
    let cancel = Arc::new(AtomicBool::new(false));
    let tasks: Vec<(String, tvbox_core::search::SearchFn)> =
        vec![("s".to_owned(), Box::new(|| Ok(Vec::new())))];
    let results =
        tvbox_core::search::search_parallel(tasks, Duration::from_millis(200), cancel.clone());
    assert_eq!(results.len(), 1);
    cancel.store(true, Ordering::Relaxed);
    let tasks: Vec<(String, tvbox_core::search::SearchFn)> =
        vec![("s".to_owned(), Box::new(|| Ok(Vec::new())))];
    let results = tvbox_core::search::search_parallel(tasks, Duration::from_millis(200), cancel);
    assert_eq!(results[0].state, tvbox_core::search::SearchState::Cancelled);
}
