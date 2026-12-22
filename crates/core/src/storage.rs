//! SQLite storage for sources, favorites, history, playback progress and settings.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::Result;

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SourceRow {
    pub id: i64,
    pub name: String,
    pub url: String,
    pub kind: String,
    pub sites_count: i64,
    pub added_at: i64,
    pub last_used_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FavoriteRow {
    pub id: i64,
    pub source_id: i64,
    pub site_key: String,
    pub vod_id: String,
    pub vod_name: String,
    pub vod_pic: String,
    pub flag: String,
    pub remarks: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HistoryRow {
    pub id: i64,
    pub source_id: i64,
    pub site_key: String,
    pub vod_id: String,
    pub vod_name: String,
    pub vod_pic: String,
    pub episode_index: i64,
    pub episode_name: String,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProgressRow {
    pub source_id: i64,
    pub site_key: String,
    pub vod_id: String,
    pub episode_index: i64,
    pub episode_name: String,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub updated_at: i64,
}

pub struct Storage {
    conn: Connection,
}

impl Storage {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        if let Some(parent) = path.as_ref().parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path)?;
        let storage = Self { conn };
        storage.init()?;
        Ok(storage)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let storage = Self { conn };
        storage.init()?;
        Ok(storage)
    }

    fn init(&self) -> Result<()> {
        self.conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS sources (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               name TEXT NOT NULL,
               url TEXT NOT NULL UNIQUE,
               kind TEXT NOT NULL DEFAULT '',
               raw_config TEXT NOT NULL DEFAULT '',
               sites_count INTEGER NOT NULL DEFAULT 0,
               added_at INTEGER NOT NULL,
               last_used_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS favorites (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               source_id INTEGER NOT NULL,
               site_key TEXT NOT NULL,
               vod_id TEXT NOT NULL,
               vod_name TEXT NOT NULL DEFAULT '',
               vod_pic TEXT NOT NULL DEFAULT '',
               flag TEXT NOT NULL DEFAULT '',
               remarks TEXT NOT NULL DEFAULT '',
               created_at INTEGER NOT NULL,
               UNIQUE(source_id, site_key, vod_id)
             );
             CREATE TABLE IF NOT EXISTS history (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               source_id INTEGER NOT NULL,
               site_key TEXT NOT NULL,
               vod_id TEXT NOT NULL,
               vod_name TEXT NOT NULL DEFAULT '',
               vod_pic TEXT NOT NULL DEFAULT '',
               episode_index INTEGER NOT NULL DEFAULT 0,
               episode_name TEXT NOT NULL DEFAULT '',
               position_ms INTEGER NOT NULL DEFAULT 0,
               duration_ms INTEGER NOT NULL DEFAULT 0,
               updated_at INTEGER NOT NULL,
               UNIQUE(source_id, site_key, vod_id)
             );
             CREATE TABLE IF NOT EXISTS progress (
               source_id INTEGER NOT NULL,
               site_key TEXT NOT NULL,
               vod_id TEXT NOT NULL,
               episode_index INTEGER NOT NULL,
               episode_name TEXT NOT NULL DEFAULT '',
               position_ms INTEGER NOT NULL DEFAULT 0,
               duration_ms INTEGER NOT NULL DEFAULT 0,
               updated_at INTEGER NOT NULL,
               PRIMARY KEY(source_id, site_key, vod_id, episode_index)
             );
             CREATE TABLE IF NOT EXISTS settings (
               key TEXT PRIMARY KEY,
               value TEXT NOT NULL
             );",
        )?;
        Ok(())
    }

    // ---- sources ----

    pub fn upsert_source(
        &self,
        name: &str,
        url: &str,
        kind: &str,
        raw_config: &str,
        sites_count: i64,
    ) -> Result<i64> {
        let now = now_secs();
        self.conn.execute(
            "INSERT INTO sources(name, url, kind, raw_config, sites_count, added_at, last_used_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?6)
             ON CONFLICT(url) DO UPDATE SET
               name = excluded.name,
               kind = excluded.kind,
               raw_config = excluded.raw_config,
               sites_count = excluded.sites_count,
               last_used_at = excluded.last_used_at",
            params![name, url, kind, raw_config, sites_count, now],
        )?;
        let id: i64 = self.conn.query_row(
            "SELECT id FROM sources WHERE url = ?1",
            params![url],
            |row| row.get(0),
        )?;
        Ok(id)
    }

    pub fn touch_source(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE sources SET last_used_at = ?1 WHERE id = ?2",
            params![now_secs(), id],
        )?;
        Ok(())
    }

    pub fn list_sources(&self) -> Result<Vec<SourceRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, url, kind, sites_count, added_at, last_used_at FROM sources ORDER BY last_used_at DESC, id DESC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok(SourceRow {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    url: row.get(2)?,
                    kind: row.get(3)?,
                    sites_count: row.get(4)?,
                    added_at: row.get(5)?,
                    last_used_at: row.get(6)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_source_config(&self, id: i64) -> Result<Option<String>> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT raw_config FROM sources WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(raw)
    }

    pub fn remove_source(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM sources WHERE id = ?1", params![id])?;
        Ok(())
    }

    // ---- favorites ----

    pub fn add_favorite(
        &self,
        source_id: i64,
        site_key: &str,
        vod_id: &str,
        vod_name: &str,
        vod_pic: &str,
        flag: &str,
        remarks: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO favorites(source_id, site_key, vod_id, vod_name, vod_pic, flag, remarks, created_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(source_id, site_key, vod_id) DO UPDATE SET
               vod_name = excluded.vod_name, vod_pic = excluded.vod_pic,
               flag = excluded.flag, remarks = excluded.remarks",
            params![source_id, site_key, vod_id, vod_name, vod_pic, flag, remarks, now_secs()],
        )?;
        Ok(())
    }

    pub fn remove_favorite(&self, source_id: i64, site_key: &str, vod_id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM favorites WHERE source_id = ?1 AND site_key = ?2 AND vod_id = ?3",
            params![source_id, site_key, vod_id],
        )?;
        Ok(())
    }

    pub fn is_favorite(&self, source_id: i64, site_key: &str, vod_id: &str) -> Result<bool> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM favorites WHERE source_id = ?1 AND site_key = ?2 AND vod_id = ?3",
            params![source_id, site_key, vod_id],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    pub fn list_favorites(&self) -> Result<Vec<FavoriteRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, source_id, site_key, vod_id, vod_name, vod_pic, flag, remarks, created_at
             FROM favorites ORDER BY created_at DESC, id DESC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok(FavoriteRow {
                    id: row.get(0)?,
                    source_id: row.get(1)?,
                    site_key: row.get(2)?,
                    vod_id: row.get(3)?,
                    vod_name: row.get(4)?,
                    vod_pic: row.get(5)?,
                    flag: row.get(6)?,
                    remarks: row.get(7)?,
                    created_at: row.get(8)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    // ---- history ----

    pub fn record_history(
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
    ) -> Result<()> {
        let now = now_secs();
        self.conn.execute(
            "INSERT INTO history(source_id, site_key, vod_id, vod_name, vod_pic,
                                 episode_index, episode_name, position_ms, duration_ms, updated_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(source_id, site_key, vod_id) DO UPDATE SET
               vod_name = excluded.vod_name, vod_pic = excluded.vod_pic,
               episode_index = excluded.episode_index, episode_name = excluded.episode_name,
               position_ms = excluded.position_ms, duration_ms = excluded.duration_ms,
               updated_at = excluded.updated_at",
            params![
                source_id,
                site_key,
                vod_id,
                vod_name,
                vod_pic,
                episode_index,
                episode_name,
                position_ms,
                duration_ms,
                now
            ],
        )?;
        self.save_progress(
            source_id,
            site_key,
            vod_id,
            episode_index,
            episode_name,
            position_ms,
            duration_ms,
        )?;
        Ok(())
    }

    pub fn list_history(&self, limit: i64) -> Result<Vec<HistoryRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, source_id, site_key, vod_id, vod_name, vod_pic,
                    episode_index, episode_name, position_ms, duration_ms, updated_at
             FROM history ORDER BY updated_at DESC, id DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit], |row| {
                Ok(HistoryRow {
                    id: row.get(0)?,
                    source_id: row.get(1)?,
                    site_key: row.get(2)?,
                    vod_id: row.get(3)?,
                    vod_name: row.get(4)?,
                    vod_pic: row.get(5)?,
                    episode_index: row.get(6)?,
                    episode_name: row.get(7)?,
                    position_ms: row.get(8)?,
                    duration_ms: row.get(9)?,
                    updated_at: row.get(10)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn remove_history(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM history WHERE id = ?1", params![id])?;
        Ok(())
    }

    // ---- progress ----

    #[allow(clippy::too_many_arguments)]
    pub fn save_progress(
        &self,
        source_id: i64,
        site_key: &str,
        vod_id: &str,
        episode_index: i64,
        episode_name: &str,
        position_ms: i64,
        duration_ms: i64,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO progress(source_id, site_key, vod_id, episode_index, episode_name,
                                  position_ms, duration_ms, updated_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(source_id, site_key, vod_id, episode_index) DO UPDATE SET
               episode_name = excluded.episode_name,
               position_ms = excluded.position_ms,
               duration_ms = excluded.duration_ms,
               updated_at = excluded.updated_at",
            params![
                source_id,
                site_key,
                vod_id,
                episode_index,
                episode_name,
                position_ms,
                duration_ms,
                now_secs()
            ],
        )?;
        Ok(())
    }

    pub fn load_progress(
        &self,
        source_id: i64,
        site_key: &str,
        vod_id: &str,
        episode_index: i64,
    ) -> Result<Option<ProgressRow>> {
        let row = self
            .conn
            .query_row(
                "SELECT source_id, site_key, vod_id, episode_index, episode_name,
                        position_ms, duration_ms, updated_at
                 FROM progress WHERE source_id = ?1 AND site_key = ?2 AND vod_id = ?3 AND episode_index = ?4",
                params![source_id, site_key, vod_id, episode_index],
                |row| {
                    Ok(ProgressRow {
                        source_id: row.get(0)?,
                        site_key: row.get(1)?,
                        vod_id: row.get(2)?,
                        episode_index: row.get(3)?,
                        episode_name: row.get(4)?,
                        position_ms: row.get(5)?,
                        duration_ms: row.get(6)?,
                        updated_at: row.get(7)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    // ---- settings ----

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings(key, value) VALUES(?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        let value = self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_sources_favorites_history_progress_settings() {
        let storage = Storage::open_in_memory().unwrap();
        let source_id = storage
            .upsert_source(
                "示例源",
                "http://example.test/tv",
                "jpeg-tail-base64",
                "{}",
                49,
            )
            .unwrap();
        assert_eq!(storage.list_sources().unwrap().len(), 1);

        storage
            .add_favorite(
                source_id,
                "site_1",
                "v1",
                "测试影片",
                "http://pic",
                "线路A",
                "HD",
            )
            .unwrap();
        assert!(storage.is_favorite(source_id, "site_1", "v1").unwrap());
        assert_eq!(storage.list_favorites().unwrap().len(), 1);
        storage.remove_favorite(source_id, "site_1", "v1").unwrap();
        assert!(!storage.is_favorite(source_id, "site_1", "v1").unwrap());

        storage
            .record_history(
                source_id,
                "site_1",
                "v1",
                "测试影片",
                "http://pic",
                2,
                "第3集",
                120_000,
                1_800_000,
            )
            .unwrap();
        let history = storage.list_history(10).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].episode_index, 2);
        let progress = storage
            .load_progress(source_id, "site_1", "v1", 2)
            .unwrap()
            .unwrap();
        assert_eq!(progress.position_ms, 120_000);
        assert_eq!(progress.duration_ms, 1_800_000);

        storage.set_setting("theme", "dark").unwrap();
        assert_eq!(
            storage.get_setting("theme").unwrap().as_deref(),
            Some("dark")
        );

        storage.remove_source(source_id).unwrap();
        assert!(storage.list_sources().unwrap().is_empty());
    }
}
