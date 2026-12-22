//! Site search aggregation with per-site timeout and cancellation.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::models::VideoItem;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum SearchState {
    Done(Vec<VideoItem>),
    Failed(String),
    TimedOut,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SiteSearchResult {
    pub site_key: String,
    pub state: SearchState,
    pub elapsed_ms: u64,
}

pub type SearchFn = Box<dyn FnOnce() -> Result<Vec<VideoItem>, String> + Send + 'static>;

/// Runs one search function per site in parallel, bounding the total wait by
/// `timeout` and honouring a shared cancellation flag.
pub fn search_parallel(
    tasks: Vec<(String, SearchFn)>,
    timeout: Duration,
    cancel: Arc<AtomicBool>,
) -> Vec<SiteSearchResult> {
    let started = Instant::now();
    let (tx, rx) = mpsc::channel::<(String, Result<Vec<VideoItem>, String>, u64)>();
    let mut pending: Vec<String> = Vec::with_capacity(tasks.len());
    for (site_key, task) in tasks {
        pending.push(site_key.clone());
        let tx = tx.clone();
        let cancel = cancel.clone();
        std::thread::spawn(move || {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let begun = Instant::now();
            let result = task();
            let elapsed = begun.elapsed().as_millis() as u64;
            let _ = tx.send((site_key, result, elapsed));
            // On cancellation the closure may still finish; its result is
            // ignored by the collector.
        });
    }
    drop(tx);

    let mut results: Vec<SiteSearchResult> = Vec::with_capacity(pending.len());
    let mut finished: Vec<String> = Vec::new();
    let deadline = started + timeout;
    loop {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let remaining = deadline.saturating_duration_since(now);
        match rx.recv_timeout(remaining) {
            Ok((site_key, result, elapsed_ms)) => {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                finished.push(site_key.clone());
                results.push(SiteSearchResult {
                    site_key,
                    state: match result {
                        Ok(items) => SearchState::Done(items),
                        Err(error) => SearchState::Failed(error),
                    },
                    elapsed_ms,
                });
                if results.len() == pending.len() {
                    return results;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => break,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    let cancelled = cancel.load(Ordering::Relaxed);
    for site_key in pending {
        if finished.iter().any(|k| k == &site_key) {
            continue;
        }
        results.push(SiteSearchResult {
            site_key,
            state: if cancelled {
                SearchState::Cancelled
            } else {
                SearchState::TimedOut
            },
            elapsed_ms: started.elapsed().as_millis() as u64,
        });
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str) -> VideoItem {
        VideoItem {
            vod_id: id.to_owned(),
            vod_name: "测试".to_owned(),
            ..Default::default()
        }
    }

    #[test]
    fn bounds_slow_sites_and_keeps_fast_results() {
        let cancel = Arc::new(AtomicBool::new(false));
        let tasks: Vec<(String, SearchFn)> = vec![
            ("fast".to_owned(), Box::new(|| Ok(vec![item("1")]))),
            (
                "slow".to_owned(),
                Box::new(|| {
                    std::thread::sleep(Duration::from_millis(400));
                    Ok(vec![item("2")])
                }),
            ),
            ("fail".to_owned(), Box::new(|| Err("boom".to_owned()))),
        ];
        let started = Instant::now();
        let results = search_parallel(tasks, Duration::from_millis(80), cancel);
        assert!(started.elapsed() < Duration::from_millis(300));
        let fast = results.iter().find(|r| r.site_key == "fast").unwrap();
        assert_eq!(fast.state, SearchState::Done(vec![item("1")]));
        let slow = results.iter().find(|r| r.site_key == "slow").unwrap();
        assert_eq!(slow.state, SearchState::TimedOut);
        let fail = results.iter().find(|r| r.site_key == "fail").unwrap();
        assert_eq!(fail.state, SearchState::Failed("boom".to_owned()));
    }

    #[test]
    fn cancellation_marks_unfinished_sites_cancelled() {
        let cancel = Arc::new(AtomicBool::new(true));
        let tasks: Vec<(String, SearchFn)> =
            vec![("site".to_owned(), Box::new(|| Ok(vec![item("1")])))];
        let results = search_parallel(tasks, Duration::from_secs(1), cancel);
        assert_eq!(results[0].state, SearchState::Cancelled);
    }
}
