//! JVM crawler host lifecycle and HTTP RPC client.

mod host;

pub use host::{HostClient, HostConfig, HostRpc};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum HostError {
    #[error("failed to start JVM host: {0}")]
    Spawn(String),
    #[error("JVM host transport error: {0}")]
    Transport(String),
    #[error("JVM host protocol error: {0}")]
    Protocol(String),
    #[error("JVM host request failed: {error}")]
    Remote {
        error: String,
        code: Option<String>,
        trace: Option<String>,
    },
}

impl HostError {
    pub fn is_timeout(&self) -> bool {
        match self {
            HostError::Remote { code, error, .. } => {
                code.as_deref() == Some("timeout") || error.contains("timed out")
            }
            HostError::Transport(message) => message.contains("timed out"),
            _ => false,
        }
    }

    pub fn is_transport(&self) -> bool {
        matches!(self, HostError::Transport(_) | HostError::Spawn(_))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Health {
    pub uptime_ms: u64,
    pub jars: usize,
    pub sites: usize,
    pub heap_used_bytes: u64,
    pub heap_max_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreparedJar {
    pub jar_key: String,
    pub converted_jar: String,
    pub dexes: Vec<String>,
    pub reused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogLine {
    pub seq: u64,
    pub time_ms: u64,
    pub message: String,
}
