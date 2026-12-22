//! TVBox core: configuration decoding, spider jar handling, play URL parsing,
//! local media proxy, models and SQLite storage. No UI or JVM host code lives here.

pub mod config;
pub mod jar;
pub mod models;
pub mod play;
pub mod proxy;
pub mod search;
pub mod storage;

pub use config::{Config, ConfigDiagnostics, ConfigError, DecodedConfig, Site, decode_config};
pub use jar::{JarArtifact, SpiderSpec, fetch_spider_jar, find_zip_offset, parse_spider_spec};
pub use models::{
    Category, CategoryPage, Home, PlayerContent, VideoDetail, VideoItem, parse_category,
    parse_detail, parse_home, parse_player, parse_search,
};
pub use play::{
    Episode, ParseKind, PlaySource, ResolvedPlay, looks_direct_media, merge_missing_headers,
    parse_play_sources, resolve_parse, unwrap_local_proxy,
};
pub use proxy::MediaProxy;
pub use storage::Storage;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("{0}")]
    Message(String),
    #[error("config error: {0}")]
    Config(#[from] ConfigError),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("http: {0}")]
    Http(#[from] reqwest::Error),
    #[error("url: {0}")]
    Url(#[from] url::ParseError),
    #[error("zip: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T, E = CoreError> = std::result::Result<T, E>;
