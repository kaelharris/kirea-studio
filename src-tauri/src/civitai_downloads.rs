use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use reqwest::header::{
    HeaderMap, HeaderValue, ACCEPT, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE, USER_AGENT,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::Emitter;
use tokio::io::AsyncWriteExt;
use tokio::sync::watch;

use crate::civitai::{
    build_http_client, get_model_details, transform_civitai_image_url, CivitaiModelSummary,
    CivitaiSearchQuery, CivitaiSearchResult, CivitaiVersion,
};
use crate::credential_store::{CredentialKind, CredentialStore};
use crate::download_manager::{
    build_download_client, chrono_now, fetch_with_safe_redirects, header_u64,
    parse_content_range_total, read_response_error_detail, resolve_civitai_models_root,
    sanitize_model_file_name, sha256_file, validate_download_url, write_file_atomic, SafeFetchAuth,
    DOWNLOAD_USER_AGENT,
};
use crate::model_vault;

pub(crate) const CIVITAI_TYPE_FOLDERS: &[(&str, &str)] = &[
    ("Checkpoint", "checkpoints"),
    ("LORA", "loras"),
    ("TextualInversion", "embeddings"),
    ("VAE", "vae"),
    ("Controlnet", "controlnet"),
    ("Upscaler", "upscale_models"),
    ("MotionModel", "diffusion_models"),
    ("Other", "checkpoints"),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CivitaiDownloadTask {
    pub id: String,
    pub model_id: i64,
    pub version_id: i64,
    pub model_name: String,
    pub version_name: String,
    pub architecture: String,
    pub file_name: String,
    pub target_path: String,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub speed_bytes_per_sec: u64,
    pub eta_seconds: Option<u64>,
    pub status: String,
    pub error: Option<String>,
    pub created_at: String,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedRequest {
    model: CivitaiModelSummary,
    version: CivitaiVersion,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedEntry {
    task: CivitaiDownloadTask,
    request: PersistedRequest,
}

#[derive(Debug, Clone)]
pub(crate) struct CivitaiStartDownloadInput {
    pub model: CivitaiModelSummary,
    pub version: CivitaiVersion,
    pub target_path: String,
    pub api_key: Option<String>,
}

struct ActiveCivitai {
    generation: u64,
    cancel: watch::Sender<bool>,
    action: Arc<Mutex<Option<String>>>,
    cancel_requested: Arc<AtomicBool>,
}

struct CivitaiEntry {
    task: CivitaiDownloadTask,
    request: CivitaiStartDownloadInput,
    active: Option<ActiveCivitai>,
}

struct CivitaiInner {
    entries: HashMap<String, CivitaiEntry>,
    next_generation: u64,
}

struct CivitaiShared {
    inner: Mutex<CivitaiInner>,
    app: Option<tauri::AppHandle>,
    client: reqwest::Client,
    persist_path: Option<PathBuf>,
    preview_cache_dir: Option<PathBuf>,
    user_data_dir: Option<PathBuf>,
}

#[derive(Clone)]
pub(crate) struct CivitaiDownloadManager {
    shared: Arc<CivitaiShared>,
}

fn file_len_for_path(path: &Path) -> u64 {
    std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

fn write_file_atomic_sync(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create directory: {error}"))?;
    }
    let tmp = PathBuf::from(format!("{}.tmp", path.to_string_lossy()));
    std::fs::write(&tmp, bytes).map_err(|error| error.to_string())?;
    // Rename replaces the target in place (MoveFileEx REPLACE_EXISTING); a
    // delete-then-rename leaves readers a window where the file is missing.
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(_) => {
            let _ = std::fs::remove_file(path);
            std::fs::rename(&tmp, path).map_err(|error| error.to_string())
        }
    }
}

fn preview_extension(content_type: &str) -> &'static str {
    let lower = content_type.to_ascii_lowercase();
    if lower.contains("webp") {
        ".webp"
    } else if lower.contains("jpeg") || lower.contains("jpg") {
        ".jpg"
    } else {
        ".png"
    }
}

fn strip_extension_path(path: &Path) -> PathBuf {
    let parent = path.parent();
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
        .to_string();
    match parent {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(stem),
        _ => PathBuf::from(stem),
    }
}

pub(crate) fn resolve_civitai_target_path(
    models_root: &Path,
    model_type: &str,
    architecture: &str,
    file_name: &str,
) -> PathBuf {
    let mut folder = CIVITAI_TYPE_FOLDERS
        .iter()
        .find(|(kind, _)| *kind == model_type)
        .map(|(_, folder)| *folder)
        .unwrap_or("checkpoints");
    if model_type == "Checkpoint" && matches!(architecture, "moss_image" | "anima" | "z_image") {
        folder = "diffusion_models";
    }
    let use_architecture_folder = matches!(model_type, "Checkpoint" | "LORA" | "TextualInversion")
        && architecture != "unknown";
    let mut target = models_root.join(folder);
    if use_architecture_folder {
        target = target.join(architecture);
    }
    target.join(file_name)
}

pub(crate) fn build_civitai_sidecar(
    model_id: i64,
    version_id: i64,
    model_name: &str,
    version: &CivitaiVersion,
    description: Option<&str>,
    downloaded_at: &str,
) -> Value {
    json!({
        "source": "civitai",
        "modelId": model_id,
        "modelVersionId": version_id,
        "modelName": model_name,
        "name": version.name,
        "baseModel": version.base_model,
        "trainedWords": version.trained_words,
        "description": description.unwrap_or(""),
        "sha256": version.sha256,
        "modelUrl": format!("https://civitai.com/models/{model_id}?modelVersionId={version_id}"),
        "downloadedAt": downloaded_at,
    })
}

pub(crate) fn architecture_label(architecture: &str) -> &'static str {
    match architecture {
        "sd15" => "SD 1.5",
        "sdxl" => "SDXL",
        "illustrious" => "Illustrious",
        "pony" => "Pony",
        "flux" => "Flux",
        "z_image" => "Z-Image Turbo",
        "anima" => "Anima",
        "moss_image" => "MOSS-Image",
        "krea2" => "Krea 2",
        "ltx_video" => "LTX Video",
        "wan_video" => "Wan Video",
        _ => "Unknown",
    }
}

pub(crate) fn evaluate_lora_compatibility(lora_arch: &str, base_arch: &str) -> (bool, String) {
    if lora_arch == "unknown" || base_arch == "unknown" {
        return (
            false,
            "Architecture unknown; missing metadata to verify LoRA compatibility.".into(),
        );
    }
    if lora_arch == base_arch {
        return (true, "Exact architecture match.".into());
    }
    if (lora_arch == "sdxl" && base_arch == "illustrious")
        || (lora_arch == "illustrious" && base_arch == "sdxl")
    {
        return (
            true,
            "SDXL-family cross-pair; usually applies cleanly.".into(),
        );
    }
    (
        false,
        format!(
            "{} LoRAs cannot be applied to {}.",
            architecture_label(lora_arch),
            architecture_label(base_arch)
        ),
    )
}

pub(crate) fn evaluate_embedding_compatibility(
    embedding_arch: &str,
    base_arch: &str,
) -> (bool, String) {
    if embedding_arch == "unknown" || base_arch == "unknown" {
        return (
            false,
            "Architecture unknown; missing metadata to verify Embedding compatibility.".into(),
        );
    }
    if embedding_arch == base_arch {
        return (true, "Exact architecture match.".into());
    }
    if (embedding_arch == "sdxl" && base_arch == "illustrious")
        || (embedding_arch == "illustrious" && base_arch == "sdxl")
    {
        return (
            true,
            "SDXL-family compatible embedding; vectors align with SDXL text encoders.".into(),
        );
    }
    (
        false,
        format!(
            "{} embeddings cannot be used with {} models.",
            architecture_label(embedding_arch),
            architecture_label(base_arch)
        ),
    )
}

fn is_active_status(status: &str) -> bool {
    matches!(
        status,
        "queued" | "downloading" | "verifying" | "finalizing"
    )
}

impl CivitaiDownloadManager {
    pub(crate) fn new(
        persist_path: Option<PathBuf>,
        preview_cache_dir: Option<PathBuf>,
        app: Option<tauri::AppHandle>,
        user_data_dir: Option<PathBuf>,
    ) -> Result<Self, String> {
        let client = build_download_client(None)?;
        let manager = Self {
            shared: Arc::new(CivitaiShared {
                inner: Mutex::new(CivitaiInner {
                    entries: HashMap::new(),
                    next_generation: 1,
                }),
                app,
                client,
                persist_path,
                preview_cache_dir,
                user_data_dir,
            }),
        };
        manager.load_persisted();
        Ok(manager)
    }

    fn load_persisted(&self) {
        let Some(path) = &self.shared.persist_path else {
            return;
        };
        let Ok(raw) = std::fs::read_to_string(path) else {
            return;
        };
        let Ok(data) = serde_json::from_str::<Vec<PersistedEntry>>(&raw) else {
            return;
        };
        let mut inner = match self.shared.inner.lock() {
            Ok(inner) => inner,
            Err(_) => return,
        };
        for item in data {
            let PersistedEntry { task, request } = item;
            if task.id.is_empty() {
                continue;
            }
            let mut task = task;
            let part_path = PathBuf::from(format!("{}.part", task.target_path));
            let part_bytes = file_len_for_path(&part_path);
            let target_bytes = file_len_for_path(Path::new(&task.target_path));
            if target_bytes > 0
                && (task.total_bytes == 0 || target_bytes >= task.total_bytes.saturating_sub(4096))
            {
                task.status = "completed".into();
                task.downloaded_bytes = target_bytes;
                task.total_bytes = target_bytes;
                task.speed_bytes_per_sec = 0;
                task.eta_seconds = None;
            } else if is_active_status(&task.status) {
                task.downloaded_bytes = part_bytes;
                task.speed_bytes_per_sec = 0;
                task.eta_seconds = None;
                task.status = if part_bytes > 0 { "paused" } else { "failed" }.into();
                task.error = Some(
                    if part_bytes > 0 {
                        "Interrupted by application exit — ready to resume."
                    } else {
                        "Interrupted before data was saved."
                    }
                    .into(),
                );
            }
            let task_id = task.id.clone();
            let target_path = task.target_path.clone();
            inner.entries.insert(
                task_id,
                CivitaiEntry {
                    task,
                    request: CivitaiStartDownloadInput {
                        model: request.model,
                        version: request.version,
                        target_path,
                        api_key: None,
                    },
                    active: None,
                },
            );
        }
    }

    fn save_persisted(&self) {
        let Some(path) = &self.shared.persist_path else {
            return;
        };
        let data: Vec<PersistedEntry> = {
            let Ok(inner) = self.shared.inner.lock() else {
                return;
            };
            inner
                .entries
                .values()
                .map(|entry| PersistedEntry {
                    task: entry.task.clone(),
                    request: PersistedRequest {
                        model: entry.request.model.clone(),
                        version: entry.request.version.clone(),
                    },
                })
                .collect()
        };
        if let Ok(json) = serde_json::to_string_pretty(&data) {
            let _ = write_file_atomic_sync(path, json.as_bytes());
        }
    }

    fn emit_task(&self, task: &CivitaiDownloadTask) {
        if let Some(app) = &self.shared.app {
            let _ = app.emit("civitai-download-progress", task);
        }
    }

    pub(crate) fn list_downloads(&self) -> Vec<CivitaiDownloadTask> {
        let mut tasks: Vec<CivitaiDownloadTask> = self
            .shared
            .inner
            .lock()
            .map(|inner| {
                inner
                    .entries
                    .values()
                    .map(|entry| entry.task.clone())
                    .collect()
            })
            .unwrap_or_default();
        tasks.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        tasks
    }

    pub(crate) fn get_task(&self, id: &str) -> Option<CivitaiDownloadTask> {
        self.shared
            .inner
            .lock()
            .ok()
            .and_then(|inner| inner.entries.get(id).map(|entry| entry.task.clone()))
    }

    pub(crate) fn clear_completed(&self) -> u64 {
        let mut inner = match self.shared.inner.lock() {
            Ok(inner) => inner,
            Err(_) => return 0,
        };
        let remove_ids: Vec<String> = inner
            .entries
            .iter()
            .filter(|(_, entry)| {
                matches!(
                    entry.task.status.as_str(),
                    "completed" | "failed" | "cancelled"
                )
            })
            .map(|(id, _)| id.clone())
            .collect();
        let count = remove_ids.len() as u64;
        for id in remove_ids {
            inner.entries.remove(&id);
        }
        drop(inner);
        if count > 0 {
            self.save_persisted();
        }
        count
    }

    pub(crate) fn prepare_shutdown(&self) {
        let mut tasks_to_emit: Vec<CivitaiDownloadTask> = Vec::new();
        {
            let Ok(mut inner) = self.shared.inner.lock() else {
                return;
            };
            for entry in inner.entries.values_mut() {
                if !is_active_status(&entry.task.status) {
                    continue;
                }
                if let Some(active) = &entry.active {
                    if let Ok(mut guard) = active.action.lock() {
                        *guard = Some("shutdown".into());
                    }
                    let _ = active.cancel.send(true);
                }
                let part_path = PathBuf::from(format!("{}.part", entry.task.target_path));
                let part_bytes = file_len_for_path(&part_path);
                entry.task.status = if part_bytes > 0 { "paused" } else { "failed" }.into();
                entry.task.downloaded_bytes = part_bytes;
                entry.task.speed_bytes_per_sec = 0;
                entry.task.eta_seconds = None;
                entry.task.error = Some(
                    if part_bytes > 0 {
                        "Interrupted by application exit — ready to resume."
                    } else {
                        "Interrupted before data was saved."
                    }
                    .into(),
                );
                tasks_to_emit.push(entry.task.clone());
            }
        }
        let _ = tasks_to_emit;
        self.save_persisted();
    }

    fn resolve_api_key(&self, input_key: Option<&str>) -> Option<String> {
        if let Some(dir) = &self.shared.user_data_dir {
            return CredentialStore::new(dir.clone())
                .get(CredentialKind::Civitai)
                .ok()
                .flatten()
                .map(|secret| secret.expose_secret().to_string());
        }
        input_key.filter(|key| !key.is_empty()).map(str::to_string)
    }

    pub(crate) fn start(
        &self,
        input: CivitaiStartDownloadInput,
    ) -> Result<CivitaiDownloadTask, String> {
        validate_download_url(&input.version.download_url)?;
        let id = format!("civitai_{}", input.version.id);
        let mut inner = self
            .shared
            .inner
            .lock()
            .map_err(|_| "Civitai download manager lock was poisoned.".to_string())?;
        if let Some(existing) = inner.entries.get(&id) {
            if is_active_status(&existing.task.status) {
                return Ok(existing.task.clone());
            }
        }
        let existing_created_at = inner
            .entries
            .get(&id)
            .map(|entry| entry.task.created_at.clone());
        let file_name = sanitize_model_file_name(
            Some(&input.version.file_name),
            &format!("{}-v{}", input.model.name, input.version.id),
        );
        let target_path = input.target_path.clone();

        if Path::new(&target_path).exists() {
            let existing_bytes = file_len_for_path(Path::new(&target_path));
            if existing_bytes == 0 {
                let _ = std::fs::remove_file(&target_path);
            } else if input.version.size_bytes == 0
                || (existing_bytes as i64 - input.version.size_bytes as i64).abs() <= 4096
            {
                let completed_at = chrono_now();
                let task = CivitaiDownloadTask {
                    id: id.clone(),
                    model_id: input.model.id,
                    version_id: input.version.id,
                    model_name: input.model.name.clone(),
                    version_name: input.version.name.clone(),
                    architecture: input.version.architecture.clone(),
                    file_name,
                    target_path,
                    total_bytes: existing_bytes,
                    downloaded_bytes: existing_bytes,
                    speed_bytes_per_sec: 0,
                    eta_seconds: None,
                    status: "completed".into(),
                    error: None,
                    created_at: existing_created_at.unwrap_or_else(|| completed_at.clone()),
                    completed_at: Some(completed_at),
                };
                inner.entries.insert(
                    id,
                    CivitaiEntry {
                        task: task.clone(),
                        request: CivitaiStartDownloadInput {
                            target_path: task.target_path.clone(),
                            ..input
                        },
                        active: None,
                    },
                );
                drop(inner);
                self.emit_task(&task);
                return Ok(task);
            } else {
                return Err(format!(
                    "A different file already exists at '{target_path}'. Remove or rename it before downloading this version."
                ));
            }
        }

        let now = chrono_now();
        let task = CivitaiDownloadTask {
            id: id.clone(),
            model_id: input.model.id,
            version_id: input.version.id,
            model_name: input.model.name.clone(),
            version_name: input.version.name.clone(),
            architecture: input.version.architecture.clone(),
            file_name,
            target_path,
            total_bytes: input.version.size_bytes,
            downloaded_bytes: 0,
            speed_bytes_per_sec: 0,
            eta_seconds: None,
            status: "queued".into(),
            error: None,
            created_at: existing_created_at.unwrap_or(now),
            completed_at: None,
        };
        inner.entries.insert(
            id.clone(),
            CivitaiEntry {
                task: task.clone(),
                request: input,
                active: None,
            },
        );
        drop(inner);
        self.emit_task(&task);
        self.save_persisted();
        self.launch(id);
        Ok(task)
    }

    pub(crate) fn pause_download(&self, id: &str) -> bool {
        let mut inner = match self.shared.inner.lock() {
            Ok(inner) => inner,
            Err(_) => return false,
        };
        let Some(entry) = inner.entries.get_mut(id) else {
            return false;
        };
        if entry.task.status != "queued" && entry.task.status != "downloading" {
            return false;
        }
        let part_path = PathBuf::from(format!("{}.part", entry.task.target_path));
        let part_bytes = file_len_for_path(&part_path);
        let signal = entry.active.as_ref().map(|active| {
            if let Ok(mut guard) = active.action.lock() {
                *guard = Some("pause".into());
            }
            active.cancel.clone()
        });
        entry.task.status = "paused".into();
        entry.task.downloaded_bytes = part_bytes;
        entry.task.speed_bytes_per_sec = 0;
        entry.task.eta_seconds = None;
        entry.task.error = Some("Paused by user.".into());
        let task = entry.task.clone();
        drop(inner);
        if let Some(cancel) = signal {
            let _ = cancel.send(true);
        }
        self.emit_task(&task);
        self.save_persisted();
        true
    }

    pub(crate) fn cancel_download(&self, id: &str) -> bool {
        let signal = {
            let mut inner = match self.shared.inner.lock() {
                Ok(inner) => inner,
                Err(_) => return false,
            };
            let Some(entry) = inner.entries.get_mut(id) else {
                return false;
            };
            if !is_active_status(&entry.task.status) {
                return false;
            }
            if let Some(active) = &entry.active {
                active.cancel_requested.store(true, Ordering::SeqCst);
                if let Ok(mut guard) = active.action.lock() {
                    *guard = Some("cancel".into());
                }
                Some(active.cancel.clone())
            } else {
                let part_path = PathBuf::from(format!("{}.part", entry.task.target_path));
                let _ = std::fs::remove_file(&part_path);
                entry.task.status = "cancelled".into();
                entry.task.downloaded_bytes = 0;
                entry.task.speed_bytes_per_sec = 0;
                entry.task.eta_seconds = None;
                entry.task.error = Some("Cancelled by user.".into());
                None
            }
        };
        if let Some(cancel) = signal {
            let _ = cancel.send(true);
        }
        if let Some(task) = self.get_task(id) {
            if task.status == "cancelled" {
                self.emit_task(&task);
            }
        }
        self.save_persisted();
        true
    }

    pub(crate) fn retry_download(&self, id: &str) -> Option<CivitaiDownloadTask> {
        let mut inner = match self.shared.inner.lock() {
            Ok(inner) => inner,
            Err(_) => return None,
        };
        let entry = inner.entries.get_mut(id)?;
        if is_active_status(&entry.task.status) {
            return Some(entry.task.clone());
        }
        let part_path = PathBuf::from(format!("{}.part", entry.task.target_path));
        let part_bytes = file_len_for_path(&part_path);
        entry.task.status = "queued".into();
        entry.task.downloaded_bytes = part_bytes;
        entry.task.speed_bytes_per_sec = 0;
        entry.task.eta_seconds = None;
        entry.task.error = None;
        entry.task.completed_at = None;
        let task = entry.task.clone();
        drop(inner);
        self.emit_task(&task);
        self.save_persisted();
        self.launch(id.to_string());
        Some(task)
    }

    fn launch(&self, id: String) {
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let action = Arc::new(Mutex::new(None::<String>));
        let cancel_requested = Arc::new(AtomicBool::new(false));
        let generation = {
            let Ok(mut inner) = self.shared.inner.lock() else {
                return;
            };
            let generation = inner.next_generation;
            inner.next_generation += 1;
            let Some(entry) = inner.entries.get_mut(&id) else {
                return;
            };
            entry.active = Some(ActiveCivitai {
                generation,
                cancel: cancel_tx,
                action: action.clone(),
                cancel_requested: cancel_requested.clone(),
            });
            generation
        };
        let manager = self.clone();
        let task_id = id.clone();
        tauri::async_runtime::spawn(async move {
            manager
                .execute_transfer(task_id, generation, cancel_rx, action, cancel_requested)
                .await;
        });
    }

    fn clear_active_if(&self, id: &str, generation: u64) {
        if let Ok(mut inner) = self.shared.inner.lock() {
            if let Some(entry) = inner.entries.get_mut(id) {
                let matches = entry
                    .active
                    .as_ref()
                    .map(|active| active.generation == generation)
                    .unwrap_or(false);
                if matches {
                    entry.active = None;
                }
            }
        }
    }

    fn update_task<F>(&self, id: &str, save: bool, mutate: F) -> Option<CivitaiDownloadTask>
    where
        F: FnOnce(&mut CivitaiDownloadTask),
    {
        let task = {
            let mut inner = self.shared.inner.lock().ok()?;
            let entry = inner.entries.get_mut(id)?;
            mutate(&mut entry.task);
            entry.task.clone()
        };
        self.emit_task(&task);
        if save {
            self.save_persisted();
        }
        Some(task)
    }

    fn finalize_cancelled(&self, id: &str) {
        let part_path = self
            .get_task(id)
            .map(|task| PathBuf::from(format!("{}.part", task.target_path)));
        if let Some(path) = part_path {
            let _ = std::fs::remove_file(path);
        }
        self.update_task(id, true, |task| {
            task.status = "cancelled".into();
            task.downloaded_bytes = 0;
            task.speed_bytes_per_sec = 0;
            task.eta_seconds = None;
            task.error = Some("Cancelled by user.".into());
        });
        self.save_persisted();
    }

    async fn execute_transfer(
        &self,
        id: String,
        generation: u64,
        mut cancel: watch::Receiver<bool>,
        action: Arc<Mutex<Option<String>>>,
        cancel_requested: Arc<AtomicBool>,
    ) {
        let result = self.run_transfer(&id, &mut cancel, &cancel_requested).await;
        if let Err(message) = result {
            let action_value = action.lock().ok().and_then(|mut guard| guard.take());
            if action_value.as_deref() != Some("shutdown") {
                let current = self.get_task(&id);
                if let Some(task) = current {
                    let part_path = PathBuf::from(format!("{}.part", task.target_path));
                    if task.status == "paused" || action_value.as_deref() == Some("pause") {
                        let part_bytes = if part_path.exists() {
                            file_len_for_path(&part_path)
                        } else {
                            task.downloaded_bytes
                        };
                        self.update_task(&id, true, |task| {
                            task.status = "paused".into();
                            task.downloaded_bytes = part_bytes;
                            task.speed_bytes_per_sec = 0;
                            task.eta_seconds = None;
                            task.error = Some("Paused by user.".into());
                        });
                    } else if cancel_requested.load(Ordering::SeqCst)
                        || *cancel.borrow()
                        || action_value.as_deref() == Some("cancel")
                    {
                        self.finalize_cancelled(&id);
                    } else {
                        let part_bytes = file_len_for_path(&part_path);
                        self.update_task(&id, true, |task| {
                            task.status = "failed".into();
                            task.downloaded_bytes = part_bytes;
                            task.speed_bytes_per_sec = 0;
                            task.eta_seconds = None;
                            task.error = Some(message);
                        });
                    }
                }
            }
        }
        self.clear_active_if(&id, generation);
        self.save_persisted();
    }

    async fn run_transfer(
        &self,
        id: &str,
        cancel: &mut watch::Receiver<bool>,
        cancel_requested: &Arc<AtomicBool>,
    ) -> Result<(), String> {
        let (initial_task, request) = {
            let Ok(inner) = self.shared.inner.lock() else {
                return Ok(());
            };
            let Some(entry) = inner.entries.get(id) else {
                return Ok(());
            };
            (entry.task.clone(), entry.request.clone())
        };
        let target = PathBuf::from(&initial_task.target_path);
        let part_path = PathBuf::from(format!("{}.part", initial_task.target_path));
        if cancel_requested.load(Ordering::SeqCst) {
            return Err("aborted".into());
        }
        if let Some(parent) = target.parent() {
            if !parent.as_os_str().is_empty() {
                tokio::fs::create_dir_all(parent)
                    .await
                    .map_err(|error| format!("Could not create download directory: {error}"))?;
            }
        }
        if cancel_requested.load(Ordering::SeqCst) {
            return Err("aborted".into());
        }
        let mut existing_bytes = file_len_for_path(&part_path);
        self.update_task(id, false, |task| {
            task.status = "downloading".into();
            task.downloaded_bytes = existing_bytes;
            task.speed_bytes_per_sec = 0;
            task.eta_seconds = None;
            task.error = None;
        });

        let api_key = self.resolve_api_key(request.api_key.as_deref());
        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, HeaderValue::from_static(DOWNLOAD_USER_AGENT));
        headers.insert(ACCEPT, HeaderValue::from_static("application/octet-stream"));
        if existing_bytes > 0 {
            if let Ok(value) = HeaderValue::from_str(&format!("bytes={existing_bytes}-")) {
                headers.insert(RANGE, value);
            }
        }
        let auth_value = api_key
            .as_ref()
            .filter(|key| !key.is_empty())
            .map(|key| format!("Bearer {key}"));
        let response = fetch_with_safe_redirects(
            &self.shared.client,
            &request.version.download_url,
            &headers,
            auth_value.as_deref().map(|value| SafeFetchAuth {
                name: "authorization",
                value,
            }),
            6,
            "Too many redirects while fetching Civitai resource.",
        )
        .await?;
        let status = response.status();
        let code = status.as_u16();
        if code == 401 {
            let detail = read_response_error_detail(response).await;
            return Err(format!(
                "Civitai requires authentication for this download (HTTP 401){} Add or update the API key in Settings → Civitai Hub.",
                detail
                    .map(|value| format!(": {value}"))
                    .unwrap_or_else(|| ".".into())
            ));
        }
        if code == 403 {
            let detail = read_response_error_detail(response).await;
            return Err(format!(
                "Civitai refused this download (HTTP 403){} The model may be gated, in early access, or restricted; accept its terms on Civitai and verify your API key has access.",
                detail
                    .map(|value| format!(": {value}"))
                    .unwrap_or_else(|| ".".into())
            ));
        }
        if code == 404 || code == 410 || code == 451 {
            let detail = read_response_error_detail(response).await;
            return Err(format!(
                "Civitai reports this file as unavailable (HTTP {code}){}",
                detail
                    .map(|value| format!(": {value}"))
                    .unwrap_or_else(|| ".".into())
            ));
        }
        if code == 429 {
            return Err(
                "Civitai rate limit reached while downloading. Wait a moment and retry.".into(),
            );
        }
        let already_complete = code == 416
            && initial_task.total_bytes > 0
            && existing_bytes >= initial_task.total_bytes;
        let mut total_bytes = initial_task.total_bytes;
        if !already_complete {
            if !status.is_success() && code != 206 {
                return Err(format!(
                    "HTTP {code} {}",
                    status.canonical_reason().unwrap_or("")
                ));
            }
            let is_partial = code == 206;
            if !is_partial && existing_bytes > 0 {
                let _ = tokio::fs::remove_file(&part_path).await;
                existing_bytes = 0;
            }
            let content_length = header_u64(response.headers(), CONTENT_LENGTH).unwrap_or(0);
            let content_range = response
                .headers()
                .get(CONTENT_RANGE)
                .and_then(|value| value.to_str().ok())
                .map(str::to_string);
            let mut resolved_total = total_bytes;
            if content_range.is_some() {
                if let Some(total) = content_range.as_deref().and_then(parse_content_range_total) {
                    resolved_total = total;
                }
            } else if content_length > 0 {
                resolved_total = if is_partial {
                    existing_bytes + content_length
                } else {
                    content_length
                };
            }
            total_bytes = resolved_total;
            self.update_task(id, false, |task| {
                task.total_bytes = resolved_total;
            });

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
                let chunk = match next_chunk_or_cancel(&mut stream, cancel).await {
                    Ok(Some(Ok(chunk))) => chunk,
                    Ok(Some(Err(error))) => {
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
                if now.duration_since(last_emit_at) >= Duration::from_millis(250)
                    || downloaded == chunk_len
                {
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
                    let remaining = total_bytes.saturating_sub(downloaded);
                    let eta = if smoothed_speed > 1024.0 && remaining > 0 {
                        Some((remaining as f64 / smoothed_speed).ceil() as u64)
                    } else {
                        None
                    };
                    self.update_task(id, false, |task| {
                        task.downloaded_bytes = downloaded;
                        task.speed_bytes_per_sec = smoothed_speed.round() as u64;
                        task.eta_seconds = eta;
                    });
                    last_emit_at = now;
                }
            }
            file.flush()
                .await
                .map_err(|error| format!("Could not flush download file: {error}"))?;
            drop(file);
        }

        let final_part_size = file_len_for_path(&part_path);
        if total_bytes > 0
            && final_part_size != total_bytes
            && (total_bytes as i64 - final_part_size as i64).abs() > 4096
        {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(format!(
                "Incomplete download: received {final_part_size} of {total_bytes} bytes."
            ));
        }

        self.update_task(id, true, |task| {
            task.status = "verifying".into();
            task.downloaded_bytes = final_part_size;
            task.speed_bytes_per_sec = 0;
            task.eta_seconds = None;
        });

        if let Some(expected) = request
            .version
            .sha256
            .as_ref()
            .filter(|hash| !hash.is_empty())
        {
            let actual = match sha256_file(&part_path, cancel).await? {
                Some(hash) => hash,
                None => return Err("aborted".into()),
            };
            if actual != expected.to_ascii_lowercase() {
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(format!(
                    "SHA-256 verification failed. Expected {}…, got {}….",
                    &expected[..expected.len().min(12)],
                    &actual[..actual.len().min(12)]
                ));
            }
        }

        self.update_task(id, true, |task| {
            task.status = "finalizing".into();
        });

        let sidecar = build_civitai_sidecar(
            request.model.id,
            request.version.id,
            &request.model.name,
            &request.version,
            request.model.description.as_deref(),
            &chrono_now(),
        );
        let sidecar_pretty = serde_json::to_string_pretty(&sidecar)
            .map_err(|error| format!("Could not encode Civitai sidecar: {error}"))?;
        let sidecar_path = strip_extension_path(&target).with_extension("civitai.info");
        write_file_atomic(&sidecar_path, sidecar_pretty.as_bytes()).await?;

        self.cache_preview(&request.version, &target).await;

        if target.exists() {
            let _ = tokio::fs::remove_file(&target).await;
        }
        tokio::fs::rename(&part_path, &target)
            .await
            .map_err(|error| format!("Could not move downloaded file into place: {error}"))?;

        if let Some(app) = &self.shared.app {
            let _ = model_vault::scan_models_for_app(app).await;
        }

        let completed_at = chrono_now();
        let completed_task = self.update_task(id, true, |task| {
            task.status = "completed".into();
            task.downloaded_bytes = final_part_size;
            task.total_bytes = final_part_size;
            task.speed_bytes_per_sec = 0;
            task.eta_seconds = None;
            task.completed_at = Some(completed_at);
            task.error = None;
        });
        if let Some(task) = completed_task {
            if let Some(app) = &self.shared.app {
                let _ = app.emit("civitai-download-completed", &task);
            }
        }
        Ok(())
    }

    async fn cache_preview(&self, version: &CivitaiVersion, target_path: &Path) {
        let Some(primary) = version.primary_preview_url.as_deref() else {
            return;
        };
        let preview_url = transform_civitai_image_url(primary, 768, 85);
        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, HeaderValue::from_static(DOWNLOAD_USER_AGENT));
        let Ok(response) = fetch_with_safe_redirects(
            &self.shared.client,
            &preview_url,
            &headers,
            None,
            6,
            "Too many redirects while fetching Civitai resource.",
        )
        .await
        else {
            return;
        };
        if !response.status().is_success() {
            return;
        }
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_string();
        let Ok(bytes) = response.bytes().await else {
            return;
        };
        if bytes.is_empty() {
            return;
        }
        let ext = preview_extension(&content_type);
        let base = strip_extension_path(target_path);
        let local_preview = PathBuf::from(format!("{}.preview{ext}", base.to_string_lossy()));
        let _ = tokio::fs::write(&local_preview, &bytes).await;
        if let Some(dir) = &self.shared.preview_cache_dir {
            let _ = tokio::fs::create_dir_all(dir).await;
            let _ =
                tokio::fs::write(dir.join(format!("civitai-{}{ext}", version.id)), &bytes).await;
        }
    }
}

async fn next_chunk_or_cancel<S, T>(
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

pub(crate) fn legacy_civitai_persist_path(user_data_dir: &Path) -> PathBuf {
    user_data_dir.join("cache").join("civitai-downloads.json")
}

pub(crate) fn legacy_civitai_preview_dir(user_data_dir: &Path) -> PathBuf {
    user_data_dir.join("cache").join("civitai-previews")
}

pub(crate) fn prepare_civitai_context(
    app: &tauri::AppHandle,
) -> Result<CivitaiDownloadManager, String> {
    let user_data_dir = crate::resolve_legacy_user_data_dir()?;
    CivitaiDownloadManager::new(
        Some(legacy_civitai_persist_path(&user_data_dir)),
        Some(legacy_civitai_preview_dir(&user_data_dir)),
        Some(app.clone()),
        Some(user_data_dir),
    )
}

fn resolve_civitai_api_key_for_command() -> Option<String> {
    let dir = crate::resolve_legacy_user_data_dir().ok()?;
    CredentialStore::new(dir)
        .get(CredentialKind::Civitai)
        .ok()
        .flatten()
        .map(|secret| secret.expose_secret().to_string())
}

fn load_models_for_civitai() -> Result<Vec<model_vault::ModelRecord>, String> {
    let connection = model_vault::open_vault_db()?;
    model_vault::list_models_from_db(&connection, None)
}

#[tauri::command]
pub(crate) async fn search_civitai_models(
    app: tauri::AppHandle,
    query: Value,
) -> Result<CivitaiSearchResult, String> {
    let parsed: CivitaiSearchQuery = if query.is_null() {
        CivitaiSearchQuery::default()
    } else {
        serde_json::from_value(query)
            .map_err(|error| format!("Invalid Civitai search query: {error}"))?
    };
    parsed.validate()?;
    let (store, defaults, _) = crate::settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let mut effective = parsed;
    effective.nsfw = Some(if settings.nsfw_filter {
        false
    } else {
        effective.nsfw == Some(true)
    });
    let local_models = load_models_for_civitai()?;
    let client = build_http_client(Some(Duration::from_secs(30)))?;
    let api_key = resolve_civitai_api_key_for_command();
    crate::civitai::search_models(&client, &effective, &local_models, api_key.as_deref()).await
}

#[tauri::command]
pub(crate) async fn get_civitai_model_details(
    app: tauri::AppHandle,
    model_id: i64,
) -> Result<CivitaiModelSummary, String> {
    let _ = app;
    if model_id <= 0 {
        return Err("Model ID must be a positive integer.".into());
    }
    let local_models = load_models_for_civitai()?;
    let client = build_http_client(Some(Duration::from_secs(30)))?;
    let api_key = resolve_civitai_api_key_for_command();
    get_model_details(&client, model_id, &local_models, api_key.as_deref()).await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct CivitaiStartDownloadRequest {
    model_id: i64,
    version_id: i64,
    #[serde(default)]
    target_architecture: Option<String>,
}

#[tauri::command]
pub(crate) async fn start_civitai_download(
    app: tauri::AppHandle,
    manager: tauri::State<'_, CivitaiDownloadManager>,
    request: Value,
) -> Result<CivitaiDownloadTask, String> {
    let parsed: CivitaiStartDownloadRequest = serde_json::from_value(request)
        .map_err(|error| format!("Invalid Civitai download request: {error}"))?;
    if parsed.model_id <= 0 || parsed.version_id <= 0 {
        return Err("Model and version IDs must be positive integers.".into());
    }
    let local_models = load_models_for_civitai()?;
    let client = build_http_client(Some(Duration::from_secs(30)))?;
    let api_key = resolve_civitai_api_key_for_command();
    let model =
        get_model_details(&client, parsed.model_id, &local_models, api_key.as_deref()).await?;
    let version = model
        .versions
        .iter()
        .find(|candidate| candidate.id == parsed.version_id)
        .cloned()
        .ok_or_else(|| {
            format!(
                "Civitai version {} is not available for model {}.",
                parsed.version_id, parsed.model_id
            )
        })?;
    if !version.downloadable {
        return Err(format!(
            "Civitai version {} has no downloadable file; it may be unavailable or restricted.",
            parsed.version_id
        ));
    }
    if let Some(target) = parsed
        .target_architecture
        .as_deref()
        .filter(|value| !value.is_empty() && *value != "unknown")
    {
        if model.model_type == "LORA" {
            let (compatible, message) = evaluate_lora_compatibility(&version.architecture, target);
            if !compatible {
                return Err(format!("Incompatible LoRA: {message}"));
            }
        } else if model.model_type == "TextualInversion" {
            let (compatible, message) =
                evaluate_embedding_compatibility(&version.architecture, target);
            if !compatible {
                return Err(format!("Incompatible Embedding: {message}"));
            }
        }
    }

    let (store, defaults, _) = crate::settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let user_data_dir = crate::resolve_legacy_user_data_dir()?;
    let managed_models_dir = user_data_dir.join("models");
    let models_root = resolve_civitai_models_root(&settings, &managed_models_dir);
    let file_name = sanitize_model_file_name(
        Some(&version.file_name),
        &format!("{}-v{}", model.name, version.id),
    );
    let target_path = resolve_civitai_target_path(
        &models_root,
        &model.model_type,
        &version.architecture,
        &file_name,
    );
    manager.start(CivitaiStartDownloadInput {
        model,
        version,
        target_path: target_path.to_string_lossy().into_owned(),
        api_key: None,
    })
}

#[tauri::command]
pub(crate) fn list_civitai_downloads(
    manager: tauri::State<'_, CivitaiDownloadManager>,
) -> Vec<CivitaiDownloadTask> {
    manager.list_downloads()
}

#[tauri::command]
pub(crate) fn pause_civitai_download(
    manager: tauri::State<'_, CivitaiDownloadManager>,
    id: String,
) -> bool {
    manager.pause_download(&id)
}

#[tauri::command]
pub(crate) fn resume_civitai_download(
    manager: tauri::State<'_, CivitaiDownloadManager>,
    id: String,
) -> Option<CivitaiDownloadTask> {
    manager.retry_download(&id)
}

#[tauri::command]
pub(crate) fn retry_civitai_download(
    manager: tauri::State<'_, CivitaiDownloadManager>,
    id: String,
) -> Option<CivitaiDownloadTask> {
    manager.retry_download(&id)
}

#[tauri::command]
pub(crate) fn cancel_civitai_download(
    manager: tauri::State<'_, CivitaiDownloadManager>,
    id: String,
) -> bool {
    manager.cancel_download(&id)
}

#[tauri::command]
pub(crate) fn clear_completed_civitai_downloads(
    manager: tauri::State<'_, CivitaiDownloadManager>,
) -> u64 {
    manager.clear_completed()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::Digest;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn sample_model() -> CivitaiModelSummary {
        CivitaiModelSummary {
            id: 123,
            name: "Demo Model".into(),
            creator: Some("artist".into()),
            model_type: "Checkpoint".into(),
            nsfw: false,
            description: Some("Demo description".into()),
            tags: vec![],
            stats: crate::civitai::CivitaiStats {
                downloads: 0.0,
                thumbs_up: 0.0,
                rating: 0.0,
            },
            versions: vec![],
            primary_preview_url: None,
            installed: false,
        }
    }

    fn sample_version(id: i64, url: String, sha256: Option<String>, size: u64) -> CivitaiVersion {
        CivitaiVersion {
            id,
            name: "v1".into(),
            base_model: "Illustrious".into(),
            architecture: "illustrious".into(),
            availability: Some("Public".into()),
            file_name: "demo.safetensors".into(),
            download_url: url,
            downloadable: true,
            size_bytes: size,
            sha256,
            trained_words: vec!["trigger".into()],
            release_notes: None,
            primary_preview_url: None,
            sample_image_urls: vec![],
            published_at: None,
            installed: false,
        }
    }

    #[test]
    fn resolves_target_folders_and_architectures() {
        let root = Path::new("C:\\models");
        assert_eq!(
            resolve_civitai_target_path(root, "Checkpoint", "illustrious", "a.safetensors"),
            PathBuf::from("C:\\models\\checkpoints\\illustrious\\a.safetensors")
        );
        assert_eq!(
            resolve_civitai_target_path(root, "Checkpoint", "moss_image", "a.safetensors"),
            PathBuf::from("C:\\models\\diffusion_models\\moss_image\\a.safetensors")
        );
        assert_eq!(
            resolve_civitai_target_path(root, "LORA", "unknown", "a.safetensors"),
            PathBuf::from("C:\\models\\loras\\a.safetensors")
        );
        assert_eq!(
            resolve_civitai_target_path(root, "TextualInversion", "sdxl", "a.pt"),
            PathBuf::from("C:\\models\\embeddings\\sdxl\\a.pt")
        );
        assert_eq!(
            resolve_civitai_target_path(root, "VAE", "sdxl", "a.safetensors"),
            PathBuf::from("C:\\models\\vae\\a.safetensors")
        );
    }

    #[test]
    fn builds_sidecar_and_evaluates_compatibility() {
        let version = sample_version(5, "https://example.com/a".into(), None, 10);
        let sidecar = build_civitai_sidecar(1, 5, "Model", &version, None, "2026-01-01T00:00:00Z");
        assert_eq!(sidecar["source"], "civitai");
        assert_eq!(
            sidecar["modelUrl"],
            "https://civitai.com/models/1?modelVersionId=5"
        );
        assert_eq!(sidecar["description"], "");
        assert_eq!(sidecar["trainedWords"], json!(["trigger"]));
        assert!(evaluate_lora_compatibility("sdxl", "illustrious").0);
        assert!(!evaluate_lora_compatibility("pony", "illustrious").0);
        assert_eq!(
            evaluate_lora_compatibility("pony", "illustrious").1,
            "Pony LoRAs cannot be applied to Illustrious."
        );
        assert!(!evaluate_embedding_compatibility("sd15", "sdxl").0);
        assert_eq!(
            evaluate_embedding_compatibility("sd15", "sdxl").1,
            "SD 1.5 embeddings cannot be used with SDXL models."
        );
    }

    async fn spawn_server(
        body: Vec<u8>,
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
                                    if parsed < body.len() {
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
                    for chunk in slice.chunks(1024) {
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

    async fn wait_civitai_terminal(
        manager: &CivitaiDownloadManager,
        id: &str,
    ) -> CivitaiDownloadTask {
        for _ in 0..500 {
            let task = manager.get_task(id).expect("task");
            if matches!(
                task.status.as_str(),
                "completed" | "failed" | "cancelled" | "paused"
            ) {
                return task;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("task did not finish");
    }

    #[tokio::test]
    async fn downloads_writes_sidecar_and_persists_without_api_key() {
        let dir = std::env::temp_dir().join(format!(
            "kirea-civitai-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let body: Vec<u8> = (0..4096).map(|i| (i % 251) as u8).collect();
        let hash = crate::download_manager::hex_string(&sha2::Sha256::digest(&body));
        let (url, server) = spawn_server(body.clone(), Duration::ZERO).await;
        let persist = dir.join("cache").join("civitai-downloads.json");
        let manager = CivitaiDownloadManager::new(
            Some(persist.clone()),
            Some(dir.join("previews")),
            None,
            None,
        )
        .expect("manager");
        let version = sample_version(456, url, Some(hash.clone()), body.len() as u64);
        let target = dir.join("models").join("demo.safetensors");
        let task = manager
            .start(CivitaiStartDownloadInput {
                model: sample_model(),
                version,
                target_path: target.to_string_lossy().into_owned(),
                api_key: Some("secret-test-key".into()),
            })
            .expect("start");
        assert_eq!(task.id, "civitai_456");
        let done = wait_civitai_terminal(&manager, "civitai_456").await;
        assert_eq!(done.status, "completed", "error: {:?}", done.error);
        assert_eq!(done.downloaded_bytes, body.len() as u64);
        assert_eq!(std::fs::read(&target).unwrap(), body);
        let sidecar = dir.join("models").join("demo.civitai.info");
        let parsed: Value =
            serde_json::from_str(&std::fs::read_to_string(&sidecar).unwrap()).unwrap();
        assert_eq!(parsed["modelVersionId"], 456);
        assert_eq!(parsed["trainedWords"], json!(["trigger"]));
        let persisted = std::fs::read_to_string(&persist).unwrap();
        assert!(!persisted.contains("secret-test-key"));
        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retries_paused_task_from_sync_command_context() {
        let dir = std::env::temp_dir().join(format!(
            "kirea-civitai-retry-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("paused.safetensors");
        let persist = dir.join("civitai-downloads.json");
        let persisted = vec![PersistedEntry {
            task: CivitaiDownloadTask {
                id: "civitai_9".into(),
                model_id: 9,
                version_id: 9,
                model_name: "M".into(),
                version_name: "V".into(),
                architecture: "sdxl".into(),
                file_name: "paused.safetensors".into(),
                target_path: target.to_string_lossy().into_owned(),
                total_bytes: 100,
                downloaded_bytes: 0,
                speed_bytes_per_sec: 0,
                eta_seconds: None,
                status: "paused".into(),
                error: Some("Paused by user.".into()),
                created_at: "2026-01-01T00:00:00Z".into(),
                completed_at: None,
            },
            request: PersistedRequest {
                model: sample_model(),
                version: sample_version(9, "http://127.0.0.1:1/file".into(), None, 100),
            },
        }];
        std::fs::write(&persist, serde_json::to_string_pretty(&persisted).unwrap()).unwrap();
        let manager =
            CivitaiDownloadManager::new(Some(persist), None, None, None).expect("manager");
        let retried = manager.retry_download("civitai_9").expect("retried task");
        assert_eq!(retried.status, "queued");
        let _ = manager.cancel_download("civitai_9");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn recovers_interrupted_and_cancels_downloads() {
        let dir = std::env::temp_dir().join(format!(
            "kirea-civitai-recover-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("interrupted.safetensors");
        let part = PathBuf::from(format!("{}.part", target.to_string_lossy()));
        std::fs::write(&part, b"partial").unwrap();
        let persist = dir.join("civitai-downloads.json");
        let task = CivitaiDownloadTask {
            id: "civitai_1".into(),
            model_id: 1,
            version_id: 1,
            model_name: "M".into(),
            version_name: "V".into(),
            architecture: "sdxl".into(),
            file_name: "interrupted.safetensors".into(),
            target_path: target.to_string_lossy().into_owned(),
            total_bytes: 100,
            downloaded_bytes: 0,
            speed_bytes_per_sec: 0,
            eta_seconds: None,
            status: "downloading".into(),
            error: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            completed_at: None,
        };
        let persisted = vec![PersistedEntry {
            task,
            request: PersistedRequest {
                model: sample_model(),
                version: sample_version(1, "https://example.com/file".into(), None, 100),
            },
        }];
        std::fs::write(&persist, serde_json::to_string_pretty(&persisted).unwrap()).unwrap();
        let manager =
            CivitaiDownloadManager::new(Some(persist), None, None, None).expect("manager");
        let recovered = manager.get_task("civitai_1").expect("recovered");
        assert_eq!(recovered.status, "paused");
        assert_eq!(recovered.downloaded_bytes, 7);
        assert_eq!(
            recovered.error.as_deref(),
            Some("Interrupted by application exit — ready to resume.")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
