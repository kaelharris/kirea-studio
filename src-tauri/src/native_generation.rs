use crate::comfy_client::ComfyApiClient;
use crate::path_safety::canonicalize_existing_path;
use crate::settings_store::SettingsStore;
use crate::{resolve_legacy_user_data_dir, settings_context};
use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use rusqlite::{params, Connection, OpenFlags};
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{Emitter, State};
use tokio_tungstenite::tungstenite::Message;

const WORKFLOW_ID: &str = "t2i_sdxl_base";
const WORKFLOW_VERSION: &str = "1.0.0";
const MAX_PROMPT_CHARS: usize = 10_000;
const MAX_NEGATIVE_PROMPT_CHARS: usize = 5_000;
const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

fn decode_preview_frame(frame: &[u8]) -> Option<(&'static str, &[u8])> {
    if frame.len() < 11 || frame.len() > MAX_IMAGE_BYTES {
        return None;
    }

    let event_type = u32::from_be_bytes(frame.get(..4)?.try_into().ok()?);
    if !matches!(event_type, 1 | 2) {
        return None;
    }

    let image_type = u32::from_be_bytes(frame.get(4..8)?.try_into().ok()?);
    let image = frame.get(8..)?;
    let (mime, signature) = match image_type {
        1 => ("image/jpeg", b"\xff\xd8\xff".as_slice()),
        2 => ("image/png", b"\x89PNG\r\n\x1a\n".as_slice()),
        _ => return None,
    };

    image.starts_with(signature).then_some((mime, image))
}

#[derive(Clone, Default)]
pub(crate) struct ActiveGenerations(Arc<Mutex<std::collections::HashMap<String, String>>>);

fn open_profile_database() -> Result<Connection, String> {
    let profile = resolve_legacy_user_data_dir()?;
    let parent = profile
        .parent()
        .ok_or_else(|| "The Kirea profile has no parent directory.".to_string())?;
    let path = SettingsStore::legacy_database_path(parent);
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| format!("Could not open the existing Kirea database: {error}"))?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|error| format!("Could not configure the Kirea database: {error}"))?;
    connection
        .execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(|error| format!("Could not configure the Kirea database: {error}"))?;
    Ok(connection)
}

fn parse_json(raw: String) -> Value {
    serde_json::from_str(&raw).unwrap_or(Value::Null)
}

fn list_workspace_data(connection: &Connection) -> Result<Value, String> {
    let mut jobs_statement = connection
        .prepare(
            "SELECT id, prompt_id, status, error_kind, error_message, prompt, negative_prompt,
                    checkpoint, workflow_id, workflow_version, mode, settings_json, progress_step,
                    progress_max, current_node, output_paths_json, submitted_at, started_at,
                    completed_at, batch_index, batch_total
             FROM generation_jobs ORDER BY submitted_at DESC LIMIT 150",
        )
        .map_err(|error| format!("Could not read generation history: {error}"))?;
    let jobs = jobs_statement
        .query_map([], |row| {
            let settings: String = row.get(11)?;
            let output_paths: String = row.get(15)?;
            Ok(json!({
                "id": row.get::<_, String>(0)?,
                "promptId": row.get::<_, Option<String>>(1)?,
                "status": row.get::<_, String>(2)?,
                "errorKind": row.get::<_, String>(3)?,
                "errorMessage": row.get::<_, Option<String>>(4)?,
                "prompt": row.get::<_, String>(5)?,
                "negativePrompt": row.get::<_, String>(6)?,
                "checkpoint": row.get::<_, String>(7)?,
                "workflowId": row.get::<_, String>(8)?,
                "workflowVersion": row.get::<_, String>(9)?,
                "mode": row.get::<_, String>(10)?,
                "settings": parse_json(settings),
                "progressStep": row.get::<_, i64>(12)?,
                "progressMax": row.get::<_, i64>(13)?,
                "currentNode": row.get::<_, Option<String>>(14)?,
                "previewDataUrl": Value::Null,
                "outputPaths": parse_json(output_paths),
                "submittedAt": row.get::<_, String>(16)?,
                "startedAt": row.get::<_, Option<String>>(17)?,
                "completedAt": row.get::<_, Option<String>>(18)?,
                "batchIndex": row.get::<_, i64>(19)?,
                "batchTotal": row.get::<_, i64>(20)?,
                "characterId": Value::Null,
                "loraRecipeId": Value::Null,
                "storyId": Value::Null,
                "storySceneId": Value::Null,
                "startupInterrupted": false
            }))
        })
        .map_err(|error| format!("Could not query generation history: {error}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Could not map generation history: {error}"))?;

    let mut images_statement = connection
        .prepare(
            "SELECT id, job_id, file_path, file_name, format, width, height, size_bytes, prompt,
                    negative_prompt, seed, checkpoint, loras_json, workflow_id, sampler, scheduler,
                    steps, cfg, denoise, mode, favorite, tags_json, collection_id, created_at
             FROM generated_images ORDER BY created_at DESC LIMIT 150",
        )
        .map_err(|error| format!("Could not read the image library: {error}"))?;
    let images = images_statement
        .query_map([], |row| {
            Ok(json!({
                "id": row.get::<_, String>(0)?,
                "jobId": row.get::<_, String>(1)?,
                "filePath": row.get::<_, String>(2)?,
                "fileName": row.get::<_, String>(3)?,
                "format": row.get::<_, String>(4)?,
                "width": row.get::<_, i64>(5)?,
                "height": row.get::<_, i64>(6)?,
                "sizeBytes": row.get::<_, i64>(7)?,
                "prompt": row.get::<_, String>(8)?,
                "negativePrompt": row.get::<_, String>(9)?,
                "seed": row.get::<_, i64>(10)?,
                "checkpoint": row.get::<_, String>(11)?,
                "loras": parse_json(row.get::<_, String>(12)?),
                "workflowId": row.get::<_, String>(13)?,
                "sampler": row.get::<_, String>(14)?,
                "scheduler": row.get::<_, String>(15)?,
                "steps": row.get::<_, i64>(16)?,
                "cfg": row.get::<_, f64>(17)?,
                "denoise": row.get::<_, f64>(18)?,
                "mode": row.get::<_, String>(19)?,
                "favorite": row.get::<_, bool>(20)?,
                "tags": parse_json(row.get::<_, String>(21)?),
                "collectionId": row.get::<_, Option<String>>(22)?,
                "createdAt": row.get::<_, String>(23)?
            }))
        })
        .map_err(|error| format!("Could not query the image library: {error}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Could not map the image library: {error}"))?;
    Ok(json!({ "jobs": jobs, "images": images }))
}

#[tauri::command]
pub(crate) fn get_native_create_data() -> Result<Value, String> {
    let connection = open_profile_database()?;
    list_workspace_data(&connection)
}

#[tauri::command]
pub(crate) fn toggle_native_image_favorite(id: String) -> Result<Option<Value>, String> {
    if id.is_empty() || id.len() > 128 {
        return Err("Image ID is invalid.".into());
    }
    let connection = open_profile_database()?;
    let changed = connection
        .execute(
            "UPDATE generated_images SET favorite = CASE WHEN favorite = 1 THEN 0 ELSE 1 END WHERE id = ?1",
            [&id],
        )
        .map_err(|error| format!("Could not update image favorite: {error}"))?;
    if changed == 0 {
        return Ok(None);
    }
    let data = list_workspace_data(&connection)?;
    Ok(data["images"]
        .as_array()
        .and_then(|images| images.iter().find(|image| image["id"] == id))
        .cloned())
}

fn required_string<'a>(value: &'a Value, key: &str, max_chars: usize) -> Result<&'a str, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty() && text.chars().count() <= max_chars)
        .ok_or_else(|| format!("Generation field '{key}' is missing or invalid."))
}

fn bounded_integer(value: &Value, key: &str, minimum: u64, maximum: u64) -> Result<u64, String> {
    value
        .get(key)
        .and_then(Value::as_u64)
        .filter(|number| (minimum..=maximum).contains(number))
        .ok_or_else(|| format!("Generation field '{key}' must be between {minimum} and {maximum}."))
}

fn validate_txt2img_request(
    request: &Value,
    checkpoints: &[String],
    samplers: &[String],
    schedulers: &[String],
) -> Result<(Value, u64), String> {
    if request.get("mode").and_then(Value::as_str) != Some("txt2img")
        || request.get("workflowId").and_then(Value::as_str) != Some(WORKFLOW_ID)
    {
        return Err(
            "The native Create slice supports the existing text-to-image workflow only.".into(),
        );
    }
    let prompt = required_string(request, "prompt", MAX_PROMPT_CHARS)?;
    if prompt.trim().is_empty() {
        return Err("Enter a prompt before generating.".into());
    }
    if request
        .get("negativePrompt")
        .and_then(Value::as_str)
        .is_none_or(|value| value.chars().count() > MAX_NEGATIVE_PROMPT_CHARS)
    {
        return Err("Negative prompt must be 5000 characters or fewer.".into());
    }
    let checkpoint = required_string(request, "checkpoint", 255)?;
    if !checkpoints.iter().any(|candidate| candidate == checkpoint) {
        return Err(
            "The selected checkpoint is not available in the connected ComfyUI runtime.".into(),
        );
    }
    let width = bounded_integer(request, "width", 64, 2048)?;
    let height = bounded_integer(request, "height", 64, 2048)?;
    if width % 8 != 0 || height % 8 != 0 {
        return Err("Image width and height must be multiples of 8.".into());
    }
    bounded_integer(request, "steps", 1, 50)?;
    request
        .get("cfg")
        .and_then(Value::as_f64)
        .filter(|cfg| (1.0..=20.0).contains(cfg))
        .ok_or_else(|| "CFG must be between 1 and 20.".to_string())?;
    let sampler = required_string(request, "sampler", 64)?;
    if !samplers.iter().any(|candidate| candidate == sampler) {
        return Err(
            "The selected sampler is not supported by the connected ComfyUI runtime.".into(),
        );
    }
    let scheduler = required_string(request, "scheduler", 64)?;
    if !schedulers.iter().any(|candidate| candidate == scheduler) {
        return Err(
            "The selected scheduler is not supported by the connected ComfyUI runtime.".into(),
        );
    }
    if request.get("batchCount").and_then(Value::as_u64) != Some(1)
        || request.get("batchSize").and_then(Value::as_u64) != Some(1)
        || request
            .get("loras")
            .and_then(Value::as_array)
            .is_none_or(|loras| !loras.is_empty())
        || request
            .get("inputImagePath")
            .is_some_and(|path| !path.is_null())
        || request
            .get("hiresFix")
            .is_some_and(|config| config.get("enabled").and_then(Value::as_bool) == Some(true))
        || request.get("outputFormat").and_then(Value::as_str) != Some("png")
    {
        return Err("This native slice currently requires one PNG text-to-image output without LoRAs or high-resolution fix.".into());
    }

    let mut normalized = request.clone();
    let seed = if request.get("randomSeed").and_then(Value::as_bool) == Some(true) {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| format!("System clock is invalid: {error}"))?
            .as_nanos() as u64;
        (timestamp ^ NEXT_ID.fetch_add(1, Ordering::Relaxed)) & i64::MAX as u64
    } else {
        request
            .get("seed")
            .and_then(Value::as_u64)
            .filter(|seed| *seed <= i64::MAX as u64)
            .ok_or_else(|| "Seed must be an integer between 0 and 2^63-1.".to_string())?
    };
    if let Some(object) = normalized.as_object_mut() {
        object.insert("seed".into(), json!(seed));
        object.insert("randomSeed".into(), json!(false));
    }
    Ok((normalized, seed))
}

fn build_txt2img_graph(request: &Value, seed: u64) -> Value {
    json!({
        "1": {
            "class_type": "CheckpointLoaderSimple",
            "inputs": { "ckpt_name": request["checkpoint"] }
        },
        "2": {
            "class_type": "CLIPTextEncode",
            "inputs": { "text": request["prompt"], "clip": ["1", 1] }
        },
        "3": {
            "class_type": "CLIPTextEncode",
            "inputs": { "text": request["negativePrompt"], "clip": ["1", 1] }
        },
        "4": {
            "class_type": "EmptyLatentImage",
            "inputs": {
                "width": request["width"],
                "height": request["height"],
                "batch_size": 1
            }
        },
        "5": {
            "class_type": "KSampler",
            "inputs": {
                "seed": seed,
                "steps": request["steps"],
                "cfg": request["cfg"],
                "sampler_name": request["sampler"],
                "scheduler": request["scheduler"],
                "denoise": 1.0,
                "model": ["1", 0],
                "positive": ["2", 0],
                "negative": ["3", 0],
                "latent_image": ["4", 0]
            }
        },
        "6": {
            "class_type": "VAEDecode",
            "inputs": { "samples": ["5", 0], "vae": ["1", 2] }
        },
        "7": {
            "class_type": "SaveImage",
            "inputs": { "filename_prefix": "Kirea", "images": ["6", 0] }
        }
    })
}

fn job_id() -> String {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    format!(
        "kirea-{timestamp}-{}",
        NEXT_ID.fetch_add(1, Ordering::Relaxed)
    )
}

fn create_job_value(id: &str, prompt_id: Option<&str>, request: &Value, status: &str) -> Value {
    let submitted_at = chrono_like_now();
    json!({
        "id": id,
        "promptId": prompt_id,
        "status": status,
        "errorKind": "NONE",
        "errorMessage": null,
        "prompt": request["prompt"],
        "negativePrompt": request["negativePrompt"],
        "checkpoint": request["checkpoint"],
        "workflowId": WORKFLOW_ID,
        "workflowVersion": WORKFLOW_VERSION,
        "mode": "txt2img",
        "settings": request,
        "progressStep": 0,
        "progressMax": request["steps"],
        "currentNode": null,
        "previewDataUrl": null,
        "outputPaths": [],
        "submittedAt": submitted_at,
        "startedAt": null,
        "completedAt": null,
        "batchIndex": 1,
        "batchTotal": 1
    })
}

fn chrono_like_now() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".into())
}

fn persist_job(connection: &Connection, job: &Value) -> Result<(), String> {
    let settings = serde_json::to_string(&job["settings"])
        .map_err(|error| format!("Could not serialize generation settings: {error}"))?;
    let output_paths = serde_json::to_string(&job["outputPaths"])
        .map_err(|error| format!("Could not serialize generation outputs: {error}"))?;
    connection.execute(
        "INSERT INTO generation_jobs (
            id, prompt_id, status, error_kind, error_message, prompt, negative_prompt,
            checkpoint, workflow_id, workflow_version, mode, settings_json, progress_step,
            progress_max, current_node, output_paths_json, submitted_at, started_at,
            completed_at, batch_index, batch_total
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)
         ON CONFLICT(id) DO UPDATE SET
            prompt_id = excluded.prompt_id,
            status = excluded.status,
            error_kind = excluded.error_kind,
            error_message = excluded.error_message,
            settings_json = excluded.settings_json,
            progress_step = excluded.progress_step,
            progress_max = excluded.progress_max,
            current_node = excluded.current_node,
            output_paths_json = excluded.output_paths_json,
            started_at = COALESCE(generation_jobs.started_at, excluded.started_at),
            completed_at = excluded.completed_at",
        params![
            job["id"].as_str(),
            job["promptId"].as_str(),
            job["status"].as_str(),
            job["errorKind"].as_str(),
            job["errorMessage"].as_str(),
            job["prompt"].as_str(),
            job["negativePrompt"].as_str(),
            job["checkpoint"].as_str(),
            job["workflowId"].as_str(),
            job["workflowVersion"].as_str(),
            job["mode"].as_str(),
            settings,
            job["progressStep"].as_i64(),
            job["progressMax"].as_i64(),
            job["currentNode"].as_str(),
            output_paths,
            job["submittedAt"].as_str(),
            job["startedAt"].as_str(),
            job["completedAt"].as_str(),
            1,
            1
        ],
    )
    .map_err(|error| format!("Could not persist generation status: {error}"))?;
    Ok(())
}

fn output_directory(settings: &crate::settings_store::AppSettings) -> Result<PathBuf, String> {
    if settings.output_directory.trim().is_empty() {
        return Err("The Kirea output directory is not configured.".into());
    }
    let directory = PathBuf::from(&settings.output_directory);
    if !directory.is_absolute()
        || directory
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return Err("The Kirea output directory must be an absolute path.".into());
    }
    let mut existing = directory.as_path();
    while !existing.exists() {
        existing = existing
            .parent()
            .ok_or_else(|| "The Kirea output directory has no existing parent.".to_string())?;
    }
    let existing_root = canonicalize_existing_path(existing)
        .map_err(|error| format!("The Kirea output directory is unsafe: {error}"))?;
    if !existing_root.is_dir() {
        return Err("The Kirea output directory parent is not a directory.".into());
    }
    fs::create_dir_all(&directory)
        .map_err(|error| format!("Could not create the Kirea output directory: {error}"))?;
    let canonical = canonicalize_existing_path(&directory)
        .map_err(|error| format!("The Kirea output directory is unsafe: {error}"))?;
    if !canonical.is_dir() {
        return Err("The Kirea output path is not a directory.".into());
    }
    Ok(canonical)
}

fn png_dimensions(bytes: &[u8]) -> Result<(u32, u32), String> {
    if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" || &bytes[12..16] != b"IHDR" {
        return Err("ComfyUI output is not a valid PNG image.".into());
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().expect("four-byte PNG width"));
    let height = u32::from_be_bytes(bytes[20..24].try_into().expect("four-byte PNG height"));
    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err("ComfyUI output has invalid dimensions.".into());
    }
    Ok((width, height))
}

fn save_png(
    settings: &crate::settings_store::AppSettings,
    job: &Value,
    filename: &str,
    bytes: &[u8],
) -> Result<Value, String> {
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("Generated PNG exceeds the 64 MiB image limit.".into());
    }
    let (width, height) = png_dimensions(bytes)?;
    let directory = output_directory(settings)?;
    let path = directory.join(filename);
    let temp_path = directory.join(format!(".{filename}.tmp"));
    let mut temp = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp_path)
        .map_err(|error| format!("Could not create a temporary output file: {error}"))?;
    if let Err(error) = temp.write_all(bytes).and_then(|_| temp.sync_all()) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("Could not persist generated PNG: {error}"));
    }
    drop(temp);
    if let Err(error) = fs::rename(&temp_path, &path) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("Could not finalize generated PNG: {error}"));
    }
    let file_path = path.to_string_lossy().into_owned();
    let created_at = chrono_like_now();
    let connection = open_profile_database()?;
    if let Err(error) = connection.execute(
        "INSERT INTO generated_images (
            id, job_id, file_path, file_name, format, width, height, size_bytes, prompt,
            negative_prompt, seed, checkpoint, loras_json, workflow_id, sampler, scheduler,
            steps, cfg, denoise, mode, favorite, tags_json, collection_id, created_at
         ) VALUES (?1, ?2, ?3, ?4, 'png', ?5, ?6, ?7, ?8, ?9, ?10, ?11, '[]', ?12, ?13, ?14, ?15, ?16, 1.0, 'txt2img', 0, '[]', NULL, ?17)",
        params![
            format!("image-{}", job["id"].as_str().unwrap_or_default()),
            job["id"].as_str(),
            file_path,
            filename,
            i64::from(width),
            i64::from(height),
            bytes.len() as i64,
            job["prompt"].as_str(),
            job["negativePrompt"].as_str(),
            job["settings"]["seed"].as_i64(),
            job["checkpoint"].as_str(),
            job["workflowId"].as_str(),
            job["settings"]["sampler"].as_str(),
            job["settings"]["scheduler"].as_str(),
            job["settings"]["steps"].as_i64(),
            job["settings"]["cfg"].as_f64(),
            created_at
        ],
    ) {
        let _ = fs::remove_file(&path);
        return Err(format!(
            "Could not register generated image in the Kirea library: {error}"
        ));
    }
    Ok(json!({
        "id": format!("image-{}", job["id"].as_str().unwrap_or_default()),
        "jobId": job["id"],
        "filePath": file_path,
        "fileName": filename,
        "format": "png",
        "width": width,
        "height": height,
        "sizeBytes": bytes.len(),
        "prompt": job["prompt"],
        "negativePrompt": job["negativePrompt"],
        "seed": job["settings"]["seed"],
        "checkpoint": job["checkpoint"],
        "loras": [],
        "workflowId": job["workflowId"],
        "sampler": job["settings"]["sampler"],
        "scheduler": job["settings"]["scheduler"],
        "steps": job["settings"]["steps"],
        "cfg": job["settings"]["cfg"],
        "denoise": 1.0,
        "mode": "txt2img",
        "favorite": false,
        "tags": [],
        "collectionId": null,
        "createdAt": created_at
    }))
}

fn entry_for_prompt(history: &Value, prompt_id: &str) -> Option<Value> {
    history.get(prompt_id).cloned().or_else(|| {
        if history.get("prompt_id").and_then(Value::as_str) == Some(prompt_id) {
            Some(history.clone())
        } else {
            None
        }
    })
}

fn output_references(entry: &Value) -> Vec<(String, String, String)> {
    entry
        .get("outputs")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|outputs| outputs.values())
        .filter_map(|output| output.get("images").and_then(Value::as_array))
        .flatten()
        .filter_map(|image| {
            Some((
                image.get("filename")?.as_str()?.to_owned(),
                image
                    .get("subfolder")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                image
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("output")
                    .to_owned(),
            ))
        })
        .collect()
}

fn emit_update(app: &tauri::AppHandle, job: &Value, image: Option<Value>) {
    let _ = app.emit(
        "native-generation-update",
        json!({ "job": job, "image": image }),
    );
}

fn set_job_status(job: &mut Value, status: &str, error: Option<&str>) {
    job["status"] = json!(status);
    job["errorKind"] = json!(if error.is_some() {
        "RUNTIME_CRASH"
    } else {
        "NONE"
    });
    job["errorMessage"] = error.map_or(Value::Null, |message| json!(message));
    if status == "RUNNING" && job["startedAt"].is_null() {
        job["startedAt"] = json!(chrono_like_now());
    }
    if matches!(status, "COMPLETED" | "FAILED" | "CANCELLED") {
        job["completedAt"] = json!(chrono_like_now());
        job["currentNode"] = Value::Null;
    }
}

async fn finish_from_history(
    app: &tauri::AppHandle,
    client: &ComfyApiClient,
    job: &mut Value,
    settings: &crate::settings_store::AppSettings,
    prompt_id: &str,
) -> Result<bool, String> {
    let history = client.get_history(prompt_id).await?;
    let Some(entry) = entry_for_prompt(&history, prompt_id) else {
        return Ok(false);
    };
    let outputs = output_references(&entry);
    if outputs.is_empty() {
        return Ok(false);
    }
    set_job_status(job, "PROCESSING_OUTPUT", None);
    let connection = open_profile_database()?;
    persist_job(&connection, job)?;
    emit_update(app, job, None);

    let (filename, subfolder, output_type) = outputs[0].clone();
    let bytes = client
        .fetch_output(&filename, &subfolder, &output_type)
        .await?;
    let persisted_name = format!("Kirea-{}.png", job["id"].as_str().unwrap_or_default());
    let image = save_png(settings, job, &persisted_name, &bytes)?;
    job["outputPaths"] = json!([image["filePath"]]);
    set_job_status(job, "COMPLETED", None);
    persist_job(&connection, job)?;
    emit_update(app, job, Some(image));
    Ok(true)
}

struct GenerationWatch {
    app: tauri::AppHandle,
    client: ComfyApiClient,
    settings: crate::settings_store::AppSettings,
    job_id: String,
    prompt_id: String,
    job: Value,
    socket: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    active: ActiveGenerations,
}

impl GenerationWatch {
    async fn run(self) {
        let Self {
            app,
            client,
            settings,
            job_id,
            prompt_id,
            mut job,
            socket,
            active,
        } = self;
        let connection = match open_profile_database() {
            Ok(connection) => connection,
            Err(error) => {
                eprintln!("Kirea generation watcher could not open the database: {error}");
                return;
            }
        };
        let mut socket = Some(socket);
        let mut ticker = tokio::time::interval(Duration::from_secs(2));
        loop {
            let message = tokio::select! {
                message = async {
                    match socket.as_mut() {
                        Some(socket) => socket.next().await,
                        None => futures_util::future::pending().await,
                    }
                } => message,
                _ = ticker.tick() => {
                    match finish_from_history(&app, &client, &mut job, &settings, &prompt_id).await {
                        Ok(true) => break,
                        Ok(false) => {},
                        Err(error) => {
                            eprintln!("Kirea generation history check failed: {error}");
                        }
                    }
                    continue;
                }
            };
            let Some(message) = message else {
                socket = None;
                continue;
            };
            match message {
                Ok(Message::Binary(data)) => {
                    let Some((mime, preview)) = decode_preview_frame(&data) else {
                        continue;
                    };
                    job["previewDataUrl"] = json!(format!(
                        "data:{mime};base64,{}",
                        base64::engine::general_purpose::STANDARD.encode(preview)
                    ));
                    emit_update(&app, &job, None);
                }
                Ok(Message::Text(text)) => {
                    let Ok(event) = serde_json::from_str::<Value>(text.as_ref()) else {
                        continue;
                    };
                    let event_type = event
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let data = &event["data"];
                    if data
                        .get("prompt_id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| id != prompt_id)
                    {
                        continue;
                    }
                    match event_type {
                        "execution_start" => set_job_status(&mut job, "RUNNING", None),
                        "progress" => {
                            if let Some(value) = data.get("value").and_then(Value::as_i64) {
                                job["progressStep"] = json!(value);
                            }
                            if let Some(max) = data.get("max").and_then(Value::as_i64) {
                                job["progressMax"] = json!(max);
                            }
                            set_job_status(&mut job, "RUNNING", None);
                        }
                        "executing" => {
                            job["currentNode"] = data.get("node").cloned().unwrap_or(Value::Null);
                            set_job_status(&mut job, "RUNNING", None);
                        }
                        "execution_error" => {
                            let error = data
                                .get("exception_message")
                                .and_then(Value::as_str)
                                .unwrap_or("ComfyUI reported a generation error.");
                            set_job_status(&mut job, "FAILED", Some(error));
                            if let Err(persist_error) = persist_job(&connection, &job) {
                                eprintln!("Could not persist failed generation: {persist_error}");
                            }
                            emit_update(&app, &job, None);
                            break;
                        }
                        "execution_interrupted" => {
                            set_job_status(&mut job, "CANCELLED", None);
                            if let Err(persist_error) = persist_job(&connection, &job) {
                                eprintln!(
                                    "Could not persist cancelled generation: {persist_error}"
                                );
                            }
                            emit_update(&app, &job, None);
                            break;
                        }
                        "execution_success" => {
                            let _ =
                                finish_from_history(&app, &client, &mut job, &settings, &prompt_id)
                                    .await;
                            if job["status"] == "COMPLETED" {
                                break;
                            }
                        }
                        _ => {}
                    }
                    if let Err(error) = persist_job(&connection, &job) {
                        eprintln!("Could not persist generation progress: {error}");
                    }
                    emit_update(&app, &job, None);
                }
                Ok(Message::Close(_)) | Err(_) => {
                    socket = None;
                }
                Ok(Message::Ping(payload)) => {
                    if let Some(socket) = socket.as_mut() {
                        let _ = socket.send(Message::Pong(payload)).await;
                    }
                }
                _ => {}
            }
        }
        if let Ok(mut active) = active.0.lock() {
            active.remove(&job_id);
        };
    }
}

#[tauri::command]
pub(crate) async fn submit_generation(
    app: tauri::AppHandle,
    request: Value,
    active: State<'_, ActiveGenerations>,
) -> Result<Vec<Value>, String> {
    let (store, defaults, _) = settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let client = ComfyApiClient::new(&settings.comfy_host, settings.comfy_port)?;
    let (samplers, schedulers) = client.get_samplers_and_schedulers().await?;
    let checkpoints = client.list_checkpoints().await?;
    let (request, seed) = validate_txt2img_request(&request, &checkpoints, &samplers, &schedulers)?;
    let job_id = job_id();
    let client_id = format!("kirea-client-{job_id}");
    let websocket_url = client.websocket_url(&client_id);
    let (socket, _) = tokio_tungstenite::connect_async(websocket_url.as_str())
        .await
        .map_err(|error| format!("Could not connect to ComfyUI progress stream: {error}"))?;
    let graph = build_txt2img_graph(&request, seed);
    let prompt_id = client.submit_prompt(&graph, &client_id).await?;
    let job = create_job_value(&job_id, Some(&prompt_id), &request, "QUEUED");
    let connection = open_profile_database()?;
    persist_job(&connection, &job)?;
    emit_update(&app, &job, None);
    {
        let mut active = active
            .0
            .lock()
            .map_err(|_| "The active generation registry is unavailable.".to_string())?;
        active.insert(job_id.clone(), prompt_id.clone());
    }
    let watcher_app = app.clone();
    let watcher_client = client.clone();
    let watcher_settings = settings.clone();
    let watcher_active = active.inner().clone();
    let watcher_job_id = job_id.clone();
    tokio::spawn(async move {
        GenerationWatch {
            app: watcher_app,
            client: watcher_client,
            settings: watcher_settings,
            job_id: watcher_job_id,
            prompt_id,
            job,
            socket,
            active: watcher_active,
        }
        .run()
        .await;
    });
    Ok(vec![create_job_value(&job_id, None, &request, "QUEUED")])
}

#[tauri::command]
pub(crate) async fn cancel_generation(
    app: tauri::AppHandle,
    job_id: String,
    active: State<'_, ActiveGenerations>,
) -> Result<bool, String> {
    if job_id.is_empty() || job_id.len() > 128 {
        return Err("Generation job ID is invalid.".into());
    }
    let prompt_id = active
        .0
        .lock()
        .map_err(|_| "The active generation registry is unavailable.".to_string())?
        .get(&job_id)
        .cloned();
    let Some(prompt_id) = prompt_id else {
        return Ok(false);
    };
    let (store, defaults, _) = settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let client = ComfyApiClient::new(&settings.comfy_host, settings.comfy_port)?;
    client.interrupt_prompt(&prompt_id).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::{
        build_txt2img_graph, decode_preview_frame, png_dimensions, validate_txt2img_request,
    };
    use serde_json::json;

    fn request() -> serde_json::Value {
        json!({
            "workflowId": "t2i_sdxl_base",
            "mode": "txt2img",
            "prompt": "A watercolor landscape at sunrise",
            "negativePrompt": "blurry",
            "checkpoint": "NovaCartoonILV6.safetensors",
            "width": 1024,
            "height": 1024,
            "steps": 24,
            "cfg": 6.5,
            "sampler": "dpmpp_2m",
            "scheduler": "karras",
            "seed": 42,
            "randomSeed": false,
            "batchCount": 1,
            "batchSize": 1,
            "outputFormat": "png",
            "inputImagePath": null,
            "loras": [],
            "hiresFix": { "enabled": false }
        })
    }

    #[test]
    fn accepts_the_supported_text_to_image_request_and_builds_comfy_graph() {
        let (validated, seed) = validate_txt2img_request(
            &request(),
            &["NovaCartoonILV6.safetensors".into()],
            &["dpmpp_2m".into()],
            &["karras".into()],
        )
        .expect("valid T2I request");
        let graph = build_txt2img_graph(&validated, seed);

        assert_eq!(seed, 42);
        assert_eq!(graph["1"]["class_type"], "CheckpointLoaderSimple");
        assert_eq!(
            graph["1"]["inputs"]["ckpt_name"],
            "NovaCartoonILV6.safetensors"
        );
        assert_eq!(graph["5"]["class_type"], "KSampler");
        assert_eq!(graph["5"]["inputs"]["seed"], 42);
        assert_eq!(graph["7"]["class_type"], "SaveImage");
    }

    #[test]
    fn rejects_generation_modes_or_models_outside_the_native_slice() {
        let mut unsupported_mode = request();
        unsupported_mode["mode"] = json!("img2img");
        assert!(validate_txt2img_request(
            &unsupported_mode,
            &["NovaCartoonILV6.safetensors".into()],
            &["dpmpp_2m".into()],
            &["karras".into()],
        )
        .is_err());

        assert!(validate_txt2img_request(
            &request(),
            &["DifferentCheckpoint.safetensors".into()],
            &["dpmpp_2m".into()],
            &["karras".into()],
        )
        .is_err());
    }

    #[test]
    fn validates_png_output_header_before_persistence() {
        let mut png_header = [0_u8; 24];
        png_header[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        png_header[12..16].copy_from_slice(b"IHDR");
        png_header[16..20].copy_from_slice(&1024_u32.to_be_bytes());
        png_header[20..24].copy_from_slice(&768_u32.to_be_bytes());
        assert_eq!(
            png_dimensions(&png_header).expect("valid PNG header"),
            (1024, 768)
        );
        assert!(png_dimensions(b"not a PNG").is_err());
    }

    #[test]
    fn decodes_comfyui_preview_frame_headers() {
        let mut frame = [0_u8, 0, 0, 2, 0, 0, 0, 1].to_vec();
        frame.extend_from_slice(b"\xff\xd8\xffjpeg-data");

        let (mime, image) = decode_preview_frame(&frame).expect("valid ComfyUI preview");
        assert_eq!(mime, "image/jpeg");
        assert_eq!(image, b"\xff\xd8\xffjpeg-data");
    }
}
