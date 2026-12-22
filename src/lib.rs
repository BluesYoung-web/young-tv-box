//! Young TV Box app shell: sources, browse, search, detail, player,
//! favorites/history and diagnostics screens over the Rust core and JVM host.

mod backend;
mod ui;

use std::collections::BTreeMap;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use backend::{AppBackend, Diagnostics};
use nsh_base::{SliderValue, input, slider, theme};
use nsh_core::element::desktop::window as app_window;
use nsh_core::element::native;
use nsh_core::prelude::*;
use serde_json::json;
use tvbox_core::config::Site;
use tvbox_core::models::{Category, Home, VideoDetail, VideoItem};
use tvbox_core::play::PlaySource;
use tvbox_core::storage::{FavoriteRow, HistoryRow, SourceRow};
use ui::{
    CONTROL_H, SIDEBAR_W, badge, pill, pill_dim, primary_button, search_input, secondary_button,
    section_label, sidebar_item,
};

type SharedBackend = Arc<Mutex<AppBackend>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Screen {
    Sources,
    Browse,
    Search,
    Detail,
    Player,
    Library,
    Settings,
}

#[derive(Clone, Debug, PartialEq)]
struct SiteUi {
    key: String,
    name: String,
    api: String,
}

#[derive(Clone, Debug, PartialEq)]
struct DetailUi {
    source_id: i64,
    site_key: String,
    site_name: String,
    detail: VideoDetail,
    sources: Vec<PlaySource>,
    favorite: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
enum PlayerEngine {
    #[default]
    Builtin,
    Mpv,
}

impl PlayerEngine {
    fn as_key(self) -> &'static str {
        match self {
            Self::Builtin => "builtin",
            Self::Mpv => "mpv",
        }
    }

    fn from_key(key: Option<&str>) -> Self {
        match key {
            Some("mpv") => Self::Mpv,
            _ => Self::Builtin,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Builtin => "内置播放器",
            Self::Mpv => "MPV 播放器",
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Builtin => Self::Mpv,
            Self::Mpv => Self::Builtin,
        }
    }
}

static PLAY_TOKEN_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_play_token() -> String {
    format!("play-{}", PLAY_TOKEN_SEQ.fetch_add(1, Ordering::Relaxed))
}

fn parse_json_f64(value: &serde_json::Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|s| s.parse::<f64>().ok()))
}

#[derive(Clone, Debug, PartialEq)]
struct PlayerUi {
    source_id: i64,
    site_key: String,
    site_name: String,
    vod_id: String,
    vod_name: String,
    vod_pic: String,
    episode_index: i64,
    episode_name: String,
    flag: String,
    kind: String,
    url: String,
    original_url: String,
    page_url: String,
    inject_js: String,
    headers: BTreeMap<String, String>,
    reason: String,
    paused: bool,
    time_pos: f64,
    duration: f64,
    volume: f64,
    status: String,
    resume_ms: i64,
    engine: PlayerEngine,
    play_token: String,
}

#[native_module("young-tv-box/native")]
fn native_module(registry: &mut Registry) {
    registry.register::<App>();
}

#[cfg(target_os = "macos")]
#[native_components(macos)]
fn register_native_components(components: &nsh_platform_macos::Components) {
    young_tv_player::register(components);
}

fn format_time(ms: i64) -> String {
    let total = (ms.max(0) / 1000) as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn progress_text(position_ms: i64, duration_ms: i64) -> String {
    if duration_ms > 0 {
        let pct = ((position_ms.max(0) as f64 / duration_ms as f64) * 100.0).round() as i64;
        format!(
            "{} / {} ({}%)",
            format_time(position_ms),
            format_time(duration_ms),
            pct.clamp(0, 100)
        )
    } else if position_ms > 0 {
        format!("看到 {}", format_time(position_ms))
    } else {
        "未开始".to_owned()
    }
}

fn site_to_ui(sites: &[Site]) -> Vec<SiteUi> {
    sites
        .iter()
        .map(|s| SiteUi {
            key: s.key.clone(),
            name: if s.name.trim().is_empty() {
                s.key.clone()
            } else {
                s.name.clone()
            },
            api: s.api.clone(),
        })
        .collect()
}

fn with_home_category(mut class: Vec<Category>) -> Vec<Category> {
    class.insert(
        0,
        Category {
            type_id: String::new(),
            type_name: "首页".to_owned(),
            type_flag: String::new(),
        },
    );
    class
}

fn persist_player_engine(backend: SharedBackend, engine: PlayerEngine) {
    spawn(async move {
        let _ = blocking(move || -> Result<(), String> {
            let guard = backend.lock().map_err(|_| "backend lock".to_owned())?;
            guard.set_setting("player_engine", engine.as_key())
        })
        .await;
    });
}

fn set_default_player_engine(
    backend: SharedBackend,
    player_engine: Signal<PlayerEngine>,
    status: Signal<String>,
    engine: PlayerEngine,
) {
    if engine == PlayerEngine::Mpv && !cfg!(target_os = "macos") {
        status.set("MPV 播放器仅在 macOS 上可用".to_owned());
        return;
    }
    player_engine.set(engine);
    persist_player_engine(backend, engine);
    status.set(format!("默认播放器：{}", engine.label()));
}

fn switch_player_engine(
    backend: SharedBackend,
    player: Signal<Option<PlayerUi>>,
    player_engine: Signal<PlayerEngine>,
    status: Signal<String>,
) {
    let Some(mut p) = player.get() else {
        return;
    };
    if p.kind != "direct" {
        status.set("当前内容不是直链媒体，无法切换播放器".to_owned());
        return;
    }
    let next = p.engine.other();
    if next == PlayerEngine::Mpv && !cfg!(target_os = "macos") {
        status.set("MPV 播放器仅在 macOS 上可用".to_owned());
        return;
    }
    let position_ms = (p.time_pos.max(0.0) * 1000.0) as i64;
    p.engine = next;
    p.play_token = next_play_token();
    p.paused = next == PlayerEngine::Builtin && position_ms > 1000;
    p.resume_ms = if next == PlayerEngine::Builtin {
        position_ms
    } else {
        0
    };
    p.status = format!("正在切换到{}...", next.label());
    player.set(Some(p));
    player_engine.set(next);
    persist_player_engine(backend, next);
    status.set(format!("已切换到{}", next.label()));
}

fn player_error_banner(
    player: Signal<Option<PlayerUi>>,
    status: Signal<String>,
    backend: SharedBackend,
    player_engine: Signal<PlayerEngine>,
) -> impl IntoElement {
    when(
        move || {
            player
                .get()
                .map(|p| p.status.starts_with("播放错误"))
                .unwrap_or(false)
        },
        move || {
            let b = backend.clone();
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .w_full()
                .px_4()
                .py_2()
                .child(
                    view().flex_1().child(
                        text(move || player.get().map(|p| p.status).unwrap_or_default())
                            .text_size(px(14.0))
                            .line_height(px(22.0))
                            .text_color(move || theme().destructive),
                    ),
                )
                .child(small_button("切换播放器", 32.0, move || {
                    switch_player_engine(b.clone(), player, player_engine, status);
                }))
        },
    )
}

fn save_progress_async(backend: SharedBackend, p: &PlayerUi) {
    if p.kind != "direct" || p.vod_id.is_empty() || p.time_pos <= 0.0 {
        return;
    }
    let info = p.clone();
    let position_ms = (info.time_pos * 1000.0) as i64;
    let duration_ms = (info.duration.max(0.0) * 1000.0) as i64;
    spawn(async move {
        let _ = blocking(move || -> Result<(), String> {
            let guard = backend.lock().map_err(|_| "backend lock".to_owned())?;
            guard.record_progress(
                info.source_id,
                &info.site_key,
                &info.vod_id,
                &info.vod_name,
                &info.vod_pic,
                info.episode_index,
                &info.episode_name,
                position_ms,
                duration_ms,
            )
        })
        .await;
    });
}

fn open_site_and_home(
    backend: SharedBackend,
    site_key: String,
    categories: Signal<Vec<Category>>,
    items: Signal<Vec<VideoItem>>,
    page: Signal<i64>,
    pagecount: Signal<i64>,
    selected_tid: Signal<String>,
    active_site_key: Signal<String>,
    active_site_name: Signal<String>,
    screen: Signal<Screen>,
    status: Signal<String>,
) {
    spawn(async move {
        status.set("正在打开站点并获取首页...".to_owned());
        let key = site_key.clone();
        let result = blocking(move || -> Result<(Site, Home), String> {
            let mut guard = backend.lock().map_err(|_| "backend lock".to_owned())?;
            let site = guard.select_site(&key)?;
            let home = guard.home()?;
            Ok((site, home))
        })
        .await
        .unwrap_or_else(|e| Err(format!("后台任务失败: {e}")));
        match result {
            Ok((site, home)) => {
                active_site_key.set(site.key.clone());
                active_site_name.set(site.name.clone());
                categories.set(with_home_category(home.class));
                items.set(home.list);
                page.set(1);
                pagecount.set(1);
                selected_tid.set(String::new());
                screen.set(Screen::Browse);
                status.set(format!(
                    "站点：{} · 首页 {} 条",
                    site.name,
                    items.get().len()
                ));
            }
            Err(e) => status.set(format!("打开站点失败: {e}")),
        }
    });
}

fn open_source_flow(
    backend: SharedBackend,
    source_id: i64,
    sites: Signal<Vec<SiteUi>>,
    active_source_name: Signal<String>,
    categories: Signal<Vec<Category>>,
    items: Signal<Vec<VideoItem>>,
    page: Signal<i64>,
    pagecount: Signal<i64>,
    selected_tid: Signal<String>,
    active_site_key: Signal<String>,
    active_site_name: Signal<String>,
    screen: Signal<Screen>,
    status: Signal<String>,
) {
    spawn(async move {
        status.set("正在加载配置源与站点...".to_owned());
        let result = blocking(
            move || -> Result<(String, Vec<SiteUi>, Result<Option<(Site, Home)>, String>), String> {
                let mut guard = backend.lock().map_err(|_| "backend lock".to_owned())?;
                let source_name = guard
                    .list_sources()
                    .ok()
                    .and_then(|rows| rows.into_iter().find(|r| r.id == source_id))
                    .map(|r| r.name)
                    .unwrap_or_default();
                let site_list = guard.activate_source(source_id)?;
                let sites_ui = site_to_ui(&site_list);
                let opened: Result<Option<(Site, Home)>, String> = match site_list.first() {
                    Some(first) => guard
                        .select_site(&first.key)
                        .and_then(|site| guard.home().map(|home| (site, home)))
                        .map(Some)
                        .map_err(|e| {
                            format!("已加载 {} 个站点，但打开首个站点失败: {e}", site_list.len())
                        }),
                    None => Ok(None),
                };
                Ok((source_name, sites_ui, opened))
            },
        )
        .await
        .unwrap_or_else(|e| Err(format!("后台任务失败: {e}")));
        match result {
            Ok((source_name, site_list, opened)) => {
                let count = site_list.len();
                if !source_name.is_empty() {
                    active_source_name.set(source_name);
                }
                sites.set(site_list);
                match opened {
                    Ok(Some((site, home))) => {
                        active_site_key.set(site.key.clone());
                        active_site_name.set(site.name.clone());
                        categories.set(with_home_category(home.class));
                        items.set(home.list);
                        page.set(1);
                        pagecount.set(1);
                        selected_tid.set(String::new());
                        screen.set(Screen::Browse);
                        status.set(format!("已加载 {} 个站点 · 当前：{}", count, site.name));
                    }
                    Ok(None) => status.set("配置源中没有可用的 Java spider 站点".to_owned()),
                    Err(e) => status.set(e),
                }
            }
            Err(e) => status.set(format!("加载配置源失败: {e}")),
        }
    });
}

fn load_browse_page(
    backend: SharedBackend,
    tid: String,
    pg: i64,
    items: Signal<Vec<VideoItem>>,
    page: Signal<i64>,
    pagecount: Signal<i64>,
    status: Signal<String>,
) {
    spawn(async move {
        status.set("正在加载内容...".to_owned());
        let result = blocking(move || -> Result<(Vec<VideoItem>, i64, i64), String> {
            let mut guard = backend.lock().map_err(|_| "backend lock".to_owned())?;
            if tid.trim().is_empty() {
                let home = guard.home()?;
                Ok((home.list, 1, 1))
            } else {
                let page_data = guard.category(&tid, pg, false, json!({}))?;
                Ok((
                    page_data.list,
                    page_data.page.max(pg),
                    page_data.pagecount.max(1),
                ))
            }
        })
        .await
        .unwrap_or_else(|e| Err(format!("后台任务失败: {e}")));
        match result {
            Ok((list, current, pages)) => {
                let n = list.len();
                items.set(list);
                page.set(current);
                pagecount.set(pages);
                status.set(format!("第 {current}/{pages} 页 · {n} 条"));
            }
            Err(e) => status.set(format!("加载内容失败: {e}")),
        }
    });
}

fn msearch_keyword(id: &str) -> Option<String> {
    let rest = id.strip_prefix("msearch:")?;
    let rest = rest.trim_start_matches('#');
    let keyword = rest.split("###").next().unwrap_or(rest).trim();
    if keyword.is_empty() {
        None
    } else {
        Some(keyword.to_owned())
    }
}

fn run_search(
    backend: SharedBackend,
    key: String,
    all_sites: bool,
    search_results: Signal<Vec<backend::SearchHit>>,
    search_seq: Signal<u64>,
    search_loading: Signal<bool>,
    search_active_key: Signal<String>,
    status: Signal<String>,
) {
    let seq = search_seq.get().wrapping_add(1);
    search_seq.set(seq);
    search_loading.set(true);
    search_active_key.set(key.clone());
    status.set(if all_sites {
        format!("正在全站搜索：{key}")
    } else {
        format!("正在搜索：{key}")
    });
    spawn(async move {
        let b_task = backend.clone();
        let key_task = key.clone();
        let result = blocking(move || -> Result<Vec<backend::SearchHit>, String> {
            let mut guard = b_task.lock().map_err(|_| "backend lock".to_owned())?;
            if all_sites {
                guard.search_all(&key_task)
            } else {
                let list = guard.search(&key_task)?;
                let source_id = guard.active_source_id();
                let (site_key, site_name) = guard
                    .active_site()
                    .map(|site| (site.key.clone(), site.name.clone()))
                    .unwrap_or_default();
                Ok(list
                    .into_iter()
                    .map(|item| backend::SearchHit {
                        source_id,
                        site_key: site_key.clone(),
                        site_name: site_name.clone(),
                        item,
                    })
                    .collect())
            }
        })
        .await
        .unwrap_or_else(|e| Err(format!("后台任务失败: {e}")));
        if search_seq.get() != seq {
            return;
        }
        search_loading.set(false);
        match result {
            Ok(list) => {
                let n = list.len();
                search_results.set(list);
                if all_sites {
                    status.set(format!("全站搜索「{key}」：{n} 条结果"));
                } else {
                    status.set(format!("搜索「{key}」：{n} 条结果"));
                }
            }
            Err(e) => status.set(format!("搜索失败: {e}")),
        }
    });
}

fn open_detail(
    backend: SharedBackend,
    id: String,
    detail: Signal<Option<DetailUi>>,
    selected_flag: Signal<String>,
    screen: Signal<Screen>,
    status: Signal<String>,
) {
    spawn(async move {
        status.set("正在加载详情...".to_owned());
        let result = blocking(
            move || -> Result<(i64, String, String, backend::DetailData, bool), String> {
                let mut guard = backend.lock().map_err(|_| "backend lock".to_owned())?;
                let data = guard.detail(&id)?;
                let source_id = guard.active_source_id();
                let site_key = guard
                    .active_site()
                    .map(|s| s.key.clone())
                    .unwrap_or_default();
                let site_name = guard
                    .active_site()
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                let fav = if source_id > 0 && !site_key.is_empty() {
                    guard
                        .is_favorite(source_id, &site_key, &data.detail.vod_id)
                        .unwrap_or(false)
                } else {
                    false
                };
                Ok((source_id, site_key, site_name, data, fav))
            },
        )
        .await
        .unwrap_or_else(|e| Err(format!("后台任务失败: {e}")));
        match result {
            Ok((source_id, site_key, site_name, data, favorite)) => {
                let first_flag = data
                    .sources
                    .first()
                    .map(|s| s.flag.clone())
                    .unwrap_or_default();
                selected_flag.set(first_flag);
                detail.set(Some(DetailUi {
                    source_id,
                    site_key,
                    site_name,
                    detail: data.detail,
                    sources: data.sources,
                    favorite,
                }));
                screen.set(Screen::Detail);
                status.set("详情已加载".to_owned());
            }
            Err(e) => status.set(format!("加载详情失败: {e}")),
        }
    });
}

fn open_library_detail(
    backend: SharedBackend,
    source_id: i64,
    site_key: String,
    vod_id: String,
    sites: Signal<Vec<SiteUi>>,
    active_source_name: Signal<String>,
    detail: Signal<Option<DetailUi>>,
    selected_flag: Signal<String>,
    active_site_key: Signal<String>,
    active_site_name: Signal<String>,
    screen: Signal<Screen>,
    status: Signal<String>,
) {
    spawn(async move {
        status.set("正在打开站点并加载详情...".to_owned());
        let result = blocking(
            move || -> Result<(String, Vec<SiteUi>, String, String, String, backend::DetailData, bool), String> {
            let mut guard = backend.lock().map_err(|_| "backend lock".to_owned())?;
            let source_name = guard
                .list_sources()
                .ok()
                .and_then(|rows| rows.into_iter().find(|r| r.id == source_id))
                .map(|r| r.name)
                .unwrap_or_default();
            let (site_list, site) = guard.activate_site_for(source_id, &site_key)?;
            let data = guard.detail(&vod_id)?;
            let fav = guard
                .is_favorite(source_id, &site_key, &data.detail.vod_id)
                .unwrap_or(false);
            Ok((
                source_name,
                site_to_ui(&site_list),
                site.key,
                site.name,
                data.detail.vod_id.clone(),
                data,
                fav,
            ))
        })
        .await
        .unwrap_or_else(|e| Err(format!("后台任务失败: {e}")));
        match result {
            Ok((source_name, site_list, site_key, site_name, _vod_id, data, favorite)) => {
                if !source_name.is_empty() {
                    active_source_name.set(source_name);
                }
                sites.set(site_list);
                active_site_key.set(site_key.clone());
                active_site_name.set(site_name.clone());
                let first_flag = data
                    .sources
                    .first()
                    .map(|s| s.flag.clone())
                    .unwrap_or_default();
                selected_flag.set(first_flag);
                detail.set(Some(DetailUi {
                    source_id,
                    site_key,
                    site_name,
                    detail: data.detail,
                    sources: data.sources,
                    favorite,
                }));
                screen.set(Screen::Detail);
                status.set("详情已加载".to_owned());
            }
            Err(e) => status.set(format!("加载详情失败: {e}")),
        }
    });
}

fn load_diagnostics(
    backend: SharedBackend,
    diagnostics: Signal<Option<Diagnostics>>,
    status: Signal<String>,
) {
    spawn(async move {
        status.set("正在运行诊断...".to_owned());
        let result = blocking(move || -> Result<Diagnostics, String> {
            let mut guard = backend.lock().map_err(|_| "backend lock".to_owned())?;
            Ok(guard.diagnostics())
        })
        .await
        .unwrap_or_else(|e| Err(format!("后台任务失败: {e}")));
        match result {
            Ok(d) => {
                status.set(if d.host_alive {
                    "诊断完成：JVM host 在线".to_owned()
                } else {
                    "诊断完成：JVM host 未运行".to_owned()
                });
                diagnostics.set(Some(d));
            }
            Err(e) => status.set(format!("诊断失败: {e}")),
        }
    });
}

fn refresh_sources(
    backend: SharedBackend,
    sources: Signal<Vec<SourceRow>>,
    status: Signal<String>,
) {
    spawn(async move {
        let result = blocking(move || -> Result<Vec<SourceRow>, String> {
            let guard = backend.lock().map_err(|_| "backend lock".to_owned())?;
            guard.list_sources()
        })
        .await
        .unwrap_or_else(|e| Err(format!("后台任务失败: {e}")));
        match result {
            Ok(list) => {
                sources.set(list);
            }
            Err(e) => status.set(format!("读取源失败: {e}")),
        }
    });
}

fn refresh_library(
    backend: SharedBackend,
    favorites: Signal<Vec<FavoriteRow>>,
    history: Signal<Vec<HistoryRow>>,
    status: Signal<String>,
) {
    spawn(async move {
        let result = blocking(
            move || -> Result<(Vec<FavoriteRow>, Vec<HistoryRow>), String> {
                let guard = backend.lock().map_err(|_| "backend lock".to_owned())?;
                Ok((guard.list_favorites()?, guard.list_history()?))
            },
        )
        .await
        .unwrap_or_else(|e| Err(format!("后台任务失败: {e}")));
        match result {
            Ok((favs, hist)) => {
                favorites.set(favs);
                history.set(hist);
            }
            Err(e) => status.set(format!("读取收藏/历史失败: {e}")),
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn begin_playback(
    backend: SharedBackend,
    detail: DetailUi,
    flag: String,
    episode_index: i64,
    episode_name: String,
    episode_url: String,
    player: Signal<Option<PlayerUi>>,
    player_engine: Signal<PlayerEngine>,
    screen: Signal<Screen>,
    status: Signal<String>,
) {
    let engine = player_engine.get();
    let source_id = detail.source_id;
    let site_key = detail.site_key;
    let site_name = detail.site_name;
    let vod_id = detail.detail.vod_id;
    let vod_name = detail.detail.vod_name;
    let vod_pic = detail.detail.vod_pic;
    status.set(format!("正在解析播放地址：{episode_name}"));
    spawn(async move {
        let flag_task = flag.clone();
        let url_task = episode_url.clone();
        let site_key_task = site_key.clone();
        let vod_id_task = vod_id.clone();
        let result = blocking(
            move || -> Result<(backend::PlayOutcome, Option<tvbox_core::storage::ProgressRow>), String> {
                let mut guard = backend
                    .lock()
                    .map_err(|_| "backend lock".to_owned())?;
                let outcome = guard.play(&flag_task, &url_task)?;
                let progress = guard.load_progress(
                    source_id,
                    &site_key_task,
                    &vod_id_task,
                    episode_index,
                )?;
                Ok((outcome, progress))
            },
        )
        .await
        .unwrap_or_else(|e| Err(format!("后台任务失败: {e}")));
        match result {
            Ok((outcome, progress)) => {
                let resume_ms = progress.as_ref().map(|p| p.position_ms).unwrap_or(0);
                let duration_ms = progress.as_ref().map(|p| p.duration_ms).unwrap_or(0);
                let p = PlayerUi {
                    source_id,
                    site_key: site_key.clone(),
                    site_name: site_name.clone(),
                    vod_id: vod_id.clone(),
                    vod_name: vod_name.clone(),
                    vod_pic: vod_pic.clone(),
                    episode_index,
                    episode_name: episode_name.clone(),
                    flag: flag.clone(),
                    kind: outcome.kind.clone(),
                    url: outcome.url.clone(),
                    original_url: outcome.original_url.clone(),
                    page_url: outcome.page_url.clone(),
                    inject_js: outcome.inject_js.clone(),
                    headers: outcome.headers.clone(),
                    reason: outcome.reason.clone(),
                    paused: engine == PlayerEngine::Builtin && resume_ms > 1000,
                    time_pos: resume_ms as f64 / 1000.0,
                    duration: duration_ms as f64 / 1000.0,
                    volume: 100.0,
                    status: outcome.reason.clone(),
                    resume_ms,
                    engine,
                    play_token: next_play_token(),
                };
                player.set(Some(p));
                screen.set(Screen::Player);
                status.set(format!("开始播放：{vod_name} {episode_name}"));
            }
            Err(e) => status.set(format!("播放失败: {e}")),
        }
    });
}

fn small_button(label: &'static str, height: f32, on_tap: impl Fn() + 'static) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_none()
        .whitespace_nowrap()
        .h(px(height))
        .px_3()
        .rounded(px(8.0))
        .bg(move || theme().secondary)
        .hover(|s| s.bg(theme().accent))
        .on_press(on_tap)
        .label(label)
        .child(
            text(label)
                .text_size(px(13.0))
                .line_height(px(18.0))
                .whitespace_nowrap()
                .text_color(move || theme().secondary_foreground),
        )
}

fn dynamic_button<F>(label: F, primary: bool, on_tap: impl Fn() + 'static) -> impl IntoElement
where
    F: Fn() -> String + Copy + 'static,
{
    view()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_none()
        .whitespace_nowrap()
        .h(px(CONTROL_H))
        .px_4()
        .rounded(px(10.0))
        .bg(move || {
            if primary {
                theme().primary
            } else {
                theme().secondary
            }
        })
        .hover(|s| s.bg(theme().accent))
        .on_press(on_tap)
        .label(label)
        .child(
            text(label)
                .text_size(px(14.0))
                .line_height(px(22.0))
                .whitespace_nowrap()
                .text_color(move || {
                    if primary {
                        theme().primary_foreground
                    } else {
                        theme().secondary_foreground
                    }
                }),
        )
}

fn toggle_pause(player: Signal<Option<PlayerUi>>) {
    if let Some(mut p) = player.get() {
        p.paused = !p.paused;
        player.set(Some(p));
    }
}

fn adjust_volume(player: Signal<Option<PlayerUi>>, delta: f64) {
    if let Some(mut p) = player.get() {
        p.volume = (p.volume + delta).clamp(0.0, 100.0);
        player.set(Some(p));
    }
}

fn dispatch_seek(
    engine: PlayerEngine,
    video_ref: ElementRef,
    native_ref: ElementRef,
    seconds: f64,
) {
    if engine == PlayerEngine::Mpv {
        native_ref.command("seek", json!({ "seconds": seconds }));
    } else {
        video_ref.seek(seconds);
    }
}

fn seek_absolute(
    player: Signal<Option<PlayerUi>>,
    video_ref: ElementRef,
    native_ref: ElementRef,
    seconds: f64,
) {
    if let Some(mut p) = player.get() {
        p.time_pos = seconds;
        let engine = p.engine;
        player.set(Some(p));
        dispatch_seek(engine, video_ref, native_ref, seconds);
    }
}

fn seek_relative(
    player: Signal<Option<PlayerUi>>,
    video_ref: ElementRef,
    native_ref: ElementRef,
    delta: f64,
) {
    if let Some(mut p) = player.get() {
        let max = if p.duration > 0.0 {
            p.duration
        } else {
            f64::INFINITY
        };
        let seconds = (p.time_pos + delta).clamp(0.0, max);
        p.time_pos = seconds;
        let engine = p.engine;
        player.set(Some(p));
        dispatch_seek(engine, video_ref, native_ref, seconds);
    }
}

fn stop_and_back_to_detail(
    backend: SharedBackend,
    player: Signal<Option<PlayerUi>>,
    screen: Signal<Screen>,
) {
    if let Some(p) = player.get() {
        save_progress_async(backend, &p);
    }
    screen.set(Screen::Detail);
}

fn screen_title(screen: Screen) -> &'static str {
    match screen {
        Screen::Sources => "配置源",
        Screen::Browse => "浏览",
        Screen::Search => "搜索",
        Screen::Detail => "影片详情",
        Screen::Player => "播放",
        Screen::Library => "收藏 / 历史",
        Screen::Settings => "设置 / 诊断",
    }
}

/// Root view: left sidebar (navigation + sites), top bar with global search,
/// seven screens and a status bar.
#[component]
pub fn App() -> impl IntoElement {
    let backend = Arc::new(Mutex::new(
        AppBackend::open().unwrap_or_else(|e| panic!("初始化后端失败: {e}")),
    ));
    let initial_player_engine = if cfg!(target_os = "macos") {
        let guard = backend.lock().unwrap_or_else(|e| e.into_inner());
        PlayerEngine::from_key(guard.get_setting("player_engine").ok().flatten().as_deref())
    } else {
        PlayerEngine::Builtin
    };

    let screen = signal(Screen::Sources);
    let status = signal(String::from("就绪"));
    let url_input = signal(String::new());
    let sources = signal(Vec::<SourceRow>::new());
    let sites = signal(Vec::<SiteUi>::new());
    let active_source_name = signal(String::new());
    let active_site_key = signal(String::new());
    let active_site_name = signal(String::new());
    let categories = signal(Vec::<Category>::new());
    let items = signal(Vec::<VideoItem>::new());
    let page = signal(1i64);
    let pagecount = signal(1i64);
    let selected_tid = signal(String::new());
    let detail = signal(Option::<DetailUi>::None);
    let detail_from = signal(Screen::Browse);
    let selected_flag = signal(String::new());
    let search_query = signal(String::new());
    let top_query = signal(String::new());
    let search_all_sites = signal(false);
    let search_seq = signal(0u64);
    let search_loading = signal(false);
    let search_active_key = signal(String::new());
    let search_results = signal(Vec::<backend::SearchHit>::new());
    let favorites = signal(Vec::<FavoriteRow>::new());
    let history = signal(Vec::<HistoryRow>::new());
    let library_history_tab = signal(false);
    let player = signal(Option::<PlayerUi>::None);
    let player_engine = signal(initial_player_engine);
    let diagnostics = signal(Option::<Diagnostics>::None);
    let video_ref = element_ref();
    let native_ref = element_ref();

    refresh_sources(backend.clone(), sources, status);
    refresh_library(backend.clone(), favorites, history, status);

    // Every 5 seconds while a direct stream is active: persist progress and
    // history from the current playback state.
    let progress_backend = backend.clone();
    set_interval(Duration::from_secs(5), move || {
        if screen.get() == Screen::Player
            && let Some(p) = player.get()
            && p.kind == "direct"
            && p.time_pos > 0.0
        {
            save_progress_async(progress_backend.clone(), &p);
        }
    });

    let root = app_window().id("main").content(move || {
        let screen = screen;
        let status = status;
        let url_input = url_input;
        let sources = sources;
        let sites = sites;
        let active_source_name = active_source_name;
        let active_site_key = active_site_key;
        let active_site_name = active_site_name;
        let categories = categories;
        let items = items;
        let page = page;
        let pagecount = pagecount;
        let selected_tid = selected_tid;
        let detail = detail;
        let detail_from = detail_from;
        let selected_flag = selected_flag;
        let search_query = search_query;
        let top_query = top_query;
        let search_all_sites = search_all_sites;
        let search_seq = search_seq;
        let search_loading = search_loading;
        let search_active_key = search_active_key;
        let search_results = search_results;
        let favorites = favorites;
        let history = history;
        let library_history_tab = library_history_tab;
        let player = player;
        let player_engine = player_engine;
        let diagnostics = diagnostics;
        let video_ref = video_ref;
        let native_ref = native_ref;
        let backend = backend.clone();

        // ---- sidebar: brand, navigation, current source, sites ----
        let sidebar = {
            let b_lib = backend.clone();
            let b_src = backend.clone();
            let b_site = backend.clone();
            let b_change = backend.clone();
            view()
                .flex_col()
                .flex_none()
                .w(px(SIDEBAR_W))
                .h_full()
                .bg(move || theme().sidebar)
                .border_r_1()
                .border_r_color(move || theme().sidebar_border)
                .child(
                    view()
                        .flex_col()
                        .justify_center()
                        .h(px(72.0))
                        .px_4()
                        .child(
                            text("Young TV Box")
                                .text_size(px(18.0))
                                .line_height(px(24.0))
                                .text_color(move || theme().sidebar_primary),
                        )
                        .child(
                            text("桌面放映厅")
                                .text_size(px(12.0))
                                .line_height(px(18.0))
                                .text_color(move || theme().sidebar_foreground),
                        ),
                )
                .child(
                    view()
                        .flex_col()
                        .gap_1()
                        .px_2()
                        .child(sidebar_item(
                            || "浏览".to_owned(),
                            move || screen.get() == Screen::Browse,
                            move || {
                                screen.set(Screen::Browse);
                            },
                        ))
                        .child(sidebar_item(
                            || "搜索".to_owned(),
                            move || screen.get() == Screen::Search,
                            move || {
                                screen.set(Screen::Search);
                            },
                        ))
                        .child(sidebar_item(
                            || "收藏与历史".to_owned(),
                            move || screen.get() == Screen::Library,
                            move || {
                                screen.set(Screen::Library);
                                refresh_library(
                                    b_lib.clone(),
                                    favorites,
                                    history,
                                    status,
                                );
                            },
                        ))
                        .child(sidebar_item(
                            || "配置源".to_owned(),
                            move || screen.get() == Screen::Sources,
                            move || {
                                screen.set(Screen::Sources);
                                refresh_sources(b_src.clone(), sources, status);
                            },
                        ))
                        .child(sidebar_item(
                            || "设置与诊断".to_owned(),
                            move || screen.get() == Screen::Settings,
                            move || {
                                screen.set(Screen::Settings);
                            },
                        )),
                )
                .child(
                    view().px_4().py_2().child(
                        view()
                            .h(px(1.0))
                            .w_full()
                            .bg(move || theme().sidebar_border),
                    ),
                )
                .child(
                    view()
                        .flex_col()
                        .gap_1()
                        .px_4()
                        .py_2()
                        .child(
                            text("当前源")
                                .text_size(px(12.0))
                                .line_height(px(18.0))
                                .text_color(move || theme().muted_foreground),
                        )
                        .child(
                            text(move || {
                                let name = active_source_name.get();
                                if name.trim().is_empty() {
                                    "未加载配置源".to_owned()
                                } else {
                                    name
                                }
                            })
                            .text_size(px(13.0))
                            .line_height(px(18.0))
                            .truncate()
                            .text_color(move || theme().sidebar_primary),
                        )
                        .child(
                            text(move || format!("{} 个站点", sites.get().len()))
                                .text_size(px(12.0))
                                .line_height(px(18.0))
                                .text_color(move || theme().muted_foreground),
                        ),
                )
                .child(
                    view().px_2().child(sidebar_item(
                        || "更换配置源".to_owned(),
                        || false,
                        move || {
                            screen.set(Screen::Sources);
                            refresh_sources(b_change.clone(), sources, status);
                        },
                    )),
                )
                .child(
                    scroll().flex_1().child(
                        view()
                            .flex_col()
                            .gap_1()
                            .px_2()
                            .pb_4()
                            .child(
                                view().px_2().py_1().child(
                                    text(move || format!("站点 · {}", sites.get().len()))
                                        .text_size(px(12.0))
                                        .line_height(px(18.0))
                                        .text_color(move || theme().muted_foreground),
                                ),
                            )
                            .child(each(
                                move || sites.get(),
                                |site| site.key.clone(),
                                move |site, _| {
                                    let b_click = b_site.clone();
                                    sidebar_item(
                                        move || site.get().name,
                                        move || active_site_key.get() == site.get().key,
                                        move || {
                                            if screen.get() == Screen::Player
                                                && let Some(p) = player.get()
                                            {
                                                save_progress_async(b_click.clone(), &p);
                                            }
                                            let key = site.get().key;
                                            open_site_and_home(
                                                b_click.clone(),
                                                key,
                                                categories,
                                                items,
                                                page,
                                                pagecount,
                                                selected_tid,
                                                active_site_key,
                                                active_site_name,
                                                screen,
                                                status,
                                            );
                                        },
                                    )
                                },
                            )),
                    ),
                )
        };

        // ---- top bar: back button, screen title, global search ----
        let topbar = {
            let b_back = backend.clone();
            let b_search = backend.clone();
            view()
                .flex_row()
                .items_center()
                .gap_4()
                .h(px(60.0))
                .px_6()
                .flex_none()
                .border_b_1()
                .border_b_color(move || theme().border)
                .child(when(
                    move || matches!(screen.get(), Screen::Detail | Screen::Player),
                    move || {
                        let b_back = b_back.clone();
                        small_button("返回", 36.0, move || {
                            if screen.get() == Screen::Player {
                                stop_and_back_to_detail(
                                    b_back.clone(),
                                    player,
                                    screen,
                                );
                            } else {
                                screen.set(detail_from.get());
                            }
                        })
                    },
                ))
                .child(
                    text(move || screen_title(screen.get()))
                        .text_size(px(22.0))
                        .line_height(px(28.0))
                        .whitespace_nowrap()
                        .text_color(move || theme().foreground),
                )
                .child(view().flex_1())
                .child(
                    view()
                        .w(px(360.0))
                        .h(px(40.0))
                        .flex_none()
                        .child(
                            input()
                                .w_full()
                                .h(px(40.0))
                                .px_3()
                                .rounded(px(10.0))
                                .border_1()
                                .border_color(move || theme().input)
                                .bg(move || theme().muted)
                                .text_size(px(14.0))
                                .text_color(move || theme().foreground)
                                .value(move || top_query.get())
                                .placeholder("搜索影片 / 剧集")
                                .on_change(move |text: &str| top_query.set(text.to_owned()))
                                .on_submit(move |text: &str| {
                                    let key = text.trim().to_owned();
                                    if key.is_empty() {
                                        status.set("请输入搜索关键词".to_owned());
                                        return;
                                    }
                                    top_query.set(key.clone());
                                    search_query.set(key.clone());
                                    search_all_sites.set(true);
                                    screen.set(Screen::Search);
                                    run_search(
                                        b_search.clone(),
                                        key,
                                        true,
                                        search_results,
                                        search_seq,
                                        search_loading,
                                        search_active_key,
                                        status,
                                    );
                                }),
                        ),
                )
        };

        // ---- sources screen ----
        let sources_view = {
            let backend = backend.clone();
            move || {
                let add_backend = backend.clone();
                let source_backend = backend.clone();
                let delete_backend = backend.clone();
                scroll().flex_1().child(
                    view()
                        .flex_col()
                        .gap_5()
                        .px_8()
                        .py_6()
                        .child(
                            view()
                                .flex_col()
                                .gap_1()
                                .child(
                                    text("配置源")
                                        .text_size(px(22.0))
                                        .line_height(px(28.0))
                                        .text_color(move || theme().foreground),
                                )
                                .child(
                                    text("支持 JSON / JSON5 / 注释 / Base64 / JPEG 尾部 Base64 / Hex 配置；自动识别 Java spider 站点。")
                                        .text_size(px(13.0))
                                        .line_height(px(20.0))
                                        .text_color(move || theme().muted_foreground),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_3()
                                .child(view().flex_1().child(search_input(
                                    move || url_input.get(),
                                    "输入 TVBox 配置地址，例如 http://.../tv",
                                    move |text: &str| url_input.set(text.to_owned()),
                                    move |_text: &str| {},
                                )))
                                .child(primary_button("添加源", move || {
                                    let raw = url_input.get().trim().to_owned();
                                    if raw.is_empty() {
                                        status.set("请输入配置地址".to_owned());
                                        return;
                                    }
                                    let b = add_backend.clone();
                                    status.set("正在下载并解析配置...".to_owned());
                                    spawn(async move {
                                        let b_task = b.clone();
                                        let result = blocking(move || -> Result<SourceRow, String> {
                                            let mut guard = b_task
                                                .lock()
                                                .map_err(|_| "backend lock".to_owned())?;
                                            guard.add_source(&raw, "")
                                        })
                                        .await
                                        .unwrap_or_else(|e| Err(format!("后台任务失败: {e}")));
                                        match result {
                                            Ok(row) => {
                                                let name = row.name.clone();
                                                let id = row.id;
                                                url_input.set(String::new());
                                                refresh_sources(b.clone(), sources, status);
                                                status.set(format!(
                                                    "已添加源：{name}，正在预加载 spider 缓存..."
                                                ));
                                                let b_preload = b.clone();
                                                let preload = blocking(
                                                    move || -> Result<backend::PreloadSummary, String> {
                                                        let mut guard = b_preload
                                                            .lock()
                                                            .map_err(|_| "backend lock".to_owned())?;
                                                        guard.preload_source(id)
                                                    },
                                                )
                                                .await
                                                .unwrap_or_else(|e| Err(format!("后台任务失败: {e}")));
                                                match &preload {
                                                    Ok(summary) if summary.errors.is_empty() => {
                                                        status.set(format!(
                                                            "已添加源：{name}，已预加载 {}/{} 个 spider 缓存（{} 个复用）",
                                                            summary.jars_ready,
                                                            summary.jars_total,
                                                            summary.jars_cached
                                                        ));
                                                    }
                                                    Ok(summary) => {
                                                        status.set(format!(
                                                            "已添加源：{name}，预加载 {}/{} 个 spider，{} 个失败",
                                                            summary.jars_ready,
                                                            summary.jars_total,
                                                            summary.errors.len()
                                                        ));
                                                    }
                                                    Err(e) => status.set(format!(
                                                        "已添加源：{name}，预加载失败: {e}"
                                                    )),
                                                }
                                                open_source_flow(
                                                    b.clone(),
                                                    id,
                                                    sites,
                                                    active_source_name,
                                                    categories,
                                                    items,
                                                    page,
                                                    pagecount,
                                                    selected_tid,
                                                    active_site_key,
                                                    active_site_name,
                                                    screen,
                                                    status,
                                                );
                                            }
                                            Err(e) => status.set(e),
                                        }
                                    });
                                })),
                        )
                        .child(section_label("已保存的源"))
                        .child(when(
                            move || sources.get().is_empty(),
                            || {
                                text("暂无源，请输入配置地址并点击添加源")
                                    .text_size(px(14.0))
                                    .line_height(px(22.0))
                                    .text_color(move || theme().muted_foreground)
                            },
                        ))
                        .child(each(
                            move || sources.get(),
                            |source| source.id,
                            move |source, _| {
                                let b_open = source_backend.clone();
                                let b_del = delete_backend.clone();
                                view()
                                    .flex_col()
                                    .gap_3()
                                    .p_4()
                                    .rounded(px(12.0))
                                    .bg(move || theme().card)
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_3()
                                            .child(
                                                view()
                                                    .flex_col()
                                                    .flex_1()
                                                    .gap_1()
                                                    .child(
                                                        text(move || source.get().name)
                                                            .text_size(px(15.0))
                                                            .line_height(px(20.0))
                                                            .text_color(move || theme().foreground),
                                                    )
                                                    .child(
                                                        text(move || {
                                                            format!(
                                                                "{} 站点 · {} · 最近使用 {}",
                                                                source.get().sites_count,
                                                                source.get().kind,
                                                                source.get().last_used_at
                                                            )
                                                        })
                                                        .text_size(px(13.0))
                                                        .line_height(px(18.0))
                                                        .text_color(move || theme().muted_foreground),
                                                    )
                                                    .child(
                                                        text(move || source.get().url)
                                                            .text_size(px(13.0))
                                                            .line_height(px(18.0))
                                                            .truncate()
                                                            .text_color(move || theme().muted_foreground),
                                                    ),
                                            )
                                            .child(primary_button("打开", move || {
                                                let id = source.get().id;
                                                open_source_flow(
                                                    b_open.clone(),
                                                    id,
                                                    sites,
                                                    active_source_name,
                                                    categories,
                                                    items,
                                                    page,
                                                    pagecount,
                                                    selected_tid,
                                                    active_site_key,
                                                    active_site_name,
                                                    screen,
                                                    status,
                                                );
                                            }))
                                            .child(secondary_button("删除", move || {
                                                let id = source.get().id;
                                                let b = b_del.clone();
                                                spawn(async move {
                                                    let b_task = b.clone();
                                                    let result =
                                                        blocking(move || -> Result<(), String> {
                                                            let mut guard = b_task
                                                                .lock()
                                                                .map_err(|_| {
                                                                    "backend lock".to_owned()
                                                                })?;
                                                            guard.remove_source(id)
                                                        })
                                                        .await
                                                        .unwrap_or_else(|e| {
                                                            Err(format!("后台任务失败: {e}"))
                                                        });
                                                    match result {
                                                        Ok(()) => {
                                                            sites.set(Vec::new());
                                                            active_source_name
                                                                .set(String::new());
                                                            active_site_key.set(String::new());
                                                            active_site_name.set(String::new());
                                                            status.set("已删除源".to_owned());
                                                            refresh_sources(
                                                                b.clone(),
                                                                sources,
                                                                status,
                                                            );
                                                        }
                                                        Err(e) => {
                                                            status.set(format!("删除失败: {e}"))
                                                        }
                                                    }
                                                });
                                            }))
                                    )
                            },
                        ))
                )
            }
        };

        // ---- browse screen ----
        let browse_view = {
            let backend = backend.clone();
            move || {
                let cat_backend = backend.clone();
                let page_backend = backend.clone();
                let detail_backend = backend.clone();
                let refresh_backend = backend.clone();
                let b_prev = page_backend.clone();
                let b_next = page_backend.clone();
                view()
                    .flex_1()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .px_6()
                            .py_5()
                            .flex_none()
                            .child(
                                view()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        text(move || {
                                            let name = active_site_name.get();
                                            if name.trim().is_empty() {
                                                "浏览".to_owned()
                                            } else {
                                                name
                                            }
                                        })
                                        .text_size(px(24.0))
                                        .line_height(px(30.0))
                                        .text_color(move || theme().foreground),
                                    )
                                    .child(
                                        text("首页 / 分类")
                                            .text_size(px(13.0))
                                            .line_height(px(18.0))
                                            .text_color(move || theme().muted_foreground),
                                    ),
                            )
                            .child(secondary_button("刷新", move || {
                                let tid = selected_tid.get();
                                let pg = if tid.trim().is_empty() { 1 } else { page.get() };
                                load_browse_page(
                                    refresh_backend.clone(),
                                    tid,
                                    pg,
                                    items,
                                    page,
                                    pagecount,
                                    status,
                                );
                            })),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .px_6()
                            .h(px(48.0))
                            .flex_none()
                            .child(scroll().horizontal().child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(each(
                                        move || categories.get(),
                                        |cat| cat.type_id.clone(),
                                        move |cat, _| {
                                            let b = cat_backend.clone();
                                            pill(
                                                move || {
                                                    let name = cat.get().type_name;
                                                    if name.is_empty() {
                                                        cat.get().type_id
                                                    } else {
                                                        name
                                                    }
                                                },
                                                move || selected_tid.get() == cat.get().type_id,
                                                move || {
                                                    let tid = cat.get().type_id;
                                                    selected_tid.set(tid.clone());
                                                    page.set(1);
                                                    load_browse_page(
                                                        b.clone(),
                                                        tid,
                                                        1,
                                                        items,
                                                        page,
                                                        pagecount,
                                                        status,
                                                    );
                                                },
                                            )
                                        },
                                    )),
                            )),
                    )
                    .child(when(
                        move || items.get().is_empty(),
                        move || {
                            view()
                                .flex_1()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .gap_2()
                                .child(
                                    text("尚未打开站点：从左侧选择一个站点")
                                        .text_size(px(14.0))
                                        .line_height(px(22.0))
                                        .text_color(move || theme().muted_foreground),
                                )
                                .child(when(
                                    move || sites.get().is_empty(),
                                    move || {
                                        text("尚未加载配置源")
                                            .text_size(px(13.0))
                                            .line_height(px(20.0))
                                            .text_color(move || theme().muted_foreground)
                                    },
                                ))
                        },
                    ))
                    .child(when(
                        move || !items.get().is_empty(),
                        move || {
                            let detail_backend = detail_backend.clone();
                            scroll().flex_1().child(
                                view()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_4()
                                    .p_6()
                                    .child(each(
                                        move || items.get(),
                                        |item| item.vod_id.clone(),
                                        move |item, _| {
                                            let b = detail_backend.clone();
                                            view()
                                                .flex_col()
                                                .w(px(168.0))
                                                .p_2()
                                                .rounded(px(10.0))
                                                .bg(move || theme().background)
                                                .hover(|s| s.bg(theme().accent))
                                                .on_press(move || {
                                                    let now = item.get();
                                                    let id = now.vod_id;
                                                    if let Some(keyword) = msearch_keyword(&id) {
                                                        search_query.set(keyword.clone());
                                                        search_all_sites.set(true);
                                                        screen.set(Screen::Search);
                                                        run_search(
                                                            b.clone(),
                                                            keyword,
                                                            true,
                                                            search_results,
                                                            search_seq,
                                                            search_loading,
                                                            search_active_key,
                                                            status,
                                                        );
                                                        return;
                                                    }
                                                    detail_from.set(Screen::Browse);
                                                    open_detail(
                                                        b.clone(),
                                                        id,
                                                        detail,
                                                        selected_flag,
                                                        screen,
                                                        status,
                                                    );
                                                })
                                                .label(move || item.get().vod_name)
                                                .child(
                                                    when(
                                                        move || !item.get().vod_pic.is_empty(),
                                                        move || {
                                                            image(move || item.get().vod_pic)
                                                                .w(px(168.0))
                                                                .h(px(240.0))
                                                                .rounded(px(8.0))
                                                                .object_fit(ResizeMode::Cover)
                                                        },
                                                    )
                                                    .otherwise(move || {
                                                        view()
                                                            .w(px(168.0))
                                                            .h(px(240.0))
                                                            .rounded(px(8.0))
                                                            .bg(move || theme().secondary)
                                                    }),
                                                )
                                                .child(
                                                    text(move || item.get().vod_name)
                                                        .text_size(px(14.0))
                                                        .line_height(px(20.0))
                                                        .truncate()
                                                        .text_color(move || theme().foreground),
                                                )
                                                .child(
                                                    text(move || item.get().vod_remarks)
                                                        .text_size(px(12.0))
                                                        .line_height(px(18.0))
                                                        .truncate()
                                                        .text_color(move || theme().muted_foreground),
                                                )
                                        },
                                    )),
                            )
                        },
                    ))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .gap_4()
                            .h(px(52.0))
                            .px_6()
                            .flex_none()
                            .border_t_1()
                            .border_t_color(move || theme().border)
                            .child(small_button("上一页", 36.0, move || {
                                let pg = page.get();
                                if pg > 1 {
                                    let tid = selected_tid.get();
                                    load_browse_page(
                                        b_prev.clone(),
                                        tid,
                                        pg - 1,
                                        items,
                                        page,
                                        pagecount,
                                        status,
                                    );
                                }
                            }))
                            .child(
                                text(move || format!("第 {} / {} 页", page.get(), pagecount.get()))
                                    .text_size(px(13.0))
                                    .line_height(px(18.0))
                                    .text_color(move || theme().muted_foreground),
                            )
                            .child(small_button("下一页", 36.0, move || {
                                let pg = page.get();
                                let pages = pagecount.get();
                                if pg < pages {
                                    let tid = selected_tid.get();
                                    load_browse_page(
                                        b_next.clone(),
                                        tid,
                                        pg + 1,
                                        items,
                                        page,
                                        pagecount,
                                        status,
                                    );
                                }
                            })),
                    )
            }
        };

        // ---- search screen ----
        let search_view = {
            let backend = backend.clone();
            move || {
                let search_backend = backend.clone();
                let submit_backend = backend.clone();
                let all_backend = backend.clone();
                let result_backend = backend.clone();
                view()
                    .flex_1()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        view()
                            .flex_col()
                            .gap_2()
                            .px_6()
                            .py_5()
                            .flex_none()
                            .child(
                                text("搜索")
                                    .text_size(px(22.0))
                                    .line_height(px(28.0))
                                    .text_color(move || theme().foreground),
                            )
                            .child(
                                text(move || {
                                    if search_all_sites.get() {
                                        "全站搜索：在所有站点中查找影片".to_owned()
                                    } else {
                                        let name = active_site_name.get();
                                        if name.trim().is_empty() {
                                            "当前未选择站点，可切换全站搜索".to_owned()
                                        } else {
                                            format!("在站点「{name}」中搜索")
                                        }
                                    }
                                })
                                .text_size(px(13.0))
                                .line_height(px(20.0))
                                .text_color(move || theme().muted_foreground),
                            )
                            .child(when(
                                move || !search_active_key.get().is_empty(),
                                move || {
                                    text(move || {
                                        format!(
                                            "搜索「{}」：{} 条结果",
                                            search_active_key.get(),
                                            search_results.get().len()
                                        )
                                    })
                                    .text_size(px(13.0))
                                    .line_height(px(20.0))
                                    .text_color(move || theme().muted_foreground)
                                },
                            ))
                            .child(when(
                                move || search_loading.get(),
                                || {
                                    text("正在搜索...")
                                        .text_size(px(13.0))
                                        .line_height(px(20.0))
                                        .text_color(move || theme().primary)
                                },
                            ))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    .child(view().flex_1().child(search_input(
                                        move || search_query.get(),
                                        "输入影片 / 剧集名称",
                                        move |text: &str| search_query.set(text.to_owned()),
                                        move |text: &str| {
                                            let key = text.trim().to_owned();
                                            if key.is_empty() {
                                                status.set("请输入搜索关键词".to_owned());
                                                return;
                                            }
                                            run_search(
                                                submit_backend.clone(),
                                                key,
                                                search_all_sites.get(),
                                                search_results,
                                                search_seq,
                                                search_loading,
                                                search_active_key,
                                                status,
                                            );
                                        },
                                    )))
                                    .child(when(
                                        move || {
                                            active_site_key.get().is_empty()
                                                && !search_all_sites.get()
                                        },
                                        move || {
                                            pill_dim(
                                                || "当前站点".to_owned(),
                                                move || search_all_sites.set(false),
                                            )
                                        },
                                    )
                                    .otherwise(move || {
                                        pill(
                                            || "当前站点".to_owned(),
                                            move || !search_all_sites.get(),
                                            move || search_all_sites.set(false),
                                        )
                                    }))
                                    .child(pill(
                                        || "全站".to_owned(),
                                        move || search_all_sites.get(),
                                        move || search_all_sites.set(true),
                                    ))
                                    .child(primary_button("搜索", move || {
                                        let key = search_query.get().trim().to_owned();
                                        if key.is_empty() {
                                            status.set("请输入搜索关键词".to_owned());
                                            return;
                                        }
                                        run_search(
                                            search_backend.clone(),
                                            key,
                                            search_all_sites.get(),
                                            search_results,
                                            search_seq,
                                            search_loading,
                                            search_active_key,
                                            status,
                                        );
                                    }))
                                    .child(secondary_button("全站搜索", move || {
                                        let key = search_query.get().trim().to_owned();
                                        if key.is_empty() {
                                            status.set("请输入搜索关键词".to_owned());
                                            return;
                                        }
                                        search_all_sites.set(true);
                                        run_search(
                                            all_backend.clone(),
                                            key,
                                            true,
                                            search_results,
                                            search_seq,
                                            search_loading,
                                            search_active_key,
                                            status,
                                        );
                                    })),
                            ),
                    )
                    .child(when(
                        move || search_results.get().is_empty() && !search_loading.get(),
                        move || {
                            view().flex_1().items_center().justify_center().child(
                                text("输入关键词开始搜索")
                                    .text_size(px(14.0))
                                    .line_height(px(22.0))
                                    .text_color(move || theme().muted_foreground),
                            )
                        },
                    ))
                    .child(when(
                        move || !search_results.get().is_empty(),
                        move || {
                            let result_backend = result_backend.clone();
                            scroll().flex_1().child(
                                view().flex_col().child(each(
                                    move || search_results.get(),
                                    |hit| format!("{}:{}", hit.site_key, hit.item.vod_id),
                                    move |hit, _| {
                                        let b = result_backend.clone();
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_3()
                                            .h(px(92.0))
                                            .px_6()
                                            .py_3()
                                            .flex_none()
                                            .border_b_1()
                                            .border_b_color(move || theme().border)
                                            .hover(|s| s.bg(theme().accent))
                                            .on_press(move || {
                                                let now = hit.get();
                                                let id = now.item.vod_id.clone();
                                                if let Some(keyword) = msearch_keyword(&id) {
                                                    search_query.set(keyword.clone());
                                                    search_all_sites.set(true);
                                                    screen.set(Screen::Search);
                                                    run_search(
                                                        b.clone(),
                                                        keyword,
                                                        true,
                                                        search_results,
                                                        search_seq,
                                                        search_loading,
                                                        search_active_key,
                                                        status,
                                                    );
                                                    return;
                                                }
                                                detail_from.set(Screen::Search);
                                                open_library_detail(
                                                    b.clone(),
                                                    now.source_id,
                                                    now.site_key,
                                                    id,
                                                    sites,
                                                    active_source_name,
                                                    detail,
                                                    selected_flag,
                                                    active_site_key,
                                                    active_site_name,
                                                    screen,
                                                    status,
                                                );
                                            })
                                            .label(move || hit.get().item.vod_name)
                                            .child(when(
                                                move || !hit.get().item.vod_pic.is_empty(),
                                                move || {
                                                    image(move || hit.get().item.vod_pic)
                                                        .w(px(54.0))
                                                        .h(px(76.0))
                                                        .rounded(px(6.0))
                                                        .object_fit(ResizeMode::Cover)
                                                },
                                            ))
                                            .child(
                                                view()
                                                    .flex_col()
                                                    .flex_1()
                                                    .gap_1()
                                                    .child(
                                                        text(move || hit.get().item.vod_name)
                                                            .text_size(px(15.0))
                                                            .line_height(px(20.0))
                                                            .truncate()
                                                            .text_color(move || theme().foreground),
                                                    )
                                                    .child(
                                                        text(move || {
                                                            let hit = hit.get();
                                                            format!(
                                                                "{} {} {}",
                                                                hit.item.type_name,
                                                                hit.item.vod_year,
                                                                hit.item.vod_remarks
                                                            )
                                                        })
                                                        .text_size(px(12.0))
                                                        .line_height(px(18.0))
                                                        .truncate()
                                                        .text_color(move || theme().muted_foreground),
                                                    ),
                                            )
                                            .child(badge(move || hit.get().site_name))
                                    },
                                )),
                            )
                        },
                    ))
            }
        };

        // ---- detail screen ----
        let detail_view = {
            let backend = backend.clone();
            move || {
                let fav_backend = backend.clone();
                let play_backend = backend.clone();
                let back_label = move || match detail_from.get() {
                    Screen::Search => "返回搜索".to_owned(),
                    Screen::Library => "返回收藏与历史".to_owned(),
                    _ => "返回浏览".to_owned(),
                };
                scroll().flex_1().child(
                    view()
                        .flex_col()
                        .gap_5()
                        .px_8()
                        .py_6()
                        .child(
                            view().flex_row().items_center().h(px(36.0)).child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .justify_center()
                                    .flex_none()
                                    .h(px(36.0))
                                    .px_3()
                                    .rounded(px(8.0))
                                    .bg(move || theme().secondary)
                                    .hover(|s| s.bg(theme().accent))
                                    .on_press(move || {
                                        screen.set(detail_from.get());
                                    })
                                    .label(back_label)
                                    .child(
                                        text(back_label)
                                            .text_size(px(13.0))
                                            .line_height(px(18.0))
                                            .text_color(move || theme().secondary_foreground),
                                    ),
                            ),
                        )
                        .child(
                            view().flex_row().gap_6().child(when(
                                move || {
                                    detail
                                        .get()
                                        .map(|d| !d.detail.vod_pic.is_empty())
                                        .unwrap_or(false)
                                },
                                move || {
                                    image(move || {
                                        detail
                                            .get()
                                            .map(|d| d.detail.vod_pic)
                                            .unwrap_or_default()
                                    })
                                    .w(px(220.0))
                                    .h(px(330.0))
                                    .rounded(px(12.0))
                                    .object_fit(ResizeMode::Cover)
                                },
                            )
                            .otherwise(move || {
                                view()
                                    .w(px(220.0))
                                    .h(px(330.0))
                                    .rounded(px(12.0))
                                    .bg(move || theme().card)
                            }))
                            .child(
                                view()
                                    .flex_col()
                                    .flex_1()
                                    .gap_3()
                                    .child(
                                        text(move || {
                                            detail
                                                .get()
                                                .map(|d| d.detail.vod_name)
                                                .unwrap_or_default()
                                        })
                                        .text_size(px(28.0))
                                        .line_height(px(36.0))
                                        .text_color(move || theme().foreground),
                                    )
                                    .child(
                                        text(move || {
                                            detail
                                                .get()
                                                .map(|d| {
                                                    let mut parts = Vec::new();
                                                    for part in [
                                                        d.detail.type_name,
                                                        d.detail.vod_year,
                                                        d.detail.vod_area,
                                                        d.detail.vod_remarks,
                                                    ] {
                                                        if !part.trim().is_empty() {
                                                            parts.push(part);
                                                        }
                                                    }
                                                    parts.join(" · ")
                                                })
                                                .unwrap_or_default()
                                        })
                                        .text_size(px(13.0))
                                        .line_height(px(20.0))
                                        .text_color(move || theme().muted_foreground),
                                    )
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(section_label("来源站点"))
                                            .child(badge(move || {
                                                detail
                                                    .get()
                                                    .map(|d| d.site_name)
                                                    .unwrap_or_default()
                                            })),
                                    )
                                    .child(
                                        text(move || {
                                            detail
                                                .get()
                                                .map(|d| {
                                                    format!(
                                                        "导演：{}  主演：{}",
                                                        d.detail.vod_director, d.detail.vod_actor
                                                    )
                                                })
                                                .unwrap_or_default()
                                        })
                                        .text_size(px(13.0))
                                        .line_height(px(20.0))
                                        .text_color(move || theme().muted_foreground),
                                    )
                                    .child(
                                        text(move || {
                                            detail
                                                .get()
                                                .map(|d| d.detail.vod_content)
                                                .unwrap_or_default()
                                        })
                                        .text_size(px(14.0))
                                        .line_height(px(22.0))
                                        .text_color(move || theme().foreground),
                                    )
                                    .child(view().flex_row().items_center().gap_3().child(
                                        dynamic_button(
                                            move || {
                                                if detail
                                                    .get()
                                                    .map(|d| d.favorite)
                                                    .unwrap_or(false)
                                                {
                                                    "取消收藏".to_owned()
                                                } else {
                                                    "收藏".to_owned()
                                                }
                                            },
                                            false,
                                            move || {
                                                let Some(current) = detail.get() else {
                                                    return;
                                                };
                                                let b = fav_backend.clone();
                                                let flag = selected_flag.get();
                                                let remarks =
                                                    current.detail.vod_remarks.clone();
                                                let currently = current.favorite;
                                                status.set(if currently {
                                                    "正在取消收藏...".to_owned()
                                                } else {
                                                    "正在收藏...".to_owned()
                                                });
                                                spawn(async move {
                                                    let b_task = b.clone();
                                                    let current_task = current.clone();
                                                    let result = blocking(
                                                        move || -> Result<bool, String> {
                                                            let guard = b_task
                                                                .lock()
                                                                .map_err(|_| {
                                                                    "backend lock".to_owned()
                                                                })?;
                                                            if currently {
                                                                guard.remove_favorite(
                                                                    current_task.source_id,
                                                                    &current_task.site_key,
                                                                    &current_task.detail.vod_id,
                                                                )?;
                                                                Ok(false)
                                                            } else {
                                                                guard.add_favorite(
                                                                    current_task.source_id,
                                                                    &current_task.site_key,
                                                                    &current_task.detail.vod_id,
                                                                    &current_task
                                                                        .detail
                                                                        .vod_name,
                                                                    &current_task
                                                                        .detail
                                                                        .vod_pic,
                                                                    &flag,
                                                                    &remarks,
                                                                )?;
                                                                Ok(true)
                                                            }
                                                        },
                                                    )
                                                    .await
                                                    .unwrap_or_else(|e| {
                                                        Err(format!("后台任务失败: {e}"))
                                                    });
                                                    match result {
                                                        Ok(is_fav) => {
                                                            if let Some(mut d) = detail.get() {
                                                                d.favorite = is_fav;
                                                                detail.set(Some(d));
                                                            }
                                                            refresh_library(
                                                                b.clone(),
                                                                favorites,
                                                                history,
                                                                status,
                                                            );
                                                            status.set(if is_fav {
                                                                "已收藏".to_owned()
                                                            } else {
                                                                "已取消收藏".to_owned()
                                                            });
                                                        }
                                                        Err(e) => {
                                                            status.set(format!(
                                                                "收藏操作失败: {e}"
                                                            ))
                                                        }
                                                    }
                                                });
                                            },
                                        ),
                                    )),
                            ),
                        )
                        .child(
                            view().flex_col().gap_2().child(section_label("播放线路")).child(
                                when(
                                    move || {
                                        detail
                                            .get()
                                            .map(|d| !d.sources.is_empty())
                                            .unwrap_or(false)
                                    },
                                    move || {
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(scroll().horizontal().child(
                                                view().flex_row().items_center().gap_2().child(
                                                    each(
                                                        move || {
                                                            detail
                                                                .get()
                                                                .map(|d| d.sources)
                                                                .unwrap_or_default()
                                                        },
                                                        |source| source.flag.clone(),
                                                        move |source, _| {
                                                            pill(
                                                                move || {
                                                                    let flag = source.get().flag;
                                                                    if flag.trim().is_empty() {
                                                                        "默认线路".to_owned()
                                                                    } else {
                                                                        flag
                                                                    }
                                                                },
                                                                move || {
                                                                    selected_flag.get()
                                                                        == source.get().flag
                                                                },
                                                                move || {
                                                                    selected_flag
                                                                        .set(source.get().flag);
                                                                },
                                                            )
                                                        },
                                                    ),
                                                ),
                                            ))
                                    },
                                )
                                .otherwise(|| {
                                    text("没有可用的播放线路")
                                        .text_size(px(14.0))
                                        .line_height(px(22.0))
                                        .text_color(move || theme().muted_foreground)
                                }),
                            ),
                        )
                        .child(
                            view().flex_col().gap_2().child(section_label("剧集")).child(
                                when(
                                    move || {
                                        detail
                                            .get()
                                            .map(|d| {
                                                let flag = selected_flag.get();
                                                d.sources
                                                    .into_iter()
                                                    .find(|s| s.flag == flag)
                                                    .map(|s| s.episodes.is_empty())
                                                    .unwrap_or(true)
                                            })
                                            .unwrap_or(true)
                                    },
                                    || {
                                        text("当前线路没有剧集")
                                            .text_size(px(14.0))
                                            .line_height(px(22.0))
                                            .text_color(move || theme().muted_foreground)
                                    },
                                )
                                .otherwise(move || {
                                    let play_backend = play_backend.clone();
                                    view().flex_row().flex_wrap().gap_2().child(each(
                                        move || {
                                            let flag = selected_flag.get();
                                            detail
                                                .get()
                                                .and_then(|d| {
                                                    d.sources
                                                        .into_iter()
                                                        .find(|s| s.flag == flag)
                                                })
                                                .map(|s| s.episodes)
                                                .unwrap_or_default()
                                        },
                                        |ep| (ep.name.clone(), ep.url.clone()),
                                        move |ep, index| {
                                            let b = play_backend.clone();
                                            let ep_label = move || {
                                                let ep_now = ep.get();
                                                if ep_now.name.trim().is_empty() {
                                                    ep_now.url
                                                } else {
                                                    ep_now.name
                                                }
                                            };
                                            view()
                                                .flex_row()
                                                .items_center()
                                                .justify_center()
                                                .flex_none()
                                                .h(px(40.0))
                                                .min_w(px(72.0))
                                                .max_w(px(180.0))
                                                .px_3()
                                                .rounded(px(8.0))
                                                .bg(move || theme().card)
                                                .hover(|s| s.bg(theme().accent))
                                                .on_press(move || {
                                                    let Some(d_snap) = detail.get() else {
                                                        return;
                                                    };
                                                    let ep_now = ep.get();
                                                    begin_playback(
                                                        b.clone(),
                                                        d_snap,
                                                        selected_flag.get(),
                                                        index.get() as i64,
                                                        ep_label(),
                                                        ep_now.url,
                                                        player,
                                                        player_engine,
                                                        screen,
                                                        status,
                                                    );
                                                })
                                                .label(ep_label)
                                                .child(
                                                    text(ep_label)
                                                        .text_size(px(13.0))
                                                        .line_height(px(18.0))
                                                        .whitespace_nowrap()
                                                        .truncate()
                                                        .text_color(move || theme().foreground),
                                                )
                                        },
                                    ))
                                }),
                            ),
                        ),
                )
            }
        };

        // ---- player screen ----
        let player_view = {
            let backend = backend.clone();
            move || {
                let event_backend = backend.clone();
                let mpv_backend = backend.clone();
                let back_backend = backend.clone();
                let unsupported_backend = backend.clone();
                let stop_backend = backend.clone();
                let key_backend = backend.clone();
                let sidebar_backend = backend.clone();
                let top_switch_backend = backend.clone();
                view()
                    .flex_1()
                    .flex_row()
                    .overflow_hidden()
                    .on_key_down(move |event: &KeyEvent| {
                        if event.is_composing {
                            return;
                        }
                        let m = event.modifiers;
                        if m.cmd || m.ctrl || m.alt {
                            return;
                        }
                        match &*event.key {
                            " " => toggle_pause(player),
                            "ArrowLeft" => {
                                seek_relative(player, video_ref, native_ref, -10.0)
                            }
                            "ArrowRight" => {
                                seek_relative(player, video_ref, native_ref, 10.0)
                            }
                            "ArrowUp" => adjust_volume(player, 5.0),
                            "ArrowDown" => adjust_volume(player, -5.0),
                            "Escape" => stop_and_back_to_detail(
                                key_backend.clone(),
                                player,
                                screen,
                            ),
                            _ => {}
                        }
                    })
                    .child(
                        view()
                            .flex_1()
                            .flex_col()
                            .overflow_hidden()
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    .h(px(52.0))
                                    .px_4()
                                    .flex_none()
                                    .border_b_1()
                                    .border_b_color(move || theme().border)
                                    .child(small_button("返回详情", 32.0, move || {
                                        stop_and_back_to_detail(
                                            back_backend.clone(),
                                            player,
                                            screen,
                                        );
                                    }))
                                    .child(
                                        text(move || {
                                            player
                                                .get()
                                                .map(|p| p.vod_name)
                                                .unwrap_or_default()
                                        })
                                        .text_size(px(15.0))
                                        .line_height(px(20.0))
                                        .truncate()
                                        .text_color(move || theme().foreground),
                                    )
                                    .child(
                                        text(move || {
                                            player
                                                .get()
                                                .map(|p| p.episode_name)
                                                .unwrap_or_default()
                                        })
                                        .text_size(px(13.0))
                                        .line_height(px(18.0))
                                        .whitespace_nowrap()
                                        .text_color(move || theme().muted_foreground),
                                    )
                                    .child(view().flex_1())
                                    .child(
                                        text(move || {
                                            player
                                                .get()
                                                .map(|p| format!("当前：{}", p.engine.label()))
                                                .unwrap_or_default()
                                        })
                                        .text_size(px(12.0))
                                        .line_height(px(18.0))
                                        .whitespace_nowrap()
                                        .text_color(move || theme().muted_foreground),
                                    )
                                    .child(small_button("切换播放器", 32.0, move || {
                                        switch_player_engine(
                                            top_switch_backend.clone(),
                                            player,
                                            player_engine,
                                            status,
                                        );
                                    })),
                            )
                            .child(
                                view()
                                    .flex_1()
                                    .overflow_hidden()
                                    .bg(move || theme().background)
                                    .child(when(
                                        move || {
                                            player
                                                .get()
                                                .map(|p| {
                                                    p.kind == "direct"
                                                        && p.engine == PlayerEngine::Builtin
                                                })
                                                .unwrap_or(false)
                                        },
                                        move || {
                                            let player_for_event = player;
                                            let status_for_event = status;
                                            let backend_for_event = event_backend.clone();
                                            view()
                                                .flex_col()
                                                .w_full()
                                                .h_full()
                                                .child(player_error_banner(
                                                    player,
                                                    status,
                                                    backend_for_event.clone(),
                                                    player_engine,
                                                ))
                                                .child(
                                                    view()
                                                        .flex_1()
                                                        .w_full()
                                                        .overflow_hidden()
                                                        .bg(move || theme().background)
                                                        .child(
                                                            video(move || {
                                                                player
                                                                    .get()
                                                                    .map(|p| p.url)
                                                                    .unwrap_or_default()
                                                            })
                                                            .w_full()
                                                            .h_full()
                                                            .paused(move || {
                                                                player
                                                                    .get()
                                                                    .map(|p| p.paused)
                                                                    .unwrap_or(true)
                                                            })
                                                            .volume(move || {
                                                                player
                                                                    .get()
                                                                    .map(|p| {
                                                                        (p.volume / 100.0) as f32
                                                                    })
                                                                    .unwrap_or(1.0)
                                                            })
                                                            .progress_interval(250.0)
                                                            .element_ref(&video_ref)
                                                            .on_load_start(move |_: &()| {
                                                                if let Some(mut p) =
                                                                    player_for_event.get()
                                                                {
                                                                    p.status =
                                                                        "正在加载媒体..."
                                                                            .to_owned();
                                                                    player_for_event
                                                                        .set(Some(p));
                                                                }
                                                            })
                                                            .on_load(move |info: &VideoInfo| {
                                                                if let Some(mut p) =
                                                                    player_for_event.get()
                                                                {
                                                                    if info.duration.is_finite()
                                                                        && info.duration > 0.0
                                                                    {
                                                                        p.duration =
                                                                            info.duration as f64;
                                                                    }
                                                                    let resume_ms = p.resume_ms;
                                                                    p.resume_ms = 0;
                                                                    p.status = "播放中".to_owned();
                                                                    if resume_ms > 1000 {
                                                                        let seconds = resume_ms
                                                                            as f64
                                                                            / 1000.0;
                                                                        p.time_pos = seconds;
                                                                        p.paused = false;
                                                                        video_ref.seek(seconds);
                                                                    }
                                                                    player_for_event
                                                                        .set(Some(p));
                                                                    status_for_event
                                                                        .set("媒体已载入".to_owned());
                                                                }
                                                            })
                                                            .on_progress(
                                                                move |progress: &VideoProgress| {
                                                                    if let Some(mut p) =
                                                                        player_for_event.get()
                                                                    {
                                                                        p.time_pos = progress
                                                                            .current_time
                                                                            .max(0.0)
                                                                            as f64;
                                                                        if progress.duration.is_finite()
                                                                            && progress.duration > 0.0
                                                                        {
                                                                            p.duration =
                                                                                progress.duration
                                                                                    as f64;
                                                                        }
                                                                        player_for_event
                                                                            .set(Some(p));
                                                                    }
                                                                },
                                                            )
                                                            .on_buffer(
                                                                move |buffering: &bool| {
                                                                    if let Some(mut p) =
                                                                        player_for_event.get()
                                                                    {
                                                                        let next = if *buffering {
                                                                            "缓冲中..."
                                                                        } else {
                                                                            "播放中"
                                                                        };
                                                                        if p.status != next {
                                                                            p.status =
                                                                                next.to_owned();
                                                                            player_for_event
                                                                                .set(Some(p));
                                                                        }
                                                                    }
                                                                },
                                                            )
                                                            .on_end(move || {
                                                                let backend_end =
                                                                    backend_for_event.clone();
                                                                if let Some(mut p) =
                                                                    player_for_event.get()
                                                                {
                                                                    p.paused = true;
                                                                    if p.duration > 0.0 {
                                                                        p.time_pos = p.duration;
                                                                    }
                                                                    p.status =
                                                                        "播放结束".to_owned();
                                                                    save_progress_async(
                                                                        backend_end,
                                                                        &p,
                                                                    );
                                                                    player_for_event
                                                                        .set(Some(p));
                                                                }
                                                                status_for_event
                                                                    .set("播放结束".to_owned());
                                                            })
                                                            .on_error(move |message: &str| {
                                                                let msg =
                                                                    format!("播放错误：{message}");
                                                                if let Some(mut p) =
                                                                    player_for_event.get()
                                                                {
                                                                    p.paused = true;
                                                                    p.status = msg.clone();
                                                                    player_for_event
                                                                        .set(Some(p));
                                                                }
                                                                status_for_event.set(msg);
                                                            }),
                                                        ),
                                                )
                                        },
                                    ))
                                    .child(when(
                                        move || {
                                            player
                                                .get()
                                                .map(|p| {
                                                    p.kind == "direct"
                                                        && p.engine == PlayerEngine::Mpv
                                                })
                                                .unwrap_or(false)
                                        },
                                        move || {
                                            let player_for_event = player;
                                            let status_for_event = status;
                                            let backend_for_event = mpv_backend.clone();
                                            view()
                                                .flex_col()
                                                .w_full()
                                                .h_full()
                                                .child(player_error_banner(
                                                    player,
                                                    status,
                                                    backend_for_event.clone(),
                                                    player_engine,
                                                ))
                                                .child(
                                                    view()
                                                        .flex_1()
                                                        .w_full()
                                                        .overflow_hidden()
                                                        .bg(move || theme().background)
                                                        .child(
                                                            native("young.tv.video")
                                                                .w_full()
                                                                .h_full()
                                                                .element_ref(&native_ref)
                                                                .prop("play", move || {
                                                                    let Some(p) =
                                                                        player.get()
                                                                    else {
                                                                        return json!({});
                                                                    };
                                                                    json!({
                                                                        "token": p.play_token,
                                                                        "url": p.url,
                                                                        "startSeconds": p.time_pos,
                                                                    })
                                                                })
                                                                .prop("paused", move || {
                                                                    player
                                                                        .get()
                                                                        .map(|p| p.paused)
                                                                        .unwrap_or(true)
                                                                })
                                                                .prop("volume", move || {
                                                                    player
                                                                        .get()
                                                                        .map(|p| p.volume)
                                                                        .unwrap_or(100.0)
                                                                })
                                                                .on_native_event(
                                                                    move |event: &NativeEvent| {
                                                                        match event
                                                                            .name
                                                                            .as_ref()
                                                                        {
                                                                            "loaded" => {
                                                                                if let Some(
                                                                                    mut p,
                                                                                ) =
                                                                                    player_for_event
                                                                                        .get()
                                                                                {
                                                                                    p.status =
                                                                                        "播放中"
                                                                                            .to_owned();
                                                                                    p.resume_ms = 0;
                                                                                    player_for_event
                                                                                        .set(Some(p));
                                                                                }
                                                                                status_for_event.set(
                                                                                    "MPV 媒体已载入"
                                                                                        .to_owned(),
                                                                                );
                                                                            }
                                                                            "progress" => {
                                                                                if let Some(
                                                                                    mut p,
                                                                                ) =
                                                                                    player_for_event
                                                                                        .get()
                                                                                {
                                                                                    if let Some(
                                                                                        seconds,
                                                                                    ) =
                                                                                        event
                                                                                            .data
                                                                                            .get("time-pos")
                                                                                            .and_then(
                                                                                                parse_json_f64,
                                                                                            )
                                                                                    {
                                                                                        p.time_pos = seconds
                                                                                            .max(0.0);
                                                                                    }
                                                                                    if let Some(
                                                                                        duration,
                                                                                    ) =
                                                                                        event
                                                                                            .data
                                                                                            .get("duration")
                                                                                            .and_then(
                                                                                                parse_json_f64,
                                                                                            )
                                                                                        && duration
                                                                                            .is_finite()
                                                                                        && duration
                                                                                            > 0.0
                                                                                    {
                                                                                        p.duration = duration;
                                                                                    }
                                                                                    player_for_event
                                                                                        .set(Some(p));
                                                                                }
                                                                            }
                                                                            "end" => {
                                                                                if let Some(
                                                                                    mut p,
                                                                                ) =
                                                                                    player_for_event
                                                                                        .get()
                                                                                {
                                                                                    p.paused = true;
                                                                                    if p.duration
                                                                                        > 0.0
                                                                                    {
                                                                                        p.time_pos = p.duration;
                                                                                    }
                                                                                    p.status =
                                                                                        "播放结束"
                                                                                            .to_owned();
                                                                                    save_progress_async(
                                                                                        backend_for_event
                                                                                            .clone(),
                                                                                        &p,
                                                                                    );
                                                                                    player_for_event
                                                                                        .set(Some(p));
                                                                                }
                                                                                status_for_event.set(
                                                                                    "播放结束"
                                                                                        .to_owned(),
                                                                                );
                                                                            }
                                                                            "error" => {
                                                                                let message =
                                                                                    event
                                                                                        .data
                                                                                        .get(
                                                                                            "message",
                                                                                        )
                                                                                        .and_then(
                                                                                            |v| {
                                                                                                v.as_str()
                                                                                            },
                                                                                        )
                                                                                        .unwrap_or(
                                                                                            "未知错误",
                                                                                        )
                                                                                        .to_owned();
                                                                                let msg =
                                                                                    format!(
                                                                                        "播放错误：{message}"
                                                                                    );
                                                                                if let Some(
                                                                                    mut p,
                                                                                ) =
                                                                                    player_for_event
                                                                                        .get()
                                                                                {
                                                                                    p.paused = true;
                                                                                    p.status =
                                                                                        msg
                                                                                            .clone();
                                                                                    player_for_event
                                                                                        .set(Some(p));
                                                                                }
                                                                                status_for_event
                                                                                    .set(msg);
                                                                            }
                                                                            _ => {}
                                                                        }
                                                                    },
                                                                ),
                                                        ),
                                                )
                                        },
                                    ))
                                    .child(when(
                                        move || {
                                            player
                                                .get()
                                                .map(|p| p.kind == "webview")
                                                .unwrap_or(false)
                                        },
                                        move || {
                                            view()
                                                .flex_col()
                                                .w_full()
                                                .h_full()
                                                .child(
                                                    view().px_4().py_2().child(
                                                        text("类型 0：WebView 嗅探页")
                                                            .text_size(px(13.0))
                                                            .line_height(px(20.0))
                                                            .text_color(move || {
                                                                theme().muted_foreground
                                                            }),
                                                    ),
                                                )
                                                .child(
                                                    view().flex_1().overflow_hidden().child(
                                                        web_view(move || {
                                                            player
                                                                .get()
                                                                .map(|p| p.page_url)
                                                                .unwrap_or_default()
                                                        })
                                                        .w_full()
                                                        .h_full(),
                                                    ),
                                                )
                                                .child(
                                                    view().px_4().py_2().child(
                                                        text("注入嗅探脚本已准备；v1 仅展示 WebView 页面，不自动替换播放地址。")
                                                            .text_size(px(13.0))
                                                            .line_height(px(20.0))
                                                            .text_color(move || {
                                                                theme().muted_foreground
                                                            }),
                                                    ),
                                                )
                                        },
                                    ))
                                    .child(when(
                                        move || {
                                            player
                                                .get()
                                                .map(|p| p.kind == "unsupported")
                                                .unwrap_or(false)
                                        },
                                        move || {
                                            let unsupported_backend =
                                                unsupported_backend.clone();
                                            view()
                                                .flex_1()
                                                .items_center()
                                                .justify_center()
                                                .child(
                                                    view()
                                                        .flex_col()
                                                        .items_center()
                                                        .gap_4()
                                                        .p_6()
                                                        .rounded(px(12.0))
                                                        .bg(move || theme().card)
                                                        .max_w(px(520.0))
                                                        .child(
                                                            text(move || {
                                                                player
                                                                    .get()
                                                                    .map(|p| p.reason)
                                                                    .unwrap_or_default()
                                                            })
                                                            .text_size(px(14.0))
                                                            .line_height(px(22.0))
                                                            .text_color(move || theme().destructive),
                                                        )
                                                        .child(
                                                            view()
                                                                .flex_row()
                                                                .items_center()
                                                                .gap_3()
                                                                .child(primary_button("返回详情", move || {
                                                                    stop_and_back_to_detail(
                                                                        unsupported_backend.clone(),
                                                                        player,
                                                                        screen,
                                                                    );
                                                                }))
                                                                .child(secondary_button("切换线路", move || {
                                                                    status.set(
                                                                        "请在右侧选集栏选择其他线路或剧集"
                                                                            .to_owned(),
                                                                    );
                                                                })),
                                                        ),
                                                )
                                        },
                                    )),
                            )
                            .child(
                                view()
                                    .flex_col()
                                    .gap_2()
                                    .h(px(92.0))
                                    .px_4()
                                    .py_3()
                                    .flex_none()
                                    .border_t_1()
                                    .border_t_color(move || theme().border)
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_3()
                                            .h(px(40.0))
                                            .child(
                                                view().w(px(56.0)).flex_none().child(
                                                    text(move || {
                                                        player
                                                            .get()
                                                            .map(|p| {
                                                                format_time(
                                                                    (p.time_pos.max(0.0)
                                                                        * 1000.0)
                                                                        as i64,
                                                                )
                                                            })
                                                            .unwrap_or_else(|| "00:00".to_owned())
                                                    })
                                                    .text_size(px(12.0))
                                                    .line_height(px(18.0))
                                                    .text_color(move || theme().muted_foreground),
                                                ),
                                            )
                                            .child(
                                                view()
                                                    .flex_1()
                                                    .h(px(32.0))
                                                    .items_center()
                                                    .child(
                                                        slider()
                                                            .w_full()
                                                            .min(0.0)
                                                            .max(move || {
                                                                player
                                                                    .get()
                                                                    .map(|p| p.duration.max(1.0))
                                                                    .unwrap_or(1.0)
                                                            })
                                                            .value(move || {
                                                                Some(SliderValue::Single(
                                                                    player
                                                                        .get()
                                                                        .map(|p| {
                                                                            p.time_pos.max(0.0)
                                                                        })
                                                                        .unwrap_or(0.0),
                                                                ))
                                                            })
                                                            .step(0.5)
                                                            .disabled(move || {
                                                                player
                                                                    .get()
                                                                    .map(|p| p.duration <= 0.0)
                                                                    .unwrap_or(true)
                                                            })
                                                            .track_class("h-6 justify-center")
                                                            .indicator_class(
                                                                "h-1.5 rounded-full bg-muted",
                                                            )
                                                            .range_class("rounded-full bg-primary")
                                                            .thumb_class(
                                                                "size-4 rounded-full bg-primary",
                                                            )
                                                            .on_change(
                                                                move |value: &SliderValue| {
                                                                    seek_absolute(
                                                                        player,
                                                                        video_ref,
                                                                        native_ref,
                                                                        value.start(),
                                                                    );
                                                                },
                                                            ),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .h(px(40.0))
                                            .child(dynamic_button(
                                                move || {
                                                    if player
                                                        .get()
                                                        .map(|p| p.paused)
                                                        .unwrap_or(false)
                                                    {
                                                        "播放".to_owned()
                                                    } else {
                                                        "暂停".to_owned()
                                                    }
                                                },
                                                true,
                                                move || toggle_pause(player),
                                            ))
                                            .child(secondary_button("-10s", move || {
                                                seek_relative(
                                                    player,
                                                    video_ref,
                                                    native_ref,
                                                    -10.0,
                                                );
                                            }))
                                            .child(secondary_button("+10s", move || {
                                                seek_relative(
                                                    player,
                                                    video_ref,
                                                    native_ref,
                                                    10.0,
                                                );
                                            }))
                                            .child(secondary_button("音量-", move || {
                                                adjust_volume(player, -5.0);
                                            }))
                                            .child(secondary_button("音量+", move || {
                                                adjust_volume(player, 5.0);
                                            }))
                                            .child(secondary_button("停止", move || {
                                                if let Some(mut p) = player.get() {
                                                    save_progress_async(
                                                        stop_backend.clone(),
                                                        &p,
                                                    );
                                                    p.paused = true;
                                                    p.status = "已停止播放".to_owned();
                                                    player.set(Some(p));
                                                }
                                                status.set("已停止播放".to_owned());
                                            }))
                                            .child(view().flex_1())
                                            .child(
                                                text("空格 播放/暂停 · ←/→ 10秒 · 上下音量 · Esc 返回")
                                                    .text_size(px(12.0))
                                                    .line_height(px(18.0))
                                                    .whitespace_nowrap()
                                                    .text_color(move || theme().muted_foreground),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        view()
                            .flex_col()
                            .flex_none()
                            .w(px(320.0))
                            .h_full()
                            .bg(move || theme().sidebar)
                            .border_l_1()
                            .border_l_color(move || theme().sidebar_border)
                            .child(
                                view()
                                    .flex_col()
                                    .gap_1()
                                    .px_4()
                                    .py_3()
                                    .child(
                                        text("选集")
                                            .text_size(px(18.0))
                                            .line_height(px(24.0))
                                            .text_color(move || theme().sidebar_foreground),
                                    )
                                    .child(
                                        text(move || {
                                            player
                                                .get()
                                                .map(|p| format!("{} · {}", p.site_name, p.flag))
                                                .unwrap_or_default()
                                        })
                                        .text_size(px(12.0))
                                        .line_height(px(18.0))
                                        .truncate()
                                        .text_color(move || theme().muted_foreground),
                                    ),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .px_4()
                                    .pb_2()
                                    .child(scroll().horizontal().child(
                                        view().flex_row().items_center().gap_2().child(each(
                                            move || {
                                                detail
                                                    .get()
                                                    .map(|d| d.sources)
                                                    .unwrap_or_default()
                                            },
                                            |source| source.flag.clone(),
                                            move |source, _| pill(
                                                move || {
                                                    let flag = source.get().flag;
                                                    if flag.trim().is_empty() {
                                                        "默认线路".to_owned()
                                                    } else {
                                                        flag
                                                    }
                                                },
                                                move || {
                                                    selected_flag.get() == source.get().flag
                                                },
                                                move || {
                                                    selected_flag.set(source.get().flag);
                                                },
                                            ),
                                        )),
                                    )),
                            )
                            .child(scroll().flex_1().child(
                                view().flex_col().gap_1().px_3().py_2().child(each(
                                    move || {
                                        let flag = selected_flag.get();
                                        detail
                                            .get()
                                            .and_then(|d| {
                                                d.sources
                                                    .into_iter()
                                                    .find(|s| s.flag == flag)
                                            })
                                            .map(|s| s.episodes)
                                            .unwrap_or_default()
                                    },
                                    |ep| (ep.name.clone(), ep.url.clone()),
                                    move |ep, index| {
                                        let b = sidebar_backend.clone();
                                        let ep_label = move || {
                                            let ep_now = ep.get();
                                            if ep_now.name.trim().is_empty() {
                                                ep_now.url
                                            } else {
                                                ep_now.name
                                            }
                                        };
                                        let is_current = move || {
                                            player
                                                .get()
                                                .map(|p| {
                                                    p.flag == selected_flag.get()
                                                        && p.episode_index
                                                            == index.get() as i64
                                                })
                                                .unwrap_or(false)
                                        };
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .flex_none()
                                            .h(px(40.0))
                                            .px_3()
                                            .rounded(px(8.0))
                                            .bg(move || {
                                                if is_current() {
                                                    theme().accent
                                                } else {
                                                    theme().sidebar
                                                }
                                            })
                                            .hover(|s| s.bg(theme().accent))
                                            .on_press(move || {
                                                let Some(d_snap) = detail.get() else {
                                                    return;
                                                };
                                                let ep_now = ep.get();
                                                begin_playback(
                                                    b.clone(),
                                                    d_snap,
                                                    selected_flag.get(),
                                                    index.get() as i64,
                                                    ep_label(),
                                                    ep_now.url,
                                                    player,
                                                    player_engine,
                                                    screen,
                                                    status,
                                                );
                                            })
                                            .label(ep_label)
                                            .child(
                                                text(ep_label)
                                                    .text_size(px(13.0))
                                                    .line_height(px(18.0))
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .text_color(move || {
                                                        if is_current() {
                                                            theme().primary
                                                        } else {
                                                            theme().sidebar_foreground
                                                        }
                                                    }),
                                            )
                                    },
                                )),
                            )),
                    )
            }
        };

        // ---- favorites / history screen ----
        let library_view = {
            let backend = backend.clone();
            move || {
                let open_backend = backend.clone();
                let fav_remove_backend = backend.clone();
                let hist_remove_backend = backend.clone();
                let fav_open_branch = open_backend.clone();
                let fav_remove_branch = fav_remove_backend.clone();
                let hist_open_branch = open_backend.clone();
                let hist_remove_branch = hist_remove_backend.clone();
                let fav_tab_backend = backend.clone();
                let hist_tab_backend = backend.clone();
                view()
                    .flex_1()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        view()
                            .flex_col()
                            .gap_2()
                            .px_8()
                            .py_6()
                            .flex_none()
                            .child(
                                text("收藏与历史")
                                    .text_size(px(22.0))
                                    .line_height(px(28.0))
                                    .text_color(move || theme().foreground),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(pill(
                                        || "收藏".to_owned(),
                                        move || !library_history_tab.get(),
                                        move || {
                                            library_history_tab.set(false);
                                            refresh_library(
                                                fav_tab_backend.clone(),
                                                favorites,
                                                history,
                                                status,
                                            );
                                        },
                                    ))
                                    .child(pill(
                                        || "历史".to_owned(),
                                        move || library_history_tab.get(),
                                        move || {
                                            library_history_tab.set(true);
                                            refresh_library(
                                                hist_tab_backend.clone(),
                                                favorites,
                                                history,
                                                status,
                                            );
                                        },
                                    )),
                            ),
                    )
                    .child(when(
                        move || !library_history_tab.get() && favorites.get().is_empty(),
                        || {
                            view().flex_1().items_center().justify_center().child(
                                text("还没有收藏")
                                    .text_size(px(14.0))
                                    .line_height(px(22.0))
                                    .text_color(move || theme().muted_foreground),
                            )
                        },
                    ))
                    .child(when(
                        move || library_history_tab.get() && history.get().is_empty(),
                        || {
                            view().flex_1().items_center().justify_center().child(
                                text("还没有观看历史")
                                    .text_size(px(14.0))
                                    .line_height(px(22.0))
                                    .text_color(move || theme().muted_foreground),
                            )
                        },
                    ))
                    .child(when(
                        move || !library_history_tab.get() && !favorites.get().is_empty(),
                        move || {
                            let open_backend = fav_open_branch.clone();
                            let fav_remove_backend = fav_remove_branch.clone();
                            scroll().flex_1().child(
                                view().flex_col().child(each(
                                    move || favorites.get(),
                                    |fav| fav.id,
                                    move |fav, _| {
                                        let b = open_backend.clone();
                                        let b_remove = fav_remove_backend.clone();
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_3()
                                            .h(px(88.0))
                                            .px_6()
                                            .py_3()
                                            .flex_none()
                                            .border_b_1()
                                            .border_b_color(move || theme().border)
                                            .hover(|s| s.bg(theme().accent))
                                            .on_press(move || {
                                                let f = fav.get();
                                                detail_from.set(Screen::Library);
                                                open_library_detail(
                                                    b.clone(),
                                                    f.source_id,
                                                    f.site_key,
                                                    f.vod_id,
                                                    sites,
                                                    active_source_name,
                                                    detail,
                                                    selected_flag,
                                                    active_site_key,
                                                    active_site_name,
                                                    screen,
                                                    status,
                                                );
                                            })
                                            .label(move || fav.get().vod_name)
                                            .child(when(
                                                move || !fav.get().vod_pic.is_empty(),
                                                move || {
                                                    image(move || fav.get().vod_pic)
                                                        .w(px(54.0))
                                                        .h(px(74.0))
                                                        .rounded(px(6.0))
                                                        .object_fit(ResizeMode::Cover)
                                                },
                                            ))
                                            .child(
                                                view()
                                                    .flex_col()
                                                    .flex_1()
                                                    .gap_1()
                                                    .child(
                                                        text(move || fav.get().vod_name)
                                                            .text_size(px(14.0))
                                                            .line_height(px(20.0))
                                                            .truncate()
                                                            .text_color(move || theme().foreground),
                                                    )
                                                    .child(
                                                        text(move || {
                                                            format!(
                                                                "{} {}",
                                                                fav.get().flag,
                                                                fav.get().remarks
                                                            )
                                                        })
                                                        .text_size(px(12.0))
                                                        .line_height(px(18.0))
                                                        .truncate()
                                                        .text_color(move || theme().muted_foreground),
                                                    ),
                                            )
                                            .child(small_button("移除", 36.0, move || {
                                                let f = fav.get();
                                                let b = b_remove.clone();
                                                spawn(async move {
                                                    let f_task = f.clone();
                                                    let b_task = b.clone();
                                                    let result = blocking(
                                                        move || -> Result<(), String> {
                                                            let guard = b_task
                                                                .lock()
                                                                .map_err(|_| {
                                                                    "backend lock".to_owned()
                                                                })?;
                                                            guard.remove_favorite(
                                                                f_task.source_id,
                                                                &f_task.site_key,
                                                                &f_task.vod_id,
                                                            )
                                                        },
                                                    )
                                                    .await
                                                    .unwrap_or_else(|e| {
                                                        Err(format!("后台任务失败: {e}"))
                                                    });
                                                    match result {
                                                        Ok(()) => {
                                                            status.set("已移除收藏".to_owned());
                                                            refresh_library(
                                                                b.clone(),
                                                                favorites,
                                                                history,
                                                                status,
                                                            );
                                                        }
                                                        Err(e) => {
                                                            status.set(format!("移除失败: {e}"))
                                                        }
                                                    }
                                                });
                                            }))
                                    },
                                )),
                            )
                        },
                    ))
                    .child(when(
                        move || library_history_tab.get() && !history.get().is_empty(),
                        move || {
                            let open_backend = hist_open_branch.clone();
                            let hist_remove_backend = hist_remove_branch.clone();
                            scroll().flex_1().child(
                                view().flex_col().child(each(
                                    move || history.get(),
                                    |row| row.id,
                                    move |row, _| {
                                        let b = open_backend.clone();
                                        let b_remove = hist_remove_backend.clone();
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_3()
                                            .h(px(88.0))
                                            .px_6()
                                            .py_3()
                                            .flex_none()
                                            .border_b_1()
                                            .border_b_color(move || theme().border)
                                            .hover(|s| s.bg(theme().accent))
                                            .on_press(move || {
                                                let h = row.get();
                                                detail_from.set(Screen::Library);
                                                open_library_detail(
                                                    b.clone(),
                                                    h.source_id,
                                                    h.site_key,
                                                    h.vod_id,
                                                    sites,
                                                    active_source_name,
                                                    detail,
                                                    selected_flag,
                                                    active_site_key,
                                                    active_site_name,
                                                    screen,
                                                    status,
                                                );
                                            })
                                            .label(move || row.get().vod_name)
                                            .child(when(
                                                move || !row.get().vod_pic.is_empty(),
                                                move || {
                                                    image(move || row.get().vod_pic)
                                                        .w(px(54.0))
                                                        .h(px(74.0))
                                                        .rounded(px(6.0))
                                                        .object_fit(ResizeMode::Cover)
                                                },
                                            ))
                                            .child(
                                                view()
                                                    .flex_col()
                                                    .flex_1()
                                                    .gap_1()
                                                    .child(
                                                        text(move || row.get().vod_name)
                                                            .text_size(px(14.0))
                                                            .line_height(px(20.0))
                                                            .truncate()
                                                            .text_color(move || theme().foreground),
                                                    )
                                                    .child(
                                                        text(move || {
                                                            let h = row.get();
                                                            format!(
                                                                "{} · {}",
                                                                h.episode_name,
                                                                progress_text(
                                                                    h.position_ms,
                                                                    h.duration_ms
                                                                )
                                                            )
                                                        })
                                                        .text_size(px(12.0))
                                                        .line_height(px(18.0))
                                                        .truncate()
                                                        .text_color(move || theme().muted_foreground),
                                                    ),
                                            )
                                            .child(small_button("移除", 36.0, move || {
                                                let h = row.get();
                                                let b = b_remove.clone();
                                                spawn(async move {
                                                    let b_task = b.clone();
                                                    let result = blocking(
                                                        move || -> Result<(), String> {
                                                            let guard = b_task
                                                                .lock()
                                                                .map_err(|_| {
                                                                    "backend lock".to_owned()
                                                                })?;
                                                            guard.remove_history(h.id)
                                                        },
                                                    )
                                                    .await
                                                    .unwrap_or_else(|e| {
                                                        Err(format!("后台任务失败: {e}"))
                                                    });
                                                    match result {
                                                        Ok(()) => {
                                                            status.set("已移除历史".to_owned());
                                                            refresh_library(
                                                                b.clone(),
                                                                favorites,
                                                                history,
                                                                status,
                                                            );
                                                        }
                                                        Err(e) => {
                                                            status.set(format!("移除失败: {e}"))
                                                        }
                                                    }
                                                });
                                            }))
                                    },
                                )),
                            )
                        },
                    ))
            }
        };

        // ---- settings / diagnostics screen ----
        let settings_view = {
            let backend = backend.clone();
            move || {
                let diag_backend = backend.clone();
                let cache_backend = backend.clone();
                let builtin_backend = backend.clone();
                let mpv_backend = backend.clone();
                scroll().flex_1().child(
                    view()
                        .flex_col()
                        .gap_5()
                        .px_8()
                        .py_6()
                        .child(
                            text("设置 / 诊断")
                                .text_size(px(22.0))
                                .line_height(px(28.0))
                                .text_color(move || theme().foreground),
                        )
                        .child(
                            view()
                                .flex_col()
                                .gap_2()
                                .p_4()
                                .rounded(px(12.0))
                                .bg(move || theme().card)
                                .child(
                                    text("默认播放器")
                                        .text_size(px(14.0))
                                        .line_height(px(20.0))
                                        .text_color(move || theme().foreground),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .child(pill(
                                            || "内置播放器".to_owned(),
                                            move || {
                                                player_engine.get()
                                                    == PlayerEngine::Builtin
                                            },
                                            move || {
                                                set_default_player_engine(
                                                    builtin_backend.clone(),
                                                    player_engine,
                                                    status,
                                                    PlayerEngine::Builtin,
                                                );
                                            },
                                        ))
                                        .child(pill(
                                            || "MPV 播放器".to_owned(),
                                            move || {
                                                player_engine.get() == PlayerEngine::Mpv
                                            },
                                            move || {
                                                set_default_player_engine(
                                                    mpv_backend.clone(),
                                                    player_engine,
                                                    status,
                                                    PlayerEngine::Mpv,
                                                );
                                            },
                                        ))
                                        .child(
                                            text("播放页右上角也可对当前影片即时切换播放器")
                                                .text_size(px(12.0))
                                                .line_height(px(18.0))
                                                .text_color(move || {
                                                    theme().muted_foreground
                                                }),
                                        ),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_3()
                                .child(primary_button("运行诊断", move || {
                                    load_diagnostics(diag_backend.clone(), diagnostics, status);
                                }))
                                .child(secondary_button("清理缓存", move || {
                                    let b = cache_backend.clone();
                                    status.set("正在清理缓存...".to_owned());
                                    spawn(async move {
                                        let b_task = b.clone();
                                        let result = blocking(move || -> Result<(), String> {
                                            let guard = b_task
                                                .lock()
                                                .map_err(|_| "backend lock".to_owned())?;
                                            guard.clear_cache()
                                        })
                                        .await
                                        .unwrap_or_else(|e| {
                                            Err(format!("后台任务失败: {e}"))
                                        });
                                        match result {
                                            Ok(()) => {
                                                status.set("已清理海报与 jar 缓存".to_owned());
                                                load_diagnostics(
                                                    b.clone(),
                                                    diagnostics,
                                                    status,
                                                );
                                            }
                                            Err(e) => status.set(format!("清理缓存失败: {e}")),
                                        }
                                    });
                                })),
                        )
                        .child(when(
                            move || diagnostics.get().is_none(),
                            || {
                                text("点击运行诊断检查 JVM host 与日志")
                                    .text_size(px(14.0))
                                    .line_height(px(22.0))
                                    .text_color(move || theme().muted_foreground)
                            },
                        ))
                        .child(when(
                            move || diagnostics.get().is_some(),
                            move || {
                                view()
                                    .flex_col()
                                    .gap_4()
                                    .child(
                                        view()
                                            .flex_col()
                                            .gap_2()
                                            .p_4()
                                            .rounded(px(12.0))
                                            .bg(move || theme().card)
                                            .child(
                                                text(move || {
                                                    let Some(d) = diagnostics.get() else {
                                                        return String::new();
                                                    };
                                                    let pid = d
                                                        .host_pid
                                                        .map(|p| p.to_string())
                                                        .unwrap_or_else(|| "-".to_owned());
                                                    let port = d
                                                        .host_port
                                                        .map(|p| p.to_string())
                                                        .unwrap_or_else(|| "-".to_owned());
                                                    let mut s = format!(
                                                        "JVM host: {} · pid={} · port={}\n",
                                                        if d.host_alive { "在线" } else { "未运行" },
                                                        pid,
                                                        port
                                                    );
                                                    if let Some(h) = &d.health {
                                                        s.push_str(&format!(
                                                            "uptime={}ms jars={} sites={} heap={}MB/{}\n",
                                                            h.uptime_ms,
                                                            h.jars,
                                                            h.sites,
                                                            h.heap_used_bytes / 1_048_576,
                                                            h.heap_max_bytes / 1_048_576
                                                        ));
                                                    }
                                                    if let Some(e) = &d.error {
                                                        s.push_str(&format!("错误：{e}\n"));
                                                    }
                                                    s.push_str(&format!(
                                                        "java: {}\nclasspath: {}\n",
                                                        d.java, d.classpath
                                                    ));
                                                    s.push_str(&format!(
                                                        "data: {}\ncache: {}\nproxy: {}\n",
                                                        d.data_dir, d.cache_dir, d.proxy_base
                                                    ));
                                                    s
                                                })
                                                .text_size(px(13.0))
                                                .line_height(px(20.0))
                                                .text_color(move || theme().foreground),
                                            ),
                                    )
                                    .child(
                                        view()
                                            .flex_col()
                                            .gap_2()
                                            .p_4()
                                            .rounded(px(12.0))
                                            .bg(move || theme().card)
                                            .child(
                                                text("JVM host 日志最近 80 行")
                                                    .text_size(px(13.0))
                                                    .line_height(px(20.0))
                                                    .text_color(move || theme().muted_foreground),
                                            )
                                            .child(
                                                text(move || {
                                                    diagnostics
                                                        .get()
                                                        .map(|d| {
                                                            if d.logs.is_empty() {
                                                                "（暂无日志）".to_owned()
                                                            } else {
                                                                d.logs.join("\n")
                                                            }
                                                        })
                                                        .unwrap_or_default()
                                                })
                                                .text_size(px(12.0))
                                                .line_height(px(18.0))
                                                .text_color(move || theme().muted_foreground),
                                            ),
                                    )
                            },
                        ))
                        .child(
                            view()
                                .flex_col()
                                .gap_2()
                                .p_4()
                                .rounded(px(12.0))
                                .bg(move || theme().card)
                                .child(
                                    text("v1 范围")
                                        .text_size(px(14.0))
                                        .line_height(px(20.0))
                                        .text_color(move || theme().foreground),
                                )
                                .child(
                                    text("已支持：Java spider（csp_*）配置源、站点浏览、分类分页、搜索、详情、播放线路（$$$ / # / $）、直链与 JSON 解析（type 1）播放、本地媒体代理、应用窗口内播放（内置播放器 / 嵌入式 MPV 播放器，可在播放页右上角即时切换）、收藏、历史与每 5 秒进度保存、海报缓存。\n边界：type 0 仅打开 WebView 嗅探页；proxy:// 本地代理回调、JS/XML/远程 API 站点和云盘 Cookie 登录不在 v1 范围内。")
                                        .text_size(px(13.0))
                                        .line_height(px(20.0))
                                        .text_color(move || theme().muted_foreground),
                                ),
                        ),
                )
            }
        };

        let screen_area = view().flex_1().overflow_hidden().child(each(
            move || vec![screen.get()],
            |s| *s,
            move |current, _| {
                view()
                    .flex_1()
                    .overflow_hidden()
                    .child(match current.get() {
                        Screen::Sources => sources_view().into_element(),
                        Screen::Browse => browse_view().into_element(),
                        Screen::Search => search_view().into_element(),
                        Screen::Detail => detail_view().into_element(),
                        Screen::Player => player_view().into_element(),
                        Screen::Library => library_view().into_element(),
                        Screen::Settings => settings_view().into_element(),
                    })
            },
        ));

        view()
            .flex_1()
            .flex_row()
            .h_full()
            .overflow_hidden()
            .bg(move || theme().background)
            .text_color(move || theme().foreground)
            .child(sidebar)
            .child(
                view()
                    .flex_1()
                    .flex_col()
                    .overflow_hidden()
                    .child(topbar)
                    .child(screen_area)
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .h(px(30.0))
                            .px_6()
                            .flex_none()
                            .border_t_1()
                            .border_t_color(move || theme().border)
                            .child(view().flex_1().overflow_hidden().child(
                                text(move || status.get())
                                    .text_size(px(13.0))
                                    .line_height(px(18.0))
                                    .truncate()
                                    .text_color(move || theme().muted_foreground),
                            ))
                            .child(
                                text(move || {
                                    let source = active_source_name.get();
                                    let source = if source.trim().is_empty() {
                                        "未加载配置源".to_owned()
                                    } else {
                                        source
                                    };
                                    let site = active_site_name.get();
                                    let site = if site.trim().is_empty() {
                                        "未选站点".to_owned()
                                    } else {
                                        site
                                    };
                                    format!("{source} · {site}")
                                })
                                .text_size(px(13.0))
                                .line_height(px(18.0))
                                .whitespace_nowrap()
                                .truncate()
                                .text_color(move || theme().muted_foreground),
                            ),
                    ),
            )
    });

    root
}

#[cfg(all(test, target_os = "macos"))]
mod native_component_registration_tests {
    #[test]
    fn nsh_generated_runner_entry_registers_embedded_player() {
        let components = nsh_platform_macos::Components::default();
        crate::__nsh_native_components_macos(&components);
        assert!(
            format!("{components:?}").contains("young.tv.video"),
            "generated nsh runner entry must register young.tv.video: {components:?}"
        );
    }
}
