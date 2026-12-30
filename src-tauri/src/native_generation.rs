use crate::comfy_client::ComfyApiClient;
use crate::image_export::save_generated_image;
use crate::library_store::get_image_by_id_from_db;
use crate::model_vault::{list_models_from_db, open_vault_db};
use crate::native_runtime::{
    discover_existing_comfy_paths, resolve_comfy_install_layout, start_runtime_on_startup,
    RuntimeProcess,
};
use crate::path_safety::canonicalize_existing_path;
use crate::settings_context;
use crate::workflow_graph::{
    build_comfy_prompt_graph, get_video_spec, get_workflow_spec, resolve_video_frame_count,
    validate_generation_request, ValidationIssue,
};
use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{Emitter, Manager, State};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio_tungstenite::tungstenite::Message;

const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;
const GENERATION_TIMEOUT: Duration = Duration::from_secs(15 * 60);
static NEXT_SEED_SEQ: AtomicU64 = AtomicU64::new(1);

fn chrono_now() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".into())
}

fn next_random_seed_u32() -> i64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let seq = NEXT_SEED_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut z = nanos ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    i64::from((z & 0xFFFF_FFFF) as u32)
}

fn short_id(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let seq = NEXT_SEED_SEQ.fetch_add(1, Ordering::Relaxed);
    let mixed = nanos.wrapping_add(seq.wrapping_mul(0x517C_C1B7_2722_0A95));
    format!("{prefix}_{:012x}", mixed & 0xFFFF_FFFF_FFFF)
}

fn parse_json_or(raw: &str, fallback: Value) -> Value {
    serde_json::from_str(raw).unwrap_or(fallback)
}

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

#[derive(Default)]
pub(crate) struct GenerationOrchestrator {
    sender: Mutex<Option<UnboundedSender<String>>>,
    cancelled_ids: Arc<Mutex<HashSet<String>>>,
    deleted_ids: Arc<Mutex<HashSet<String>>>,
    active_job_id: Arc<Mutex<Option<String>>>,
    active_prompt_id: Arc<Mutex<Option<String>>>,
    pending_ids: Arc<Mutex<Vec<String>>>,
}

impl GenerationOrchestrator {
    fn ensure_sender(
        &self,
        app: &tauri::AppHandle,
        process: RuntimeProcess,
    ) -> UnboundedSender<String> {
        let mut guard = self.sender.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(ref tx) = *guard {
            if !tx.is_closed() {
                return tx.clone();
            }
        }
        let (tx, rx) = mpsc::unbounded_channel();
        let worker_ctx = WorkerContext {
            app: app.clone(),
            process,
            cancelled_ids: Arc::clone(&self.cancelled_ids),
            deleted_ids: Arc::clone(&self.deleted_ids),
            active_job_id: Arc::clone(&self.active_job_id),
            active_prompt_id: Arc::clone(&self.active_prompt_id),
            pending_ids: Arc::clone(&self.pending_ids),
        };
        tauri::async_runtime::spawn(async move {
            worker_loop(worker_ctx, rx).await;
        });
        *guard = Some(tx.clone());
        tx
    }

    fn is_deleted(&self, job_id: &str) -> bool {
        self.deleted_ids
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .contains(job_id)
    }
}

struct WorkerContext {
    app: tauri::AppHandle,
    process: RuntimeProcess,
    cancelled_ids: Arc<Mutex<HashSet<String>>>,
    deleted_ids: Arc<Mutex<HashSet<String>>>,
    active_job_id: Arc<Mutex<Option<String>>>,
    active_prompt_id: Arc<Mutex<Option<String>>>,
    pending_ids: Arc<Mutex<Vec<String>>>,
}

impl WorkerContext {
    fn is_cancelled(&self, job_id: &str) -> bool {
        self.cancelled_ids
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .contains(job_id)
    }

    fn is_deleted(&self, job_id: &str) -> bool {
        self.deleted_ids
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .contains(job_id)
    }

    fn set_active(&self, job_id: Option<String>, prompt_id: Option<String>) {
        *self.active_job_id.lock().unwrap_or_else(|p| p.into_inner()) = job_id;
        *self
            .active_prompt_id
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = prompt_id;
    }

    fn remove_pending(&self, job_id: &str) {
        let mut pending = self.pending_ids.lock().unwrap_or_else(|p| p.into_inner());
        pending.retain(|id| id != job_id);
    }
}

pub(crate) fn reconcile_startup_interrupted_jobs(app: &tauri::AppHandle) {
    let Ok(connection) = open_vault_db() else {
        return;
    };
    let now = chrono_now();
    let updated = connection.execute(
        "UPDATE generation_jobs
         SET status = 'FAILED',
             error_kind = 'INTERRUPTED_RESTART',
             error_message = 'Job was interrupted because the application restarted before completion.',
             completed_at = COALESCE(completed_at, ?1),
             current_node = NULL,
             startup_interrupted = 1
         WHERE status IN ('IDLE', 'LOCAL_QUEUED', 'PREPARING', 'SUBMITTING', 'QUEUED', 'RUNNING', 'PROCESSING_OUTPUT')",
        params![now],
    );
    if let Ok(count) = updated {
        if count > 0 {
            if let Ok(jobs) = list_jobs_from_db(&connection) {
                for job in jobs {
                    if job.get("startupInterrupted").and_then(Value::as_bool) == Some(true) {
                        let _ = app.emit("job-updated", job);
                    }
                }
            }
        }
    }
}

fn map_job_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let settings_raw: String = row.get(11)?;
    let output_paths_raw: String = row.get(15)?;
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
        "settings": parse_json_or(&settings_raw, json!({})),
        "progressStep": row.get::<_, i64>(12)?,
        "progressMax": row.get::<_, i64>(13)?,
        "currentNode": row.get::<_, Option<String>>(14)?,
        "previewDataUrl": Value::Null,
        "outputPaths": parse_json_or(&output_paths_raw, json!([])),
        "submittedAt": row.get::<_, String>(16)?,
        "startedAt": row.get::<_, Option<String>>(17)?,
        "completedAt": row.get::<_, Option<String>>(18)?,
        "batchIndex": row.get::<_, i64>(19)?,
        "batchTotal": row.get::<_, i64>(20)?,
        "characterId": row.get::<_, Option<String>>(21)?,
        "loraRecipeId": row.get::<_, Option<String>>(22)?,
        "storyId": row.get::<_, Option<String>>(23)?,
        "storySceneId": row.get::<_, Option<String>>(24)?,
        "startupInterrupted": row.get::<_, i64>(25)? != 0
    }))
}

fn get_job_from_db(connection: &Connection, job_id: &str) -> Result<Option<Value>, String> {
    connection
        .query_row(
            "SELECT id, prompt_id, status, error_kind, error_message, prompt, negative_prompt,
                    checkpoint, workflow_id, workflow_version, mode, settings_json,
                    progress_step, progress_max, current_node, output_paths_json,
                    submitted_at, started_at, completed_at, batch_index, batch_total,
                    character_id, lora_recipe_id, story_id, story_scene_id, startup_interrupted
             FROM generation_jobs WHERE id = ?1",
            params![job_id],
            map_job_row,
        )
        .optional()
        .map_err(|error| format!("Could not read generation job: {error}"))
}

fn list_jobs_from_db(connection: &Connection) -> Result<Vec<Value>, String> {
    let mut stmt = connection
        .prepare(
            "SELECT id, prompt_id, status, error_kind, error_message, prompt, negative_prompt,
                    checkpoint, workflow_id, workflow_version, mode, settings_json,
                    progress_step, progress_max, current_node, output_paths_json,
                    submitted_at, started_at, completed_at, batch_index, batch_total,
                    character_id, lora_recipe_id, story_id, story_scene_id, startup_interrupted
             FROM generation_jobs ORDER BY submitted_at DESC LIMIT 200",
        )
        .map_err(|error| format!("Could not query generation jobs: {error}"))?;
    let rows = stmt
        .query_map([], map_job_row)
        .map_err(|error| format!("Could not map generation jobs: {error}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Could not collect generation jobs: {error}"))?;
    Ok(rows)
}

fn upsert_job_in_db(connection: &Connection, job: &Value) -> Result<(), String> {
    let settings_json = serde_json::to_string(&job["settings"]).unwrap_or_else(|_| "{}".into());
    let output_paths_json =
        serde_json::to_string(&job["outputPaths"]).unwrap_or_else(|_| "[]".into());
    connection
        .execute(
            "INSERT INTO generation_jobs (
                id, prompt_id, status, error_kind, error_message, prompt, negative_prompt,
                checkpoint, workflow_id, workflow_version, mode, settings_json,
                progress_step, progress_max, current_node, output_paths_json,
                submitted_at, started_at, completed_at, batch_index, batch_total,
                character_id, lora_recipe_id, story_id, story_scene_id, startup_interrupted
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
                ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26
             )
             ON CONFLICT(id) DO UPDATE SET
                prompt_id = excluded.prompt_id,
                status = CASE
                    WHEN generation_jobs.status = 'COMPLETED' THEN 'COMPLETED'
                    ELSE excluded.status
                END,
                error_kind = CASE
                    WHEN generation_jobs.status = 'COMPLETED' THEN 'NONE'
                    ELSE excluded.error_kind
                END,
                error_message = CASE
                    WHEN generation_jobs.status = 'COMPLETED' THEN NULL
                    ELSE excluded.error_message
                END,
                progress_step = CASE
                    WHEN generation_jobs.status = 'COMPLETED' THEN generation_jobs.progress_step
                    ELSE excluded.progress_step
                END,
                progress_max = CASE
                    WHEN generation_jobs.status = 'COMPLETED' THEN generation_jobs.progress_max
                    ELSE excluded.progress_max
                END,
                current_node = CASE
                    WHEN generation_jobs.status = 'COMPLETED' THEN NULL
                    ELSE excluded.current_node
                END,
                output_paths_json = CASE
                    WHEN generation_jobs.status = 'COMPLETED' AND excluded.output_paths_json = '[]'
                        THEN generation_jobs.output_paths_json
                    ELSE excluded.output_paths_json
                END,
                started_at = COALESCE(generation_jobs.started_at, excluded.started_at),
                completed_at = COALESCE(generation_jobs.completed_at, excluded.completed_at),
                character_id = COALESCE(excluded.character_id, generation_jobs.character_id),
                lora_recipe_id = COALESCE(excluded.lora_recipe_id, generation_jobs.lora_recipe_id),
                story_id = COALESCE(excluded.story_id, generation_jobs.story_id),
                story_scene_id = COALESCE(excluded.story_scene_id, generation_jobs.story_scene_id),
                startup_interrupted = MAX(generation_jobs.startup_interrupted, excluded.startup_interrupted)",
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
                settings_json,
                job["progressStep"].as_i64().unwrap_or(0),
                job["progressMax"].as_i64().unwrap_or(1),
                job["currentNode"].as_str(),
                output_paths_json,
                job["submittedAt"].as_str(),
                job["startedAt"].as_str(),
                job["completedAt"].as_str(),
                job["batchIndex"].as_i64().unwrap_or(1),
                job["batchTotal"].as_i64().unwrap_or(1),
                job["characterId"].as_str(),
                job["loraRecipeId"].as_str(),
                job["storyId"].as_str(),
                job["storySceneId"].as_str(),
                if job["startupInterrupted"].as_bool() == Some(true) {
                    1_i64
                } else {
                    0_i64
                }
            ],
        )
        .map_err(|error| format!("Could not persist generation job: {error}"))?;
    crate::story_store::sync_story_scene_from_job(connection, job);
    Ok(())
}

fn describe_graph_node_phase(graph: &Value, node_id: &str) -> String {
    let class_type = graph
        .get(node_id)
        .and_then(|n| n.get("class_type"))
        .and_then(Value::as_str)
        .unwrap_or(node_id);
    match class_type {
        "UNETLoader" | "CheckpointLoaderSimple" | "DiffusionModelLoader" => {
            "Loading diffusion model".into()
        }
        "CLIPLoader" | "DualCLIPLoader" => "Loading text encoder".into(),
        "VAELoader" => "Loading VAE".into(),
        "CLIPTextEncode" => "Encoding prompt".into(),
        "KSampler" | "KSamplerAdvanced" | "SamplerCustomAdvanced" => "Sampling".into(),
        "VAEDecode" => "Decoding image".into(),
        "SaveImage" | "SaveVideo" => "Saving output".into(),
        other => other.to_string(),
    }
}

fn queue_contains_prompt(queue: &Value, prompt_id: &str) -> bool {
    let check_list = |key: &str| {
        queue
            .get(key)
            .and_then(Value::as_array)
            .is_some_and(|items| {
                items.iter().any(|entry| {
                    entry
                        .get(1)
                        .and_then(Value::as_str)
                        .is_some_and(|id| id == prompt_id)
                })
            })
    };
    check_list("queue_running") || check_list("queue_pending")
}

fn classify_comfy_error(message: &str) -> &'static str {
    let lower = message.to_ascii_lowercase();
    if lower.contains("out of memory") || lower.contains("cuda error") || lower.contains("vram") {
        "VRAM_OOM"
    } else if lower.contains("missing_node")
        || lower.contains("does not exist")
        || lower.contains("unknown node")
    {
        "VALIDATION_FAILED"
    } else if lower.contains("cancel") || lower.contains("interrupt") {
        "CANCELLED"
    } else {
        "RUNTIME_CRASH"
    }
}

fn classify_image_operation(mode: &str, workflow_id: &str) -> &'static str {
    let haystack = workflow_id.to_ascii_lowercase();
    if haystack.contains("moss") {
        if haystack.contains("edit") {
            "image_edit"
        } else {
            "moss_image"
        }
    } else if haystack.contains("outpaint") || haystack.contains("inpaint") {
        "inpaint"
    } else if haystack.contains("face")
        || haystack.contains("gfpgan")
        || haystack.contains("codeformer")
    {
        "face_restore"
    } else if haystack.contains("background")
        || haystack.contains("rembg")
        || haystack.contains("rmbg")
        || haystack.contains("birefnet")
    {
        "background_remove"
    } else if haystack.contains("edit")
        || haystack.contains("kontext")
        || haystack.contains("instruct")
    {
        "image_edit"
    } else if mode == "upscale" || haystack.contains("upscale") {
        "upscale"
    } else if mode == "img2img" {
        "img2img"
    } else {
        "txt2img"
    }
}

fn commit_job(app: &tauri::AppHandle, job: &Value, deleted_ids: &Arc<Mutex<HashSet<String>>>) {
    let Some(job_id) = job.get("id").and_then(Value::as_str) else {
        return;
    };
    if deleted_ids
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .contains(job_id)
    {
        return;
    }
    if let Ok(conn) = open_vault_db() {
        let _ = upsert_job_in_db(&conn, job);
    }
    let _ = app.emit("job-updated", job.clone());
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

fn extract_history_outputs(
    entry: &Value,
    preferred_node_id: &str,
) -> Vec<(String, String, String)> {
    let Some(outputs) = entry.get("outputs").and_then(Value::as_object) else {
        return Vec::new();
    };
    let collect_from_node = |node_val: &Value| -> Vec<(String, String, String)> {
        node_val
            .get("images")
            .and_then(Value::as_array)
            .into_iter()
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
    };

    let preferred = outputs
        .get(preferred_node_id)
        .map(collect_from_node)
        .unwrap_or_default();
    let all: Vec<(String, String, String)> = if !preferred.is_empty() {
        preferred
    } else {
        outputs.values().flat_map(collect_from_node).collect()
    };

    let final_outputs: Vec<_> = all
        .iter()
        .filter(|(_, _, t)| t == "output")
        .cloned()
        .collect();
    if !final_outputs.is_empty() {
        final_outputs
    } else {
        all.into_iter().filter(|(_, _, t)| t == "temp").collect()
    }
}

fn decode_mask_data_url(data_url: &str) -> Result<Vec<u8>, String> {
    let trimmed = data_url.trim();
    let raw_b64 = trimmed
        .split_once(";base64,")
        .map(|(_, rest)| rest)
        .unwrap_or(trimmed);
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(raw_b64)
        .map_err(|error| format!("Invalid mask image data URL: {error}"))?;
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return Err("Inpainting mask exceeds allowed image size.".into());
    }
    Ok(bytes)
}

fn read_validated_input_image(raw_path: &str) -> Result<(Vec<u8>, String, &'static str), String> {
    let canonical = canonicalize_existing_path(Path::new(raw_path))
        .map_err(|error| format!("Input image path '{raw_path}' is invalid: {error}"))?;
    let meta = fs::metadata(&canonical)
        .map_err(|error| format!("Could not read input image metadata: {error}"))?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_IMAGE_BYTES as u64 {
        return Err("Input image file must be a regular file under 64 MiB.".into());
    }
    let bytes =
        fs::read(&canonical).map_err(|error| format!("Could not read input image: {error}"))?;
    let ext = canonical
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let mime = match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "png" => "image/png",
        _ => "application/octet-stream",
    };
    let name = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("input.png")
        .to_string();
    Ok((bytes, name, mime))
}

fn record_completed_generation_tx(
    connection: &mut Connection,
    job: &Value,
    saved_images: &[Value],
    prompt_record: Option<(&str, &str, &str)>,
) -> Result<Vec<Value>, String> {
    let tx = connection
        .transaction()
        .map_err(|error| format!("Could not begin generation DB transaction: {error}"))?;

    let settings_json = serde_json::to_string(&job["settings"]).unwrap_or_else(|_| "{}".into());
    let output_paths_json =
        serde_json::to_string(&job["outputPaths"]).unwrap_or_else(|_| "[]".into());
    tx.execute(
        "UPDATE generation_jobs
         SET prompt_id = ?1,
             status = 'COMPLETED',
             error_kind = 'NONE',
             error_message = NULL,
             progress_step = ?2,
             progress_max = ?3,
             current_node = NULL,
             output_paths_json = ?4,
             settings_json = ?5,
             started_at = COALESCE(started_at, ?6),
             completed_at = ?7
         WHERE id = ?8",
        params![
            job["promptId"].as_str(),
            job["progressStep"].as_i64().unwrap_or(0),
            job["progressMax"].as_i64().unwrap_or(1),
            output_paths_json,
            settings_json,
            job["startedAt"].as_str(),
            job["completedAt"].as_str(),
            job["id"].as_str()
        ],
    )
    .map_err(|error| format!("Could not update completed generation job: {error}"))?;

    let mut inserted_ids = Vec::with_capacity(saved_images.len());
    for img in saved_images {
        let img_id = img["id"].as_str().unwrap_or_default().to_string();
        let source_path = img["sourceImagePath"].as_str();
        let parent_image_id: Option<String> = match source_path {
            Some(path) if !path.is_empty() => tx
                .query_row(
                    "SELECT id FROM generated_images WHERE file_path = ?1 LIMIT 1",
                    params![path],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|error| format!("Could not look up parent image: {error}"))?,
            _ => None,
        };

        let loras_json = serde_json::to_string(&img["loras"]).unwrap_or_else(|_| "[]".into());
        let tags_json = serde_json::to_string(&img["tags"]).unwrap_or_else(|_| "[]".into());
        tx.execute(
            "INSERT INTO generated_images (
                id, job_id, file_path, file_name, format, width, height, size_bytes,
                prompt, negative_prompt, seed, checkpoint, loras_json, workflow_id,
                sampler, scheduler, steps, cfg, denoise, mode, favorite, tags_json,
                collection_id, created_at, character_id, lora_recipe_id, story_id,
                story_scene_id, parent_image_id
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                ?9, ?10, ?11, ?12, ?13, ?14,
                ?15, ?16, ?17, ?18, ?19, ?20, 0, ?21,
                NULL, ?22, ?23, ?24, ?25, ?26, ?27
             )",
            params![
                img_id,
                img["jobId"].as_str(),
                img["filePath"].as_str(),
                img["fileName"].as_str(),
                img["format"].as_str(),
                img["width"].as_i64().unwrap_or(0),
                img["height"].as_i64().unwrap_or(0),
                img["sizeBytes"].as_i64().unwrap_or(0),
                img["prompt"].as_str().unwrap_or_default(),
                img["negativePrompt"].as_str().unwrap_or_default(),
                img["seed"].as_i64().unwrap_or(0),
                img["checkpoint"].as_str().unwrap_or_default(),
                loras_json,
                img["workflowId"].as_str().unwrap_or_default(),
                img["sampler"].as_str().unwrap_or_default(),
                img["scheduler"].as_str().unwrap_or_default(),
                img["steps"].as_i64().unwrap_or(0),
                img["cfg"].as_f64().unwrap_or(1.0),
                img["denoise"].as_f64().unwrap_or(1.0),
                img["mode"].as_str().unwrap_or("txt2img"),
                tags_json,
                img["createdAt"].as_str(),
                job["characterId"].as_str(),
                job["loraRecipeId"].as_str(),
                job["storyId"].as_str(),
                job["storySceneId"].as_str(),
                parent_image_id
            ],
        )
        .map_err(|error| format!("Could not insert generated image row: {error}"))?;

        let parent_seq: i64 = match parent_image_id {
            Some(ref pid) => tx
                .query_row(
                    "SELECT COALESCE(MAX(sequence), -1) FROM image_operations WHERE image_id = ?1",
                    params![pid],
                    |row| row.get(0),
                )
                .unwrap_or(-1),
            None => -1,
        };
        let op_id = short_id("op");
        let mode_str = img["mode"].as_str().unwrap_or("txt2img");
        let wf_id_str = img["workflowId"].as_str().unwrap_or_default();
        let op_kind = classify_image_operation(mode_str, wf_id_str);
        tx.execute(
            "INSERT INTO image_operations (
                id, image_id, sequence, operation, workflow_id, workflow_version,
                checkpoint, prompt, seed, parameters_json, parent_image_id, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                op_id,
                img_id,
                parent_seq + 1,
                op_kind,
                wf_id_str,
                job["workflowVersion"].as_str(),
                img["checkpoint"].as_str().unwrap_or_default(),
                img["prompt"].as_str().unwrap_or_default(),
                img["seed"].as_i64().unwrap_or(0),
                settings_json,
                parent_image_id,
                img["createdAt"].as_str()
            ],
        )
        .map_err(|error| format!("Could not insert image lineage operation: {error}"))?;

        inserted_ids.push(img_id);
    }

    if let Some((title, prompt_text, neg_text)) = prompt_record {
        if !prompt_text.trim().is_empty() {
            let existing: Option<(String, i64)> = tx
                .query_row(
                    "SELECT id, usage_count FROM prompts WHERE prompt = ?1 AND negative_prompt = ?2 LIMIT 1",
                    params![prompt_text, neg_text],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(|error| format!("Could not inspect prompt library: {error}"))?;
            let now = chrono_now();
            if let Some((pid, count)) = existing {
                tx.execute(
                    "UPDATE prompts SET usage_count = ?1, last_used_at = ?2 WHERE id = ?3",
                    params![count + 1, now, pid],
                )
                .map_err(|error| format!("Could not update prompt usage count: {error}"))?;
            } else {
                let pid = short_id("pr");
                tx.execute(
                    "INSERT INTO prompts (
                        id, title, prompt, negative_prompt, tags_json, favorite,
                        usage_count, last_used_at, created_at
                     ) VALUES (?1, ?2, ?3, ?4, '[]', 0, 1, ?5, ?6)",
                    params![pid, title, prompt_text, neg_text, now, now],
                )
                .map_err(|error| format!("Could not record prompt library entry: {error}"))?;
            }
        }
    }

    // Port of the story-scene tail of `recordCompletedGeneration` in
    // generations-repo.ts: auto-select the first image for the scene and bump
    // draft stories; the status flip itself goes through sync_story_scene_from_job.
    let scene_id = job["storySceneId"]
        .as_str()
        .or_else(|| job["settings"]["storySceneId"].as_str());
    let story_id = job["storyId"]
        .as_str()
        .or_else(|| job["settings"]["storyId"].as_str());
    if let (Some(scene_id), Some(first_image_id)) = (scene_id, inserted_ids.first()) {
        let now = chrono_now();
        tx.execute(
            "UPDATE story_scenes
             SET selected_image_id = COALESCE(selected_image_id, ?1), updated_at = ?2
             WHERE id = ?3",
            params![first_image_id, now, scene_id],
        )
        .map_err(|error| format!("Could not sync story scene image: {error}"))?;
        if let Some(story_id) = story_id {
            let _ = tx.execute(
                "UPDATE stories
                 SET status = CASE WHEN status = 'draft' THEN 'in_progress' ELSE status END,
                     updated_at = ?1
                 WHERE id = ?2",
                params![now, story_id],
            );
        }
    }
    crate::story_store::sync_story_scene_from_job(&tx, job);

    tx.commit()
        .map_err(|error| format!("Could not commit generation DB transaction: {error}"))?;

    let mut hydrated = Vec::with_capacity(inserted_ids.len());
    for img_id in inserted_ids {
        if let Some(record) = get_image_by_id_from_db(connection, &img_id)? {
            hydrated.push(record);
        }
    }
    Ok(hydrated)
}

pub(crate) fn detect_video_container(filename: &str) -> Option<&'static str> {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".mp4") || lower.ends_with(".m4v") {
        Some("mp4")
    } else if lower.ends_with(".webm") {
        Some("webm")
    } else {
        None
    }
}

pub(crate) fn collision_free_path(target: &std::path::Path) -> std::path::PathBuf {
    if !target.exists() {
        return target.to_path_buf();
    }
    let stem = target
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("kirea")
        .to_string();
    let ext = target.extension().and_then(|s| s.to_str()).unwrap_or("");
    let dir = target.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let mut counter = 1u32;
    loop {
        let candidate = if ext.is_empty() {
            dir.join(format!("{stem}-{counter}"))
        } else {
            dir.join(format!("{stem}-{counter}.{ext}"))
        };
        if !candidate.exists() {
            return candidate;
        }
        counter += 1;
    }
}

/// Port of `saveGeneratedVideo` in `src/main/videos/video-exporter.ts`.
#[allow(clippy::too_many_arguments)]
fn save_generated_video(
    bytes: &[u8],
    source_filename: &str,
    output_root: &str,
    meta: &Value,
    video_index: usize,
    created_at: &str,
) -> Result<Value, String> {
    if bytes.is_empty() {
        return Err("ComfyUI returned an empty video file.".into());
    }
    let container = detect_video_container(source_filename).ok_or_else(|| {
        format!("ComfyUI returned '{source_filename}', which is not an MP4 or WebM video.")
    })?;
    let date_folder = if created_at.len() >= 10 {
        &created_at[..10]
    } else {
        "1970-01-01"
    };
    let target_dir = Path::new(output_root).join(date_folder);
    fs::create_dir_all(&target_dir)
        .map_err(|error| format!("Could not create video output directory: {error}"))?;
    let stamp: String = chrono_now()
        .chars()
        .map(|c| if c == ':' || c == '.' { '-' } else { c })
        .take(19)
        .collect();
    let seed = meta.get("seed").and_then(Value::as_i64).unwrap_or(0);
    let base_name = format!("kirea_{stamp}_s{seed}_v{}.{container}", video_index + 1);
    let target_path = collision_free_path(&target_dir.join(base_name));
    fs::write(&target_path, bytes)
        .map_err(|error| format!("Could not save generated video: {error}"))?;
    let sidecar_path = format!("{}.json", target_path.display());
    let meta_text = serde_json::to_string_pretty(meta).unwrap_or_else(|_| "{}".into());
    fs::write(&sidecar_path, meta_text)
        .map_err(|error| format!("Could not save generated video metadata: {error}"))?;
    Ok(json!({
        "filePath": target_path.display().to_string(),
        "fileName": target_path.file_name().and_then(|s| s.to_str()).unwrap_or_default(),
        "container": container,
        "sizeBytes": bytes.len() as i64,
    }))
}

/// Port of `recordCompletedVideoTx` in `src/main/db/repos/generations-repo.ts`.
fn record_completed_video_tx(
    connection: &mut Connection,
    job: &Value,
    videos: &[Value],
    prompt_record: Option<(&str, &str, &str)>,
) -> Result<Vec<Value>, String> {
    let tx = connection
        .transaction()
        .map_err(|error| format!("Could not begin video DB transaction: {error}"))?;
    let settings_json = serde_json::to_string(&job["settings"]).unwrap_or_else(|_| "{}".into());
    let output_paths_json =
        serde_json::to_string(&job["outputPaths"]).unwrap_or_else(|_| "[]".into());
    tx.execute(
        "UPDATE generation_jobs
         SET prompt_id = ?1, status = 'COMPLETED', error_kind = 'NONE',
             error_message = NULL, progress_step = ?2, progress_max = ?3,
             current_node = NULL, output_paths_json = ?4, settings_json = ?5,
             started_at = COALESCE(started_at, ?6), completed_at = ?7
         WHERE id = ?8",
        params![
            job["promptId"].as_str(),
            job["progressStep"].as_i64().unwrap_or(0),
            job["progressMax"].as_i64().unwrap_or(1),
            output_paths_json,
            settings_json,
            job["startedAt"].as_str(),
            job["completedAt"].as_str(),
            job["id"].as_str()
        ],
    )
    .map_err(|error| format!("Could not update completed video job: {error}"))?;

    for video in videos {
        let loras_json = serde_json::to_string(&video["loras"]).unwrap_or_else(|_| "[]".into());
        let tags_json = serde_json::to_string(&video["tags"]).unwrap_or_else(|_| "[]".into());
        tx.execute(
            "INSERT INTO generated_videos (
                id, job_id, file_path, file_name, container, width, height, size_bytes,
                duration_seconds, fps, frame_count, prompt, negative_prompt, seed,
                checkpoint, loras_json, workflow_id, sampler, scheduler, steps, cfg,
                denoise, mode, favorite, tags_json, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, 0, ?24, ?25)",
            params![
                video["id"].as_str(),
                video["jobId"].as_str(),
                video["filePath"].as_str(),
                video["fileName"].as_str(),
                video["container"].as_str(),
                video["width"].as_i64().unwrap_or(0),
                video["height"].as_i64().unwrap_or(0),
                video["sizeBytes"].as_i64().unwrap_or(0),
                video["durationSeconds"].as_f64().unwrap_or(0.0),
                video["fps"].as_f64().unwrap_or(0.0),
                video["frameCount"].as_i64().unwrap_or(0),
                video["prompt"].as_str().unwrap_or_default(),
                video["negativePrompt"].as_str().unwrap_or_default(),
                video["seed"].as_i64().unwrap_or(0),
                video["checkpoint"].as_str().unwrap_or_default(),
                loras_json,
                video["workflowId"].as_str().unwrap_or_default(),
                video["sampler"].as_str().unwrap_or_default(),
                video["scheduler"].as_str().unwrap_or_default(),
                video["steps"].as_i64().unwrap_or(0),
                video["cfg"].as_f64().unwrap_or(1.0),
                video["denoise"].as_f64().unwrap_or(1.0),
                video["mode"].as_str().unwrap_or_default(),
                tags_json,
                video["createdAt"].as_str(),
            ],
        )
        .map_err(|error| format!("Could not insert generated video row: {error}"))?;
    }

    if let Some((title, prompt_text, neg_text)) = prompt_record {
        if !prompt_text.trim().is_empty() {
            let existing: Option<(String, i64)> = tx
                .query_row(
                    "SELECT id, usage_count FROM prompts WHERE prompt = ?1 AND negative_prompt = ?2 LIMIT 1",
                    params![prompt_text, neg_text],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(|error| format!("Could not inspect prompt library: {error}"))?;
            let now = chrono_now();
            if let Some((pid, count)) = existing {
                tx.execute(
                    "UPDATE prompts SET usage_count = ?1, last_used_at = ?2 WHERE id = ?3",
                    params![count + 1, now, pid],
                )
                .map_err(|error| format!("Could not update prompt usage count: {error}"))?;
            } else {
                let pid = short_id("pr");
                tx.execute(
                    "INSERT INTO prompts (
                        id, title, prompt, negative_prompt, tags_json, favorite,
                        usage_count, last_used_at, created_at
                     ) VALUES (?1, ?2, ?3, ?4, '[]', 0, 1, ?5, ?6)",
                    params![pid, title, prompt_text, neg_text, now, now],
                )
                .map_err(|error| format!("Could not record prompt library entry: {error}"))?;
            }
        }
    }

    tx.commit()
        .map_err(|error| format!("Could not commit video DB transaction: {error}"))?;
    Ok(videos.to_vec())
}

async fn worker_loop(ctx: WorkerContext, mut rx: UnboundedReceiver<String>) {
    while let Some(job_id) = rx.recv().await {
        ctx.remove_pending(&job_id);
        if ctx.is_deleted(&job_id) || ctx.is_cancelled(&job_id) {
            continue;
        }
        process_single_job(&ctx, &job_id).await;
        ctx.set_active(None, None);
    }
}

async fn process_single_job(ctx: &WorkerContext, job_id: &str) {
    let conn = match open_vault_db() {
        Ok(c) => c,
        Err(error) => {
            eprintln!("Generation worker could not open database: {error}");
            return;
        }
    };
    let Some(mut job) = (match get_job_from_db(&conn, job_id) {
        Ok(j) => j,
        Err(error) => {
            eprintln!("Generation worker could not read job {job_id}: {error}");
            return;
        }
    }) else {
        return;
    };

    let fail_job = |job: &mut Value, error_kind: &str, message: &str| {
        if ctx.is_deleted(job_id) {
            return;
        }
        job["status"] = json!(if error_kind == "CANCELLED" {
            "CANCELLED"
        } else {
            "FAILED"
        });
        job["errorKind"] = json!(error_kind);
        job["errorMessage"] = json!(message);
        job["currentNode"] = Value::Null;
        if job["completedAt"].is_null() {
            job["completedAt"] = json!(chrono_now());
        }
        commit_job(&ctx.app, job, &ctx.deleted_ids);
    };

    if ctx.is_cancelled(job_id) {
        fail_job(&mut job, "CANCELLED", "Cancelled by user.");
        return;
    }

    ctx.set_active(Some(job_id.to_string()), None);
    job["status"] = json!("PREPARING");
    commit_job(&ctx.app, &job, &ctx.deleted_ids);

    // Acquire centralized GPU workload lease so generation and LoRA training never collide.
    let mode_for_lease = job["mode"].as_str().unwrap_or("txt2img");
    let workload_kind = if matches!(mode_for_lease, "t2v" | "i2v") {
        crate::resource_engine::WorkloadKind::VideoGeneration
    } else {
        crate::resource_engine::WorkloadKind::ImageGeneration
    };
    let resource_engine = ctx
        .app
        .try_state::<crate::resource_engine::ResourceEngine>()
        .map(|s| s.inner().clone());
    let _workload_lease = if let Some(ref engine) = resource_engine {
        match engine
            .acquire_lease(workload_kind, job_id.to_string())
            .await
        {
            Ok(lease) => Some(lease),
            Err(error) => {
                fail_job(&mut job, "RUNTIME_CRASH", &error);
                return;
            }
        }
    } else {
        None
    };

    let (store, defaults, _) = match settings_context(&ctx.app) {
        Ok(ctx_tuple) => ctx_tuple,
        Err(error) => {
            fail_job(&mut job, "VALIDATION_FAILED", &error);
            return;
        }
    };
    let settings = match store.load(&defaults) {
        Ok(s) => s,
        Err(error) => {
            fail_job(&mut job, "VALIDATION_FAILED", &error.to_string());
            return;
        }
    };

    let client = match ComfyApiClient::new(&settings.comfy_host, settings.comfy_port) {
        Ok(c) => c,
        Err(error) => {
            fail_job(&mut job, "RUNTIME_CRASH", &error);
            return;
        }
    };

    if client.get_system_stats().await.is_err() {
        let configured_root = if !settings.external_comfy_path.trim().is_empty() {
            settings.external_comfy_path.clone()
        } else if !settings.managed_comfy_path.trim().is_empty() {
            settings.managed_comfy_path.clone()
        } else {
            discover_existing_comfy_paths()
                .into_iter()
                .next()
                .unwrap_or_default()
        };
        if resolve_comfy_install_layout(&configured_root).is_some() {
            if let Err(err) = start_runtime_on_startup(ctx.app.clone(), ctx.process.clone()).await {
                fail_job(
                    &mut job,
                    "RUNTIME_CRASH",
                    &format!("Could not auto-start ComfyUI runtime: {err}"),
                );
                return;
            }
        } else {
            fail_job(
                &mut job,
                "RUNTIME_CRASH",
                "ComfyUI runtime is not running and no valid ComfyUI path is configured.",
            );
            return;
        }
    }

    if ctx.is_cancelled(job_id) || ctx.is_deleted(job_id) {
        fail_job(&mut job, "CANCELLED", "Cancelled by user.");
        return;
    }

    let hw_pre = crate::hardware_stats::detect_hardware_stats_fresh(&[]).await;
    let comfy_already_running = crate::native_runtime::process_snapshot(&ctx.process)
        .ok()
        .is_some_and(|(pid, _)| pid.is_some());
    if let Some(warning) = crate::hardware_stats::build_external_vram_warning(
        hw_pre.vram_total_mb,
        hw_pre.vram_free_mb,
        hw_pre.vram_used_mb,
        comfy_already_running,
        &hw_pre.external_gpu_apps,
    ) {
        ctx.process.append_log(&format!("[vram-warn] {warning}"));
        let _ = ctx.app.emit(
            "resource-updated",
            json!({
                "reason": "external_vram_warning",
                "at": chrono_now(),
            }),
        );
    }

    job["status"] = json!("SUBMITTING");
    commit_job(&ctx.app, &job, &ctx.deleted_ids);

    let mode = job["mode"].as_str().unwrap_or("txt2img").to_string();
    let req = job["settings"].clone();
    let mut uploaded_input_name: Option<String> = None;
    let mut uploaded_mask_name: Option<String> = None;

    if matches!(mode.as_str(), "img2img" | "upscale" | "i2v") {
        let input_path = req
            .get("inputImagePath")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if input_path.is_empty() {
            fail_job(
                &mut job,
                "VALIDATION_FAILED",
                "Input image file is required for this workflow mode.",
            );
            return;
        }
        let (bytes, file_name, mime) = match read_validated_input_image(input_path) {
            Ok(v) => v,
            Err(error) => {
                fail_job(&mut job, "VALIDATION_FAILED", &error);
                return;
            }
        };
        uploaded_input_name = match client
            .upload_image_bytes(bytes, &file_name, mime, true)
            .await
        {
            Ok(name) => Some(name),
            Err(error) => {
                fail_job(&mut job, "VALIDATION_FAILED", &error);
                return;
            }
        };

        if let Some(mask_data_url) = req
            .get("maskDataUrl")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            let mask_bytes = match decode_mask_data_url(mask_data_url) {
                Ok(b) => b,
                Err(error) => {
                    fail_job(&mut job, "VALIDATION_FAILED", &error);
                    return;
                }
            };
            let mask_filename = format!("kirea_mask_{job_id}.png");
            uploaded_mask_name = match client
                .upload_image_bytes(mask_bytes, &mask_filename, "image/png", true)
                .await
            {
                Ok(name) => Some(name),
                Err(error) => {
                    fail_job(&mut job, "VALIDATION_FAILED", &error);
                    return;
                }
            };
        } else if let Some(mask_path) = req
            .get("maskPath")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            let (mask_bytes, mask_name, mask_mime) = match read_validated_input_image(mask_path) {
                Ok(v) => v,
                Err(error) => {
                    fail_job(&mut job, "VALIDATION_FAILED", &error);
                    return;
                }
            };
            uploaded_mask_name = match client
                .upload_image_bytes(mask_bytes, &mask_name, mask_mime, true)
                .await
            {
                Ok(name) => Some(name),
                Err(error) => {
                    fail_job(&mut job, "VALIDATION_FAILED", &error);
                    return;
                }
            };
        }
    }

    let upscaler_name = req
        .get("upscale")
        .and_then(|u| u.get("upscaler"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let hires_upscaler = req
        .get("hiresFix")
        .and_then(|h| h.get("upscaler"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let hires_enabled = req
        .get("hiresFix")
        .and_then(|h| h.get("enabled"))
        .and_then(Value::as_bool)
        == Some(true);
    let needs_upscale_node = (mode == "upscale" && upscaler_name != "lanczos")
        || (hires_enabled && !hires_upscaler.starts_with("latent_"));
    let supports_upscale_model = if needs_upscale_node {
        client.has_node("UpscaleModelLoader").await
    } else {
        true
    };

    let installed_models = match list_models_from_db(&conn, None) {
        Ok(m) => m,
        Err(error) => {
            fail_job(&mut job, "VALIDATION_FAILED", &error);
            return;
        }
    };

    if matches!(mode.as_str(), "t2v" | "i2v") {
        let workflow_id = job["workflowId"].as_str().unwrap_or_default();
        let is_ltx25 = matches!(workflow_id, "t2v_ltx25_distilled" | "i2v_ltx25_distilled");
        let required_nodes: &[&str] = if is_ltx25 && mode == "i2v" {
            &[
                "UNETLoader",
                "CLIPLoader",
                "LTXVPreprocess",
                "LTXVImgToVideoInplace",
                "LTXVEmptyLatentAudio",
                "LTXVConcatAVLatent",
                "LTXVSeparateAVLatent",
                "LTXVAudioVAEDecode",
                "SamplerCustomAdvanced",
                "VAEDecodeTiled",
                "CreateVideo",
                "SaveVideo",
            ]
        } else if is_ltx25 {
            &[
                "UNETLoader",
                "CLIPLoader",
                "LTXVEmptyLatentAudio",
                "LTXVConcatAVLatent",
                "LTXVSeparateAVLatent",
                "LTXVAudioVAEDecode",
                "SamplerCustomAdvanced",
                "VAEDecodeTiled",
                "CreateVideo",
                "SaveVideo",
            ]
        } else if mode == "i2v" {
            &["CreateVideo", "SaveVideo", "LTXVImgToVideo"]
        } else {
            &["CreateVideo", "SaveVideo"]
        };
        for node_class in required_nodes {
            if !client.has_node(node_class).await {
                let workflow_label = workflow_id.to_string();
                let message = format!(
                    "ComfyUI does not expose the '{node_class}' node required by '{workflow_label}'. Update ComfyUI to a version with native video nodes (0.3.30+)."
                );
                fail_job(&mut job, "VALIDATION_FAILED", &message);
                return;
            }
        }
    }

    let resolved_seed = req
        .get("seed")
        .and_then(Value::as_i64)
        .filter(|s| *s >= 0)
        .unwrap_or_else(next_random_seed_u32);
    let filename_prefix = format!("kirea_{job_id}");

    // Transparently remap mismatched Anima LoRAs (28 <-> 40 <-> 52 DiT blocks) into KIREA's
    // cache directory while leaving original `req` intact for Library/History provenance.
    let mut effective_req = req.clone();
    let ckpt_ref = effective_req
        .get("checkpoint")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let ckpt_rec = installed_models.iter().find(|m| {
        m.category != "lora"
            && (m.relative_path.eq_ignore_ascii_case(&ckpt_ref)
                || m.name.eq_ignore_ascii_case(&ckpt_ref))
    });
    let ckpt_is_anima = ckpt_rec
        .and_then(|m| {
            m.metadata
                .as_ref()
                .and_then(|md| md.architecture_override.as_deref())
                .or(Some(m.architecture.as_str()))
        })
        .map(|a| a.eq_ignore_ascii_case("anima"))
        .unwrap_or_else(|| {
            let wf = effective_req
                .get("workflowId")
                .and_then(Value::as_str)
                .unwrap_or_default();
            wf.to_ascii_lowercase().contains("anima")
        });
    if ckpt_is_anima {
        let target_blocks = crate::anima_lora_remap::infer_anima_checkpoint_blocks(
            ckpt_rec.map(|m| Path::new(m.file_path.as_str())),
            &ckpt_ref,
        );
        if let (Some(target_blocks), Ok(user_data_dir)) =
            (target_blocks, crate::resolve_legacy_user_data_dir())
        {
            let cache_dir = crate::anima_lora_remap::remapped_loras_dir(&user_data_dir);
            let mut pending_swaps: Vec<(
                usize,
                String,
                crate::anima_lora_remap::RemappedLoraResult,
            )> = Vec::new();
            if let Some(loras_arr) = effective_req.get("loras").and_then(Value::as_array) {
                for (idx, lora) in loras_arr.iter().enumerate() {
                    let orig_name = lora.get("name").and_then(Value::as_str).unwrap_or_default();
                    let Some(lora_rec) = installed_models.iter().find(|m| {
                        m.category == "lora"
                            && (m.relative_path.eq_ignore_ascii_case(orig_name)
                                || m.name.eq_ignore_ascii_case(orig_name))
                    }) else {
                        continue;
                    };
                    match crate::anima_lora_remap::ensure_remapped_anima_lora(
                        Path::new(&lora_rec.file_path),
                        target_blocks,
                        &cache_dir,
                    ) {
                        Ok(Some(res)) => pending_swaps.push((idx, orig_name.to_string(), res)),
                        Ok(None) => {}
                        Err(err) => ctx.process.append_log(&format!(
                            "[anima] Skipped auto-remap for '{orig_name}': {err}"
                        )),
                    }
                }
            }
            if !pending_swaps.is_empty() {
                let live_loras = client
                    .list_models_in_folder("loras")
                    .await
                    .unwrap_or_default();
                let mut warned_missing = false;
                if let Some(loras_mut) =
                    effective_req.get_mut("loras").and_then(Value::as_array_mut)
                {
                    for (idx, orig_name, res) in pending_swaps {
                        let matched_name = live_loras.iter().find(|candidate| {
                            let c_norm = candidate.replace('\\', "/");
                            c_norm.eq_ignore_ascii_case(&res.file_name)
                                || c_norm
                                    .rsplit('/')
                                    .next()
                                    .is_some_and(|leaf| leaf.eq_ignore_ascii_case(&res.file_name))
                        });
                        if let Some(live_name) = matched_name {
                            if let Some(slot) =
                                loras_mut.get_mut(idx).and_then(Value::as_object_mut)
                            {
                                slot.insert("name".into(), Value::String(live_name.clone()));
                            }
                            let cache_note = if res.from_cache { " (cached)" } else { "" };
                            ctx.process.append_log(&format!(
                                "[anima] Auto-remapped LoRA '{orig_name}' ({}-block -> {}-block){cache_note}.",
                                res.source_blocks, res.target_blocks
                            ));
                        } else if !warned_missing {
                            warned_missing = true;
                            ctx.process.append_log(
                                "[anima] Attached ComfyUI does not have KIREA's remapped-loras path registered; restart the Engine in System to enable automatic Anima LoRA block remapping.",
                            );
                        }
                    }
                }
            }
        }
    }

    let (spec, graph) = match build_comfy_prompt_graph(
        &effective_req,
        uploaded_input_name.as_deref(),
        uploaded_mask_name.as_deref(),
        &installed_models,
        &filename_prefix,
        resolved_seed,
        supports_upscale_model,
    ) {
        Ok(built) => built,
        Err(error) => {
            fail_job(&mut job, "VALIDATION_FAILED", &error);
            return;
        }
    };

    let checkpoint_name = req
        .get("checkpoint")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let incoming_model_bytes: u64 = installed_models
        .iter()
        .find(|m| {
            m.relative_path.eq_ignore_ascii_case(&checkpoint_name)
                || m.name.eq_ignore_ascii_case(&checkpoint_name)
        })
        .map(|m| m.size_bytes)
        .unwrap_or(0);
    let (_, res_cfg) = crate::resource_engine::ResourceConfig::from_settings(&settings, 0);
    let mut is_heavy_model = false;
    if let Some(ref engine) = resource_engine {
        if let Ok((_reason, heavy)) = engine
            .prepare_for_workload(
                &ctx.app,
                &ctx.process,
                &settings,
                Some(&client),
                Some(&checkpoint_name),
                incoming_model_bytes,
                false,
            )
            .await
        {
            is_heavy_model = heavy;
        }
    }

    let client_id = format!("kirea-tauri-{job_id}");
    let mut prompt_id = String::new();
    let mut completed_attempt = false;

    for attempt in 0..2_u8 {
        if ctx.is_cancelled(job_id) || ctx.is_deleted(job_id) {
            fail_job(&mut job, "CANCELLED", "Cancelled by user.");
            return;
        }
        let ws_stream =
            match tokio_tungstenite::connect_async(client.websocket_url(&client_id).as_str()).await
            {
                Ok((socket, _)) => Some(socket),
                Err(error) => {
                    eprintln!("Warning: ComfyUI WebSocket preview stream unavailable: {error}");
                    None
                }
            };

        prompt_id = match client.submit_prompt(&graph, &client_id).await {
            Ok(id) => id,
            Err(error) => {
                let kind = classify_comfy_error(&error);
                if kind == "VRAM_OOM"
                    && attempt == 0
                    && res_cfg.oom_auto_retry
                    && !ctx.is_cancelled(job_id)
                {
                    if let Some(ref engine) = resource_engine {
                        engine.record_oom_recovery().await;
                    }
                    ctx.process.append_log(
                        "[resource] VRAM OOM on submit — reclaiming memory and retrying once.",
                    );
                    let _ = client.free_memory(true, true).await;
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    continue;
                }
                fail_job(&mut job, kind, &error);
                return;
            }
        };

        if let Some(ref engine) = resource_engine {
            engine
                .record_model_resident(&checkpoint_name, incoming_model_bytes)
                .await;
        }

        ctx.set_active(Some(job_id.to_string()), Some(prompt_id.clone()));
        job["promptId"] = json!(prompt_id);
        job["status"] = json!("QUEUED");
        if let Some(obj) = job.get_mut("settings").and_then(Value::as_object_mut) {
            obj.insert("seed".into(), json!(resolved_seed));
            obj.insert("randomSeed".into(), json!(false));
        }
        commit_job(&ctx.app, &job, &ctx.deleted_ids);

        // Wait for ComfyUI execution via WS + periodic /history & /queue fallback
        let mut socket = ws_stream;
        let mut poll_tick = tokio::time::interval(Duration::from_millis(1200));
        let deadline = tokio::time::Instant::now()
            + if matches!(job["mode"].as_str(), Some("t2v" | "i2v")) {
                Duration::from_secs(45 * 60)
            } else {
                GENERATION_TIMEOUT
            };
        let mut retry_after_oom = false;
        let mut stage_started_at = tokio::time::Instant::now();
        let mut last_ws_activity = tokio::time::Instant::now();
        let mut last_heartbeat_at = tokio::time::Instant::now();
        let mut last_queue_check_at = tokio::time::Instant::now();
        let mut missing_from_queue_strikes: u8 = 0;
        let mut active_phase_label: Option<String> = None;

        loop {
            if ctx.is_deleted(job_id) {
                return;
            }
            if ctx.is_cancelled(job_id) {
                let _ = client.interrupt_prompt(&prompt_id).await;
                let _ = client
                    .delete_queue_items(std::slice::from_ref(&prompt_id))
                    .await;
                let _ = client.free_memory(is_heavy_model, true).await;
                fail_job(&mut job, "CANCELLED", "Cancelled by user.");
                return;
            }

            let ws_or_poll = tokio::select! {
                _ = tokio::time::sleep_until(deadline) => {
                    fail_job(&mut job, "RUNTIME_CRASH", "Generation timed out waiting for ComfyUI.");
                    return;
                }
                _ = poll_tick.tick() => {
                    if let Ok(history) = client.get_history(&prompt_id).await {
                        if let Some(entry) = entry_for_prompt(&history, &prompt_id) {
                            let status_str = entry
                                .pointer("/status/status_str")
                                .and_then(Value::as_str)
                                .unwrap_or_default();
                            if status_str == "error" {
                                let details = entry
                                    .pointer("/status/messages")
                                    .map(|m| m.to_string())
                                    .unwrap_or_else(|| "ComfyUI reported execution error.".into());
                                let kind = classify_comfy_error(&details);
                                if kind == "VRAM_OOM"
                                    && attempt == 0
                                    && res_cfg.oom_auto_retry
                                    && !ctx.is_cancelled(job_id)
                                {
                                    retry_after_oom = true;
                                    break;
                                }
                                fail_job(&mut job, kind, &format!("ComfyUI reported execution error: {details}"));
                                return;
                            }
                            if !extract_history_outputs(&entry, spec.output_node_id).is_empty()
                                || entry.pointer("/status/completed").and_then(Value::as_bool) == Some(true)
                            {
                                completed_attempt = true;
                                break;
                            }
                        }
                    }
                    // Verify prompt is still present in ComfyUI's queue during silent/offload periods.
                    if last_ws_activity.elapsed() >= Duration::from_secs(10)
                        && last_queue_check_at.elapsed() >= Duration::from_secs(10)
                    {
                        last_queue_check_at = tokio::time::Instant::now();
                        if let Ok(queue) = client.get_queue().await {
                            if queue_contains_prompt(&queue, &prompt_id) {
                                missing_from_queue_strikes = 0;
                            } else {
                                missing_from_queue_strikes = missing_from_queue_strikes.saturating_add(1);
                                if missing_from_queue_strikes >= 3 {
                                    fail_job(
                                        &mut job,
                                        "RUNTIME_CRASH",
                                        "ComfyUI dropped the queued prompt unexpectedly.",
                                    );
                                    return;
                                }
                            }
                        }
                    }
                    // Emit friendly elapsed heartbeat during heavy model loads/offload before step 1.
                    if stage_started_at.elapsed() >= Duration::from_secs(8)
                        && last_heartbeat_at.elapsed() >= Duration::from_secs(5)
                    {
                        last_heartbeat_at = tokio::time::Instant::now();
                        let label = active_phase_label
                            .as_deref()
                            .unwrap_or(if is_heavy_model {
                                "Loading heavy model / offloading"
                            } else {
                                "Processing"
                            });
                        let secs = stage_started_at.elapsed().as_secs();
                        job["currentNode"] = json!(format!("{label} ({secs}s)"));
                        commit_job(&ctx.app, &job, &ctx.deleted_ids);
                    }
                    continue;
                }
                msg = async {
                    match socket.as_mut() {
                        Some(s) => s.next().await,
                        None => futures_util::future::pending().await,
                    }
                } => msg,
            };

            let Some(message) = ws_or_poll else {
                socket = None;
                continue;
            };
            last_ws_activity = tokio::time::Instant::now();
            missing_from_queue_strikes = 0;

            match message {
                Ok(Message::Binary(frame)) => {
                    if let Some((mime, bytes)) = decode_preview_frame(&frame) {
                        job["previewDataUrl"] = json!(format!(
                            "data:{mime};base64,{}",
                            base64::engine::general_purpose::STANDARD.encode(bytes)
                        ));
                        let _ = ctx.app.emit("job-updated", job.clone());
                    }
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
                        "execution_start" => {
                            stage_started_at = tokio::time::Instant::now();
                            job["status"] = json!("RUNNING");
                            if job["startedAt"].is_null() {
                                job["startedAt"] = json!(chrono_now());
                            }
                            commit_job(&ctx.app, &job, &ctx.deleted_ids);
                        }
                        "executing" => {
                            let node_val = data.get("node").cloned().unwrap_or(Value::Null);
                            if !node_val.is_null() {
                                let node_id_str = node_val.as_str().unwrap_or_default();
                                let phase = describe_graph_node_phase(&graph, node_id_str);
                                if active_phase_label.as_deref() != Some(phase.as_str()) {
                                    stage_started_at = tokio::time::Instant::now();
                                    active_phase_label = Some(phase.clone());
                                }
                                job["status"] = json!("RUNNING");
                                if job["startedAt"].is_null() {
                                    job["startedAt"] = json!(chrono_now());
                                }
                                job["currentNode"] = json!(phase);
                                commit_job(&ctx.app, &job, &ctx.deleted_ids);
                            }
                        }
                        "progress" => {
                            stage_started_at = tokio::time::Instant::now();
                            job["status"] = json!("RUNNING");
                            if job["startedAt"].is_null() {
                                job["startedAt"] = json!(chrono_now());
                            }
                            if let Some(v) = data.get("value").and_then(Value::as_i64) {
                                job["progressStep"] = json!(v);
                            }
                            if let Some(m) = data.get("max").and_then(Value::as_i64) {
                                job["progressMax"] = json!(m);
                            }
                            if let Some(node) = data.get("node").and_then(Value::as_str) {
                                let phase = describe_graph_node_phase(&graph, node);
                                active_phase_label = Some(phase.clone());
                                job["currentNode"] = json!(phase);
                            }
                            commit_job(&ctx.app, &job, &ctx.deleted_ids);
                        }
                        "execution_error" => {
                            let msg = data
                                .get("exception_message")
                                .and_then(Value::as_str)
                                .unwrap_or("ComfyUI reported a generation error.");
                            let node_type = data
                                .get("node_type")
                                .and_then(Value::as_str)
                                .unwrap_or_default();
                            let full = if node_type.is_empty() {
                                msg.to_string()
                            } else {
                                format!("{node_type}: {msg}")
                            };
                            let kind = classify_comfy_error(&full);
                            if kind == "VRAM_OOM"
                                && attempt == 0
                                && res_cfg.oom_auto_retry
                                && !ctx.is_cancelled(job_id)
                            {
                                retry_after_oom = true;
                                break;
                            }
                            fail_job(&mut job, kind, &full);
                            return;
                        }
                        "execution_interrupted" => {
                            fail_job(&mut job, "CANCELLED", "Execution interrupted by user.");
                            return;
                        }
                        "execution_success" => {
                            completed_attempt = true;
                            break;
                        }
                        _ => {}
                    }
                }
                Ok(Message::Ping(payload)) => {
                    if let Some(ref mut s) = socket {
                        let _ = s.send(Message::Pong(payload)).await;
                    }
                }
                Ok(Message::Close(_)) | Err(_) => {
                    socket = None;
                }
                _ => {}
            }
        }

        if retry_after_oom {
            if let Some(ref engine) = resource_engine {
                engine.record_oom_recovery().await;
            }
            ctx.process.append_log(
                "[resource] VRAM OOM during execution — reclaiming memory and retrying safely once.",
            );
            let _ = client.free_memory(true, true).await;
            tokio::time::sleep(Duration::from_millis(500)).await;
            continue;
        }
        if completed_attempt {
            break;
        }
    }
    if !completed_attempt {
        fail_job(
            &mut job,
            "RUNTIME_CRASH",
            "ComfyUI generation did not complete.",
        );
        return;
    }

    if ctx.is_deleted(job_id) {
        return;
    }
    if ctx.is_cancelled(job_id) {
        fail_job(&mut job, "CANCELLED", "Cancelled by user.");
        return;
    }

    job["status"] = json!("PROCESSING_OUTPUT");
    commit_job(&ctx.app, &job, &ctx.deleted_ids);

    // Fetch history with short retry for filesystem sync
    let mut history_entry = None;
    for attempt in 0..8 {
        if let Ok(history) = client.get_history(&prompt_id).await {
            if let Some(entry) = entry_for_prompt(&history, &prompt_id) {
                if !extract_history_outputs(&entry, spec.output_node_id).is_empty() || attempt == 7
                {
                    history_entry = Some(entry);
                    break;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    let Some(entry) = history_entry else {
        fail_job(
            &mut job,
            "MISSING_OUTPUT",
            "ComfyUI completed execution but history entry was missing.",
        );
        return;
    };

    if entry.pointer("/status/status_str").and_then(Value::as_str) == Some("error") {
        let details = entry
            .pointer("/status/messages")
            .map(|m| m.to_string())
            .unwrap_or_else(|| "ComfyUI execution error.".into());
        let kind = classify_comfy_error(&details);
        fail_job(
            &mut job,
            kind,
            &format!("ComfyUI reported execution error: {details}"),
        );
        return;
    }

    let outputs = extract_history_outputs(&entry, spec.output_node_id);
    if outputs.is_empty() {
        fail_job(
            &mut job,
            "MISSING_OUTPUT",
            if matches!(mode.as_str(), "t2v" | "i2v") {
                "ComfyUI finished without producing any output video files."
            } else {
                "ComfyUI finished without producing any output image files."
            },
        );
        return;
    }

    if matches!(mode.as_str(), "t2v" | "i2v") {
        let video_outputs: Vec<_> = outputs
            .iter()
            .filter(|(filename, _, _)| detect_video_container(filename).is_some())
            .collect();
        if video_outputs.is_empty() {
            let got = outputs
                .iter()
                .map(|(name, _, _)| name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            fail_job(
                &mut job,
                "MISSING_OUTPUT",
                &format!("ComfyUI finished without producing an MP4 or WebM video (got: {got})."),
            );
            return;
        }
        let Some(video_spec) = get_video_spec(spec.id) else {
            fail_job(&mut job, "RUNTIME_CRASH", "Video workflow spec is missing.");
            return;
        };
        let requested_duration = req
            .get("video")
            .and_then(|v| v.get("durationSeconds"))
            .and_then(Value::as_f64)
            .unwrap_or(video_spec.default_frame_count as f64 / video_spec.fps);
        let (frame_count, duration_seconds, _, _) =
            resolve_video_frame_count(requested_duration, video_spec);
        let created_at = chrono_now();
        let width = req.get("width").and_then(Value::as_i64).unwrap_or(0);
        let height = req.get("height").and_then(Value::as_i64).unwrap_or(0);
        let steps = req.get("steps").and_then(Value::as_i64).unwrap_or(30);
        let cfg = req.get("cfg").and_then(Value::as_f64).unwrap_or(6.0);
        let sampler_name = req
            .get("sampler")
            .and_then(Value::as_str)
            .unwrap_or("euler")
            .to_string();
        let scheduler_name = req
            .get("scheduler")
            .and_then(Value::as_str)
            .unwrap_or("normal")
            .to_string();
        let denoise = req.get("denoise").and_then(Value::as_f64).unwrap_or(1.0);

        let mut saved_paths = Vec::with_capacity(video_outputs.len());
        let mut saved_videos = Vec::with_capacity(video_outputs.len());
        for (idx, (filename, subfolder, out_type)) in video_outputs.iter().enumerate() {
            let raw_video = match client.fetch_output(filename, subfolder, out_type).await {
                Ok(b) => b,
                Err(error) => {
                    fail_job(&mut job, "MISSING_OUTPUT", &error);
                    return;
                }
            };
            let meta = json!({
                "app": "Kirea Studio",
                "version": "1.0.0",
                "jobId": job_id,
                "workflowId": spec.id,
                "workflowVersion": spec.version,
                "mode": mode,
                "prompt": job["prompt"],
                "negativePrompt": job["negativePrompt"],
                "checkpoint": job["checkpoint"],
                "loras": req.get("loras").cloned().unwrap_or_else(|| json!([])),
                "seed": resolved_seed,
                "width": width,
                "height": height,
                "steps": steps,
                "cfg": cfg,
                "sampler": sampler_name,
                "scheduler": scheduler_name,
                "denoise": denoise,
                "durationSeconds": duration_seconds,
                "fps": video_spec.fps,
                "frameCount": frame_count,
                "createdAt": created_at
            });
            let saved = match save_generated_video(
                &raw_video,
                filename,
                &settings.output_directory,
                &meta,
                idx,
                &created_at,
            ) {
                Ok(s) => s,
                Err(error) => {
                    fail_job(&mut job, "RUNTIME_CRASH", &error);
                    return;
                }
            };
            saved_paths.push(saved["filePath"].as_str().unwrap_or_default().to_string());
            saved_videos.push(json!({
                "id": short_id("vid"),
                "jobId": job_id,
                "filePath": saved["filePath"],
                "fileName": saved["fileName"],
                "container": saved["container"],
                "width": width,
                "height": height,
                "sizeBytes": saved["sizeBytes"],
                "durationSeconds": duration_seconds,
                "fps": video_spec.fps,
                "frameCount": frame_count,
                "prompt": job["prompt"],
                "negativePrompt": job["negativePrompt"],
                "seed": resolved_seed,
                "checkpoint": job["checkpoint"],
                "loras": req.get("loras").cloned().unwrap_or_else(|| json!([])),
                "workflowId": spec.id,
                "sampler": sampler_name,
                "scheduler": scheduler_name,
                "steps": steps,
                "cfg": cfg,
                "denoise": denoise,
                "mode": mode,
                "favorite": false,
                "tags": [],
                "createdAt": created_at
            }));
        }

        if ctx.is_deleted(job_id) {
            return;
        }
        job["status"] = json!("COMPLETED");
        job["errorKind"] = json!("NONE");
        job["errorMessage"] = Value::Null;
        job["progressStep"] = json!(steps);
        job["progressMax"] = json!(steps);
        job["currentNode"] = Value::Null;
        job["outputPaths"] = json!(saved_paths);
        job["completedAt"] = json!(created_at.clone());

        let prompt_text = job["prompt"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_string();
        let title_snippet: String = {
            let mut chars = prompt_text.chars();
            let taken: String = chars.by_ref().take(48).collect();
            if chars.next().is_some() {
                format!("{taken}.")
            } else if taken.is_empty() {
                "Untitled Prompt".into()
            } else {
                taken
            }
        };
        let neg_text = job["negativePrompt"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let prompt_entry = if prompt_text.is_empty() {
            None
        } else {
            Some((title_snippet, prompt_text, neg_text))
        };

        let mut db_conn = match open_vault_db() {
            Ok(c) => c,
            Err(error) => {
                fail_job(&mut job, "RUNTIME_CRASH", &error);
                return;
            }
        };
        let hydrated_videos = match record_completed_video_tx(
            &mut db_conn,
            &job,
            &saved_videos,
            prompt_entry
                .as_ref()
                .map(|(t, p, n)| (t.as_str(), p.as_str(), n.as_str())),
        ) {
            Ok(list) => list,
            Err(error) => {
                fail_job(&mut job, "RUNTIME_CRASH", &error);
                return;
            }
        };

        let _ = ctx.app.emit("job-updated", job);
        for video in hydrated_videos {
            let _ = ctx.app.emit("video-created", video);
        }
        return;
    }

    let created_at = chrono_now();
    let output_format = req
        .get("outputFormat")
        .and_then(Value::as_str)
        .unwrap_or("png");
    let source_input_path = req
        .get("inputImagePath")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string());

    let mut saved_paths = Vec::with_capacity(outputs.len());
    let mut saved_records = Vec::with_capacity(outputs.len());

    let kirea_meta = json!({
        "app": "Kirea Studio",
        "version": "1.0.0",
        "jobId": job_id,
        "workflowId": spec.id,
        "workflowVersion": spec.version,
        "mode": mode,
        "prompt": job["prompt"],
        "negativePrompt": job["negativePrompt"],
        "checkpoint": job["checkpoint"],
        "vae": req.get("vae").cloned().unwrap_or_else(|| json!("auto")),
        "loras": req.get("loras").cloned().unwrap_or_else(|| json!([])),
        "seed": resolved_seed,
        "width": req.get("width").and_then(Value::as_i64).unwrap_or(1024),
        "height": req.get("height").and_then(Value::as_i64).unwrap_or(1024),
        "steps": req.get("steps").and_then(Value::as_i64).unwrap_or(28),
        "cfg": req.get("cfg").and_then(Value::as_f64).unwrap_or(6.0),
        "sampler": req.get("sampler").and_then(Value::as_str).unwrap_or("euler_ancestral"),
        "scheduler": req.get("scheduler").and_then(Value::as_str).unwrap_or("normal"),
        "denoise": req.get("denoise").and_then(Value::as_f64).unwrap_or(1.0),
        "hiresFix": req.get("hiresFix").cloned().unwrap_or(Value::Null),
        "upscale": req.get("upscale").cloned().unwrap_or(Value::Null),
        "createdAt": created_at
    });

    for (idx, (filename, subfolder, out_type)) in outputs.iter().enumerate() {
        let raw_png = match client.fetch_output(filename, subfolder, out_type).await {
            Ok(b) => b,
            Err(error) => {
                fail_job(&mut job, "MISSING_OUTPUT", &error);
                return;
            }
        };
        let saved = match save_generated_image(
            &raw_png,
            &settings.output_directory,
            output_format,
            &kirea_meta,
            resolved_seed,
            idx,
            &created_at,
        ) {
            Ok(s) => s,
            Err(error) => {
                fail_job(&mut job, "RUNTIME_CRASH", &error);
                return;
            }
        };
        saved_paths.push(saved.file_path.clone());
        saved_records.push(json!({
            "id": short_id("img"),
            "jobId": job_id,
            "filePath": saved.file_path,
            "fileName": saved.file_name,
            "format": saved.format,
            "width": saved.width,
            "height": saved.height,
            "sizeBytes": saved.size_bytes,
            "prompt": job["prompt"],
            "negativePrompt": job["negativePrompt"],
            "seed": resolved_seed,
            "checkpoint": job["checkpoint"],
            "loras": req.get("loras").cloned().unwrap_or_else(|| json!([])),
            "workflowId": spec.id,
            "sampler": req.get("sampler").and_then(Value::as_str).unwrap_or("euler_ancestral"),
            "scheduler": req.get("scheduler").and_then(Value::as_str).unwrap_or("normal"),
            "steps": req.get("steps").and_then(Value::as_i64).unwrap_or(28),
            "cfg": req.get("cfg").and_then(Value::as_f64).unwrap_or(6.0),
            "denoise": req.get("denoise").and_then(Value::as_f64).unwrap_or(1.0),
            "mode": mode,
            "tags": [],
            "createdAt": created_at,
            "sourceImagePath": source_input_path
        }));
    }

    if ctx.is_deleted(job_id) {
        return;
    }

    let completed_max = if mode == "upscale" {
        1
    } else {
        req.get("steps").and_then(Value::as_i64).unwrap_or(28)
    };
    job["status"] = json!("COMPLETED");
    job["errorKind"] = json!("NONE");
    job["errorMessage"] = Value::Null;
    job["progressStep"] = json!(completed_max);
    job["progressMax"] = json!(completed_max);
    job["currentNode"] = Value::Null;
    job["outputPaths"] = json!(saved_paths);
    job["completedAt"] = json!(created_at);

    let prompt_text = job["prompt"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_string();
    let title_snippet: String = {
        let mut chars = prompt_text.chars();
        let taken: String = chars.by_ref().take(48).collect();
        if chars.next().is_some() {
            format!("{taken}…")
        } else if taken.is_empty() {
            "Untitled Prompt".into()
        } else {
            taken
        }
    };
    let neg_text = job["negativePrompt"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let prompt_entry = if mode == "upscale" || prompt_text.is_empty() {
        None
    } else {
        Some((title_snippet, prompt_text, neg_text))
    };

    let mut db_conn = match open_vault_db() {
        Ok(c) => c,
        Err(error) => {
            fail_job(&mut job, "RUNTIME_CRASH", &error);
            return;
        }
    };
    let hydrated_images = match record_completed_generation_tx(
        &mut db_conn,
        &job,
        &saved_records,
        prompt_entry
            .as_ref()
            .map(|(t, p, n)| (t.as_str(), p.as_str(), n.as_str())),
    ) {
        Ok(list) => list,
        Err(error) => {
            fail_job(&mut job, "RUNTIME_CRASH", &error);
            return;
        }
    };

    let _ = ctx.app.emit("job-updated", job);
    for img in hydrated_images {
        let _ = ctx.app.emit("image-created", img);
    }
    if let Some(ref engine) = resource_engine {
        engine
            .post_workload_trim_if_needed(&ctx.app, &ctx.process, &client, is_heavy_model)
            .await;
    }
}

#[tauri::command]
pub(crate) async fn validate_job(
    request: Value,
    process: State<'_, RuntimeProcess>,
) -> Result<Vec<ValidationIssue>, String> {
    let conn = open_vault_db()?;
    let models = list_models_from_db(&conn, None)?;
    let mut issues = validate_generation_request(&request, &models);
    let comfy_running = crate::native_runtime::process_snapshot(process.inner())
        .ok()
        .is_some_and(|(pid, _)| pid.is_some());
    let hw = crate::hardware_stats::detect_hardware_stats(&[]).await;
    if hw.available {
        if let Some(warning) = crate::hardware_stats::build_external_vram_warning(
            hw.vram_total_mb,
            hw.vram_free_mb,
            hw.vram_used_mb,
            comfy_running,
            &hw.external_gpu_apps,
        ) {
            issues.push(ValidationIssue {
                field: "vram",
                severity: "warning",
                message: warning,
            });
        } else if !comfy_running && hw.vram_free_mb > 0 && hw.vram_free_mb < 4_500 {
            issues.push(ValidationIssue {
                field: "vram",
                severity: "warning",
                message: format!(
                    "Only {:.1} GB VRAM is currently free ({:.1} GB used of {:.0} GB). Close other GPU applications before generating to prevent slowdowns or OOM.",
                    hw.vram_free_mb as f64 / 1024.0,
                    hw.vram_used_mb as f64 / 1024.0,
                    hw.vram_total_mb as f64 / 1024.0,
                ),
            });
        }
    }
    Ok(issues)
}

#[tauri::command]
pub(crate) fn submit_job(
    app: tauri::AppHandle,
    orchestrator: State<'_, GenerationOrchestrator>,
    process: State<'_, RuntimeProcess>,
    request: Value,
) -> Result<Vec<Value>, String> {
    submit_job_impl(&app, &orchestrator, process.inner(), request)
}

pub(crate) fn submit_job_impl(
    app: &tauri::AppHandle,
    orchestrator: &GenerationOrchestrator,
    process: &RuntimeProcess,
    request: Value,
) -> Result<Vec<Value>, String> {
    let mode = request
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("txt2img");
    // t2v/i2v are supported via the video workflow specs in workflow_graph.rs.

    let conn = open_vault_db()?;
    let models = list_models_from_db(&conn, None)?;
    let issues = validate_generation_request(&request, &models);
    let errors: Vec<String> = issues
        .iter()
        .filter(|i| i.severity == "error")
        .map(|i| i.message.clone())
        .collect();
    if !errors.is_empty() {
        return Err(errors.join(" "));
    }

    let workflow_id = request
        .get("workflowId")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing workflowId.".to_string())?;
    let spec = get_workflow_spec(workflow_id)
        .ok_or_else(|| format!("Unknown image workflow '{workflow_id}'."))?;

    let batch_total = request
        .get("batchCount")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .clamp(1, 8);
    let req_seed = request.get("seed").and_then(Value::as_i64).unwrap_or(-1);
    let is_random =
        req_seed == -1 || request.get("randomSeed").and_then(Value::as_bool) == Some(true);
    let base_seed = if is_random {
        next_random_seed_u32()
    } else {
        req_seed.max(0)
    };

    let sender = orchestrator.ensure_sender(app, process.clone());
    let mut created = Vec::with_capacity(batch_total as usize);

    for idx in 0..batch_total {
        let job_seed = if is_random {
            next_random_seed_u32()
        } else {
            base_seed + idx as i64
        };
        let mut per_job_req = request.clone();
        if let Some(obj) = per_job_req.as_object_mut() {
            obj.insert("seed".into(), json!(job_seed));
            obj.insert("randomSeed".into(), json!(false));
            obj.insert("batchCount".into(), json!(1));
        }

        let is_upscale = mode == "upscale";
        let display_checkpoint = if is_upscale {
            per_job_req
                .pointer("/upscale/upscaler")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("lanczos")
                .to_string()
        } else {
            per_job_req
                .get("checkpoint")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let display_prompt = if is_upscale {
            let scale = per_job_req
                .pointer("/upscale/scale")
                .and_then(Value::as_u64)
                .unwrap_or(4);
            format!("AI Upscale {scale}× ({display_checkpoint})")
        } else {
            per_job_req
                .get("prompt")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let negative_prompt = if is_upscale {
            String::new()
        } else {
            per_job_req
                .get("negativePrompt")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let initial_progress_max = if is_upscale {
            1
        } else {
            per_job_req
                .get("steps")
                .and_then(Value::as_i64)
                .unwrap_or(28)
        };

        let job = json!({
            "id": short_id("job"),
            "promptId": Value::Null,
            "status": "IDLE",
            "errorKind": "NONE",
            "errorMessage": Value::Null,
            "prompt": display_prompt,
            "negativePrompt": negative_prompt,
            "checkpoint": display_checkpoint,
            "workflowId": spec.id,
            "workflowVersion": spec.version,
            "mode": mode,
            "settings": per_job_req,
            "progressStep": 0,
            "progressMax": initial_progress_max,
            "currentNode": Value::Null,
            "previewDataUrl": Value::Null,
            "outputPaths": [],
            "submittedAt": chrono_now(),
            "startedAt": Value::Null,
            "completedAt": Value::Null,
            "batchIndex": idx + 1,
            "batchTotal": batch_total,
            "characterId": request.get("characterId").cloned().unwrap_or(Value::Null),
            "loraRecipeId": request.get("loraRecipeId").cloned().unwrap_or(Value::Null),
            "storyId": request.get("storyId").cloned().unwrap_or(Value::Null),
            "storySceneId": request.get("storySceneId").cloned().unwrap_or(Value::Null),
            "startupInterrupted": false
        });

        let job_id = job["id"].as_str().unwrap_or_default().to_string();
        upsert_job_in_db(&conn, &job)?;
        {
            let mut pending = orchestrator
                .pending_ids
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            pending.push(job_id.clone());
        }
        let _ = app.emit("job-updated", job.clone());
        let _ = sender.send(job_id);
        created.push(job);
    }

    if let Some(recipe_id) = request.get("loraRecipeId").and_then(Value::as_str) {
        if !recipe_id.trim().is_empty() {
            let now = chrono_now();
            let _ = conn.execute(
                "UPDATE lora_recipes SET usage_count = usage_count + 1, last_used_at = ?1 WHERE id = ?2",
                params![now, recipe_id],
            );
        }
    }

    Ok(created)
}

#[tauri::command]
pub(crate) fn list_jobs() -> Result<Vec<Value>, String> {
    let conn = open_vault_db()?;
    list_jobs_from_db(&conn)
}

#[tauri::command]
pub(crate) async fn cancel_job(
    app: tauri::AppHandle,
    orchestrator: State<'_, GenerationOrchestrator>,
    job_id: String,
) -> Result<bool, String> {
    if orchestrator.is_deleted(&job_id) {
        return Ok(false);
    }

    let conn = open_vault_db()?;
    let Some(mut job) = get_job_from_db(&conn, &job_id)? else {
        return Ok(false);
    };
    let status = job["status"].as_str().unwrap_or_default();
    if matches!(status, "COMPLETED" | "FAILED" | "CANCELLED") {
        return Ok(false);
    }

    {
        orchestrator
            .cancelled_ids
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(job_id.clone());
    }

    let was_pending = {
        let mut pending = orchestrator
            .pending_ids
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let had = pending.iter().any(|id| id == &job_id);
        pending.retain(|id| id != &job_id);
        had
    };

    if was_pending {
        job["status"] = json!("CANCELLED");
        job["errorKind"] = json!("CANCELLED");
        job["errorMessage"] = json!("Cancelled before starting.");
        job["completedAt"] = json!(chrono_now());
        job["currentNode"] = Value::Null;
        upsert_job_in_db(&conn, &job)?;
        let _ = app.emit("job-updated", job);
        return Ok(true);
    }

    let is_active = orchestrator
        .active_job_id
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_deref()
        == Some(job_id.as_str());
    if is_active {
        let prompt_id = orchestrator
            .active_prompt_id
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let Ok((store, defaults, _)) = settings_context(&app) {
            if let Ok(settings) = store.load(&defaults) {
                if let Ok(client) = ComfyApiClient::new(&settings.comfy_host, settings.comfy_port) {
                    if let Some(ref pid) = prompt_id {
                        let _ = client.interrupt_prompt(pid).await;
                        let _ = client.delete_queue_items(std::slice::from_ref(pid)).await;
                    }
                }
            }
        }
        return Ok(true);
    }

    Ok(false)
}

#[tauri::command]
pub(crate) fn retry_job(
    app: tauri::AppHandle,
    orchestrator: State<'_, GenerationOrchestrator>,
    process: State<'_, RuntimeProcess>,
    job_id: String,
) -> Result<Vec<Value>, String> {
    let conn = open_vault_db()?;
    let prev =
        get_job_from_db(&conn, &job_id)?.ok_or_else(|| format!("Job '{job_id}' not found."))?;
    let mut settings = prev.get("settings").cloned().unwrap_or_else(|| json!({}));
    if let Some(obj) = settings.as_object_mut() {
        if obj
            .get("workflowId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .is_empty()
        {
            obj.insert("workflowId".into(), prev["workflowId"].clone());
        }
        if obj
            .get("checkpoint")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .is_empty()
        {
            obj.insert("checkpoint".into(), prev["checkpoint"].clone());
        }
        if obj
            .get("prompt")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .is_empty()
        {
            obj.insert("prompt".into(), prev["prompt"].clone());
        }
        obj.insert("batchCount".into(), json!(1));
    }
    submit_job(app, orchestrator, process, settings)
}

#[tauri::command]
pub(crate) async fn delete_job(
    app: tauri::AppHandle,
    orchestrator: State<'_, GenerationOrchestrator>,
    job_id: String,
) -> Result<bool, String> {
    let _ = cancel_job(app.clone(), orchestrator.clone(), job_id.clone()).await;
    {
        orchestrator
            .deleted_ids
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(job_id.clone());
        let mut pending = orchestrator
            .pending_ids
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        pending.retain(|id| id != &job_id);
    }
    let conn = open_vault_db()?;
    let changes = conn
        .execute("DELETE FROM generation_jobs WHERE id = ?1", params![job_id])
        .map_err(|error| format!("Could not delete generation job: {error}"))?;
    if changes > 0 {
        let _ = app.emit("job-deleted", job_id);
        Ok(true)
    } else {
        Ok(false)
    }
}

#[tauri::command]
pub(crate) async fn delete_jobs(
    app: tauri::AppHandle,
    orchestrator: State<'_, GenerationOrchestrator>,
    job_ids: Vec<String>,
) -> Result<usize, String> {
    let mut deleted_count = 0_usize;
    for id in job_ids {
        if delete_job(app.clone(), orchestrator.clone(), id).await? {
            deleted_count += 1;
        }
    }
    Ok(deleted_count)
}

#[cfg(test)]
mod tests {
    use super::{describe_graph_node_phase, queue_contains_prompt};
    use serde_json::json;

    #[test]
    fn describes_graph_node_phases_for_long_running_feedback() {
        let graph = json!({
            "28": { "class_type": "UNETLoader" },
            "30": { "class_type": "CLIPLoader" },
            "29": { "class_type": "VAELoader" },
            "6": { "class_type": "CLIPTextEncode" },
            "3": { "class_type": "KSampler" },
            "8": { "class_type": "VAEDecode" },
            "9": { "class_type": "SaveImage" },
            "99": { "class_type": "CustomNode" }
        });
        assert_eq!(
            describe_graph_node_phase(&graph, "28"),
            "Loading diffusion model"
        );
        assert_eq!(
            describe_graph_node_phase(&graph, "30"),
            "Loading text encoder"
        );
        assert_eq!(describe_graph_node_phase(&graph, "29"), "Loading VAE");
        assert_eq!(describe_graph_node_phase(&graph, "6"), "Encoding prompt");
        assert_eq!(describe_graph_node_phase(&graph, "3"), "Sampling");
        assert_eq!(describe_graph_node_phase(&graph, "8"), "Decoding image");
        assert_eq!(describe_graph_node_phase(&graph, "9"), "Saving output");
        assert_eq!(describe_graph_node_phase(&graph, "99"), "CustomNode");
        assert_eq!(describe_graph_node_phase(&graph, "404"), "404");
    }

    #[test]
    fn detects_prompt_in_comfy_running_or_pending_queue() {
        let queue = json!({
            "queue_running": [[1, "prompt-run", {}]],
            "queue_pending": [[2, "prompt-wait", {}]]
        });
        assert!(queue_contains_prompt(&queue, "prompt-run"));
        assert!(queue_contains_prompt(&queue, "prompt-wait"));
        assert!(!queue_contains_prompt(&queue, "prompt-gone"));
    }
}
