use comfy_client::{ComfyApiClient, ComfySystemStats};
use reqwest::{redirect::Policy, Client};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::Manager;
use tauri_plugin_opener::OpenerExt;
use url::Url;

mod anima_lora_remap;
mod canvas_export;
mod canvas_studio;
mod civitai;
mod civitai_downloads;
mod comfy_client;
pub mod credential_store;
mod download_manager;
mod hardware_stats;
mod huggingface;
mod image_export;
mod library_store;
mod model_vault;
mod native_generation;
mod native_runtime;
mod ordered_map;
mod path_safety;
mod resource_engine;
mod runtime_lifecycle;
pub mod settings_store;
mod story_planner;
mod story_store;
mod tag_intelligence;
mod time_util;
mod training_manager;
mod training_store;
mod update_service;
mod video_store;
mod workflow_archive;
mod workflow_civitai;
mod workflow_graph;
mod workflow_import;
mod workflow_ledger;

use credential_store::{CredentialKind, CredentialStatus, CredentialStore};
use path_safety::{
    canonicalize_approved_path, canonicalize_existing_path, is_reparse_point, PathSafetyError,
};
use settings_store::{default_settings, AppSettings, SettingsPatch, SettingsStore};

const MAX_APPROVED_INPUT_FILES: usize = 4096;
const MAX_IMAGE_DATA_URL_BYTES: u64 = 64 * 1024 * 1024;
const MAX_MEDIA_RANGE_CHUNK_BYTES: u64 = 4 * 1024 * 1024;
const MEDIA_ROOTS_CACHE_TTL: Duration = Duration::from_secs(10);

#[derive(Default)]
struct ApprovedInputFiles(Mutex<HashSet<PathBuf>>);

pub(crate) fn approve_input_file(app: &tauri::AppHandle, path: &Path) {
    if let Some(approved) = app.try_state::<ApprovedInputFiles>() {
        if let Ok(mut paths) = approved.0.lock() {
            if paths.len() >= MAX_APPROVED_INPUT_FILES {
                paths.clear();
            }
            paths.insert(path.to_path_buf());
        }
    }
}

#[derive(Default)]
struct MediaCacheState {
    roots: Vec<PathBuf>,
    loaded_at: Option<Instant>,
    ro_db: Option<rusqlite::Connection>,
}

#[derive(Default)]
struct MediaAccessCache(Mutex<MediaCacheState>);

impl MediaAccessCache {
    fn invalidate(&self) {
        if let Ok(mut guard) = self.0.lock() {
            guard.loaded_at = None;
            guard.roots.clear();
        }
    }

    fn media_roots(&self, app: &tauri::AppHandle) -> Result<Vec<PathBuf>, String> {
        {
            let guard = self
                .0
                .lock()
                .map_err(|_| "Media cache unavailable.".to_string())?;
            if let Some(loaded_at) = guard.loaded_at {
                if loaded_at.elapsed() < MEDIA_ROOTS_CACHE_TTL && !guard.roots.is_empty() {
                    return Ok(guard.roots.clone());
                }
            }
        }
        let (store, defaults, _) = settings_context(app)?;
        let settings = store.load(&defaults).map_err(|error| error.to_string())?;
        let user_data_dir = resolve_legacy_user_data_dir()?;
        let pictures_dir = app
            .path()
            .picture_dir()
            .map_err(|error| format!("Could not resolve the Pictures directory: {error}"))?;
        let roots = vec![
            PathBuf::from(&settings.output_directory),
            pictures_dir.join("Kirea Studio"),
            user_data_dir.join("cache").join("inputs"),
            user_data_dir.join("cache"),
            user_data_dir.join("characters"),
            user_data_dir.join("model-previews"),
            user_data_dir.join("models"),
            PathBuf::from(&settings.external_comfy_path),
            PathBuf::from(&settings.managed_comfy_path),
        ];
        if let Ok(mut guard) = self.0.lock() {
            guard.roots = roots.clone();
            guard.loaded_at = Some(Instant::now());
        }
        Ok(roots)
    }

    fn is_registered_generated_image(&self, selected: &Path, plain: &str) -> bool {
        let Ok(mut guard) = self.0.lock() else {
            return false;
        };
        if guard.ro_db.is_none() {
            let Ok(user_data_dir) = resolve_legacy_user_data_dir() else {
                return false;
            };
            let Some(parent) = user_data_dir.parent() else {
                return false;
            };
            let db_path = SettingsStore::legacy_database_path(parent);
            let conn = rusqlite::Connection::open_with_flags(
                db_path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                    | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
            .ok();
            if let Some(ref c) = conn {
                let _ = c.busy_timeout(Duration::from_secs(2));
            }
            guard.ro_db = conn;
        }
        let Some(ref conn) = guard.ro_db else {
            return false;
        };
        let found_img = conn
            .query_row(
                "SELECT 1 FROM generated_images WHERE LOWER(file_path) = LOWER(?1) OR LOWER(file_path) = LOWER(?2) LIMIT 1",
                rusqlite::params![selected.to_string_lossy().as_ref(), plain],
                |row| row.get::<_, i64>(0),
            )
            .ok()
            .is_some();
        if found_img {
            return true;
        }
        conn.query_row(
            "SELECT 1 FROM character_references WHERE LOWER(file_path) = LOWER(?1) OR LOWER(file_path) = LOWER(?2) LIMIT 1",
            rusqlite::params![selected.to_string_lossy().as_ref(), plain],
            |row| row.get::<_, i64>(0),
        )
        .ok()
        .is_some()
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct NativeBootstrap {
    app_version: &'static str,
    platform: &'static str,
    architecture: &'static str,
}

#[tauri::command]
fn native_bootstrap() -> NativeBootstrap {
    NativeBootstrap {
        app_version: env!("CARGO_PKG_VERSION"),
        platform: std::env::consts::OS,
        architecture: std::env::consts::ARCH,
    }
}

fn validate_external_https_url(raw_url: &str) -> Result<Url, String> {
    if raw_url.is_empty() || raw_url.len() > 2048 || raw_url.trim() != raw_url {
        return Err(
            "External URL must contain 1 to 2048 bytes with no surrounding whitespace.".into(),
        );
    }

    let url = Url::parse(raw_url).map_err(|_| "External URL is invalid.".to_string())?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Only credential-free HTTPS URLs may be opened externally.".into());
    }
    Ok(url)
}

#[tauri::command]
fn open_external_url(app: tauri::AppHandle, raw_url: String) -> Result<(), String> {
    let url = validate_external_https_url(&raw_url)?;
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(|error| format!("Could not open external URL: {error}"))
}

pub(crate) fn resolve_legacy_user_data_dir() -> Result<PathBuf, String> {
    let roaming_app_data = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| "Windows APPDATA environment variable is unavailable.".to_string())?;
    let profile = roaming_app_data.join("ai-image-studio-desktop");
    let metadata = fs::symlink_metadata(&profile)
        .map_err(|error| format!("Could not access the existing Kirea profile: {error}"))?;
    if is_reparse_point(&metadata) {
        return Err("The existing Kirea profile is a symbolic link or reparse point.".into());
    }
    if !metadata.is_dir() {
        return Err("The existing Kirea profile is not a directory.".into());
    }
    fs::canonicalize(&profile)
        .map(crate::path_safety::strip_windows_verbatim_prefix)
        .map_err(|error| format!("Could not resolve the existing Kirea profile: {error}"))
}

pub(crate) fn settings_context(
    app: &tauri::AppHandle,
) -> Result<(SettingsStore, AppSettings, CredentialStore), String> {
    let user_data_dir = resolve_legacy_user_data_dir()?;
    let database_path = SettingsStore::legacy_database_path(
        user_data_dir
            .parent()
            .ok_or_else(|| "The Kirea profile has no parent directory.".to_string())?,
    );
    let pictures_dir = app
        .path()
        .picture_dir()
        .map_err(|error| format!("Could not resolve the Pictures directory: {error}"))?;
    let defaults = default_settings(&user_data_dir, &pictures_dir);
    let settings = SettingsStore::open(database_path).map_err(|error| error.to_string())?;
    let credentials = CredentialStore::new(user_data_dir);
    Ok((settings, defaults, credentials))
}

fn apply_credential_status(
    settings: &mut AppSettings,
    credentials: &CredentialStore,
) -> Result<(), String> {
    settings.civitai_api_key_set = credentials
        .has_secret(CredentialKind::Civitai)
        .map_err(|error| error.to_string())?;
    settings.huggingface_token_set = Some(
        credentials
            .has_secret(CredentialKind::HuggingFace)
            .map_err(|error| error.to_string())?,
    );
    Ok(())
}

#[tauri::command]
fn get_settings(app: tauri::AppHandle) -> Result<AppSettings, String> {
    let (store, defaults, credentials) = settings_context(&app)?;
    let mut settings = store.load(&defaults).map_err(|error| error.to_string())?;
    apply_credential_status(&mut settings, &credentials)?;
    Ok(settings)
}

#[tauri::command]
async fn get_comfy_system_stats(app: tauri::AppHandle) -> Result<ComfySystemStats, String> {
    let (store, defaults, _) = settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let client = ComfyApiClient::new(&settings.comfy_host, settings.comfy_port)?;
    client.get_system_stats().await
}

#[tauri::command]
fn update_settings(app: tauri::AppHandle, patch: Value) -> Result<AppSettings, String> {
    let (store, defaults, credentials) = settings_context(&app)?;
    let patch = SettingsPatch::parse_json(patch).map_err(|error| error.to_string())?;
    let mut settings = store
        .save(&defaults, &patch)
        .map_err(|error| error.to_string())?;
    if !settings.output_directory.trim().is_empty() {
        let _ = fs::create_dir_all(&settings.output_directory);
    }
    if let Some(cache) = app.try_state::<MediaAccessCache>() {
        cache.invalidate();
    }
    apply_credential_status(&mut settings, &credentials)?;
    Ok(settings)
}

#[tauri::command]
async fn get_hardware_stats(app: tauri::AppHandle) -> Result<hardware_stats::GpuStats, String> {
    let (store, defaults, _) = settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    Ok(hardware_stats::detect_hardware_stats(&[
        settings.output_directory,
        settings.download_directory,
        settings.managed_comfy_path,
        settings.external_comfy_path,
    ])
    .await)
}

#[tauri::command]
fn get_diagnostics(
    app: tauri::AppHandle,
    process: tauri::State<'_, native_runtime::RuntimeProcess>,
) -> Result<Value, String> {
    let (store, defaults, credentials) = settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let user_data_dir = resolve_legacy_user_data_dir()?;
    let db_path = SettingsStore::legacy_database_path(
        user_data_dir
            .parent()
            .ok_or_else(|| "The Kirea profile has no parent directory.".to_string())?,
    );
    let logs_dir = user_data_dir.join("logs");
    let mut recent_logs = process.logs();
    if recent_logs.len() > 150 {
        let start = recent_logs.len() - 150;
        recent_logs = recent_logs[start..].to_vec();
    }
    let cred_note = |kind: CredentialKind| match credentials.status(kind) {
        CredentialStatus::Ok => "ok",
        CredentialStatus::Missing => "missing",
        CredentialStatus::NeedsReauth(_) => "needs_reauth",
    };
    Ok(json!({
        "appVersion": env!("CARGO_PKG_VERSION"),
        "shellVersion": "Tauri 2 (native)",
        "webviewVersion": "WebView2",
        "backendVersion": "Rust",
        "userDataPath": user_data_dir.to_string_lossy().into_owned(),
        "logsPath": logs_dir.to_string_lossy().into_owned(),
        "dbPath": db_path.to_string_lossy().into_owned(),
        "outputDirectory": settings.output_directory,
        "credentialStatus": {
            "civitai": cred_note(CredentialKind::Civitai),
            "huggingface": cred_note(CredentialKind::HuggingFace),
        },
        "recentLogs": recent_logs
    }))
}

#[tauri::command]
async fn export_logs(
    app: tauri::AppHandle,
    process: tauri::State<'_, native_runtime::RuntimeProcess>,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;

    let runtime_logs = process.logs();
    let dialog_app = app.clone();
    let target = tauri::async_runtime::spawn_blocking(move || {
        dialog_app
            .dialog()
            .file()
            .set_title("Export Kirea Studio Diagnostics Logs")
            .set_file_name("kirea-studio-logs.txt")
            .add_filter("Text Logs", &["txt", "log"])
            .blocking_save_file()
    })
    .await
    .map_err(|error| format!("Export logs dialog failed: {error}"))?;

    let Some(selected) = target else {
        return Ok(None);
    };
    let path = selected
        .into_path()
        .map_err(|error| format!("Export logs dialog returned an invalid path: {error}"))?;
    let payload = [
        format!(
            "Kirea Studio Tauri Diagnostics Export - {}",
            env!("CARGO_PKG_VERSION")
        ),
        "--- Runtime Logs ---".to_string(),
        runtime_logs.join("\n"),
    ]
    .join("\n");
    fs::write(&path, payload)
        .map_err(|error| format!("Could not write diagnostics log: {error}"))?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

#[tauri::command]
fn set_civitai_api_key(api_key: String) -> Result<Value, String> {
    let credentials = CredentialStore::new(resolve_legacy_user_data_dir()?);
    let has_api_key = credentials
        .set(CredentialKind::Civitai, &api_key)
        .map_err(|error| error.to_string())?;
    Ok(json!({ "hasApiKey": has_api_key }))
}

#[tauri::command]
fn get_credential_diagnostics() -> Result<Value, String> {
    let credentials = CredentialStore::new(resolve_legacy_user_data_dir()?);
    let describe = |kind: CredentialKind| match credentials.status(kind) {
        CredentialStatus::Ok => json!({ "status": "ok" }),
        CredentialStatus::Missing => json!({ "status": "missing" }),
        CredentialStatus::NeedsReauth(reason) => json!({
            "status": "needs_reauth",
            "message": reason
        }),
    };
    Ok(json!({
        "civitai": describe(CredentialKind::Civitai),
        "huggingface": describe(CredentialKind::HuggingFace),
    }))
}

#[tauri::command]
async fn test_civitai_connection() -> Result<Value, String> {
    let credentials = CredentialStore::new(resolve_legacy_user_data_dir()?);
    let api_key = match credentials.get(CredentialKind::Civitai) {
        Ok(secret) => secret,
        Err(error) => {
            return Ok(json!({
                "ok": false,
                "authenticated": false,
                "needsReauth": true,
                "message": format!(
                    "Stored Civitai API key could not be decrypted ({error}). Existing secret file was preserved; re-enter your API key to restore authenticated access."
                )
            }));
        }
    };

    let result =
        civitai::test_connection(api_key.as_ref().map(|secret| secret.expose_secret())).await;
    Ok(json!({
        "ok": result.ok,
        "authenticated": result.authenticated,
        "message": result.message
    }))
}

#[tauri::command]
fn set_huggingface_token(token: String) -> Result<Value, String> {
    let credentials = CredentialStore::new(resolve_legacy_user_data_dir()?);
    let has_token = credentials
        .set(CredentialKind::HuggingFace, &token)
        .map_err(|error| error.to_string())?;
    Ok(json!({ "hasToken": has_token }))
}

#[tauri::command]
async fn test_huggingface_connection() -> Result<Value, String> {
    let credentials = CredentialStore::new(resolve_legacy_user_data_dir()?);
    let token = match credentials.get(CredentialKind::HuggingFace) {
        Ok(Some(secret)) => secret,
        Ok(None) => {
            return Ok(json!({
                "ok": true,
                "authenticated": false,
                "username": Value::Null,
                "message": "Anonymous browsing works. Add a token for gated repositories."
            }));
        }
        Err(error) => {
            return Ok(json!({
                "ok": false,
                "authenticated": false,
                "needsReauth": true,
                "username": Value::Null,
                "message": format!(
                    "Stored Hugging Face token could not be decrypted ({error}). Existing secret file was preserved; re-enter your token to restore access."
                )
            }));
        }
    };

    let client = Client::builder()
        .redirect(Policy::limited(5))
        .timeout(Duration::from_secs(12))
        .user_agent("KireaStudio/1.1 (Tauri)")
        .build()
        .map_err(|error| format!("Could not initialize HTTPS client: {error}"))?;

    match client
        .get("https://huggingface.co/api/whoami-v2")
        .bearer_auth(token.expose_secret())
        .send()
        .await
    {
        Ok(resp) => {
            let status = resp.status();
            if status.as_u16() == 401 || status.as_u16() == 403 {
                Ok(json!({
                    "ok": false,
                    "authenticated": false,
                    "username": Value::Null,
                    "message": "Hugging Face rejected the stored token."
                }))
            } else if !status.is_success() {
                Ok(json!({
                    "ok": false,
                    "authenticated": false,
                    "username": Value::Null,
                    "message": format!("Hugging Face returned HTTP {}.", status.as_u16())
                }))
            } else {
                let body: Value = resp.json().await.unwrap_or(Value::Null);
                let username = body
                    .get("name")
                    .and_then(Value::as_str)
                    .or_else(|| body.get("preferred_username").and_then(Value::as_str))
                    .map(str::to_string);
                Ok(json!({
                    "ok": true,
                    "authenticated": true,
                    "username": username,
                    "message": match username {
                        Some(ref name) => format!("Connected as Hugging Face user '{name}'."),
                        None => "Authenticated Hugging Face connection succeeded.".into(),
                    }
                }))
            }
        }
        Err(error) => Ok(json!({
            "ok": false,
            "authenticated": false,
            "username": Value::Null,
            "message": format!("Could not reach Hugging Face: {error}")
        })),
    }
}

#[tauri::command]
fn open_path(app: tauri::AppHandle, target_path: String) -> Result<(), String> {
    if target_path.is_empty() || target_path.encode_utf16().count() > 1024 {
        return Err("Path must contain 1 to 1024 characters.".into());
    }

    let (store, defaults, _) = settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let user_data_dir = resolve_legacy_user_data_dir()?;
    let pictures_dir = app
        .path()
        .picture_dir()
        .map_err(|error| format!("Could not resolve the Pictures directory: {error}"))?;

    let mut approved_roots = vec![
        user_data_dir.clone(),
        user_data_dir.join("logs"),
        pictures_dir.join("Kirea Studio"),
        user_data_dir.join("models"),
        user_data_dir.join("runtime").join("comfyui-managed"),
    ];
    approved_roots.extend(
        [
            settings.output_directory,
            settings.download_directory,
            settings.external_comfy_path,
            settings.managed_comfy_path,
        ]
        .into_iter()
        .filter(|path| !path.is_empty())
        .map(PathBuf::from),
    );
    approved_roots.extend(
        settings
            .extra_model_dirs
            .into_iter()
            .filter(|path| !path.is_empty())
            .map(PathBuf::from),
    );

    let resolved = canonicalize_approved_path(&PathBuf::from(target_path), &approved_roots)
        .map_err(|error| error.to_string())?;
    let resolved_text = resolved.to_string_lossy().into_owned();
    if resolved.is_file() {
        app.opener()
            .reveal_item_in_dir(resolved_text)
            .map_err(|error| format!("Could not reveal path: {error}"))
    } else {
        app.opener()
            .open_path(resolved_text, None::<&str>)
            .map_err(|error| format!("Could not open path: {error}"))
    }
}

fn image_mime_type(path: &Path) -> Result<&'static str, String> {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => Ok("image/png"),
        Some("jpg" | "jpeg") => Ok("image/jpeg"),
        Some("webp") => Ok("image/webp"),
        _ => Err("Unsupported image extension.".into()),
    }
}

fn image_data_url(path: &Path) -> Result<String, String> {
    let mime = image_mime_type(path)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000);
    }
    let file = options
        .open(path)
        .map_err(|error| format!("Could not read image: {error}"))?;
    let metadata = file
        .metadata()
        .map_err(|error| format!("Could not inspect image: {error}"))?;
    if is_reparse_point(&metadata) || !metadata.is_file() {
        return Err("Image path is not a regular file.".into());
    }
    if metadata.len() > MAX_IMAGE_DATA_URL_BYTES {
        return Err("Image exceeds the 64 MiB in-memory preview limit.".into());
    }
    let prefix = format!("data:{mime};base64,");
    let encoded_capacity = (metadata.len() as usize).div_ceil(3) * 4;
    let mut output = Vec::with_capacity(prefix.len() + encoded_capacity);
    output.extend_from_slice(prefix.as_bytes());
    let mut encoder =
        base64::write::EncoderWriter::new(output, &base64::engine::general_purpose::STANDARD);
    let mut limited_file = file.take(MAX_IMAGE_DATA_URL_BYTES + 1);
    let bytes_read = io::copy(&mut limited_file, &mut encoder)
        .map_err(|error| format!("Could not read image: {error}"))?;
    let output = encoder
        .finish()
        .map_err(|error| format!("Could not encode image: {error}"))?;
    if bytes_read > MAX_IMAGE_DATA_URL_BYTES {
        return Err("Image exceeds the 64 MiB in-memory preview limit.".into());
    }
    String::from_utf8(output).map_err(|error| format!("Could not encode image: {error}"))
}

fn resolve_media_path(
    requested: &Path,
    approved_roots: &[PathBuf],
    approved_inputs: &HashSet<PathBuf>,
) -> Result<PathBuf, String> {
    match canonicalize_approved_path(requested, approved_roots) {
        Ok(path) => Ok(path),
        Err(PathSafetyError::OutsideApprovedRoots) => {
            let selected =
                canonicalize_existing_path(requested).map_err(|error| error.to_string())?;
            if approved_inputs.contains(&selected) {
                Ok(selected)
            } else {
                Err("Unauthorized image path access rejected.".into())
            }
        }
        Err(error) => Err(error.to_string()),
    }
}

#[tauri::command]
async fn pick_directory(
    app: tauri::AppHandle,
    title: Option<String>,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;

    let dialog_app = app.clone();
    let selected = tauri::async_runtime::spawn_blocking(move || {
        let mut builder = dialog_app.dialog().file();
        if let Some(ref t) = title {
            if !t.trim().is_empty() {
                builder = builder.set_title(t);
            }
        }
        builder.blocking_pick_folder()
    })
    .await
    .map_err(|error| format!("Directory picker failed: {error}"))?;

    let Some(selected) = selected else {
        return Ok(None);
    };
    let selected = selected
        .into_path()
        .map_err(|error| format!("Directory picker returned an invalid path: {error}"))?;
    Ok(Some(selected.to_string_lossy().into_owned()))
}

#[tauri::command]
async fn pick_native_image(app: tauri::AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;

    let dialog_app = app.clone();
    let selected = tauri::async_runtime::spawn_blocking(move || {
        dialog_app
            .dialog()
            .file()
            .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
            .blocking_pick_file()
    })
    .await
    .map_err(|error| format!("Image picker failed: {error}"))?;

    let Some(selected) = selected else {
        return Ok(None);
    };
    let selected = selected
        .into_path()
        .map_err(|error| format!("Image picker returned an invalid path: {error}"))?;
    let canonical = canonicalize_existing_path(&selected).map_err(|error| error.to_string())?;
    image_mime_type(&canonical)?;
    if !canonical.is_file() {
        return Err("The selected image is not a regular file.".into());
    }

    let approved = app.state::<ApprovedInputFiles>();
    let mut paths = approved
        .0
        .lock()
        .map_err(|_| "The approved input path registry is unavailable.".to_string())?;
    if !paths.contains(&canonical) && paths.len() >= MAX_APPROVED_INPUT_FILES {
        return Err(
            "Too many external input images are open; restart Kirea Studio to clear the limit."
                .into(),
        );
    }
    paths.insert(canonical.clone());
    Ok(Some(canonical.to_string_lossy().into_owned()))
}

#[tauri::command]
fn get_file_data_url(app: tauri::AppHandle, file_path: String) -> Result<String, String> {
    if file_path.is_empty() || file_path.encode_utf16().count() > 1024 {
        return Err("Image path must contain 1 to 1024 characters.".into());
    }

    let (store, defaults, _) = settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let user_data_dir = resolve_legacy_user_data_dir()?;
    let pictures_dir = app
        .path()
        .picture_dir()
        .map_err(|error| format!("Could not resolve the Pictures directory: {error}"))?;
    let media_roots = [
        settings.output_directory,
        pictures_dir
            .join("Kirea Studio")
            .to_string_lossy()
            .into_owned(),
        user_data_dir
            .join("cache")
            .join("inputs")
            .to_string_lossy()
            .into_owned(),
        user_data_dir.join("cache").to_string_lossy().into_owned(),
    ]
    .into_iter()
    .filter(|path| !path.is_empty())
    .map(PathBuf::from)
    .collect::<Vec<_>>();
    let requested = PathBuf::from(file_path);
    let approved = app.state::<ApprovedInputFiles>();
    let canonical = {
        let paths = approved
            .0
            .lock()
            .map_err(|_| "The approved input path registry is unavailable.".to_string())?;
        match resolve_media_path(&requested, &media_roots, &paths) {
            Ok(path) => path,
            Err(err) => {
                // Also allow canonical existing image files registered in generated_images (legacy/custom output folders)
                let selected = canonicalize_existing_path(&requested).map_err(|_| err.clone())?;
                let plain = selected
                    .to_string_lossy()
                    .trim_start_matches(r"\\?\")
                    .to_string();
                let is_registered = model_vault::open_vault_db()
                    .ok()
                    .and_then(|conn| {
                        conn.query_row(
                            "SELECT 1 FROM generated_images WHERE LOWER(file_path) = LOWER(?1) OR LOWER(file_path) = LOWER(?2) LIMIT 1",
                            rusqlite::params![selected.to_string_lossy().as_ref(), plain],
                            |row| row.get::<_, i64>(0),
                        )
                        .ok()
                    })
                    .is_some();
                if is_registered {
                    selected
                } else {
                    return Err(err);
                }
            }
        }
    };
    image_data_url(&canonical)
}

fn media_protocol_path_from_query(query: Option<&str>) -> Option<String> {
    query.and_then(|query| {
        url::form_urlencoded::parse(query.as_bytes())
            .find(|(key, _)| key == "p")
            .map(|(_, value)| value.into_owned())
    })
}

fn media_protocol_content_type(path: &Path) -> Option<&'static str> {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => Some("image/png"),
        Some("jpg" | "jpeg") => Some("image/jpeg"),
        Some("webp") => Some("image/webp"),
        Some("mp4") => Some("video/mp4"),
        Some("m4v") => Some("video/x-m4v"),
        Some("webm") => Some("video/webm"),
        Some("mkv") => Some("video/x-matroska"),
        Some("mov") => Some("video/quicktime"),
        _ => None,
    }
}

fn parse_http_byte_range(header: &str, total_len: u64) -> Option<(u64, u64)> {
    let spec = header.trim().strip_prefix("bytes=")?.trim();
    if spec.contains(',') || total_len == 0 {
        return None;
    }
    let (start_s, end_s) = spec.split_once('-')?;
    let start_s = start_s.trim();
    let end_s = end_s.trim();
    if start_s.is_empty() {
        let suffix: u64 = end_s.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total_len.saturating_sub(suffix);
        let end = (total_len - 1).min(start.saturating_add(MAX_MEDIA_RANGE_CHUNK_BYTES - 1));
        return Some((start, end));
    }
    let start: u64 = start_s.parse().ok()?;
    if start >= total_len {
        return None;
    }
    let requested_end = if end_s.is_empty() {
        total_len - 1
    } else {
        end_s.parse::<u64>().ok()?.min(total_len - 1)
    };
    if requested_end < start {
        return None;
    }
    let capped_end = requested_end.min(start.saturating_add(MAX_MEDIA_RANGE_CHUNK_BYTES - 1));
    Some((start, capped_end))
}

fn resolve_servable_media_path(
    requested: &Path,
    approved_roots: &[PathBuf],
    approved_inputs: &HashSet<PathBuf>,
    media_cache: &MediaAccessCache,
) -> Result<PathBuf, String> {
    // A missing, file, or reparse-point configured root must not block the other roots.
    let usable_roots = approved_roots
        .iter()
        .filter(|root| {
            root.is_absolute()
                && fs::symlink_metadata(root)
                    .is_ok_and(|metadata| metadata.is_dir() && !is_reparse_point(&metadata))
        })
        .cloned()
        .collect::<Vec<_>>();
    match resolve_media_path(requested, &usable_roots, approved_inputs) {
        Ok(path) => Ok(path),
        Err(err) => {
            // Also allow legacy/custom output images registered in generated_images.
            let selected = canonicalize_existing_path(requested).map_err(|_| err.clone())?;
            let plain = selected
                .to_string_lossy()
                .trim_start_matches(r"\\?\")
                .to_string();
            if media_cache.is_registered_generated_image(&selected, &plain) {
                Ok(selected)
            } else {
                Err(err)
            }
        }
    }
}

fn media_protocol_response(
    app: &tauri::AppHandle,
    request: &tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<Vec<u8>> {
    let error_response = |status: u16, message: &str| {
        tauri::http::Response::builder()
            .status(status)
            .header("Content-Type", "text/plain; charset=utf-8")
            .body(message.as_bytes().to_vec())
            .unwrap_or_else(|_| tauri::http::Response::new(message.as_bytes().to_vec()))
    };

    let Some(raw_path) = media_protocol_path_from_query(request.uri().query()) else {
        return error_response(400, "Missing path parameter");
    };
    if raw_path.is_empty() || raw_path.encode_utf16().count() > 1024 {
        return error_response(400, "Invalid path parameter");
    }
    let requested = PathBuf::from(&raw_path);
    if media_protocol_content_type(&requested).is_none() {
        return error_response(400, "Unsupported extension");
    }
    let media_cache = app.state::<MediaAccessCache>();
    let Ok(media_roots) = media_cache.media_roots(app) else {
        return error_response(500, "Media roots unavailable");
    };
    let approved = app.state::<ApprovedInputFiles>();
    let Ok(approved_inputs) = approved.0.lock().map(|paths| paths.clone()) else {
        return error_response(500, "Input registry unavailable");
    };
    let canonical = match resolve_servable_media_path(
        &requested,
        &media_roots,
        &approved_inputs,
        media_cache.inner(),
    ) {
        Ok(path) => path,
        Err(_) => {
            return if fs::symlink_metadata(&requested).is_err() {
                error_response(404, "Not found")
            } else {
                error_response(403, "Forbidden path")
            };
        }
    };
    let Some(content_type) = media_protocol_content_type(&canonical) else {
        return error_response(400, "Unsupported extension");
    };
    let mut file = match OpenOptions::new().read(true).open(&canonical) {
        Ok(file) => file,
        Err(_) => return error_response(404, "Not found"),
    };
    let Ok(metadata) = file.metadata() else {
        return error_response(404, "Not found");
    };
    if is_reparse_point(&metadata) || !metadata.is_file() {
        return error_response(403, "Forbidden path");
    }
    let total_len = metadata.len();

    if let Some(range_header) = request
        .headers()
        .get("range")
        .and_then(|value| value.to_str().ok())
    {
        let Some((start, end)) = parse_http_byte_range(range_header, total_len) else {
            return tauri::http::Response::builder()
                .status(416)
                .header("Content-Range", format!("bytes */{total_len}"))
                .header("Accept-Ranges", "bytes")
                .body(Vec::new())
                .unwrap_or_else(|_| error_response(416, "Range not satisfiable"));
        };
        let chunk_len = end - start + 1;
        if file.seek(SeekFrom::Start(start)).is_err() {
            return error_response(500, "Read failed");
        }
        let mut bytes = Vec::with_capacity(chunk_len as usize);
        if file.take(chunk_len).read_to_end(&mut bytes).is_err() {
            return error_response(500, "Read failed");
        }
        return tauri::http::Response::builder()
            .status(206)
            .header("Content-Type", content_type)
            .header("Accept-Ranges", "bytes")
            .header("Content-Range", format!("bytes {start}-{end}/{total_len}"))
            .header("Content-Length", bytes.len().to_string())
            .header("Cache-Control", "private, max-age=3600")
            .body(bytes)
            .unwrap_or_else(|_| error_response(500, "Response error"));
    }

    if total_len > MAX_IMAGE_DATA_URL_BYTES {
        return tauri::http::Response::builder()
            .status(413)
            .header("Content-Type", "text/plain; charset=utf-8")
            .header("Accept-Ranges", "bytes")
            .body(b"Media file exceeds full-response limit; use Range requests.".to_vec())
            .unwrap_or_else(|_| error_response(413, "Payload too large"));
    }
    let mut bytes = Vec::with_capacity(total_len as usize);
    match file
        .take(MAX_IMAGE_DATA_URL_BYTES + 1)
        .read_to_end(&mut bytes)
    {
        Ok(read) if (read as u64) <= MAX_IMAGE_DATA_URL_BYTES => tauri::http::Response::builder()
            .status(200)
            .header("Content-Type", content_type)
            .header("Accept-Ranges", "bytes")
            .header("Content-Length", bytes.len().to_string())
            .header("Cache-Control", "private, max-age=3600")
            .body(bytes)
            .unwrap_or_else(|_| error_response(500, "Response error")),
        Ok(_) => error_response(413, "Payload too large"),
        Err(_) => error_response(404, "Not found"),
    }
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .register_asynchronous_uri_scheme_protocol("kirea-media", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(media_protocol_response(&app, &request));
            });
        })
        .manage(ApprovedInputFiles::default())
        .manage(MediaAccessCache::default())
        .manage(native_runtime::RuntimeProcess::default())
        .manage(runtime_lifecycle::ManagedInstallState::default())
        .manage(native_generation::GenerationOrchestrator::default())
        .manage(resource_engine::ResourceEngine::new())
        .manage(tag_intelligence::TagIntelligenceState::default())
        .manage(training_manager::TrainingManager::new())
        .setup(|app| {
            native_generation::reconcile_startup_interrupted_jobs(&app.handle().clone());
            training_manager::reconcile_interrupted_training_jobs();
            let handle = app.handle().clone();
            if let Some(engine) = handle.try_state::<resource_engine::ResourceEngine>() {
                engine.spawn_idle_reclaimer(handle.clone());
            }
            let downloads = download_manager::prepare_downloads_context(&handle)?;
            app.manage(downloads);
            let civitai_downloads = civitai_downloads::prepare_civitai_context(&handle)?;
            app.manage(civitai_downloads);
            update_service::init(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            // Hidden storyboard-export windows share the main window's app state;
            // destroying one must not tear down the runtime or download managers.
            if window.label().starts_with("kirea-canvas-export-") {
                return;
            }
            if matches!(event, tauri::WindowEvent::Destroyed) {
                training_manager::dispose_training(window.app_handle());
                if let Some(process) = window.try_state::<native_runtime::RuntimeProcess>() {
                    native_runtime::stop_owned_runtime(process.inner());
                }
                if let Some(manager) = window.try_state::<download_manager::DownloadManager>() {
                    manager.prepare_shutdown();
                }
                if let Some(manager) =
                    window.try_state::<civitai_downloads::CivitaiDownloadManager>()
                {
                    manager.prepare_shutdown();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            native_bootstrap,
            open_external_url,
            open_path,
            pick_directory,
            pick_native_image,
            get_file_data_url,
            get_diagnostics,
            export_logs,
            get_settings,
            update_settings,
            get_hardware_stats,
            get_comfy_system_stats,
            resource_engine::get_resource_snapshot,
            resource_engine::reclaim_resources,
            resource_engine::get_resource_profile_plan,
            set_civitai_api_key,
            get_credential_diagnostics,
            test_civitai_connection,
            set_huggingface_token,
            test_huggingface_connection,
            download_manager::list_downloads,
            download_manager::start_model_download,
            download_manager::pause_download,
            download_manager::resume_download,
            download_manager::cancel_download,
            download_manager::clear_completed_downloads,
            civitai_downloads::search_civitai_models,
            civitai_downloads::get_civitai_model_details,
            civitai_downloads::start_civitai_download,
            civitai_downloads::list_civitai_downloads,
            civitai_downloads::pause_civitai_download,
            civitai_downloads::resume_civitai_download,
            civitai_downloads::retry_civitai_download,
            civitai_downloads::cancel_civitai_download,
            civitai_downloads::clear_completed_civitai_downloads,
            huggingface::search_huggingface_models,
            huggingface::get_huggingface_repo,
            huggingface::check_huggingface_compatibility,
            huggingface::start_huggingface_downloads,
            native_runtime::get_runtime_state,
            native_runtime::discover_runtime,
            native_runtime::test_runtime_connection,
            native_runtime::start_runtime,
            native_runtime::stop_runtime,
            native_runtime::get_runtime_logs,
            native_runtime::get_samplers_and_schedulers,
            runtime_lifecycle::check_runtime_release,
            runtime_lifecycle::install_managed_runtime,
            update_service::get_update_state,
            update_service::check_for_updates,
            update_service::download_update,
            update_service::cancel_update_download,
            update_service::dismiss_update,
            update_service::set_update_channel,
            update_service::install_update,
            model_vault::scan_models,
            model_vault::list_models,
            model_vault::update_model_metadata,
            model_vault::get_model_preview,
            model_vault::import_model_preview,
            model_vault::delete_model,
            native_generation::validate_job,
            native_generation::submit_job,
            native_generation::list_jobs,
            native_generation::cancel_job,
            native_generation::retry_job,
            native_generation::delete_job,
            native_generation::delete_jobs,
            library_store::list_images,
            library_store::list_library_media,
            library_store::toggle_image_favorite,
            library_store::update_image_meta,
            library_store::delete_image,
            library_store::export_image,
            library_store::batch_delete_library_media,
            library_store::batch_export_library_media,
            library_store::batch_set_library_collection,
            library_store::batch_set_library_favorite,
            library_store::batch_set_library_project,
            library_store::list_image_versions,
            library_store::relink_image_file,
            library_store::list_recoverable_jobs,
            library_store::restore_image_from_job,
            library_store::list_smart_collections,
            library_store::save_smart_collection,
            library_store::delete_smart_collection,
            library_store::list_collections,
            library_store::create_collection,
            library_store::delete_collection,
            library_store::list_prompts,
            library_store::save_prompt,
            library_store::delete_prompt,
            library_store::list_lora_recipes,
            library_store::save_lora_recipe,
            library_store::delete_lora_recipe,
            video_store::list_videos,
            video_store::toggle_video_favorite,
            video_store::delete_video,
            video_store::export_video,
            training_store::list_training_datasets,
            training_store::create_training_dataset,
            training_store::delete_training_dataset,
            training_store::add_training_dataset_images,
            training_store::import_training_dataset_folder,
            training_store::update_training_dataset_item,
            training_store::bulk_update_training_captions,
            training_store::remove_training_dataset_item,
            training_store::list_training_jobs,
            training_store::list_training_adapters,
            training_store::delete_training_adapter,
            training_manager::preflight_character_training,
            training_manager::start_character_training,
            training_manager::pause_character_training,
            training_manager::cancel_character_training,
            training_manager::list_training_checkpoints,
            training_manager::delete_training_checkpoint,
            training_manager::install_trained_adapter_to_vault,
            story_store::list_stories,
            story_store::get_story,
            story_store::save_story,
            story_store::delete_story,
            story_store::save_story_scene,
            story_store::delete_story_scene,
            story_store::reorder_story_scenes,
            story_store::set_story_scene_cast,
            story_store::select_story_scene_image,
            story_store::list_canvases,
            story_store::save_canvas,
            story_store::delete_canvas,
            story_store::save_canvas_item,
            story_store::delete_canvas_item,
            story_store::reorder_canvas_items,
            story_store::sync_canvas,
            story_store::list_story_exports,
            story_store::open_canvas_export_folder,
            canvas_export::export_canvas_png,
            canvas_export::export_canvas_pdf,
            canvas_studio::list_canvas_documents,
            canvas_studio::save_canvas_document,
            canvas_studio::delete_canvas_document,
            canvas_studio::export_canvas_studio_png,
            canvas_studio::export_canvas_studio_pdf,
            canvas_studio::prepare_canvas_handoff,
            story_planner::plan_story_scene,
            story_planner::generate_story_scene,
            story_planner::generate_story,
            workflow_import::analyze_workflow_url,
            workflow_import::analyze_workflow_file,
            workflow_import::analyze_workflow_archive_file,
            workflow_import::install_workflow_import,
            workflow_import::list_installed_workflows,
            workflow_import::reveal_installed_workflow,
            workflow_import::remove_installed_workflow,
            workflow_import::revalidate_installed_workflow,
            workflow_import::reimport_installed_workflow,
            workflow_civitai::search_civitai_workflows,
            workflow_civitai::get_civitai_workflow_details,
            workflow_civitai::prepare_civitai_workflow_import,
            tag_intelligence::get_tag_intelligence_status,
            tag_intelligence::get_tag_model_catalog,
            tag_intelligence::download_tag_model_pack,
            tag_intelligence::probe_local_tag_llm,
            tag_intelligence::release_tag_intelligence_llm,
            tag_intelligence::ai_suggest_tags
        ])
        .run(tauri::generate_context!())
        .expect("error while running Kirea Studio Tauri preview");
}

#[cfg(test)]
mod tests {
    use super::{
        image_data_url, media_protocol_content_type, media_protocol_path_from_query,
        native_bootstrap, resolve_media_path, resolve_servable_media_path,
        validate_external_https_url,
    };
    use std::collections::HashSet;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn bootstrap_reports_compiled_runtime_metadata() {
        let bootstrap = native_bootstrap();

        assert_eq!(bootstrap.platform, std::env::consts::OS);
        assert_eq!(bootstrap.architecture, std::env::consts::ARCH);
        assert!(!bootstrap.app_version.is_empty());
    }

    #[test]
    fn external_url_command_accepts_only_bounded_credential_free_https_urls() {
        assert_eq!(
            validate_external_https_url("https://example.com/path")
                .expect("valid URL")
                .as_str(),
            "https://example.com/path"
        );
        for invalid in [
            "http://example.com",
            "javascript:alert(1)",
            "https://user:pass@example.com",
            " https://example.com",
            "",
        ] {
            assert!(validate_external_https_url(invalid).is_err(), "{invalid}");
        }
        assert!(validate_external_https_url(&format!("https://{}", "a".repeat(2048))).is_err());
    }

    #[test]
    fn image_data_url_preserves_supported_media_type_and_bytes() {
        let path = std::env::temp_dir().join(format!(
            "kirea-image-data-url-{}-{}.PNG",
            std::process::id(),
            NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&path, [0x89, b'P', b'N', b'G']).expect("write fixture");

        assert_eq!(
            image_data_url(&path).expect("encode image fixture"),
            "data:image/png;base64,iVBORw=="
        );
        fs::remove_file(path).expect("remove fixture");
    }

    #[test]
    fn image_data_url_rejects_unsupported_media_types() {
        let path = std::env::temp_dir().join(format!(
            "kirea-image-data-url-{}-{}.unsupported",
            std::process::id(),
            NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&path, b"fixture").expect("write fixture");

        assert_eq!(
            image_data_url(&path).expect_err("reject unsupported extension"),
            "Unsupported image extension."
        );
        fs::remove_file(path).expect("remove fixture");
    }

    #[test]
    fn image_data_url_rejects_files_over_the_preview_limit() {
        let path = std::env::temp_dir().join(format!(
            "kirea-image-data-url-{}-{}.png",
            std::process::id(),
            NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let file = fs::File::create(&path).expect("create sparse fixture");
        file.set_len(64 * 1024 * 1024 + 1)
            .expect("size sparse fixture");
        drop(file);

        assert_eq!(
            image_data_url(&path).expect_err("reject oversized image"),
            "Image exceeds the 64 MiB in-memory preview limit."
        );
        fs::remove_file(path).expect("remove fixture");
    }

    #[test]
    fn media_access_requires_an_approved_root_or_a_native_selection() {
        let directory = std::env::temp_dir().join(format!(
            "kirea-media-authorization-{}-{}",
            std::process::id(),
            NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let approved_root = directory.join("approved");
        let external = directory.join("external");
        fs::create_dir_all(&approved_root).expect("create approved fixture root");
        fs::create_dir_all(&external).expect("create external fixture root");
        let selected = external.join("selected.png");
        let unselected = external.join("unselected.png");
        fs::write(&selected, b"selected").expect("write selected fixture");
        fs::write(&unselected, b"unselected").expect("write unselected fixture");
        let approved_inputs =
            HashSet::from([fs::canonicalize(&selected).expect("canonical selected fixture")]);

        assert_eq!(
            resolve_media_path(
                &selected,
                std::slice::from_ref(&approved_root),
                &approved_inputs
            )
            .expect("allow native selection"),
            fs::canonicalize(&selected).expect("canonical selected fixture")
        );
        assert_eq!(
            resolve_media_path(
                &unselected,
                std::slice::from_ref(&approved_root),
                &approved_inputs
            )
            .expect_err("reject arbitrary external file"),
            "Unauthorized image path access rejected."
        );
        fs::remove_dir_all(directory).expect("remove authorization fixtures");
    }

    #[test]
    fn media_protocol_decodes_query_paths_and_maps_media_types() {
        assert_eq!(
            media_protocol_path_from_query(Some("p=C%3A%5CUsers%5CHarris%5Cpic+one.png")),
            Some(r"C:\Users\Harris\pic one.png".to_string())
        );
        assert_eq!(media_protocol_path_from_query(Some("q=1")), None);
        assert_eq!(media_protocol_path_from_query(None), None);
        assert_eq!(
            media_protocol_content_type(std::path::Path::new("a.PNG")),
            Some("image/png")
        );
        assert_eq!(
            media_protocol_content_type(std::path::Path::new("clip.webm")),
            Some("video/webm")
        );
        assert_eq!(
            media_protocol_content_type(std::path::Path::new("a.html")),
            None
        );
    }

    #[test]
    fn servable_media_path_ignores_unusable_roots_and_allows_approved_files() {
        let directory = std::env::temp_dir().join(format!(
            "kirea-media-protocol-{}-{}",
            std::process::id(),
            NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let approved_root = directory.join("approved");
        fs::create_dir_all(&approved_root).expect("create approved fixture root");
        let media = approved_root.join("image.png");
        fs::write(&media, b"fixture").expect("write media fixture");
        let not_a_dir = approved_root.join("file.png");
        fs::write(&not_a_dir, b"fixture").expect("write file fixture");
        let roots = vec![
            PathBuf::from(""),
            not_a_dir,
            directory.join("missing-root"),
            approved_root.clone(),
        ];

        let cache = super::MediaAccessCache::default();
        assert_eq!(
            resolve_servable_media_path(&media, &roots, &HashSet::new(), &cache)
                .expect("resolve approved media"),
            fs::canonicalize(&media).expect("canonical media fixture")
        );
        assert_eq!(
            media_protocol_content_type(
                &resolve_servable_media_path(&media, &roots, &HashSet::new(), &cache)
                    .expect("resolve approved media")
            ),
            Some("image/png")
        );
        fs::remove_dir_all(directory).expect("remove media protocol fixtures");
    }

    #[test]
    fn parses_bounded_http_byte_ranges() {
        let parse = super::parse_http_byte_range;
        let max_chunk = super::MAX_MEDIA_RANGE_CHUNK_BYTES;
        assert_eq!(parse("bytes=0-1023", 10_000), Some((0, 1023)));
        assert_eq!(
            parse("bytes=0-", 10 * 1024 * 1024),
            Some((0, max_chunk - 1))
        );
        assert_eq!(parse("bytes=-512", 2048), Some((1536, 2047)));
        assert_eq!(parse("bytes=5000-100", 10_000), None);
        assert_eq!(parse("bytes=10000-", 10_000), None);
        assert_eq!(parse("bytes=0-1,2-3", 10_000), None);
        assert_eq!(parse("items=0-10", 10_000), None);
    }
}
