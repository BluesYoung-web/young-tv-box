use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{Health, HostError, LogLine, PreparedJar};

#[derive(Debug, Clone)]
pub struct HostConfig {
    /// Java executable (`java`, or an absolute path to a bundled JRE).
    pub java: String,
    /// Classpath containing `box.youngtv.host.Main` and its dependencies;
    /// typically `.../lib/*`.
    pub classpath: String,
    /// Host working directory for converted jars, app data and logs.
    pub work_dir: PathBuf,
    pub extra_jvm_args: Vec<String>,
}

impl HostConfig {
    pub fn new(
        java: impl Into<String>,
        classpath: impl Into<String>,
        work_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            java: java.into(),
            classpath: classpath.into(),
            work_dir: work_dir.into(),
            extra_jvm_args: vec!["-Xmx512m".to_owned()],
        }
    }
}

struct Launched {
    child: Child,
    port: u16,
    token: String,
    base: String,
}

fn random_token() -> String {
    let mut hasher = Sha256::new();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    hasher.update(nanos.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    let stack = &nanos as *const u128 as usize;
    hasher.update(stack.to_le_bytes());
    let mut out = hex::encode(hasher.finalize());
    out.truncate(40);
    out
}

fn launch(config: &HostConfig) -> Result<Launched, HostError> {
    std::fs::create_dir_all(&config.work_dir)
        .map_err(|e| HostError::Spawn(format!("create work dir: {e}")))?;
    let token = random_token();
    let mut cmd = Command::new(&config.java);
    for arg in &config.extra_jvm_args {
        cmd.arg(arg);
    }
    cmd.arg(format!("-Dyoungtv.workdir={}", config.work_dir.display()))
        .arg("-cp")
        .arg(&config.classpath)
        .arg("box.youngtv.host.Main")
        .arg("serve")
        .env("YOUNGTV_HOST_TOKEN", &token)
        .env("YOUNGTV_WORKDIR", &config.work_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| HostError::Spawn(format!("spawn {}: {e}", config.java)))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| HostError::Spawn("child stdout missing".to_owned()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| HostError::Spawn("child stderr missing".to_owned()))?;

    let (tx, rx) = mpsc::channel::<String>();
    std::thread::Builder::new()
        .name("jvm-host-stdout".to_owned())
        .spawn(move || {
            let reader = BufReader::new(stdout);
            let mut sent_ready = false;
            for line in reader.lines() {
                let Ok(line) = line else { break };
                if !sent_ready {
                    let _ = tx.send(line);
                    sent_ready = true;
                    let _ = tx.send(String::new());
                } else if !line.is_empty() {
                    log::info!(target: "jvm-host", "{line}");
                }
            }
        })
        .map_err(|e| HostError::Spawn(format!("stdout reader thread: {e}")))?;
    std::thread::Builder::new()
        .name("jvm-host-stderr".to_owned())
        .spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines() {
                let Ok(line) = line else { break };
                if !line.is_empty() {
                    log::warn!(target: "jvm-host", "{line}");
                }
            }
        })
        .map_err(|e| HostError::Spawn(format!("stderr reader thread: {e}")))?;

    let timeout = Duration::from_secs(30);
    let line = match rx.recv_timeout(timeout) {
        Ok(line) => line,
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(HostError::Spawn(format!(
                "timed out waiting for READY line from JVM host after {}s",
                timeout.as_secs()
            )));
        }
    };
    let port: u16 = match line.strip_prefix("READY ") {
        Some(port) => port
            .trim()
            .parse()
            .map_err(|e| HostError::Spawn(format!("invalid READY line {line:?}: {e}")))?,
        None => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(HostError::Spawn(format!(
                "unexpected first line from host: {line:?}"
            )));
        }
    };
    Ok(Launched {
        child,
        port,
        base: format!("http://127.0.0.1:{port}"),
        token,
    })
}

fn rpc_call(
    http: &reqwest::blocking::Client,
    base: &str,
    token: &str,
    method: reqwest::Method,
    path: &str,
    body: Option<&Value>,
    timeout: Duration,
) -> Result<Value, HostError> {
    let url = format!("{base}{path}");
    let mut request = http
        .request(method, &url)
        .header("X-YoungTV-Token", token)
        .timeout(timeout);
    if let Some(body) = body {
        request = request.json(body);
    }
    let response = request
        .send()
        .map_err(|e| HostError::Transport(format!("{path}: {e}")))?;
    let status = response.status();
    let text = response
        .text()
        .map_err(|e| HostError::Transport(format!("{path} body: {e}")))?;
    let value: Value = serde_json::from_str(&text).map_err(|e| {
        HostError::Protocol(format!("{path} HTTP {status}: invalid JSON: {e}: {text}"))
    })?;
    let ok = value.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
    if !ok {
        let error = value
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown host error")
            .to_owned();
        let code = value
            .get("code")
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        let trace = value
            .get("trace")
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        return Err(HostError::Remote { error, code, trace });
    }
    Ok(value)
}

/// Cloneable RPC endpoint for concurrent calls against one live host process.
#[derive(Clone)]
pub struct HostRpc {
    base: String,
    token: String,
    http: reqwest::blocking::Client,
}

impl HostRpc {
    fn rpc(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<Value, HostError> {
        rpc_call(
            &self.http,
            &self.base,
            &self.token,
            method,
            path,
            body,
            timeout,
        )
    }

    pub fn open_site(
        &self,
        jar_key: &str,
        api: &str,
        ext: &str,
        headers: &BTreeMap<String, String>,
        proxy_base: &str,
    ) -> Result<String, HostError> {
        let value = self.rpc(
            reqwest::Method::POST,
            "/v1/site/open",
            Some(&json!({
                "jarKey": jar_key,
                "api": api,
                "ext": ext,
                "headers": headers,
                "proxyBase": proxy_base,
            })),
            Duration::from_secs(20),
        )?;
        value
            .get("handle")
            .and_then(|v| v.as_str())
            .map(str::to_owned)
            .ok_or_else(|| HostError::Protocol("site/open response has no handle".to_owned()))
    }

    pub fn close_site(&self, handle: &str) -> Result<(), HostError> {
        self.rpc(
            reqwest::Method::POST,
            "/v1/site/close",
            Some(&json!({"handle": handle})),
            Duration::from_secs(5),
        )?;
        Ok(())
    }

    pub fn search(
        &self,
        handle: &str,
        key: &str,
        quick: bool,
        pg: Option<&str>,
        timeout: Duration,
    ) -> Result<String, HostError> {
        let mut args = json!({"key": key, "quick": quick});
        if let Some(pg) = pg {
            args["pg"] = json!(pg);
        }
        let timeout_ms = timeout.as_millis().min(600_000) as u64;
        let value = self.rpc(
            reqwest::Method::POST,
            "/v1/site/call",
            Some(&json!({
                "handle": handle,
                "method": "search",
                "args": args,
                "timeoutMs": timeout_ms,
            })),
            timeout + Duration::from_secs(5),
        )?;
        let result = value.get("result").cloned().unwrap_or(Value::Null);
        match result {
            Value::String(s) => Ok(s),
            other => Ok(other.to_string()),
        }
    }
}

/// Owns one JVM crawler host process and speaks its loopback HTTP protocol.
pub struct HostClient {
    config: HostConfig,
    child: Child,
    port: u16,
    token: String,
    base: String,
    http: reqwest::blocking::Client,
}

impl HostClient {
    pub fn spawn(config: HostConfig) -> Result<Self, HostError> {
        let launched = launch(&config)?;
        let http = reqwest::blocking::Client::builder()
            .no_proxy()
            .build()
            .map_err(|e| HostError::Spawn(format!("http client: {e}")))?;
        Ok(Self {
            config,
            child: launched.child,
            port: launched.port,
            token: launched.token,
            base: launched.base,
            http,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Kills the host process; `ensure_healthy` or `restart` brings it back.
    pub fn kill_process(&mut self) -> Result<(), HostError> {
        let _ = self.child.kill();
        let _ = self.child.wait();
        Ok(())
    }

    /// Replaces the child process with a fresh one. Site handles from the old
    /// process become invalid; prepared jars remain cached on disk.
    pub fn restart(&mut self) -> Result<(), HostError> {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let launched = launch(&self.config)?;
        self.child = launched.child;
        self.port = launched.port;
        self.token = launched.token;
        self.base = launched.base;
        Ok(())
    }

    /// Health-checks the host, restarting it if the process died or is unresponsive.
    pub fn ensure_healthy(&mut self) -> Result<Health, HostError> {
        if self.is_alive() {
            if let Ok(health) = self.health() {
                return Ok(health);
            }
        }
        self.restart()?;
        self.health()
    }

    fn rpc(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<Value, HostError> {
        rpc_call(
            &self.http,
            &self.base,
            &self.token,
            method,
            path,
            body,
            timeout,
        )
    }

    pub fn rpc_handle(&self) -> HostRpc {
        HostRpc {
            base: self.base.clone(),
            token: self.token.clone(),
            http: self.http.clone(),
        }
    }

    pub fn health(&self) -> Result<Health, HostError> {
        let value = self.rpc(
            reqwest::Method::GET,
            "/v1/health",
            None,
            Duration::from_secs(5),
        )?;
        Ok(Health {
            uptime_ms: value.get("uptimeMs").and_then(|v| v.as_u64()).unwrap_or(0),
            jars: value.get("jars").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
            sites: value.get("sites").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
            heap_used_bytes: value
                .get("heapUsedBytes")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            heap_max_bytes: value
                .get("heapMaxBytes")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
        })
    }

    pub fn logs(&self, since: u64) -> Result<(Vec<LogLine>, u64), HostError> {
        let value = self.rpc(
            reqwest::Method::GET,
            &format!("/v1/logs?since={since}&max=500"),
            None,
            Duration::from_secs(5),
        )?;
        let mut lines = Vec::new();
        if let Some(arr) = value.get("lines").and_then(|v| v.as_array()) {
            for item in arr {
                lines.push(LogLine {
                    seq: item.get("seq").and_then(|v| v.as_u64()).unwrap_or(0),
                    time_ms: item.get("timeMs").and_then(|v| v.as_u64()).unwrap_or(0),
                    message: item
                        .get("message")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_owned(),
                });
            }
        }
        let next = value.get("next").and_then(|v| v.as_u64()).unwrap_or(since);
        Ok((lines, next))
    }

    pub fn prepare_jar(&self, local_path: &Path) -> Result<PreparedJar, HostError> {
        let abs = std::fs::canonicalize(local_path)
            .map_err(|e| HostError::Spawn(format!("jar path {}: {e}", local_path.display())))?;
        let value = self.rpc(
            reqwest::Method::POST,
            "/v1/jar/prepare",
            Some(&json!({
                "path": abs.to_string_lossy(),
                "converterVersion": "2",
            })),
            Duration::from_secs(240),
        )?;
        Ok(PreparedJar {
            jar_key: value
                .get("jarKey")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned(),
            converted_jar: value
                .get("convertedJar")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned(),
            dexes: value
                .get("dexes")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            reused: value
                .get("reused")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        })
    }

    pub fn open_site(
        &self,
        jar_key: &str,
        api: &str,
        ext: &str,
        headers: &BTreeMap<String, String>,
        proxy_base: &str,
    ) -> Result<String, HostError> {
        let value = self.rpc(
            reqwest::Method::POST,
            "/v1/site/open",
            Some(&json!({
                "jarKey": jar_key,
                "api": api,
                "ext": ext,
                "headers": headers,
                "proxyBase": proxy_base,
            })),
            Duration::from_secs(30),
        )?;
        value
            .get("handle")
            .and_then(|v| v.as_str())
            .map(str::to_owned)
            .ok_or_else(|| HostError::Protocol("site/open response has no handle".to_owned()))
    }

    pub fn close_site(&self, handle: &str) -> Result<(), HostError> {
        self.rpc(
            reqwest::Method::POST,
            "/v1/site/close",
            Some(&json!({"handle": handle})),
            Duration::from_secs(10),
        )?;
        Ok(())
    }

    pub fn call_site(
        &self,
        handle: &str,
        method: &str,
        args: Value,
        timeout: Duration,
    ) -> Result<Value, HostError> {
        let timeout_ms = timeout.as_millis().min(600_000) as u64;
        let transport_timeout = timeout + Duration::from_secs(10);
        let value = self.rpc(
            reqwest::Method::POST,
            "/v1/site/call",
            Some(&json!({
                "handle": handle,
                "method": method,
                "args": args,
                "timeoutMs": timeout_ms,
            })),
            transport_timeout,
        )?;
        Ok(value.get("result").cloned().unwrap_or(Value::Null))
    }

    fn call_string(
        &self,
        handle: &str,
        method: &str,
        args: Value,
        timeout: Duration,
    ) -> Result<String, HostError> {
        let result = self.call_site(handle, method, args, timeout)?;
        match result {
            Value::String(s) => Ok(s),
            other => Ok(other.to_string()),
        }
    }

    pub fn home(&self, handle: &str, filter: bool, timeout: Duration) -> Result<String, HostError> {
        self.call_string(handle, "home", json!({"filter": filter}), timeout)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn category(
        &self,
        handle: &str,
        tid: &str,
        pg: &str,
        filter: bool,
        extend: Value,
        timeout: Duration,
    ) -> Result<String, HostError> {
        self.call_string(
            handle,
            "category",
            json!({"tid": tid, "pg": pg, "filter": filter, "extend": extend}),
            timeout,
        )
    }

    pub fn detail(
        &self,
        handle: &str,
        ids: &[String],
        timeout: Duration,
    ) -> Result<String, HostError> {
        self.call_string(handle, "detail", json!({"ids": ids}), timeout)
    }

    pub fn search(
        &self,
        handle: &str,
        key: &str,
        quick: bool,
        pg: Option<&str>,
        timeout: Duration,
    ) -> Result<String, HostError> {
        let mut args = json!({"key": key, "quick": quick});
        if let Some(pg) = pg {
            args["pg"] = json!(pg);
        }
        self.call_string(handle, "search", args, timeout)
    }

    pub fn proxy_local(
        &self,
        handle: &str,
        params: &BTreeMap<String, String>,
        timeout: Duration,
    ) -> Result<Value, HostError> {
        self.call_site(handle, "proxy", json!({"params": params}), timeout)
    }

    pub fn play(
        &self,
        handle: &str,
        flag: &str,
        id: &str,
        vip_flags: &[String],
        timeout: Duration,
    ) -> Result<String, HostError> {
        self.call_string(
            handle,
            "play",
            json!({"flag": flag, "id": id, "vipFlags": vip_flags}),
            timeout,
        )
    }
}

impl Drop for HostClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
