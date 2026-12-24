use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, ACCEPT, LOCATION, RANGE, USER_AGENT};
use reqwest::{redirect::Policy, Client, Response};
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::Emitter;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;

use crate::credential_store::{CredentialKind, CredentialStore};
use crate::hardware_stats::{disk_free_bytes, drive_root_key};
use crate::model_vault;
use crate::settings_store::AppSettings;

pub(crate) const DOWNLOAD_USER_AGENT: &str = "KireaStudio/1.0.1 (Windows Desktop)";

pub(crate) fn chrono_now() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".into())
}

pub(crate) fn validate_download_url(raw_url: &str) -> Result<url::Url, String> {
    let parsed =
        url::Url::parse(raw_url.trim()).map_err(|_| "Download URL is invalid.".to_string())?;
    match parsed.scheme() {
        "http" | "https" => {}
        _ => return Err("Download URL must use HTTP or HTTPS.".into()),
    }
    if parsed.host_str().is_none() {
        return Err("Download URL must include a host.".into());
    }
    Ok(parsed)
}

pub(crate) fn build_download_client(timeout: Option<Duration>) -> Result<Client, String> {
    let mut builder = Client::builder()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(15));
    if let Some(timeout) = timeout {
        builder = builder.timeout(timeout);
    }
    builder
        .build()
        .map_err(|error| format!("Could not initialize HTTP client: {error}"))
}

pub(crate) struct SafeFetchAuth<'a> {
    pub name: &'a str,
    pub value: &'a str,
}

pub(crate) async fn fetch_with_safe_redirects(
    client: &Client,
    initial_url: &str,
    base_headers: &HeaderMap,
    auth: Option<SafeFetchAuth<'_>>,
    max_hops: usize,
    too_many_message: &str,
) -> Result<Response, String> {
    let initial = validate_download_url(initial_url)?;
    let initial_origin = initial.origin();
    let mut current = initial.clone();
    for hop in 0..=max_hops {
        validate_download_url(current.as_str())?;
        let mut headers = base_headers.clone();
        if let Some(auth) = auth.as_ref() {
            if current.origin() == initial_origin {
                if let Ok(value) = HeaderValue::from_str(auth.value) {
                    if let Ok(name) = HeaderName::from_bytes(auth.name.as_bytes()) {
                        headers.insert(name, value);
                    }
                }
            }
        }
        let response = client
            .get(current.clone())
            .headers(headers)
            .send()
            .await
            .map_err(|error| error.to_string())?;
        let status = response.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let Some(location) = response.headers().get(LOCATION).cloned() else {
                return Ok(response);
            };
            if hop == max_hops {
                return Err(too_many_message.to_string());
            }
            let location_text = location
                .to_str()
                .map_err(|_| "Redirect location header is invalid.".to_string())?;
            let next = current
                .join(location_text)
                .map_err(|_| "Redirect location URL is invalid.".to_string())?;
            validate_download_url(next.as_str())?;
            current = next;
            continue;
        }
        return Ok(response);
    }
    Err(too_many_message.to_string())
}

pub(crate) fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

pub(crate) async fn read_response_error_detail(response: Response) -> Option<String> {
    let text = response.text().await.ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(trimmed) {
        for key in ["message", "error", "details"] {
            let Some(value) = map.get(key) else {
                continue;
            };
            if value.is_null() {
                continue;
            }
            let text = value.as_str()?;
            let collapsed = collapse_whitespace(text);
            if collapsed.is_empty() {
                return None;
            }
            return Some(truncate_chars(&collapsed, 300));
        }
        return None;
    }
    let collapsed = collapse_whitespace(trimmed);
    if collapsed.is_empty() {
        None
    } else {
        Some(truncate_chars(&collapsed, 300))
    }
}

pub(crate) async fn write_file_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            tokio::fs::create_dir_all(parent).await.map_err(|error| {
                format!("Could not create directory {}: {error}", parent.display())
            })?;
        }
    }
    let tmp = PathBuf::from(format!("{}.tmp", path.to_string_lossy()));
    tokio::fs::write(&tmp, bytes)
        .await
        .map_err(|error| format!("Could not write {}: {error}", tmp.display()))?;
    let _ = tokio::fs::remove_file(path).await;
    tokio::fs::rename(&tmp, path)
        .await
        .map_err(|error| format!("Could not move {} into place: {error}", tmp.display()))
}

#[cfg(test)]
pub(crate) fn sidecar_path(target_path: &Path) -> PathBuf {
    target_path.with_extension("civitai.info")
}

pub(crate) const MODEL_EXTENSIONS: &[&str] =
    &[".safetensors", ".ckpt", ".pt", ".pth", ".bin", ".gguf"];

pub(crate) fn sanitize_model_file_name(raw: Option<&str>, fallback: &str) -> String {
    let raw = raw.unwrap_or("").replace('\\', "/");
    let base = raw.rsplit('/').next().unwrap_or("");
    let mut cleaned = String::with_capacity(base.len());
    for ch in base.chars() {
        if ch == '<'
            || ch == '>'
            || ch == ':'
            || ch == '"'
            || ch == '/'
            || ch == '\\'
            || ch == '|'
            || ch == '?'
            || ch == '*'
            || (ch as u32) <= 0x1f
        {
            cleaned.push('_');
        } else {
            cleaned.push(ch);
        }
    }
    let mut collapsed = String::with_capacity(cleaned.len());
    let mut in_space = false;
    for ch in cleaned.chars() {
        if ch.is_whitespace() {
            if !in_space {
                collapsed.push(' ');
                in_space = true;
            }
        } else {
            in_space = false;
            collapsed.push(ch);
        }
    }
    let trimmed = collapsed
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', ' ']);
    if trimmed.is_empty() {
        let stem = match fallback.rfind('.') {
            Some(idx) if idx > 0 => &fallback[..idx],
            _ => fallback,
        };
        return format!("{stem}.safetensors");
    }
    let lower = trimmed.to_ascii_lowercase();
    if MODEL_EXTENSIONS.iter().any(|ext| lower.ends_with(ext)) {
        trimmed.to_string()
    } else {
        format!("{trimmed}.safetensors")
    }
}

pub(crate) fn resolve_civitai_models_root(
    settings: &AppSettings,
    managed_models_dir: &Path,
) -> PathBuf {
    let comfy_root = PathBuf::from(if settings.runtime_mode == "managed" {
        &settings.managed_comfy_path
    } else {
        &settings.external_comfy_path
    });
    if comfy_root.exists() {
        let nested = comfy_root.join("ComfyUI").join("models");
        if nested.exists() {
            nested
        } else {
            comfy_root.join("models")
        }
    } else {
        managed_models_dir.to_path_buf()
    }
}

pub(crate) fn parse_content_range_total(value: &str) -> Option<u64> {
    let tail = value.rsplit('/').next()?.trim();
    if tail.is_empty() || !tail.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    tail.parse::<u64>().ok()
}

pub(crate) fn header_u64(headers: &HeaderMap, name: HeaderName) -> Option<u64> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .and_then(|text| text.trim().parse::<u64>().ok())
}

pub(crate) fn hex_string(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub(crate) async fn sha256_file(
    path: &Path,
    cancel: &mut watch::Receiver<bool>,
) -> Result<Option<String>, String> {
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|error| format!("Could not open downloaded file for verification: {error}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        if *cancel.borrow() {
            return Ok(None);
        }
        let read = file
            .read(&mut buffer)
            .await
            .map_err(|error| format!("Could not read downloaded file for verification: {error}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(Some(hex_string(&hasher.finalize())))
}

fn absolute_target_path(raw: &str) -> PathBuf {
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        path
    } else {
        std::env::current_dir()
            .map(|dir| dir.join(&path))
            .unwrap_or(path)
    }
}

fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

// Resolves the bundled 7za binary next to the Tauri executable (bin/7za.exe)
// first, falling back to a dev checkout's node_modules/7zip-bin or PATH.
pub(crate) fn resolve_7za_path() -> PathBuf {
    if let Ok(custom) = std::env::var("KireaStudio_7ZA_PATH") {
        let path = PathBuf::from(custom);
        if path.is_file() {
            return path;
        }
    }
    let file_name = if cfg!(windows) { "7za.exe" } else { "7za" };
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            let bundled = exe_dir.join("bin").join(file_name);
            if bundled.is_file() {
                return bundled;
            }
            let sibling = exe_dir.join(file_name);
            if sibling.is_file() {
                return sibling;
            }
        }
        let platform_dir = if cfg!(windows) {
            "win/x64"
        } else if cfg!(target_os = "macos") {
            if std::env::consts::ARCH == "aarch64" {
                "mac/arm64"
            } else {
                "mac/x64"
            }
        } else {
            "linux/x64"
        };
        let mut dir = exe.parent();
        while let Some(current) = dir {
            let candidate = current
                .join("node_modules")
                .join("7zip-bin")
                .join(platform_dir)
                .join(file_name);
            if candidate.is_file() {
                return candidate;
            }
            dir = current.parent();
        }
    }
    PathBuf::from(file_name)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DownloadTask {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub url: String,
    pub target_path: String,
    pub category: Option<String>,
    pub source_name: Option<String>,
    pub license_name: Option<String>,
    pub expected_sha256: Option<String>,
    pub actual_sha256: Option<String>,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub speed_bytes_per_sec: u64,
    pub eta_seconds: Option<u64>,
    pub status: String,
    pub error: Option<String>,
    pub created_at: String,
    pub completed_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StartDownloadInput {
    pub id: Option<String>,
    pub kind: String,
    pub title: String,
    pub url: String,
    pub target_path: String,
    pub category: Option<String>,
    pub source_name: Option<String>,
    pub license_name: Option<String>,
    pub expected_sha256: Option<String>,
    pub expected_bytes: Option<u64>,
    #[serde(default)]
    pub extract_to_dir: Option<String>,
}

pub(crate) type HeaderProvider =
    Arc<dyn Fn(&DownloadTask) -> Option<(String, String)> + Send + Sync>;

struct ActiveDownload {
    generation: u64,
    cancel: watch::Sender<bool>,
    action: Arc<Mutex<Option<String>>>,
    join: Option<tokio::task::JoinHandle<()>>,
}

struct ManagerInner {
    tasks: HashMap<String, DownloadTask>,
    active: HashMap<String, ActiveDownload>,
    extract_targets: HashMap<String, String>,
    next_generation: u64,
    counter: u64,
}

struct ManagerShared {
    inner: Mutex<ManagerInner>,
    app: Option<tauri::AppHandle>,
    db_path: PathBuf,
    client: Client,
    user_data_dir: Option<PathBuf>,
    header_provider: Option<HeaderProvider>,
}

#[derive(Clone)]
pub(crate) struct DownloadManager {
    shared: Arc<ManagerShared>,
}

fn open_downloads_db(db_path: &Path) -> Result<Connection, String> {
    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create database directory: {error}"))?;
    }
    let connection = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| format!("Could not open downloads database: {error}"))?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|error| format!("Could not configure downloads database: {error}"))?;
    connection
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS downloads (
                id TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                title TEXT NOT NULL,
                url TEXT NOT NULL,
                target_path TEXT NOT NULL,
                category TEXT,
                source_name TEXT,
                license_name TEXT,
                expected_sha256 TEXT,
                actual_sha256 TEXT,
                total_bytes INTEGER NOT NULL DEFAULT 0,
                downloaded_bytes INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL,
                error TEXT,
                created_at TEXT NOT NULL,
                completed_at TEXT
            );",
        )
        .map_err(|error| format!("Could not prepare downloads database: {error}"))?;
    Ok(connection)
}

fn row_to_task(row: &rusqlite::Row<'_>) -> rusqlite::Result<DownloadTask> {
    let total_bytes: i64 = row.get::<_, Option<i64>>(10)?.unwrap_or(0);
    let downloaded_bytes: i64 = row.get::<_, Option<i64>>(11)?.unwrap_or(0);
    Ok(DownloadTask {
        id: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
        kind: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
        title: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
        url: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
        target_path: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
        category: row.get(5)?,
        source_name: row.get(6)?,
        license_name: row.get(7)?,
        expected_sha256: row.get(8)?,
        actual_sha256: row.get(9)?,
        total_bytes: total_bytes.max(0) as u64,
        downloaded_bytes: downloaded_bytes.max(0) as u64,
        speed_bytes_per_sec: 0,
        eta_seconds: None,
        status: row.get::<_, Option<String>>(12)?.unwrap_or_default(),
        error: row.get(13)?,
        created_at: row.get::<_, Option<String>>(14)?.unwrap_or_default(),
        completed_at: row.get(15)?,
    })
}

fn upsert_task_db(db_path: &Path, task: &DownloadTask) -> Result<(), String> {
    let connection = open_downloads_db(db_path)?;
    connection
        .execute(
            "INSERT INTO downloads (
                id, kind, title, url, target_path, category, source_name, license_name,
                expected_sha256, actual_sha256, total_bytes, downloaded_bytes, status, error,
                created_at, completed_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
            ON CONFLICT(id) DO UPDATE SET
                actual_sha256 = excluded.actual_sha256,
                total_bytes = excluded.total_bytes,
                downloaded_bytes = excluded.downloaded_bytes,
                status = excluded.status,
                error = excluded.error,
                completed_at = excluded.completed_at",
            params![
                task.id,
                task.kind,
                task.title,
                task.url,
                task.target_path,
                task.category,
                task.source_name,
                task.license_name,
                task.expected_sha256,
                task.actual_sha256,
                task.total_bytes as i64,
                task.downloaded_bytes as i64,
                task.status,
                task.error,
                task.created_at,
                task.completed_at,
            ],
        )
        .map_err(|error| format!("Could not persist download: {error}"))?;
    Ok(())
}

fn list_tasks_db(db_path: &Path, limit: i64) -> Result<Vec<DownloadTask>, String> {
    let connection = open_downloads_db(db_path)?;
    let mut stmt = connection
        .prepare(
            "SELECT id, kind, title, url, target_path, category, source_name, license_name,
                    expected_sha256, actual_sha256, total_bytes, downloaded_bytes, status, error,
                    created_at, completed_at
             FROM downloads ORDER BY created_at DESC LIMIT ?1",
        )
        .map_err(|error| format!("Could not read downloads: {error}"))?;
    let rows = stmt
        .query_map([limit], row_to_task)
        .map_err(|error| format!("Could not read downloads: {error}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Could not read downloads: {error}"))
}

fn delete_task_db(db_path: &Path, id: &str) -> Result<(), String> {
    let connection = open_downloads_db(db_path)?;
    connection
        .execute("DELETE FROM downloads WHERE id = ?1", params![id])
        .map_err(|error| format!("Could not delete download: {error}"))?;
    Ok(())
}

fn clear_completed_db(db_path: &Path) -> Result<(), String> {
    let connection = open_downloads_db(db_path)?;
    connection
        .execute(
            "DELETE FROM downloads WHERE status IN ('completed', 'failed', 'cancelled')",
            [],
        )
        .map_err(|error| format!("Could not clear downloads: {error}"))?;
    Ok(())
}

async fn fetch_chunk_or_cancel<S, T>(
    stream: &mut S,
    cancel: &mut watch::Receiver<bool>,
) -> Result<Option<T>, ()>
where
    S: futures_util::Stream<Item = T> + Unpin,
{
    if *cancel.borrow() {
        return Err(());
    }
    loop {
        tokio::select! {
            chunk = stream.next() => return Ok(chunk),
            changed = cancel.changed() => {
                if changed.is_err() || *cancel.borrow() {
                    return Err(());
                }
            }
        }
    }
}

impl DownloadManager {
    pub(crate) fn new(
        db_path: PathBuf,
        app: Option<tauri::AppHandle>,
        user_data_dir: Option<PathBuf>,
        header_provider: Option<HeaderProvider>,
    ) -> Result<Self, String> {
        let client = build_download_client(None)?;
        let manager = Self {
            shared: Arc::new(ManagerShared {
                inner: Mutex::new(ManagerInner {
                    tasks: HashMap::new(),
                    active: HashMap::new(),
                    extract_targets: HashMap::new(),
                    next_generation: 1,
                    counter: 0,
                }),
                app,
                db_path,
                client,
                user_data_dir,
                header_provider,
            }),
        };
        manager.recover_interrupted()?;
        Ok(manager)
    }

    fn recover_interrupted(&self) -> Result<(), String> {
        let mut tasks = list_tasks_db(&self.shared.db_path, 100)?;
        let mut recovered_ids: Vec<String> = Vec::new();
        for task in tasks.iter_mut() {
            if matches!(
                task.status.as_str(),
                "downloading" | "pending" | "verifying" | "extracting"
            ) {
                let part_path = PathBuf::from(format!("{}.part", task.target_path));
                let part_bytes = file_len(&part_path);
                task.downloaded_bytes = part_bytes;
                task.speed_bytes_per_sec = 0;
                task.eta_seconds = None;
                if part_bytes > 0 {
                    task.status = "paused".into();
                    task.error = Some("Interrupted by application exit — ready to resume.".into());
                } else {
                    task.status = "failed".into();
                    task.error = Some("Interrupted before data was saved.".into());
                }
                recovered_ids.push(task.id.clone());
            }
        }
        let mut inner = self
            .shared
            .inner
            .lock()
            .map_err(|_| "Download manager lock was poisoned.".to_string())?;
        for task in tasks {
            inner.tasks.insert(task.id.clone(), task);
        }
        drop(inner);
        for id in recovered_ids {
            let task = {
                let inner = self
                    .shared
                    .inner
                    .lock()
                    .map_err(|_| "Download manager lock was poisoned.".to_string())?;
                inner.tasks.get(&id).cloned()
            };
            if let Some(task) = task {
                upsert_task_db(&self.shared.db_path, &task)?;
            }
        }
        Ok(())
    }

    pub(crate) fn list_downloads(&self) -> Vec<DownloadTask> {
        let mut tasks: Vec<DownloadTask> = self
            .shared
            .inner
            .lock()
            .map(|inner| inner.tasks.values().cloned().collect())
            .unwrap_or_default();
        tasks.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        tasks
    }

    pub(crate) fn get_task(&self, id: &str) -> Option<DownloadTask> {
        self.shared
            .inner
            .lock()
            .ok()
            .and_then(|inner| inner.tasks.get(id).cloned())
    }

    fn headers_for_task(&self, task: &DownloadTask) -> Option<(String, String)> {
        if let Some(provider) = &self.shared.header_provider {
            return provider(task);
        }
        if task.source_name.as_deref() != Some("huggingface") {
            return None;
        }
        let dir = self.shared.user_data_dir.clone()?;
        CredentialStore::new(dir)
            .get(CredentialKind::HuggingFace)
            .ok()
            .flatten()
            .map(|secret| {
                (
                    "authorization".to_string(),
                    format!("Bearer {}", secret.expose_secret()),
                )
            })
    }

    fn emit(&self, event: &str, payload: impl Serialize + Clone) {
        if let Some(app) = &self.shared.app {
            let _ = app.emit(event, payload);
        }
    }

    async fn commit_task(&self, task: DownloadTask) -> Result<(), String> {
        {
            let mut inner = self
                .shared
                .inner
                .lock()
                .map_err(|_| "Download manager lock was poisoned.".to_string())?;
            inner.tasks.insert(task.id.clone(), task.clone());
        }
        upsert_task_db(&self.shared.db_path, &task)?;
        if task.status == "completed" && task.kind == "model" {
            if let Some(app) = &self.shared.app {
                let _ = model_vault::scan_models_for_app(app).await;
            }
        }
        self.emit("download-updated", task);
        Ok(())
    }

    pub(crate) async fn start_download(
        &self,
        input: StartDownloadInput,
    ) -> Result<DownloadTask, String> {
        validate_download_url(&input.url)?;
        let resolved_target = absolute_target_path(&input.target_path);
        let target_dir = resolved_target
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| resolved_target.clone());
        tokio::fs::create_dir_all(&target_dir)
            .await
            .map_err(|error| format!("Could not create target directory: {error}"))?;

        let required_bytes = (input.expected_bytes.unwrap_or(0) as f64)
            * if input.extract_to_dir.is_some() {
                2.6
            } else {
                1.05
            };
        if required_bytes > 0.0 {
            let (drive_root, _) = drive_root_key(&target_dir);
            if let Some(free_bytes) = disk_free_bytes(&target_dir) {
                let raw_gb = free_bytes as f64 / (1024_f64 * 1024_f64 * 1024_f64);
                let free_gb = (raw_gb * 100.0).round() / 100.0;
                let rounded_free_bytes = free_gb * (1024_f64 * 1024_f64 * 1024_f64);
                if rounded_free_bytes < required_bytes {
                    let needed_gb = required_bytes / (1024_f64 * 1024_f64 * 1024_f64);
                    return Err(format!(
                        "Insufficient free disk space on {drive_root} ({free_gb:.2} GB free, need ~{needed_gb:.2} GB)."
                    ));
                }
            }
        }

        let id = match input.id {
            Some(id) if !id.trim().is_empty() => id,
            _ => {
                let mut inner = self
                    .shared
                    .inner
                    .lock()
                    .map_err(|_| "Download manager lock was poisoned.".to_string())?;
                inner.counter += 1;
                format!(
                    "dl_{}{:x}{:x}",
                    std::process::id(),
                    inner.counter,
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos() as u64)
                        .unwrap_or(0)
                        & 0xffff
                )
            }
        };

        let (existing_task, existing_active) = {
            let inner = self
                .shared
                .inner
                .lock()
                .map_err(|_| "Download manager lock was poisoned.".to_string())?;
            (
                inner.tasks.get(&id).cloned(),
                inner.active.contains_key(&id),
            )
        };
        if existing_active
            && existing_task.as_ref().is_some_and(|task| {
                matches!(
                    task.status.as_str(),
                    "downloading" | "verifying" | "extracting"
                )
            })
        {
            if let Some(task) = existing_task {
                return Ok(task);
            }
        }

        let part_path = PathBuf::from(format!("{}.part", resolved_target.to_string_lossy()));
        let part_size = file_len(&part_path);
        let now = chrono_now();
        let task = DownloadTask {
            id,
            kind: input.kind,
            title: input.title,
            url: input.url,
            target_path: resolved_target.to_string_lossy().into_owned(),
            category: input.category,
            source_name: input.source_name,
            license_name: input.license_name,
            expected_sha256: input
                .expected_sha256
                .map(|value| value.trim().to_ascii_lowercase())
                .filter(|value| !value.is_empty()),
            actual_sha256: None,
            total_bytes: input.expected_bytes.unwrap_or(0),
            downloaded_bytes: part_size,
            speed_bytes_per_sec: 0,
            eta_seconds: None,
            status: "pending".into(),
            error: None,
            created_at: existing_task
                .as_ref()
                .map(|task| task.created_at.clone())
                .unwrap_or(now),
            completed_at: None,
        };
        if let Some(extract_dir) = input.extract_to_dir {
            if let Ok(mut inner) = self.shared.inner.lock() {
                inner.extract_targets.insert(
                    task.id.clone(),
                    absolute_target_path(&extract_dir)
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
        self.commit_task(task.clone()).await?;
        self.launch_transfer(task.id.clone());
        Ok(task)
    }

    fn launch_transfer(&self, id: String) {
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let action = Arc::new(Mutex::new(None::<String>));
        let generation = {
            let mut inner = match self.shared.inner.lock() {
                Ok(inner) => inner,
                Err(_) => return,
            };
            let generation = inner.next_generation;
            inner.next_generation += 1;
            inner.active.insert(
                id.clone(),
                ActiveDownload {
                    generation,
                    cancel: cancel_tx,
                    action: action.clone(),
                    join: None,
                },
            );
            generation
        };
        let manager = self.clone();
        let task_id = id.clone();
        let join = tokio::spawn(async move {
            manager
                .execute_transfer(task_id, generation, cancel_rx, action)
                .await;
        });
        if let Ok(mut inner) = self.shared.inner.lock() {
            if let Some(active) = inner.active.get_mut(&id) {
                if active.generation == generation {
                    active.join = Some(join);
                }
            }
        }
    }

    fn clear_active_if(&self, id: &str, generation: u64) {
        if let Ok(mut inner) = self.shared.inner.lock() {
            let should_remove = inner
                .active
                .get(id)
                .map(|active| active.generation == generation)
                .unwrap_or(false);
            if should_remove {
                inner.active.remove(id);
            }
        }
    }

    async fn execute_transfer(
        &self,
        id: String,
        generation: u64,
        mut cancel: watch::Receiver<bool>,
        action: Arc<Mutex<Option<String>>>,
    ) {
        let result = self.run_transfer(&id, &mut cancel, &action).await;
        if let Err(message) = result {
            let user_action = action.lock().ok().and_then(|mut guard| guard.take());
            let task = self.get_task(&id);
            if let Some(mut task) = task {
                let part_path = PathBuf::from(format!("{}.part", task.target_path));
                if user_action.as_deref() == Some("cancel") {
                    let _ = tokio::fs::remove_file(&part_path).await;
                    task.status = "cancelled".into();
                    task.downloaded_bytes = 0;
                    task.speed_bytes_per_sec = 0;
                    task.eta_seconds = None;
                    task.error = Some("Cancelled by user.".into());
                    let _ = self.commit_task(task).await;
                } else if user_action.as_deref() == Some("pause") || *cancel.borrow() {
                    let part_bytes = file_len(&part_path);
                    task.status = "paused".into();
                    task.downloaded_bytes = part_bytes;
                    task.speed_bytes_per_sec = 0;
                    task.eta_seconds = None;
                    task.error = None;
                    let _ = self.commit_task(task).await;
                } else {
                    let part_bytes = file_len(&part_path);
                    task.status = "failed".into();
                    task.downloaded_bytes = part_bytes;
                    task.speed_bytes_per_sec = 0;
                    task.eta_seconds = None;
                    task.error = Some(message);
                    let _ = self.commit_task(task).await;
                }
            }
        }
        self.clear_active_if(&id, generation);
    }

    async fn run_transfer(
        &self,
        id: &str,
        cancel: &mut watch::Receiver<bool>,
        action: &Arc<Mutex<Option<String>>>,
    ) -> Result<(), String> {
        let Some(mut current) = self.get_task(id) else {
            return Ok(());
        };
        let target = PathBuf::from(&current.target_path);
        let part_path = PathBuf::from(format!("{}.part", target.to_string_lossy()));
        if let Some(parent) = target.parent() {
            if !parent.as_os_str().is_empty() {
                tokio::fs::create_dir_all(parent)
                    .await
                    .map_err(|error| format!("Could not create download directory: {error}"))?;
            }
        }
        if *cancel.borrow() {
            return Err("aborted".into());
        }
        if let Ok(mut guard) = action.lock() {
            *guard = None;
        }
        let mut existing_bytes = file_len(&part_path);
        current.status = "downloading".into();
        current.downloaded_bytes = existing_bytes;
        current.error = None;
        current.speed_bytes_per_sec = 0;
        current.eta_seconds = None;
        self.commit_task(current.clone()).await?;

        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, HeaderValue::from_static(DOWNLOAD_USER_AGENT));
        headers.insert(ACCEPT, HeaderValue::from_static("application/octet-stream"));
        if existing_bytes > 0 {
            if let Ok(value) = HeaderValue::from_str(&format!("bytes={existing_bytes}-")) {
                headers.insert(RANGE, value);
            }
        }
        let auth = self.headers_for_task(&current);

        let response = fetch_with_safe_redirects(
            &self.shared.client,
            &current.url,
            &headers,
            auth.as_ref().map(|(name, value)| SafeFetchAuth {
                name: name.as_str(),
                value: value.as_str(),
            }),
            10,
            "Too many redirects while downloading model.",
        )
        .await?;
        let status = response.status();
        let status_code = status.as_u16();
        let already_complete =
            status_code == 416 && current.total_bytes > 0 && existing_bytes >= current.total_bytes;
        if !already_complete && !status.is_success() && status_code != 206 {
            return Err(format!(
                "HTTP {} {}",
                status_code,
                status.canonical_reason().unwrap_or("")
            ));
        }
        let is_partial = status_code == 206;
        if already_complete {
            // Nothing to stream; finalize from the existing .part file.
        } else {
            if !is_partial && existing_bytes > 0 {
                let _ = tokio::fs::remove_file(&part_path).await;
                existing_bytes = 0;
            }
            let content_length = header_u64(response.headers(), reqwest::header::CONTENT_LENGTH);
            let content_range = response
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|value| value.to_str().ok())
                .map(str::to_string);
            let declared_total = current.total_bytes;
            let mut resolved_total = declared_total;
            if let Some(total) = content_range.as_deref().and_then(parse_content_range_total) {
                resolved_total = total;
            } else if let Some(length) = content_length.filter(|length| *length > 0) {
                resolved_total = if is_partial {
                    existing_bytes + length
                } else {
                    length
                };
            }
            if declared_total > 0 && resolved_total > 0 && resolved_total != declared_total {
                return Err(format!(
                    "File-size verification failed. Expected {declared_total} bytes, source reports {resolved_total}."
                ));
            }
            current.total_bytes = resolved_total;
            current.downloaded_bytes = existing_bytes;
            current.speed_bytes_per_sec = 0;
            current.eta_seconds = None;
            self.commit_task(current.clone()).await?;

            let mut open_options = tokio::fs::OpenOptions::new();
            open_options.write(true).create(true);
            if is_partial && existing_bytes > 0 {
                open_options.append(true);
            } else {
                open_options.truncate(true);
            }
            let mut file = open_options
                .open(&part_path)
                .await
                .map_err(|error| format!("Could not open download file: {error}"))?;

            let mut stream = Box::pin(response.bytes_stream());
            let mut downloaded = existing_bytes;
            let mut window_bytes: u64 = 0;
            let mut window_start = Instant::now();
            let mut last_emit_at = Instant::now();
            let mut smoothed_speed: f64 = 0.0;
            loop {
                let chunk = match fetch_chunk_or_cancel(&mut stream, cancel).await {
                    Ok(Some(Ok(chunk))) => chunk,
                    Ok(Some(Err(error))) => {
                        // A cancelled request surfaces as an error; treat it as an abort.
                        if *cancel.borrow() {
                            return Err("aborted".into());
                        }
                        return Err(error.to_string());
                    }
                    Ok(None) => break,
                    Err(()) => return Err("aborted".into()),
                };
                file.write_all(&chunk)
                    .await
                    .map_err(|error| format!("Could not write download file: {error}"))?;
                let chunk_len = chunk.len() as u64;
                downloaded += chunk_len;
                window_bytes += chunk_len;
                let now = Instant::now();
                if now.duration_since(last_emit_at) >= Duration::from_millis(250) {
                    let elapsed_ms = now.duration_since(window_start).as_secs_f64() * 1000.0;
                    if elapsed_ms >= 200.0 {
                        let instant = (window_bytes as f64 * 1000.0) / elapsed_ms;
                        smoothed_speed = if smoothed_speed > 0.0 {
                            smoothed_speed * 0.65 + instant * 0.35
                        } else {
                            instant
                        };
                        window_bytes = 0;
                        window_start = now;
                    }
                    let remaining = current.total_bytes.saturating_sub(downloaded);
                    let eta = if smoothed_speed > 1024.0 && remaining > 0 {
                        Some((remaining as f64 / smoothed_speed).ceil() as u64)
                    } else {
                        None
                    };
                    current.downloaded_bytes = downloaded;
                    current.speed_bytes_per_sec = smoothed_speed.round() as u64;
                    current.eta_seconds = eta;
                    self.commit_task(current.clone()).await?;
                    last_emit_at = now;
                }
            }
            file.flush()
                .await
                .map_err(|error| format!("Could not flush download file: {error}"))?;
            drop(file);
            current.downloaded_bytes = downloaded;
        }

        let final_part_size = file_len(&part_path);
        current.downloaded_bytes = final_part_size;
        if current.total_bytes == 0 {
            current.total_bytes = final_part_size;
        }
        if final_part_size != current.total_bytes {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(format!(
                "File-size verification failed. Expected {} bytes, got {final_part_size}.",
                current.total_bytes
            ));
        }

        current.status = "verifying".into();
        current.speed_bytes_per_sec = 0;
        current.eta_seconds = None;
        self.commit_task(current.clone()).await?;

        let actual_sha256 = match sha256_file(&part_path, cancel).await? {
            Some(hash) => hash,
            None => return Err("aborted".into()),
        };
        current.actual_sha256 = Some(actual_sha256.clone());
        if let Some(expected) = current.expected_sha256.clone() {
            if !expected.is_empty() && actual_sha256 != expected {
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(format!(
                    "SHA-256 verification failed. Expected {}..., got {}...",
                    &expected[..expected.len().min(12)],
                    &actual_sha256[..actual_sha256.len().min(12)]
                ));
            }
        }

        if target.exists() {
            let _ = tokio::fs::remove_file(&target).await;
        }
        tokio::fs::rename(&part_path, &target)
            .await
            .map_err(|error| format!("Could not move downloaded file into place: {error}"))?;

        // Optional runtime archive extraction via the bundled 7za binary (no shell),
        // mirroring the Electron download manager's 15-minute execFile timeout.
        let extract_dir = self
            .shared
            .inner
            .lock()
            .ok()
            .and_then(|inner| inner.extract_targets.get(&current.id).cloned());
        if let Some(extract_dir) = extract_dir {
            current.status = "extracting".into();
            self.commit_task(current.clone()).await?;
            tokio::fs::create_dir_all(&extract_dir)
                .await
                .map_err(|error| format!("Could not create extraction directory: {error}"))?;
            let bin_7za = resolve_7za_path();
            let mut command = tokio::process::Command::new(&bin_7za);
            command
                .args([
                    "x".to_string(),
                    "-y".to_string(),
                    format!("-o{extract_dir}"),
                    target.to_string_lossy().into_owned(),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true);
            #[cfg(windows)]
            command.creation_flags(0x0800_0000);
            let mut child = command
                .spawn()
                .map_err(|error| format!("Could not run 7za for extraction: {error}"))?;
            let wait = tokio::time::timeout(Duration::from_secs(15 * 60), child.wait()).await;
            match wait {
                Err(_elapsed) => {
                    let _ = child.start_kill();
                    return Err(format!(
                        "Command failed: {bin_7za:?} 7za extraction of {} timed out after 15 minutes.",
                        current.title
                    ));
                }
                Ok(Err(error)) => {
                    return Err(format!("Could not run 7za for extraction: {error}"));
                }
                Ok(Ok(exit)) if !exit.success() => {
                    return Err(format!(
                        "Command failed: {bin_7za:?} exited with {}",
                        exit.code()
                            .map(|code| code.to_string())
                            .unwrap_or_else(|| "a signal".into())
                    ));
                }
                Ok(Ok(_)) => {}
            }
        }

        current.status = "completed".into();
        current.completed_at = Some(chrono_now());
        current.speed_bytes_per_sec = 0;
        current.eta_seconds = None;
        current.error = None;
        self.commit_task(current).await?;
        Ok(())
    }

    pub(crate) fn pause_download(&self, id: &str) -> Result<bool, String> {
        let task_status = self.get_task(id).map(|task| task.status);
        let Some(status) = task_status else {
            return Ok(false);
        };
        if !matches!(status.as_str(), "downloading" | "pending") {
            return Ok(false);
        }
        let signal = {
            let inner = self
                .shared
                .inner
                .lock()
                .map_err(|_| "Download manager lock was poisoned.".to_string())?;
            inner.active.get(id).map(|active| {
                if let Ok(mut guard) = active.action.lock() {
                    *guard = Some("pause".into());
                }
                active.cancel.clone()
            })
        };
        if let Some(cancel) = signal {
            let _ = cancel.send(true);
        }
        Ok(true)
    }

    pub(crate) async fn resume_download(&self, id: &str) -> Result<DownloadTask, String> {
        let Some(mut task) = self.get_task(id) else {
            return Err(format!("Unknown download id: {id}"));
        };
        if !matches!(task.status.as_str(), "paused" | "failed") {
            return Ok(task);
        }
        let part_path = PathBuf::from(format!("{}.part", task.target_path));
        let part_bytes = file_len(&part_path);
        if let Ok(inner) = self.shared.inner.lock() {
            if let Some(active) = inner.active.get(id) {
                if let Ok(mut guard) = active.action.lock() {
                    *guard = None;
                }
            }
        }
        task.status = "pending".into();
        task.error = None;
        task.downloaded_bytes = part_bytes;
        task.speed_bytes_per_sec = 0;
        task.eta_seconds = None;
        self.commit_task(task.clone()).await?;
        self.launch_transfer(id.to_string());
        Ok(task)
    }

    pub(crate) async fn cancel_download(&self, id: &str) -> Result<bool, String> {
        let Some(task) = self.get_task(id) else {
            return Ok(false);
        };
        let active_signal = {
            let inner = self
                .shared
                .inner
                .lock()
                .map_err(|_| "Download manager lock was poisoned.".to_string())?;
            inner.active.get(id).map(|active| {
                if let Ok(mut guard) = active.action.lock() {
                    *guard = Some("cancel".into());
                }
                active.cancel.clone()
            })
        };
        if matches!(
            task.status.as_str(),
            "downloading" | "pending" | "verifying" | "extracting"
        ) && active_signal.is_some()
        {
            if let Some(cancel) = active_signal {
                let _ = cancel.send(true);
            }
            return Ok(true);
        }
        let part_path = PathBuf::from(format!("{}.part", task.target_path));
        let _ = tokio::fs::remove_file(&part_path).await;
        let mut updated = task;
        updated.status = "cancelled".into();
        updated.downloaded_bytes = 0;
        updated.speed_bytes_per_sec = 0;
        updated.eta_seconds = None;
        updated.error = Some("Cancelled by user.".into());
        self.commit_task(updated).await?;
        Ok(true)
    }

    pub(crate) async fn clear_completed(&self) -> Result<u64, String> {
        let removed: Vec<String> = {
            let mut inner = self
                .shared
                .inner
                .lock()
                .map_err(|_| "Download manager lock was poisoned.".to_string())?;
            let ids: Vec<String> = inner
                .tasks
                .iter()
                .filter(|(_, task)| {
                    matches!(task.status.as_str(), "completed" | "failed" | "cancelled")
                })
                .map(|(id, _)| id.clone())
                .collect();
            for id in &ids {
                inner.tasks.remove(id);
            }
            ids
        };
        let count = removed.len() as u64;
        for id in &removed {
            delete_task_db(&self.shared.db_path, id)?;
        }
        if count > 0 {
            clear_completed_db(&self.shared.db_path)?;
        }
        Ok(count)
    }

    pub(crate) fn prepare_shutdown(&self) {
        if let Ok(inner) = self.shared.inner.lock() {
            for active in inner.active.values() {
                if let Ok(mut guard) = active.action.lock() {
                    if guard.is_none() {
                        *guard = Some("pause".into());
                    }
                }
                let _ = active.cancel.send(true);
            }
        }
    }
}

pub(crate) struct CuratedCatalogItem {
    pub id: &'static str,
    pub name: &'static str,
    pub file_name: &'static str,
    pub category: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
    pub source_name: &'static str,
    pub download_url: &'static str,
    pub license_name: &'static str,
    pub target_subdir: &'static str,
}

#[cfg(test)]
const MOSS_RESOLVE_BASE: &str = "https://huggingface.co/Comfy-Org/MOSS-Image/resolve/main";
const MOSS_SOURCE_NAME: &str = "Hugging Face (Comfy-Org/MOSS-Image)";

pub(crate) const CURATED_MODEL_CATALOG: &[CuratedCatalogItem] = &[
    CuratedCatalogItem {
        id: "sd-1-5-pruned-emaonly",
        name: "Stable Diffusion 1.5 (FP16 Pruned EMA)",
        file_name: "v1-5-pruned-emaonly-fp16.safetensors",
        category: "checkpoint",
        size_bytes: 2132625894,
        sha256: "b6af0efeb1756f54a3ab67a7e07e5b739c3c4f69a2c4a6b0d5b9a3d0f9f50c2b",
        source_name: "Hugging Face (Comfy-Org / RunwayML)",
        download_url: "https://huggingface.co/Comfy-Org/stable-diffusion-v1-5-archive/resolve/main/v1-5-pruned-emaonly-fp16.safetensors",
        license_name: "CreativeML Open RAIL-M",
        target_subdir: "checkpoints",
    },
    CuratedCatalogItem {
        id: "sdxl-vae-fp16-fix",
        name: "SDXL VAE FP16 Fix",
        file_name: "sdxl_vae_fp16fix.safetensors",
        category: "vae",
        size_bytes: 334641162,
        sha256: "",
        source_name: "Hugging Face (madebyollin/sdxl-vae-fp16-fix)",
        download_url: "https://huggingface.co/madebyollin/sdxl-vae-fp16-fix/resolve/main/sdxl.vae.safetensors",
        license_name: "MIT",
        target_subdir: "vae",
    },
    CuratedCatalogItem {
        id: "realesrgan-x4plus",
        name: "RealESRGAN x4plus Upscaler",
        file_name: "RealESRGAN_x4plus.pth",
        category: "upscale",
        size_bytes: 67040989,
        sha256: "",
        source_name: "GitHub Releases (xinntao/Real-ESRGAN)",
        download_url: "https://github.com/xinntao/Real-ESRGAN/releases/download/v0.1.0/RealESRGAN_x4plus.pth",
        license_name: "BSD-3-Clause",
        target_subdir: "upscale_models",
    },
    CuratedCatalogItem {
        id: "moss-sft-int8",
        name: "MOSS-Image SFT — INT8 ConvRot",
        file_name: "moss_image_sft_int8_convrot.safetensors",
        category: "diffusion_model",
        size_bytes: 5413698958,
        sha256: "b4d1475bc7eeffd7b809e82ea13a1fba1fb85c4e18365af3813722faa5c0fe4f",
        source_name: MOSS_SOURCE_NAME,
        download_url: "https://huggingface.co/Comfy-Org/MOSS-Image/resolve/main/diffusion_models/moss_image_sft_int8_convrot.safetensors",
        license_name: "Apache-2.0",
        target_subdir: "diffusion_models",
    },
    CuratedCatalogItem {
        id: "moss-sft-bf16",
        name: "MOSS-Image SFT — BF16",
        file_name: "moss_image_sft_bf16.safetensors",
        category: "diffusion_model",
        size_bytes: 10164655808,
        sha256: "f96738d8116d78b7316b57c663d8c98591ddafab7488f48e3099b7655e34ab6f",
        source_name: MOSS_SOURCE_NAME,
        download_url: "https://huggingface.co/Comfy-Org/MOSS-Image/resolve/main/diffusion_models/moss_image_sft_bf16.safetensors",
        license_name: "Apache-2.0",
        target_subdir: "diffusion_models",
    },
    CuratedCatalogItem {
        id: "moss-base-int8",
        name: "MOSS-Image Base — INT8 ConvRot",
        file_name: "moss_image_base_int8_convrot.safetensors",
        category: "diffusion_model",
        size_bytes: 5413698958,
        sha256: "f601c1e1161915fb3fea003da0c1782e374dd960fbb3978bc0e4e3fa1f2d8e6f",
        source_name: MOSS_SOURCE_NAME,
        download_url: "https://huggingface.co/Comfy-Org/MOSS-Image/resolve/main/diffusion_models/moss_image_base_int8_convrot.safetensors",
        license_name: "Apache-2.0",
        target_subdir: "diffusion_models",
    },
    CuratedCatalogItem {
        id: "moss-base-bf16",
        name: "MOSS-Image Base — BF16",
        file_name: "moss_image_base_bf16.safetensors",
        category: "diffusion_model",
        size_bytes: 10164655808,
        sha256: "cacd158728a1fb9e57c408a922b54752ec71fceb566b3821269927964e62b41f",
        source_name: MOSS_SOURCE_NAME,
        download_url: "https://huggingface.co/Comfy-Org/MOSS-Image/resolve/main/diffusion_models/moss_image_base_bf16.safetensors",
        license_name: "Apache-2.0",
        target_subdir: "diffusion_models",
    },
    CuratedCatalogItem {
        id: "moss-encoder-w4a8",
        name: "Qwen3.5-9B Text Encoder — W4A8 GPTQ",
        file_name: "qwen3.5_9b_w4a8_gptq.safetensors",
        category: "text_encoder",
        size_bytes: 7343591088,
        sha256: "4cc6a1543ad2061806da46f35f90cadb4801dcba246c44782cf42ec0feb6407c",
        source_name: MOSS_SOURCE_NAME,
        download_url: "https://huggingface.co/Comfy-Org/MOSS-Image/resolve/main/text_encoders/qwen3.5_9b_w4a8_gptq.safetensors",
        license_name: "Apache-2.0",
        target_subdir: "text_encoders",
    },
    CuratedCatalogItem {
        id: "moss-encoder-int8",
        name: "Qwen3.5-9B Text Encoder — INT8 ConvRot",
        file_name: "qwen3.5_9b_int8_convrot.safetensors",
        category: "text_encoder",
        size_bytes: 9748121532,
        sha256: "32e3787472f708fa5f83624acbf5ef23f7fc89c439e05065ea57cfe5a97f025a",
        source_name: MOSS_SOURCE_NAME,
        download_url: "https://huggingface.co/Comfy-Org/MOSS-Image/resolve/main/text_encoders/qwen3.5_9b_int8_convrot.safetensors",
        license_name: "Apache-2.0",
        target_subdir: "text_encoders",
    },
    CuratedCatalogItem {
        id: "moss-encoder-bf16",
        name: "Qwen3.5-9B Text Encoder — BF16",
        file_name: "qwen3.5_9b_bf16.safetensors",
        category: "text_encoder",
        size_bytes: 19306312328,
        sha256: "7e6e9f08d598f829cb940e60ac0c698e1f1c27a47daffd7e598cd78c78b4cc53",
        source_name: MOSS_SOURCE_NAME,
        download_url: "https://huggingface.co/Comfy-Org/MOSS-Image/resolve/main/text_encoders/qwen3.5_9b_bf16.safetensors",
        license_name: "Apache-2.0",
        target_subdir: "text_encoders",
    },
    CuratedCatalogItem {
        id: "moss-vae-small",
        name: "FLUX.2 Small VAE",
        file_name: "flux2-vae_small.safetensors",
        category: "vae",
        size_bytes: 249521340,
        sha256: "d8d52ba036475f5fb07c8b435e176d3d97ebfa82f0d1a1c317f9cc1e25bd013b",
        source_name: MOSS_SOURCE_NAME,
        download_url: "https://huggingface.co/Comfy-Org/MOSS-Image/resolve/main/vae/flux2-vae_small.safetensors",
        license_name: "Apache-2.0",
        target_subdir: "vae",
    },
    CuratedCatalogItem {
        id: "moss-edit-lora",
        name: "MOSS-Image Edit LoRA (Rank 64)",
        file_name: "moss_image_edit_lora_rank_64_bf16.safetensors",
        category: "lora",
        size_bytes: 297382216,
        sha256: "17a48b8c605dcffdedb92a2b887d18cf316505be90802717669fb6556098dcdf",
        source_name: MOSS_SOURCE_NAME,
        download_url: "https://huggingface.co/Comfy-Org/MOSS-Image/resolve/main/loras/moss_image_edit_lora_rank_64_bf16.safetensors",
        license_name: "Apache-2.0",
        target_subdir: "loras",
    },
    CuratedCatalogItem {
        id: "moss-color-depth-lora",
        name: "MOSS-Image Color/Depth Control LoRA",
        file_name: "moss_image_color_depth_control.safetensors",
        category: "lora",
        size_bytes: 313063368,
        sha256: "e5c0c3efd05e4269207a39de6005798f14c90c6687c89c54eaffe4b76c43a763",
        source_name: MOSS_SOURCE_NAME,
        download_url: "https://huggingface.co/Comfy-Org/MOSS-Image/resolve/main/loras/moss_image_color_depth_control.safetensors",
        license_name: "Apache-2.0",
        target_subdir: "loras",
    },
];

pub(crate) fn legacy_downloads_db_path() -> Result<PathBuf, String> {
    let profile = crate::resolve_legacy_user_data_dir()?;
    let parent = profile
        .parent()
        .ok_or_else(|| "The Kirea profile has no parent directory.".to_string())?;
    Ok(crate::settings_store::SettingsStore::legacy_database_path(
        parent,
    ))
}

#[tauri::command]
pub(crate) fn list_downloads(manager: tauri::State<'_, DownloadManager>) -> Vec<DownloadTask> {
    manager.list_downloads()
}

#[tauri::command]
pub(crate) async fn start_model_download(
    app: tauri::AppHandle,
    manager: tauri::State<'_, DownloadManager>,
    catalog_item_id: String,
) -> Result<DownloadTask, String> {
    if catalog_item_id.is_empty() || catalog_item_id.encode_utf16().count() > 100 {
        return Err("Catalog item ID must be 1 to 100 characters.".into());
    }
    let item = CURATED_MODEL_CATALOG
        .iter()
        .find(|item| item.id == catalog_item_id)
        .ok_or_else(|| format!("Unknown catalog item '{catalog_item_id}'."))?;
    let (store, defaults, _) = crate::settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let user_data_dir = crate::resolve_legacy_user_data_dir()?;
    let managed_models_dir = user_data_dir.join("models");
    let models_root = resolve_civitai_models_root(&settings, &managed_models_dir);
    let target_path = models_root.join(item.target_subdir).join(item.file_name);
    manager
        .start_download(StartDownloadInput {
            id: Some(format!("model_{}", item.id)),
            kind: "model".into(),
            title: item.name.into(),
            url: item.download_url.into(),
            target_path: target_path.to_string_lossy().into_owned(),
            category: Some(item.category.into()),
            source_name: Some(item.source_name.into()),
            license_name: Some(item.license_name.into()),
            expected_sha256: if item.sha256.is_empty() {
                None
            } else {
                Some(item.sha256.into())
            },
            expected_bytes: Some(item.size_bytes),
            extract_to_dir: None,
        })
        .await
}

#[tauri::command]
pub(crate) fn pause_download(
    manager: tauri::State<'_, DownloadManager>,
    id: String,
) -> Result<bool, String> {
    manager.pause_download(&id)
}

#[tauri::command]
pub(crate) async fn resume_download(
    manager: tauri::State<'_, DownloadManager>,
    id: String,
) -> Result<DownloadTask, String> {
    manager.resume_download(&id).await
}

#[tauri::command]
pub(crate) async fn cancel_download(
    manager: tauri::State<'_, DownloadManager>,
    id: String,
) -> Result<bool, String> {
    manager.cancel_download(&id).await
}

#[tauri::command]
pub(crate) async fn clear_completed_downloads(
    manager: tauri::State<'_, DownloadManager>,
) -> Result<u64, String> {
    manager.clear_completed().await
}

pub(crate) fn prepare_downloads_context(app: &tauri::AppHandle) -> Result<DownloadManager, String> {
    let user_data_dir = crate::resolve_legacy_user_data_dir()?;
    let db_path = legacy_downloads_db_path()?;
    DownloadManager::new(db_path, Some(app.clone()), Some(user_data_dir), None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tokio::net::TcpListener;

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kirea-dl-{label}-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn sanitizes_model_file_names_and_sidecar_paths() {
        assert_eq!(
            sanitize_model_file_name(Some(" ..\\bad:name?.safetensors "), "fallback"),
            "bad_name_.safetensors"
        );
        assert_eq!(
            sanitize_model_file_name(Some("model"), "fallback"),
            "model.safetensors"
        );
        assert_eq!(
            sanitize_model_file_name(Some("...."), "Demo-1.0"),
            "Demo-1.safetensors"
        );
        assert_eq!(
            sidecar_path(Path::new("C:\\models\\foo.safetensors")),
            PathBuf::from("C:\\models\\foo.civitai.info")
        );
    }

    #[test]
    fn parses_content_range_totals() {
        assert_eq!(parse_content_range_total("bytes 0-99/1000"), Some(1000));
        assert_eq!(parse_content_range_total("bytes 0-99/*"), None);
        assert_eq!(parse_content_range_total("bytes 0-99/ 250 "), Some(250));
    }

    #[test]
    fn resolves_civitai_models_root_for_runtime_modes() {
        let dir = temp_dir("models-root");
        let external = dir.join("external");
        std::fs::create_dir_all(external.join("ComfyUI").join("models")).unwrap();
        let mut settings = crate::settings_store::default_settings(&dir, &dir);
        settings.runtime_mode = "external".into();
        settings.external_comfy_path = external.to_string_lossy().into_owned();
        let managed = dir.join("managed-models");
        assert_eq!(
            resolve_civitai_models_root(&settings, &managed),
            external.join("ComfyUI").join("models")
        );
        std::fs::create_dir_all(external.join("models")).unwrap();
        std::fs::remove_dir_all(external.join("ComfyUI")).unwrap();
        assert_eq!(
            resolve_civitai_models_root(&settings, &managed),
            external.join("models")
        );
        settings.external_comfy_path = dir.join("missing").to_string_lossy().into_owned();
        assert_eq!(resolve_civitai_models_root(&settings, &managed), managed);
        let _ = std::fs::remove_dir_all(&dir);
    }

    async fn spawn_file_server(
        body: Vec<u8>,
        support_range: bool,
        chunk_size: usize,
        chunk_delay: Duration,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let body = body.clone();
                tokio::spawn(async move {
                    let mut request = vec![0_u8; 4096];
                    let read = socket.read(&mut request).await.unwrap_or(0);
                    let text = String::from_utf8_lossy(&request[..read]);
                    let mut range_start = 0usize;
                    let mut partial = false;
                    for line in text.lines() {
                        if let Some(value) = line.strip_prefix("range: bytes=") {
                            if let Some(start) = value.split('-').next() {
                                if let Ok(parsed) = start.trim().parse::<usize>() {
                                    if support_range && parsed < body.len() {
                                        range_start = parsed;
                                        partial = true;
                                    }
                                }
                            }
                        }
                    }
                    let slice = &body[range_start..];
                    let status = if partial {
                        "206 Partial Content"
                    } else {
                        "200 OK"
                    };
                    let header = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        slice.len()
                    );
                    let _ = socket.write_all(header.as_bytes()).await;
                    for chunk in slice.chunks(chunk_size.max(1)) {
                        if socket.write_all(chunk).await.is_err() {
                            break;
                        }
                        let _ = socket.flush().await;
                        if !chunk_delay.is_zero() {
                            tokio::time::sleep(chunk_delay).await;
                        }
                    }
                });
            }
        });
        (format!("http://{addr}/file.bin"), handle)
    }

    async fn wait_terminal(manager: &DownloadManager, id: &str) -> DownloadTask {
        for _ in 0..500 {
            let task = manager.get_task(id).expect("task exists");
            if matches!(
                task.status.as_str(),
                "completed" | "failed" | "cancelled" | "paused"
            ) {
                return task;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("task did not reach terminal state");
    }

    #[tokio::test]
    async fn downloads_verifies_resumes_and_persists_tasks() {
        let dir = temp_dir("download");
        let db = dir.join("kirea.db");
        let body: Vec<u8> = (0..4096).map(|i| (i % 251) as u8).collect();
        let expected_hash = hex_string(&Sha256::digest(&body));
        let (url, server) = spawn_file_server(body.clone(), true, 1024, Duration::ZERO).await;

        let manager = DownloadManager::new(db.clone(), None, None, None).expect("manager");
        let target = dir.join("models").join("sample.safetensors");
        let task = manager
            .start_download(StartDownloadInput {
                id: Some("model_test".into()),
                kind: "model".into(),
                title: "Sample".into(),
                url: url.clone(),
                target_path: target.to_string_lossy().into_owned(),
                category: Some("checkpoint".into()),
                source_name: None,
                license_name: None,
                expected_sha256: Some(expected_hash.clone()),
                expected_bytes: Some(body.len() as u64),
                extract_to_dir: None,
            })
            .await
            .expect("start");
        assert_eq!(task.id, "model_test");
        let completed = wait_terminal(&manager, "model_test").await;
        assert_eq!(
            completed.status, "completed",
            "error: {:?}",
            completed.error
        );
        assert_eq!(completed.downloaded_bytes, body.len() as u64);
        assert_eq!(completed.total_bytes, body.len() as u64);
        assert_eq!(
            completed.actual_sha256.as_deref(),
            Some(expected_hash.as_str())
        );
        assert_eq!(std::fs::read(&target).expect("downloaded file"), body);

        // New manager recovers persisted completed task and can clear it.
        let restarted = DownloadManager::new(db.clone(), None, None, None).expect("manager reopen");
        assert_eq!(restarted.list_downloads().len(), 1);
        assert_eq!(restarted.clear_completed().await.expect("clear"), 1);
        assert!(restarted.list_downloads().is_empty());
        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn pipelined_sha_mismatch_fails_and_removes_partial() {
        let dir = temp_dir("sha");
        let db = dir.join("kirea.db");
        let body = b"not-the-expected-content".to_vec();
        let (url, server) = spawn_file_server(body, false, 4096, Duration::ZERO).await;
        let manager = DownloadManager::new(db, None, None, None).expect("manager");
        let target = dir.join("bad.safetensors");
        manager
            .start_download(StartDownloadInput {
                id: Some("bad".into()),
                kind: "model".into(),
                title: "Bad".into(),
                url,
                target_path: target.to_string_lossy().into_owned(),
                category: None,
                source_name: None,
                license_name: None,
                expected_sha256: Some("0".repeat(64)),
                expected_bytes: None,
                extract_to_dir: None,
            })
            .await
            .expect("start");
        let failed = wait_terminal(&manager, "bad").await;
        assert_eq!(failed.status, "failed");
        assert!(failed
            .error
            .as_deref()
            .unwrap_or_default()
            .starts_with("SHA-256 verification failed."));
        assert!(!target.exists());
        assert!(!PathBuf::from(format!("{}.part", target.to_string_lossy())).exists());
        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn pause_and_resume_use_range_requests_and_recovery_marks_paused() {
        let dir = temp_dir("pause");
        let db = dir.join("kirea.db");
        let body: Vec<u8> = (0..64 * 1024).map(|i| (i % 251) as u8).collect();
        let (url, server) =
            spawn_file_server(body.clone(), true, 512, Duration::from_millis(15)).await;
        let manager = DownloadManager::new(db.clone(), None, None, None).expect("manager");
        let target = dir.join("slow.safetensors");
        manager
            .start_download(StartDownloadInput {
                id: Some("slow".into()),
                kind: "model".into(),
                title: "Slow".into(),
                url,
                target_path: target.to_string_lossy().into_owned(),
                category: None,
                source_name: None,
                license_name: None,
                expected_sha256: Some(hex_string(&Sha256::digest(&body))),
                expected_bytes: Some(body.len() as u64),
                extract_to_dir: None,
            })
            .await
            .expect("start");
        // Wait until some bytes are persisted, then pause.
        let mut paused_sent = false;
        for _ in 0..100 {
            let task = manager.get_task("slow").expect("task");
            if task.downloaded_bytes >= 1024 {
                assert!(manager.pause_download("slow").expect("pause"));
                paused_sent = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(paused_sent, "never saw progress before pause");
        let paused = wait_terminal(&manager, "slow").await;
        assert_eq!(paused.status, "paused");
        let part = PathBuf::from(format!("{}.part", target.to_string_lossy()));
        assert!(file_len(&part) > 0);
        let resumed = manager.resume_download("slow").await.expect("resume");
        assert_eq!(resumed.status, "pending");
        let completed = wait_terminal(&manager, "slow").await;
        assert_eq!(
            completed.status, "completed",
            "error: {:?}",
            completed.error
        );
        assert_eq!(std::fs::read(&target).expect("file"), body);
        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn recovery_reports_interrupted_downloads() {
        let dir = temp_dir("recover");
        let db = dir.join("kirea.db");
        let target = dir.join("interrupted.safetensors");
        let part = PathBuf::from(format!("{}.part", target.to_string_lossy()));
        std::fs::write(&part, b"partial").unwrap();
        let connection = open_downloads_db(&db).unwrap();
        connection
            .execute(
                "INSERT INTO downloads (id, kind, title, url, target_path, total_bytes, downloaded_bytes, status, created_at) VALUES ('r1','model','T','http://x',?1,100,0,'downloading','2026-01-01T00:00:00Z')",
                params![target.to_string_lossy().into_owned()],
            )
            .unwrap();
        drop(connection);
        let manager = DownloadManager::new(db, None, None, None).expect("manager");
        let task = manager.get_task("r1").expect("recovered task");
        assert_eq!(task.status, "paused");
        assert_eq!(task.downloaded_bytes, 7);
        assert_eq!(
            task.error.as_deref(),
            Some("Interrupted by application exit — ready to resume.")
        );
        let persisted = list_tasks_db(&manager.shared.db_path, 10).unwrap();
        assert_eq!(persisted[0].status, "paused");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn catalog_contains_all_curated_and_moss_entries() {
        assert_eq!(CURATED_MODEL_CATALOG.len(), 13);
        let moss_edit = CURATED_MODEL_CATALOG
            .iter()
            .find(|item| item.id == "moss-edit-lora")
            .expect("moss edit lora");
        assert_eq!(
            moss_edit.download_url,
            format!("{MOSS_RESOLVE_BASE}/loras/moss_image_edit_lora_rank_64_bf16.safetensors")
        );
        assert!(json!(moss_edit.size_bytes).is_number());
    }
}
