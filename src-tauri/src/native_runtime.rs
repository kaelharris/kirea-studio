use crate::comfy_client::ComfyApiClient;
use crate::path_safety::{canonicalize_existing_path, is_reparse_point};
use crate::settings_context;
use crate::settings_store::SettingsStore;
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::State;

#[derive(Clone, Default)]
pub(crate) struct RuntimeProcess(Arc<Mutex<Option<Child>>>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RuntimeState {
    status: &'static str,
    mode: String,
    api_url: String,
    comfy_version: Option<String>,
    python_version: Option<String>,
    pytorch_version: Option<String>,
    managed_pid: Option<u32>,
    managed_owned: bool,
    detected_external_paths: Vec<String>,
    installed_managed_path: Option<String>,
    is_configured_path_valid: bool,
    last_error: Option<String>,
    devices: Vec<crate::comfy_client::ComfyDevice>,
    node_types_count: u32,
    warnings: Vec<String>,
    ws_connected: bool,
}

fn settings_for_app(app: &tauri::AppHandle) -> Result<crate::settings_store::AppSettings, String> {
    let (store, defaults, _) = settings_context(app)?;
    store.load(&defaults).map_err(|error| error.to_string())
}

fn runtime_client(settings: &crate::settings_store::AppSettings) -> Result<ComfyApiClient, String> {
    ComfyApiClient::new(&settings.comfy_host, settings.comfy_port)
}

fn runtime_paths_are_valid(settings: &crate::settings_store::AppSettings) -> bool {
    if settings.runtime_mode != "external" || settings.external_comfy_path.trim().is_empty() {
        return false;
    }
    let root = PathBuf::from(&settings.external_comfy_path);
    let main = root.join("main.py");
    let python = root.join(".venv").join("Scripts").join("python.exe");
    [main, python].iter().all(|path| {
        fs::symlink_metadata(path)
            .map(|metadata| !is_reparse_point(&metadata) && metadata.is_file())
            .unwrap_or(false)
    })
}

fn configured_runtime_paths(
    settings: &crate::settings_store::AppSettings,
) -> Result<(PathBuf, PathBuf, PathBuf), String> {
    if settings.runtime_mode != "external" {
        return Err(
            "The native slice currently supports the configured external ComfyUI runtime only."
                .into(),
        );
    }
    let root = canonicalize_existing_path(&PathBuf::from(&settings.external_comfy_path))
        .map_err(|error| format!("Configured ComfyUI directory is unavailable: {error}"))?;
    let main = canonicalize_existing_path(&root.join("main.py"))
        .map_err(|error| format!("ComfyUI main.py is unavailable: {error}"))?;
    let python = canonicalize_existing_path(&root.join(".venv").join("Scripts").join("python.exe"))
        .map_err(|error| format!("ComfyUI virtual-environment Python is unavailable: {error}"))?;
    if !main.starts_with(&root) || !python.starts_with(&root) {
        return Err("ComfyUI runtime files must remain within the configured installation.".into());
    }
    if !main.is_file() || !python.is_file() {
        return Err("Configured ComfyUI runtime files are not regular files.".into());
    }
    Ok((root, main, python))
}

fn process_snapshot(process: &RuntimeProcess) -> Result<(Option<u32>, bool), String> {
    let mut child = process
        .0
        .lock()
        .map_err(|_| "The native runtime process state is unavailable.".to_string())?;
    let Some(current) = child.as_mut() else {
        return Ok((None, false));
    };
    match current
        .try_wait()
        .map_err(|error| format!("Could not inspect the owned ComfyUI process: {error}"))?
    {
        Some(_) => {
            *child = None;
            Ok((None, false))
        }
        None => Ok((Some(current.id()), true)),
    }
}

async fn make_runtime_state(
    app: &tauri::AppHandle,
    process: &RuntimeProcess,
) -> Result<RuntimeState, String> {
    let settings = settings_for_app(app)?;
    let (managed_pid, managed_owned) = process_snapshot(process)?;
    let configured_path = settings.external_comfy_path.trim();
    let detected_external_paths = if runtime_paths_are_valid(&settings) {
        vec![configured_path.to_owned()]
    } else {
        Vec::new()
    };
    let client = runtime_client(&settings)?;
    let stats = client.get_system_stats().await;
    let (status, stats, last_error) = match stats {
        Ok(stats) => ("connected", Some(stats), None),
        Err(error) => ("disconnected", None, Some(error)),
    };
    let (comfy_version, python_version, pytorch_version, devices) = stats
        .map(|stats| {
            (
                stats.comfy_version,
                stats.python_version,
                stats.pytorch_version,
                stats.devices,
            )
        })
        .unwrap_or((None, None, None, Vec::new()));
    let is_configured_path_valid = runtime_paths_are_valid(&settings);
    Ok(RuntimeState {
        status,
        mode: settings.runtime_mode.clone(),
        api_url: format!("http://{}:{}", settings.comfy_host, settings.comfy_port),
        comfy_version,
        python_version,
        pytorch_version,
        managed_pid,
        managed_owned,
        detected_external_paths,
        installed_managed_path: None,
        is_configured_path_valid,
        last_error,
        devices,
        node_types_count: 0,
        warnings: Vec::new(),
        ws_connected: false,
    })
}

#[tauri::command]
pub(crate) async fn get_runtime_state(
    app: tauri::AppHandle,
    process: State<'_, RuntimeProcess>,
) -> Result<RuntimeState, String> {
    make_runtime_state(&app, process.inner()).await
}

#[tauri::command]
pub(crate) async fn test_runtime_connection(
    app: tauri::AppHandle,
    process: State<'_, RuntimeProcess>,
) -> Result<RuntimeState, String> {
    make_runtime_state(&app, process.inner()).await
}

async fn start_runtime_inner(
    app: &tauri::AppHandle,
    process: &RuntimeProcess,
) -> Result<RuntimeState, String> {
    let settings = settings_for_app(app)?;
    let client = runtime_client(&settings)?;
    if client.get_system_stats().await.is_ok() {
        return make_runtime_state(app, process).await;
    }

    let (root, main, python) = configured_runtime_paths(&settings)?;
    {
        let mut current = process
            .0
            .lock()
            .map_err(|_| "The native runtime process state is unavailable.".to_string())?;
        if let Some(child) = current.as_mut() {
            if child
                .try_wait()
                .map_err(|error| format!("Could not inspect the owned ComfyUI process: {error}"))?
                .is_none()
            {
                return Err("Kirea's ComfyUI process is already starting.".into());
            }
            *current = None;
        }
        let mut command = Command::new(python);
        command
            .arg(main)
            .arg("--listen")
            .arg(&settings.comfy_host)
            .arg("--port")
            .arg(settings.comfy_port.to_string())
            .current_dir(root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        *current = Some(
            command
                .spawn()
                .map_err(|error| format!("Could not start configured ComfyUI: {error}"))?,
        );
    }

    for _ in 0..60 {
        if client.get_system_stats().await.is_ok() {
            return make_runtime_state(app, process).await;
        }
        let (pid, owned) = process_snapshot(process)?;
        if !owned || pid.is_none() {
            return Err(
                "The configured ComfyUI process exited before its API became ready.".into(),
            );
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    Err("ComfyUI did not become ready within 60 seconds.".into())
}

pub(crate) async fn start_runtime_on_startup(
    app: tauri::AppHandle,
    process: RuntimeProcess,
) -> Result<RuntimeState, String> {
    start_runtime_inner(&app, &process).await
}

#[tauri::command]
pub(crate) async fn start_runtime(
    app: tauri::AppHandle,
    process: State<'_, RuntimeProcess>,
) -> Result<RuntimeState, String> {
    start_runtime_inner(&app, process.inner()).await
}

#[tauri::command]
pub(crate) async fn stop_runtime(
    app: tauri::AppHandle,
    process: State<'_, RuntimeProcess>,
) -> Result<RuntimeState, String> {
    {
        let mut child = process
            .0
            .lock()
            .map_err(|_| "The native runtime process state is unavailable.".to_string())?;
        let Some(mut owned) = child.take() else {
            return Err(
                "ComfyUI is not owned by Kirea; externally launched processes are left untouched."
                    .into(),
            );
        };
        if owned
            .try_wait()
            .map_err(|error| format!("Could not inspect the owned ComfyUI process: {error}"))?
            .is_none()
        {
            owned
                .kill()
                .map_err(|error| format!("Could not stop Kirea's ComfyUI process: {error}"))?;
            owned
                .wait()
                .map_err(|error| format!("Could not confirm ComfyUI shutdown: {error}"))?;
        }
    }
    make_runtime_state(&app, process.inner()).await
}

pub(crate) fn stop_owned_runtime(process: &RuntimeProcess) {
    if let Ok(mut child) = process.0.lock() {
        if let Some(mut child) = child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[tauri::command]
pub(crate) async fn get_comfy_create_support(
    app: tauri::AppHandle,
) -> Result<serde_json::Value, String> {
    let settings = settings_for_app(&app)?;
    let client = runtime_client(&settings)?;
    let (samplers, schedulers) = client.get_samplers_and_schedulers().await?;
    let checkpoints = client.list_checkpoints().await?;
    let profile = crate::resolve_legacy_user_data_dir()?;
    let parent = profile
        .parent()
        .ok_or_else(|| "The Kirea profile has no parent directory.".to_string())?;
    let database = SettingsStore::legacy_database_path(parent);
    let connection = Connection::open_with_flags(
        database,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| format!("Could not open the existing Kirea database: {error}"))?;
    let mut statement = connection
        .prepare(
            "SELECT id, name, relative_path, file_path, category, architecture, size_bytes,
                    sha256, source_root, is_duplicate, duplicate_of, is_incomplete,
                    compatible_workflows_json, license, description, installed, last_seen_at
             FROM models WHERE installed = 1 AND category = 'checkpoint'",
        )
        .map_err(|error| format!("Could not read installed checkpoint records: {error}"))?;
    let recorded_models = statement
        .query_map([], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, String>(0)?,
                "name": row.get::<_, String>(1)?,
                "relativePath": row.get::<_, String>(2)?,
                "filePath": row.get::<_, String>(3)?,
                "category": row.get::<_, String>(4)?,
                "architecture": row.get::<_, String>(5)?,
                "sizeBytes": row.get::<_, i64>(6)?,
                "sha256": row.get::<_, Option<String>>(7)?,
                "sourceRoot": row.get::<_, String>(8)?,
                "isDuplicate": row.get::<_, bool>(9)?,
                "duplicateOf": row.get::<_, Option<String>>(10)?,
                "isIncomplete": row.get::<_, bool>(11)?,
                "compatibleWorkflows": serde_json::from_str::<Vec<String>>(
                    &row.get::<_, String>(12)?
                ).unwrap_or_default(),
                "license": row.get::<_, Option<String>>(13)?,
                "description": row.get::<_, Option<String>>(14)?,
                "installed": row.get::<_, bool>(15)?,
                "lastSeenAt": row.get::<_, String>(16)?,
                "metadata": null,
                "discovery": null
            }))
        })
        .map_err(|error| format!("Could not query installed checkpoint records: {error}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Could not map installed checkpoint records: {error}"))?;
    let models = checkpoints
        .iter()
        .filter_map(|checkpoint| {
            recorded_models
                .iter()
                .find(|model| {
                    model["relativePath"].as_str() == Some(checkpoint.as_str())
                        || PathBuf::from(model["relativePath"].as_str().unwrap_or_default())
                            .file_name()
                            .and_then(|name| name.to_str())
                            == PathBuf::from(checkpoint)
                                .file_name()
                                .and_then(|name| name.to_str())
                })
                .cloned()
                .map(|mut model| {
                    model["relativePath"] = serde_json::json!(checkpoint);
                    model
                })
        })
        .collect::<Vec<_>>();
    if models.is_empty() && !checkpoints.is_empty() {
        return Err(
            "ComfyUI has checkpoints that are not registered in the existing Kirea model catalog."
                .into(),
        );
    }
    Ok(json!({
        "checkpoints": checkpoints,
        "models": models,
        "samplers": samplers,
        "schedulers": schedulers
    }))
}
