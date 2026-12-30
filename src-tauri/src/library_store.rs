use crate::image_export::export_image_to_destination;
use crate::model_vault::open_vault_db;
use crate::path_safety::canonicalize_approved_path;
use crate::resolve_legacy_user_data_dir;
use crate::settings_context;
use crate::settings_store::SettingsStore;
use crate::video_store::{delete_video_inner, get_video_by_id_from_db};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::Manager;

static NEXT_REC_ID: AtomicU64 = AtomicU64::new(0);
const FILE_EXISTS_CACHE_TTL: Duration = Duration::from_secs(15);
const FILE_EXISTS_CACHE_MAX: usize = 20_000;

static LIBRARY_RO_DB: OnceLock<Mutex<Option<(PathBuf, Connection)>>> = OnceLock::new();
static FILE_EXISTS_CACHE: OnceLock<Mutex<HashMap<String, (bool, Instant)>>> = OnceLock::new();

fn with_library_ro_db<T>(f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
    let profile = resolve_legacy_user_data_dir()?;
    let parent = profile
        .parent()
        .ok_or_else(|| "The Kirea profile has no parent directory.".to_string())?;
    let db_path = SettingsStore::legacy_database_path(parent);
    let slot = LIBRARY_RO_DB.get_or_init(|| Mutex::new(None));
    let mut guard = slot
        .lock()
        .map_err(|_| "Library DB cache lock poisoned.".to_string())?;
    let needs_open = match guard.as_ref() {
        Some((cached_path, _)) => cached_path != &db_path,
        None => true,
    };
    if needs_open {
        let conn = Connection::open_with_flags(
            &db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|error| format!("Could not open Kirea library database: {error}"))?;
        let _ = conn.busy_timeout(Duration::from_secs(5));
        let _ = conn.execute_batch("PRAGMA cache_size = -8000; PRAGMA temp_store = MEMORY;");
        *guard = Some((db_path, conn));
    }
    let (_, conn) = guard.as_ref().expect("library DB connection opened");
    f(conn)
}

fn check_file_exists_cached(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    let cache = FILE_EXISTS_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some((exists, checked_at)) = guard.get(path) {
            if checked_at.elapsed() < FILE_EXISTS_CACHE_TTL {
                return *exists;
            }
        }
    }
    let exists = Path::new(path).is_file();
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= FILE_EXISTS_CACHE_MAX {
            let now = Instant::now();
            guard.retain(|_, (_, at)| now.duration_since(*at) < FILE_EXISTS_CACHE_TTL);
            if guard.len() >= FILE_EXISTS_CACHE_MAX {
                guard.clear();
            }
        }
        guard.insert(path.to_string(), (exists, Instant::now()));
    }
    exists
}

pub(crate) fn invalidate_file_exists_cache(path: &str) {
    if let Some(cache) = FILE_EXISTS_CACHE.get() {
        if let Ok(mut guard) = cache.lock() {
            guard.remove(path);
        }
    }
}

fn chrono_now() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".into())
}

fn short_id(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seq = NEXT_REC_ID.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}_{:x}{:x}", nanos & 0xffff_ffff, seq)
}

fn parse_json_or(raw: &str, fallback: Value) -> Value {
    serde_json::from_str(raw).unwrap_or(fallback)
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LibraryFilters {
    pub(crate) search: Option<String>,
    pub(crate) favorite_only: Option<bool>,
    pub(crate) collection_id: Option<String>,
    pub(crate) sort_by: Option<String>,
    pub(crate) limit: Option<usize>,
}

const SMART_COLLECTIONS_KEY: &str = "library_smart_collections";
const MAX_SMART_COLLECTIONS: usize = 32;
const MAX_VERSION_CHAIN_NODES: usize = 100;
const MAX_RELINK_IMAGE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LibraryMediaQuery {
    pub(crate) media_type: Option<String>,
    pub(crate) search: Option<String>,
    pub(crate) favorite_only: Option<bool>,
    pub(crate) collection_id: Option<String>,
    pub(crate) story_id: Option<String>,
    pub(crate) versioned_only: Option<bool>,
    pub(crate) min_dimension: Option<i64>,
    pub(crate) created_after: Option<String>,
    pub(crate) missing_only: Option<bool>,
    pub(crate) sort_by: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) aspect_ratio: Option<String>,
    pub(crate) limit: Option<usize>,
    pub(crate) offset: Option<usize>,
}

fn format_archive_line(img: &Value, reason: &str, archived_at: &str) -> String {
    serde_json::to_string(&json!({
        "archivedAt": archived_at,
        "reason": reason,
        "image": img
    }))
    .unwrap_or_default()
}

fn archive_deleted_image_metadata(img: &Value, reason: &str) {
    let Ok(profile) = resolve_legacy_user_data_dir() else {
        return;
    };
    let logs_dir = profile.join("logs");
    let _ = fs::create_dir_all(&logs_dir);
    let archive_path = logs_dir.join("deleted-metadata-archive.jsonl");
    let line = format_archive_line(img, reason, &chrono_now());
    if line.is_empty() {
        return;
    }
    if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(archive_path)
    {
        let _ = writeln!(file, "{line}");
    }
}

fn attach_operation_lineage(connection: &Connection, records: &mut [Value]) -> Result<(), String> {
    if records.is_empty() {
        return Ok(());
    }
    // Walk only the returned IDs and their ancestor chain instead of full-table scanning.
    let mut parents: HashMap<String, Option<String>> = HashMap::new();
    let mut frontier: Vec<String> = records
        .iter()
        .filter_map(|r| r.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let mut visited: HashSet<String> = HashSet::new();

    while !frontier.is_empty() && visited.len() < 10_000 {
        let batch: Vec<String> = frontier
            .drain(..)
            .filter(|id| visited.insert(id.clone()))
            .collect();
        if batch.is_empty() {
            break;
        }
        for chunk in batch.chunks(400) {
            let placeholders = vec!["?"; chunk.len()].join(",");
            let sql = format!(
                "SELECT id, parent_image_id FROM generated_images WHERE id IN ({placeholders})"
            );
            let mut stmt = connection
                .prepare(&sql)
                .map_err(|error| format!("Could not query image lineage parents: {error}"))?;
            let refs: Vec<&dyn rusqlite::ToSql> =
                chunk.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
            let rows = stmt
                .query_map(refs.as_slice(), |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
                })
                .map_err(|error| format!("Could not map image parents: {error}"))?;
            for row in rows.flatten() {
                if let Some(ref pid) = row.1 {
                    if !visited.contains(pid) {
                        frontier.push(pid.clone());
                    }
                }
                parents.insert(row.0, row.1);
            }
        }
    }

    let mut operations: HashMap<String, Vec<Value>> = HashMap::new();
    let all_ids: Vec<String> = visited.into_iter().collect();
    for chunk in all_ids.chunks(400) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT id, image_id, sequence, operation, workflow_id, workflow_version,
                    checkpoint, prompt, seed, parameters_json, parent_image_id, created_at
             FROM image_operations WHERE image_id IN ({placeholders}) ORDER BY sequence ASC"
        );
        let mut op_stmt = connection
            .prepare(&sql)
            .map_err(|error| format!("Could not query image operations: {error}"))?;
        let refs: Vec<&dyn rusqlite::ToSql> =
            chunk.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
        let op_rows = op_stmt
            .query_map(refs.as_slice(), |row| {
                let image_id: String = row.get(1)?;
                let params_raw: String = row.get(9)?;
                Ok((
                    image_id.clone(),
                    json!({
                        "id": row.get::<_, String>(0)?,
                        "imageId": image_id,
                        "sequence": row.get::<_, i64>(2)?,
                        "operation": row.get::<_, String>(3)?,
                        "workflowId": row.get::<_, String>(4)?,
                        "workflowVersion": row.get::<_, Option<String>>(5)?,
                        "checkpoint": row.get::<_, String>(6)?,
                        "prompt": row.get::<_, String>(7)?,
                        "seed": row.get::<_, i64>(8)?,
                        "parameters": parse_json_or(&params_raw, json!({})),
                        "parentImageId": row.get::<_, Option<String>>(10)?,
                        "createdAt": row.get::<_, String>(11)?
                    }),
                ))
            })
            .map_err(|error| format!("Could not map image operations: {error}"))?;
        for row in op_rows.flatten() {
            operations.entry(row.0).or_default().push(row.1);
        }
    }

    for record in records.iter_mut() {
        let Some(id) = record.get("id").and_then(Value::as_str).map(str::to_owned) else {
            continue;
        };
        let mut lineage = Vec::<Value>::new();
        let mut seen = HashSet::<String>::new();
        let mut cursor = Some(id.clone());
        while let Some(curr) = cursor {
            if !seen.insert(curr.clone()) {
                break;
            }
            if let Some(ops) = operations.get(&curr) {
                lineage.extend(ops.iter().cloned());
            }
            cursor = parents.get(&curr).cloned().flatten();
        }
        lineage.sort_by_key(|op| op.get("sequence").and_then(Value::as_i64).unwrap_or(0));
        if let Some(obj) = record.as_object_mut() {
            obj.insert(
                "parentImageId".into(),
                parents
                    .get(&id)
                    .and_then(|v| v.as_deref())
                    .map_or(Value::Null, |v| json!(v)),
            );
            obj.insert("operations".into(), Value::Array(lineage));
        }
    }
    Ok(())
}

fn map_image_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let loras_raw: String = row.get(12)?;
    let tags_raw: String = row.get(21)?;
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
        "loras": parse_json_or(&loras_raw, json!([])),
        "workflowId": row.get::<_, String>(13)?,
        "sampler": row.get::<_, String>(14)?,
        "scheduler": row.get::<_, String>(15)?,
        "steps": row.get::<_, i64>(16)?,
        "cfg": row.get::<_, f64>(17)?,
        "denoise": row.get::<_, f64>(18)?,
        "mode": row.get::<_, String>(19)?,
        "favorite": row.get::<_, i64>(20)? != 0,
        "tags": parse_json_or(&tags_raw, json!([])),
        "collectionId": row.get::<_, Option<String>>(22)?,
        "createdAt": row.get::<_, String>(23)?,
        "characterId": row.get::<_, Option<String>>(24)?,
        "loraRecipeId": row.get::<_, Option<String>>(25)?,
        "storyId": row.get::<_, Option<String>>(26)?,
        "storySceneId": row.get::<_, Option<String>>(27)?,
        "parentImageId": row.get::<_, Option<String>>(28)?,
        "sourceImagePath": row.get::<_, Option<String>>(29)?,
        "childCount": row.get::<_, i64>(30).unwrap_or(0)
    }))
}

pub(crate) fn query_images(
    connection: &Connection,
    filters: &LibraryFilters,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let mut clauses = Vec::<String>::new();
    let mut bind_values = Vec::<String>::new();

    if filters.favorite_only == Some(true) {
        clauses.push("g.favorite = 1".into());
    }
    if let Some(ref cid) = filters.collection_id {
        if !cid.trim().is_empty() {
            clauses.push(format!("g.collection_id = ?{}", bind_values.len() + 1));
            bind_values.push(cid.clone());
        }
    }
    if let Some(ref q) = filters.search {
        let trimmed = q.trim();
        if !trimmed.is_empty() {
            let pattern = format!("%{trimmed}%");
            let idx = bind_values.len() + 1;
            clauses.push(format!(
                "(g.prompt LIKE ?{idx} OR g.checkpoint LIKE ?{idx} OR g.tags_json LIKE ?{idx} OR g.file_name LIKE ?{idx})"
            ));
            bind_values.push(pattern);
        }
    }

    let where_clause = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };
    let order = match filters.sort_by.as_deref() {
        Some("oldest") => "ORDER BY g.created_at ASC",
        Some("name") => "ORDER BY g.file_name COLLATE NOCASE ASC",
        _ => "ORDER BY g.created_at DESC",
    };

    let sql = format!(
        "SELECT g.id, g.job_id, g.file_path, g.file_name, g.format, g.width, g.height,
                g.size_bytes, g.prompt, g.negative_prompt, g.seed, g.checkpoint, g.loras_json,
                g.workflow_id, g.sampler, g.scheduler, g.steps, g.cfg, g.denoise, g.mode,
                g.favorite, g.tags_json, g.collection_id, g.created_at, g.character_id,
                g.lora_recipe_id, g.story_id, g.story_scene_id, g.parent_image_id,
                json_extract(j.settings_json, '$.inputImagePath') AS source_image_path,
                (SELECT COUNT(*) FROM generated_images c WHERE c.parent_image_id = g.id) AS child_count
         FROM generated_images g
         LEFT JOIN generation_jobs j ON g.job_id = j.id
         {where_clause}
         {order}
         LIMIT {limit}"
    );
    let mut stmt = connection
        .prepare(&sql)
        .map_err(|error| format!("Could not prepare image query: {error}"))?;

    let mut params_refs: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(bind_values.len());
    for v in &bind_values {
        params_refs.push(v);
    }
    let mut rows = stmt
        .query_map(params_refs.as_slice(), map_image_row)
        .map_err(|error| format!("Could not query images: {error}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Could not map images: {error}"))?;

    attach_operation_lineage(connection, &mut rows)?;
    Ok(rows)
}

pub(crate) fn get_image_by_id_from_db(
    connection: &Connection,
    id: &str,
) -> Result<Option<Value>, String> {
    let mut stmt = connection
        .prepare(
            "SELECT g.id, g.job_id, g.file_path, g.file_name, g.format, g.width, g.height,
                    g.size_bytes, g.prompt, g.negative_prompt, g.seed, g.checkpoint, g.loras_json,
                    g.workflow_id, g.sampler, g.scheduler, g.steps, g.cfg, g.denoise, g.mode,
                    g.favorite, g.tags_json, g.collection_id, g.created_at, g.character_id,
                    g.lora_recipe_id, g.story_id, g.story_scene_id, g.parent_image_id,
                    json_extract(j.settings_json, '$.inputImagePath') AS source_image_path,
                    (SELECT COUNT(*) FROM generated_images c WHERE c.parent_image_id = g.id) AS child_count
             FROM generated_images g
             LEFT JOIN generation_jobs j ON g.job_id = j.id
             WHERE g.id = ?1",
        )
        .map_err(|error| format!("Could not prepare image lookup: {error}"))?;
    let maybe = stmt
        .query_row([id], map_image_row)
        .optional()
        .map_err(|error| format!("Could not query image: {error}"))?;
    let Some(img) = maybe else {
        return Ok(None);
    };
    let mut list = vec![img];
    attach_operation_lineage(connection, &mut list)?;
    Ok(list.into_iter().next())
}

#[tauri::command]
pub(crate) fn list_images(filters: Option<Value>) -> Result<Vec<Value>, String> {
    let parsed: LibraryFilters = match filters {
        Some(v) if !v.is_null() => serde_json::from_value(v)
            .map_err(|error| format!("Invalid library filters: {error}"))?,
        _ => LibraryFilters::default(),
    };
    let limit = parsed.limit.unwrap_or(500).clamp(1, 5000);
    let connection = open_vault_db()?;
    query_images(&connection, &parsed, limit)
}

fn summarize_prompt(prompt: &str) -> String {
    let first_line = prompt.trim().lines().next().map(str::trim).unwrap_or("");
    if first_line.chars().count() > 90 {
        let prefix: String = first_line.chars().take(87).collect();
        format!("{prefix}…")
    } else {
        first_line.to_string()
    }
}

#[tauri::command]
pub(crate) fn list_library_media(query: Option<Value>) -> Result<Value, String> {
    let q: LibraryMediaQuery = match query {
        Some(v) if !v.is_null() => serde_json::from_value(v)
            .map_err(|error| format!("Invalid library media query: {error}"))?,
        _ => LibraryMediaQuery::default(),
    };

    with_library_ro_db(|connection| {
        // Build SQL predicates once so counts, pagination, and rows stay consistent and fast.
        let mut img_clauses = Vec::<String>::new();
        let mut img_binds = Vec::<String>::new();
        let mut vid_clauses = Vec::<String>::new();
        let mut vid_binds = Vec::<String>::new();
        let mut video_impossible = false;

        if q.favorite_only == Some(true) {
            img_clauses.push("g.favorite = 1".into());
            vid_clauses.push("v.favorite = 1".into());
        }
        if let Some(cid) = q
            .collection_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let idx = img_binds.len() + 1;
            img_clauses.push(format!("g.collection_id = ?{idx}"));
            img_binds.push(cid.to_string());
            video_impossible = true;
        }
        if let Some(sid) = q
            .story_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let idx = img_binds.len() + 1;
            img_clauses.push(format!("g.story_id = ?{idx}"));
            img_binds.push(sid.to_string());
            video_impossible = true;
        }
        if q.versioned_only == Some(true) {
            img_clauses.push(
                "(g.parent_image_id IS NOT NULL OR EXISTS (SELECT 1 FROM generated_images c WHERE c.parent_image_id = g.id))"
                    .into(),
            );
            video_impossible = true;
        }
        if let Some(min_dim) = q.min_dimension.filter(|v| *v > 0) {
            let idx_i = img_binds.len() + 1;
            img_clauses.push(format!("(g.width >= ?{idx_i} OR g.height >= ?{idx_i})"));
            img_binds.push(min_dim.to_string());
            let idx_v = vid_binds.len() + 1;
            vid_clauses.push(format!("(v.width >= ?{idx_v} OR v.height >= ?{idx_v})"));
            vid_binds.push(min_dim.to_string());
        }
        if let Some(after) = q
            .created_after
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let idx_i = img_binds.len() + 1;
            img_clauses.push(format!("g.created_at >= ?{idx_i}"));
            img_binds.push(after.to_string());
            let idx_v = vid_binds.len() + 1;
            vid_clauses.push(format!("v.created_at >= ?{idx_v}"));
            vid_binds.push(after.to_string());
        }
        if let Some(m) = q
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "all")
        {
            let pat = format!("%{}%", m.to_ascii_lowercase());
            let idx_i = img_binds.len() + 1;
            img_clauses.push(format!("LOWER(g.checkpoint) LIKE ?{idx_i}"));
            img_binds.push(pat.clone());
            let idx_v = vid_binds.len() + 1;
            vid_clauses.push(format!("LOWER(v.checkpoint) LIKE ?{idx_v}"));
            vid_binds.push(pat);
        }
        match q.aspect_ratio.as_deref().unwrap_or("all") {
            "landscape" => {
                img_clauses.push("g.width > g.height AND g.width > 0 AND g.height > 0".into());
                vid_clauses.push("v.width > v.height AND v.width > 0 AND v.height > 0".into());
            }
            "portrait" => {
                img_clauses.push("g.height > g.width AND g.width > 0 AND g.height > 0".into());
                vid_clauses.push("v.height > v.width AND v.width > 0 AND v.height > 0".into());
            }
            "square" => {
                img_clauses.push("g.width = g.height AND g.width > 0".into());
                vid_clauses.push("v.width = v.height AND v.width > 0".into());
            }
            _ => {}
        }
        if let Some(s) = q.search.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let pat = format!("%{}%", s.to_ascii_lowercase());
            let idx_i = img_binds.len() + 1;
            img_clauses.push(format!(
                "(LOWER(g.prompt) LIKE ?{idx_i} OR LOWER(g.negative_prompt) LIKE ?{idx_i} OR LOWER(g.checkpoint) LIKE ?{idx_i} OR LOWER(g.tags_json) LIKE ?{idx_i} OR LOWER(g.file_name) LIKE ?{idx_i} OR LOWER(g.workflow_id) LIKE ?{idx_i} OR LOWER(g.sampler) LIKE ?{idx_i} OR CAST(g.seed AS TEXT) LIKE ?{idx_i})"
            ));
            img_binds.push(pat.clone());
            let idx_v = vid_binds.len() + 1;
            vid_clauses.push(format!(
                "(LOWER(v.prompt) LIKE ?{idx_v} OR LOWER(v.negative_prompt) LIKE ?{idx_v} OR LOWER(v.checkpoint) LIKE ?{idx_v} OR LOWER(v.tags_json) LIKE ?{idx_v} OR LOWER(v.file_name) LIKE ?{idx_v} OR LOWER(v.workflow_id) LIKE ?{idx_v} OR LOWER(v.sampler) LIKE ?{idx_v} OR CAST(v.seed AS TEXT) LIKE ?{idx_v})"
            ));
            vid_binds.push(pat);
        }

        let img_where = if img_clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", img_clauses.join(" AND "))
        };
        let vid_where = if vid_clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", vid_clauses.join(" AND "))
        };

        let img_refs: Vec<&dyn rusqlite::ToSql> = img_binds
            .iter()
            .map(|s| s as &dyn rusqlite::ToSql)
            .collect();
        let image_count: usize = connection
            .query_row(
                &format!("SELECT COUNT(*) FROM generated_images g {img_where}"),
                img_refs.as_slice(),
                |row| row.get::<_, i64>(0),
            )
            .map_err(|e| format!("Could not count library images: {e}"))?
            .max(0) as usize;

        let vid_refs: Vec<&dyn rusqlite::ToSql> = vid_binds
            .iter()
            .map(|s| s as &dyn rusqlite::ToSql)
            .collect();
        let video_count: usize = if video_impossible {
            0
        } else {
            connection
                .query_row(
                    &format!("SELECT COUNT(*) FROM generated_videos v {vid_where}"),
                    vid_refs.as_slice(),
                    |row| row.get::<_, i64>(0),
                )
                .unwrap_or(0)
                .max(0) as usize
        };

        let mut models_set = HashSet::<String>::new();
        if let Ok(mut stmt) = connection.prepare(
            "SELECT DISTINCT TRIM(checkpoint) FROM generated_images WHERE TRIM(checkpoint) != ''
             UNION
             SELECT DISTINCT TRIM(checkpoint) FROM generated_videos WHERE TRIM(checkpoint) != ''",
        ) {
            if let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0)) {
                for name in rows.flatten() {
                    if !name.is_empty() {
                        models_set.insert(name);
                    }
                }
            }
        }
        let mut models: Vec<String> = models_set.into_iter().collect();
        models.sort();

        let requested_type = q.media_type.as_deref().unwrap_or("all");
        let sort_key = q.sort_by.as_deref().unwrap_or("newest");
        let missing_only = q.missing_only == Some(true);
        let offset = q.offset.unwrap_or(0);
        let limit = q.limit.map(|l| l.clamp(1, 5000));
        let fetch_cap = limit.map(|l| l.saturating_add(offset)).unwrap_or(5000);

        let img_order = match sort_key {
            "oldest" => "ORDER BY g.created_at ASC",
            "name" => "ORDER BY LOWER(g.prompt) ASC, LOWER(g.file_name) ASC",
            _ => "ORDER BY g.created_at DESC",
        };
        let vid_order = match sort_key {
            "oldest" => "ORDER BY v.created_at ASC",
            "name" => "ORDER BY LOWER(v.prompt) ASC, LOWER(v.file_name) ASC",
            _ => "ORDER BY v.created_at DESC",
        };

        let mut all_items = Vec::<Value>::new();

        if requested_type == "all" || requested_type == "image" {
            let sql_offset = if !missing_only && requested_type == "image" {
                offset
            } else {
                0
            };
            let sql_limit = if missing_only {
                5000
            } else if requested_type == "image" {
                limit.unwrap_or(5000)
            } else {
                fetch_cap
            };
            let sql = format!(
                "SELECT g.id, g.job_id, g.file_path, g.file_name, g.format, g.width, g.height,
                        g.size_bytes, g.prompt, g.negative_prompt, g.seed, g.checkpoint, g.loras_json,
                        g.workflow_id, g.sampler, g.scheduler, g.steps, g.cfg, g.denoise, g.mode,
                        g.favorite, g.tags_json, g.collection_id, g.created_at, g.character_id,
                        g.lora_recipe_id, g.story_id, g.story_scene_id, g.parent_image_id,
                        json_extract(j.settings_json, '$.inputImagePath') AS source_image_path,
                        (SELECT COUNT(*) FROM generated_images c WHERE c.parent_image_id = g.id) AS child_count
                 FROM generated_images g
                 LEFT JOIN generation_jobs j ON g.job_id = j.id
                 {img_where}
                 {img_order}
                 LIMIT {sql_limit} OFFSET {sql_offset}"
            );
            let mut stmt = connection
                .prepare(&sql)
                .map_err(|error| format!("Could not prepare library image query: {error}"))?;
            let mut images = stmt
                .query_map(img_refs.as_slice(), map_image_row)
                .map_err(|error| format!("Could not query library images: {error}"))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| format!("Could not map library images: {error}"))?;
            attach_operation_lineage(connection, &mut images)?;
            for img in images {
                let file_path = img["filePath"].as_str().unwrap_or_default().to_string();
                let available = check_file_exists_cached(&file_path);
                let prompt = img["prompt"].as_str().unwrap_or_default();
                let file_name = img["fileName"].as_str().unwrap_or_default();
                let checkpoint = img["checkpoint"].as_str().unwrap_or_default().trim();
                let title = {
                    let s = summarize_prompt(prompt);
                    if s.is_empty() {
                        file_name.to_string()
                    } else {
                        s
                    }
                };
                let id = img["id"].as_str().unwrap_or_default().to_string();
                all_items.push(json!({
                    "id": format!("image:{id}"),
                    "mediaType": "image",
                    "sourceId": id,
                    "title": title,
                    "description": prompt,
                    "thumbnailPath": if available { Value::String(file_path.clone()) } else { Value::Null },
                    "mediaPath": if available { Value::String(file_path) } else { Value::Null },
                    "width": img["width"],
                    "height": img["height"],
                    "model": if checkpoint.is_empty() { Value::Null } else { Value::String(checkpoint.to_string()) },
                    "workflowId": img["workflowId"],
                    "tags": img["tags"],
                    "favorite": img["favorite"],
                    "favoriteSupported": true,
                    "collectionId": img["collectionId"],
                    "createdAt": img["createdAt"],
                    "updatedAt": img["createdAt"],
                    "available": available,
                    "workspace": "create",
                    "image": img
                }));
            }
        }

        if !video_impossible
            && video_count > 0
            && (requested_type == "all" || requested_type == "video")
        {
            let sql_offset = if !missing_only && requested_type == "video" {
                offset
            } else {
                0
            };
            let sql_limit = if missing_only {
                5000
            } else if requested_type == "video" {
                limit.unwrap_or(5000)
            } else {
                fetch_cap
            };
            let video_sql = format!(
                "SELECT v.id, v.job_id, v.file_path, v.file_name, v.container, v.width, v.height,
                        v.size_bytes, v.duration_seconds, v.fps, v.frame_count, v.prompt,
                        v.negative_prompt, v.seed, v.checkpoint, v.loras_json, v.workflow_id,
                        v.sampler, v.scheduler, v.steps, v.cfg, v.denoise, v.mode, v.favorite,
                        v.tags_json, v.created_at
                 FROM generated_videos v
                 {vid_where}
                 {vid_order}
                 LIMIT {sql_limit} OFFSET {sql_offset}"
            );
            if let Ok(mut stmt) = connection.prepare(&video_sql) {
                if let Ok(rows) = stmt.query_map(vid_refs.as_slice(), |row| {
                    let loras_raw: String = row.get(15)?;
                    let tags_raw: String = row.get(24)?;
                    Ok(json!({
                        "id": row.get::<_, String>(0)?,
                        "jobId": row.get::<_, String>(1)?,
                        "filePath": row.get::<_, String>(2)?,
                        "fileName": row.get::<_, String>(3)?,
                        "container": row.get::<_, String>(4)?,
                        "width": row.get::<_, i64>(5)?,
                        "height": row.get::<_, i64>(6)?,
                        "sizeBytes": row.get::<_, i64>(7)?,
                        "durationSeconds": row.get::<_, f64>(8)?,
                        "fps": row.get::<_, f64>(9)?,
                        "frameCount": row.get::<_, i64>(10)?,
                        "prompt": row.get::<_, String>(11)?,
                        "negativePrompt": row.get::<_, String>(12)?,
                        "seed": row.get::<_, i64>(13)?,
                        "checkpoint": row.get::<_, String>(14)?,
                        "loras": parse_json_or(&loras_raw, json!([])),
                        "workflowId": row.get::<_, String>(16)?,
                        "sampler": row.get::<_, String>(17)?,
                        "scheduler": row.get::<_, String>(18)?,
                        "steps": row.get::<_, i64>(19)?,
                        "cfg": row.get::<_, f64>(20)?,
                        "denoise": row.get::<_, f64>(21)?,
                        "mode": row.get::<_, String>(22)?,
                        "favorite": row.get::<_, i64>(23)? != 0,
                        "tags": parse_json_or(&tags_raw, json!([])),
                        "createdAt": row.get::<_, String>(25)?
                    }))
                }) {
                    for video in rows.flatten() {
                        let file_path = video["filePath"].as_str().unwrap_or_default().to_string();
                        let available = check_file_exists_cached(&file_path);
                        let prompt = video["prompt"].as_str().unwrap_or_default();
                        let file_name = video["fileName"].as_str().unwrap_or_default();
                        let checkpoint = video["checkpoint"].as_str().unwrap_or_default().trim();
                        let title = {
                            let s = summarize_prompt(prompt);
                            if s.is_empty() {
                                file_name.to_string()
                            } else {
                                s
                            }
                        };
                        let id = video["id"].as_str().unwrap_or_default().to_string();
                        let duration_seconds = video["durationSeconds"].clone();
                        let fps = video["fps"].clone();
                        let frame_count = video["frameCount"].clone();
                        all_items.push(json!({
                            "id": format!("video:{id}"),
                            "mediaType": "video",
                            "sourceId": id,
                            "title": title,
                            "description": prompt,
                            "thumbnailPath": if available { Value::String(file_path.clone()) } else { Value::Null },
                            "mediaPath": if available { Value::String(file_path) } else { Value::Null },
                            "width": video["width"],
                            "height": video["height"],
                            "model": if checkpoint.is_empty() { Value::Null } else { Value::String(checkpoint.to_string()) },
                            "workflowId": video["workflowId"],
                            "tags": video["tags"],
                            "favorite": video["favorite"],
                            "favoriteSupported": true,
                            "collectionId": Value::Null,
                            "createdAt": video["createdAt"],
                            "updatedAt": video["createdAt"],
                            "available": available,
                            "workspace": "video",
                            "video": video,
                            "durationSeconds": duration_seconds,
                            "fps": fps,
                            "frameCount": frame_count
                        }));
                    }
                }
            }
        }

        let (items, final_image_count, final_video_count) = if missing_only {
            let mut missing: Vec<Value> = all_items
                .into_iter()
                .filter(|item| item["available"].as_bool() != Some(true))
                .collect();
            let miss_img = missing
                .iter()
                .filter(|i| i["mediaType"].as_str() == Some("image"))
                .count();
            let miss_vid = missing
                .iter()
                .filter(|i| i["mediaType"].as_str() == Some("video"))
                .count();
            match sort_key {
                "name" => missing.sort_by(|a, b| {
                    a["title"]
                        .as_str()
                        .unwrap_or_default()
                        .cmp(b["title"].as_str().unwrap_or_default())
                }),
                "oldest" => missing.sort_by(|a, b| {
                    a["createdAt"]
                        .as_str()
                        .unwrap_or_default()
                        .cmp(b["createdAt"].as_str().unwrap_or_default())
                }),
                _ => missing.sort_by(|a, b| {
                    b["createdAt"]
                        .as_str()
                        .unwrap_or_default()
                        .cmp(a["createdAt"].as_str().unwrap_or_default())
                }),
            }
            let slice_iter = missing.into_iter().skip(offset);
            let paged: Vec<Value> = match limit {
                Some(l) => slice_iter.take(l).collect(),
                None => slice_iter.collect(),
            };
            (paged, miss_img, miss_vid)
        } else if requested_type == "all" && video_count > 0 {
            match sort_key {
                "name" => all_items.sort_by(|a, b| {
                    a["title"]
                        .as_str()
                        .unwrap_or_default()
                        .cmp(b["title"].as_str().unwrap_or_default())
                }),
                "oldest" => all_items.sort_by(|a, b| {
                    a["createdAt"]
                        .as_str()
                        .unwrap_or_default()
                        .cmp(b["createdAt"].as_str().unwrap_or_default())
                }),
                _ => all_items.sort_by(|a, b| {
                    b["createdAt"]
                        .as_str()
                        .unwrap_or_default()
                        .cmp(a["createdAt"].as_str().unwrap_or_default())
                }),
            }
            let slice_iter = all_items.into_iter().skip(offset);
            let paged: Vec<Value> = match limit {
                Some(l) => slice_iter.take(l).collect(),
                None => slice_iter.collect(),
            };
            (paged, image_count, video_count)
        } else {
            (all_items, image_count, video_count)
        };

        let total = match requested_type {
            "image" => final_image_count,
            "video" => final_video_count,
            _ => final_image_count + final_video_count,
        };
        let has_more = offset.saturating_add(items.len()) < total;

        Ok(json!({
            "items": items,
            "counts": {
                "all": final_image_count + final_video_count,
                "image": final_image_count,
                "video": final_video_count
            },
            "models": models,
            "total": total,
            "offset": offset,
            "limit": limit,
            "hasMore": has_more
        }))
    })
}

#[tauri::command]
pub(crate) fn toggle_image_favorite(id: String) -> Result<Option<Value>, String> {
    if id.is_empty() || id.len() > 128 {
        return Err("Image ID is invalid.".into());
    }
    let connection = open_vault_db()?;
    let changed = connection
        .execute(
            "UPDATE generated_images SET favorite = CASE WHEN favorite = 1 THEN 0 ELSE 1 END WHERE id = ?1",
            [&id],
        )
        .map_err(|error| format!("Could not update image favorite: {error}"))?;
    if changed == 0 {
        return Ok(None);
    }
    get_image_by_id_from_db(&connection, &id)
}

fn update_image_meta_in_db(
    connection: &Connection,
    id: &str,
    updates: &Value,
) -> Result<Option<Value>, String> {
    if id.is_empty() || id.len() > 128 {
        return Err("Image ID is invalid.".into());
    }
    let obj = updates
        .as_object()
        .ok_or_else(|| "Image metadata updates must be an object.".to_string())?;

    let tags_json: Option<String> = if let Some(tags_val) = obj.get("tags") {
        let tags: Vec<String> = serde_json::from_value(tags_val.clone())
            .map_err(|_| "Tags must be an array of strings.".to_string())?;
        if tags.len() > 24 || tags.iter().any(|t| t.chars().count() > 64) {
            return Err("At most 24 tags of 64 characters each are allowed.".into());
        }
        Some(serde_json::to_string(&tags).unwrap_or_else(|_| "[]".into()))
    } else {
        None
    };

    let collection_update: Option<Option<String>> =
        if let Some(collection_val) = obj.get("collectionId") {
            let collection_id: Option<String> = match collection_val {
                Value::Null => None,
                Value::String(s) if s.len() <= 100 => Some(s.clone()),
                _ => return Err("Collection ID is invalid.".into()),
            };
            Some(collection_id)
        } else {
            None
        };

    let story_update: Option<Option<String>> = if let Some(story_val) = obj.get("storyId") {
        let story_id: Option<String> = match story_val {
            Value::Null => None,
            Value::String(s) if s.trim().is_empty() => None,
            Value::String(s) if s.len() <= 100 => Some(s.clone()),
            _ => return Err("Story project ID is invalid.".into()),
        };
        Some(story_id)
    } else {
        None
    };

    if get_image_by_id_from_db(connection, id)?.is_none() {
        return Ok(None);
    }

    if let Some(ref tags_json) = tags_json {
        connection
            .execute(
                "UPDATE generated_images SET tags_json = ?1 WHERE id = ?2",
                params![tags_json, id],
            )
            .map_err(|error| format!("Could not update image tags: {error}"))?;
    }
    if let Some(ref collection_id) = collection_update {
        connection
            .execute(
                "UPDATE generated_images SET collection_id = ?1 WHERE id = ?2",
                params![collection_id, id],
            )
            .map_err(|error| format!("Could not update image collection: {error}"))?;
    }
    if let Some(ref story_id) = story_update {
        connection
            .execute(
                "UPDATE generated_images SET story_id = ?1 WHERE id = ?2",
                params![story_id, id],
            )
            .map_err(|error| format!("Could not update image project: {error}"))?;
    }
    get_image_by_id_from_db(connection, id)
}

#[tauri::command]
pub(crate) fn update_image_meta(id: String, updates: Value) -> Result<Option<Value>, String> {
    let connection = open_vault_db()?;
    update_image_meta_in_db(&connection, &id, &updates)
}

fn delete_image_inner(
    connection: &Connection,
    approved_output_roots: &[PathBuf],
    id: &str,
) -> Result<bool, String> {
    let Some(img) = get_image_by_id_from_db(connection, id)? else {
        return Ok(false);
    };
    archive_deleted_image_metadata(&img, "user_delete");
    if let Some(file_path) = img["filePath"].as_str() {
        invalidate_file_exists_cache(file_path);
        if let Ok(canonical) =
            canonicalize_approved_path(Path::new(file_path), approved_output_roots)
        {
            let _ = fs::remove_file(canonical);
        }
    }
    connection
        .execute("DELETE FROM generated_images WHERE id = ?1", [id])
        .map_err(|error| format!("Could not delete image record: {error}"))?;
    Ok(true)
}

fn approved_output_roots(app: &tauri::AppHandle) -> Result<Vec<PathBuf>, String> {
    let (store, defaults, _) = settings_context(app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let pictures_dir = app
        .path()
        .picture_dir()
        .map_err(|error| format!("Could not resolve Pictures dir: {error}"))?;
    Ok([
        settings.output_directory,
        pictures_dir
            .join("Kirea Studio")
            .to_string_lossy()
            .into_owned(),
    ]
    .into_iter()
    .filter(|p| !p.trim().is_empty())
    .map(PathBuf::from)
    .collect())
}

#[tauri::command]
pub(crate) fn delete_image(app: tauri::AppHandle, id: String) -> Result<(), String> {
    if id.is_empty() || id.len() > 128 {
        return Err("Image ID is invalid.".into());
    }
    let roots = approved_output_roots(&app)?;
    let connection = open_vault_db()?;
    delete_image_inner(&connection, &roots, &id)?;
    Ok(())
}

#[tauri::command]
pub(crate) async fn export_image(
    app: tauri::AppHandle,
    id: String,
    format: String,
    strip_metadata: bool,
) -> Result<Option<String>, String> {
    if id.is_empty() || id.len() > 128 {
        return Err("Image ID is invalid.".into());
    }
    if !matches!(format.as_str(), "png" | "jpeg" | "webp") {
        return Err("Unsupported export format.".into());
    }
    let connection = open_vault_db()?;
    let img = get_image_by_id_from_db(&connection, &id)?
        .ok_or_else(|| "Source image was not found in the library.".to_string())?;
    let file_path = img["filePath"]
        .as_str()
        .filter(|p| Path::new(p).is_file())
        .ok_or_else(|| "Source image file was not found on disk.".to_string())?
        .to_string();
    let file_name = img["fileName"].as_str().unwrap_or("image.png");
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("image");
    let ext = if format == "jpeg" {
        "jpg"
    } else {
        format.as_str()
    };
    let default_dir = app
        .path()
        .picture_dir()
        .unwrap_or_else(|_| PathBuf::from("."));
    let default_name = format!("{stem}.{ext}");

    use tauri_plugin_dialog::DialogExt;
    let dialog_app = app.clone();
    let fmt_upper = format.to_ascii_uppercase();
    let ext_owned = ext.to_string();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        dialog_app
            .dialog()
            .file()
            .set_title("Export Generated Image")
            .set_directory(default_dir)
            .set_file_name(&default_name)
            .add_filter(format!("{fmt_upper} Image"), &[ext_owned.as_str()])
            .blocking_save_file()
    })
    .await
    .map_err(|error| format!("Export dialog failed: {error}"))?;

    let Some(picked) = picked else {
        return Ok(None);
    };
    let dest_path = picked
        .into_path()
        .map_err(|error| format!("Invalid export destination: {error}"))?;

    let saved =
        export_image_to_destination(Path::new(&file_path), &dest_path, &format, strip_metadata)?;
    Ok(Some(saved))
}

#[tauri::command]
pub(crate) fn batch_delete_library_media(
    app: tauri::AppHandle,
    ids: Vec<String>,
) -> Result<Value, String> {
    let roots = approved_output_roots(&app)?;
    let connection = open_vault_db()?;
    let mut deleted_ids = Vec::new();
    let mut failed_ids = Vec::new();

    for id in ids {
        if let Some(source_id) = id.strip_prefix("image:") {
            match delete_image_inner(&connection, &roots, source_id) {
                Ok(true) => deleted_ids.push(id),
                _ => failed_ids.push(id),
            }
        } else if let Some(source_id) = id.strip_prefix("video:") {
            match delete_video_inner(&connection, &roots, source_id) {
                Ok(true) => deleted_ids.push(id),
                _ => failed_ids.push(id),
            }
        } else {
            failed_ids.push(id);
        }
    }
    Ok(json!({ "deletedIds": deleted_ids, "failedIds": failed_ids }))
}

#[tauri::command]
pub(crate) fn batch_export_library_media(
    ids: Vec<String>,
    destination_dir: String,
) -> Result<Value, String> {
    let dest = PathBuf::from(&destination_dir);
    if !dest.is_dir() {
        return Err("Target destination directory does not exist or is not a directory.".into());
    }
    let connection = open_vault_db()?;
    let mut exported_count = 0_usize;
    for id in ids {
        if let Some(source_id) = id.strip_prefix("image:") {
            let Ok(Some(img)) = get_image_by_id_from_db(&connection, source_id) else {
                continue;
            };
            let Some(src) = img["filePath"].as_str() else {
                continue;
            };
            let file_name = img["fileName"].as_str().unwrap_or("image.png");
            let target = dest.join(file_name);
            if export_image_to_destination(Path::new(src), &target, "png", false).is_ok() {
                exported_count += 1;
            }
        } else if let Some(source_id) = id.strip_prefix("video:") {
            let Ok(Some(video)) = get_video_by_id_from_db(&connection, source_id) else {
                continue;
            };
            let Some(src) = video["filePath"].as_str() else {
                continue;
            };
            let file_name = video["fileName"].as_str().unwrap_or("video.mp4");
            let target = dest.join(file_name);
            if fs::copy(src, &target).is_ok() {
                exported_count += 1;
            }
        }
    }
    Ok(json!({ "exportedCount": exported_count, "destinationDir": destination_dir }))
}

fn batch_set_library_collection_in_db(
    connection: &Connection,
    ids: &[String],
    collection_id: Option<&str>,
) -> Result<Value, String> {
    let normalized_collection = collection_id.map(str::trim).filter(|s| !s.is_empty());
    if normalized_collection.is_some_and(|s| s.len() > 100) {
        return Err("Collection ID is invalid.".into());
    }

    let mut parsed_ids: Vec<(&str, &str, &str)> = Vec::with_capacity(ids.len());
    let mut invalid_ids: Vec<String> = Vec::new();
    for id in ids {
        if id.len() > 128 {
            invalid_ids.push(id.clone());
            continue;
        }
        if let Some(source_id) = id.strip_prefix("image:") {
            if !source_id.trim().is_empty() {
                parsed_ids.push((id.as_str(), "image", source_id));
                continue;
            }
        } else if let Some(source_id) = id.strip_prefix("video:") {
            if !source_id.trim().is_empty() {
                parsed_ids.push((id.as_str(), "video", source_id));
                continue;
            }
        }
        invalid_ids.push(id.clone());
    }

    if !invalid_ids.is_empty() {
        return Err(format!(
            "Invalid library media ID(s): {}. Expected \"image:<id>\" or \"video:<id>\".",
            invalid_ids.join(", ")
        ));
    }

    let mut updated_count = 0_usize;
    let mut skipped_count = 0_usize;
    let mut not_found_ids: Vec<String> = Vec::new();
    for (full_id, kind, source_id) in parsed_ids {
        match kind {
            "image" => {
                let changed = connection
                    .execute(
                        "UPDATE generated_images SET collection_id = ?1 WHERE id = ?2",
                        params![normalized_collection, source_id],
                    )
                    .map_err(|error| format!("Could not update image collection: {error}"))?;
                if changed > 0 {
                    updated_count += 1;
                } else {
                    not_found_ids.push(full_id.to_string());
                }
            }
            "video" => {
                skipped_count += 1;
            }
            _ => unreachable!(),
        }
    }

    Ok(json!({
        "updatedCount": updated_count,
        "skippedCount": skipped_count,
        "notFoundIds": not_found_ids
    }))
}

#[tauri::command]
pub(crate) fn batch_set_library_collection(
    ids: Vec<String>,
    collection_id: Option<String>,
) -> Result<Value, String> {
    let connection = open_vault_db()?;
    batch_set_library_collection_in_db(&connection, &ids, collection_id.as_deref())
}

#[tauri::command]
pub(crate) fn batch_set_library_favorite(
    ids: Vec<String>,
    favorite: bool,
) -> Result<Value, String> {
    let connection = open_vault_db()?;
    let mut updated_count = 0_usize;
    let target_val = i32::from(favorite);
    for id in ids {
        if let Some(source_id) = id.strip_prefix("image:") {
            if connection
                .execute(
                    "UPDATE generated_images SET favorite = ?1 WHERE id = ?2 AND favorite != ?1",
                    params![target_val, source_id],
                )
                .is_ok_and(|n| n > 0)
            {
                updated_count += 1;
            }
        } else if let Some(source_id) = id.strip_prefix("video:") {
            if connection
                .execute(
                    "UPDATE generated_videos SET favorite = ?1 WHERE id = ?2 AND favorite != ?1",
                    params![target_val, source_id],
                )
                .is_ok_and(|n| n > 0)
            {
                updated_count += 1;
            }
        }
    }
    Ok(json!({ "updatedCount": updated_count }))
}

#[tauri::command]
pub(crate) fn list_collections() -> Result<Vec<Value>, String> {
    let connection = open_vault_db()?;
    let mut stmt = connection
        .prepare(
            "SELECT c.id, c.name, c.description, c.created_at, COUNT(i.id) AS image_count
             FROM collections c
             LEFT JOIN generated_images i ON i.collection_id = c.id
             GROUP BY c.id
             ORDER BY c.created_at DESC",
        )
        .map_err(|error| format!("Could not query collections: {error}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(json!({
                "id": row.get::<_, String>(0)?,
                "name": row.get::<_, String>(1)?,
                "description": row.get::<_, String>(2)?,
                "createdAt": row.get::<_, String>(3)?,
                "imageCount": row.get::<_, i64>(4)?
            }))
        })
        .map_err(|error| format!("Could not map collections: {error}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Could not read collections: {error}"))?;
    Ok(rows)
}

#[tauri::command]
pub(crate) fn create_collection(
    name: String,
    description: Option<String>,
) -> Result<Value, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 80 {
        return Err("Collection name must be 1 to 80 characters.".into());
    }
    let desc = description.unwrap_or_default().trim().to_string();
    if desc.chars().count() > 300 {
        return Err("Collection description must be 300 characters or fewer.".into());
    }
    let id = short_id("col");
    let created_at = chrono_now();
    let connection = open_vault_db()?;
    connection
        .execute(
            "INSERT INTO collections (id, name, description, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![&id, trimmed, &desc, &created_at],
        )
        .map_err(|error| format!("Could not create collection: {error}"))?;
    Ok(json!({
        "id": id,
        "name": trimmed,
        "description": desc,
        "createdAt": created_at,
        "imageCount": 0
    }))
}

#[tauri::command]
pub(crate) fn delete_collection(id: String) -> Result<(), String> {
    if id.is_empty() || id.len() > 100 {
        return Err("Collection ID is invalid.".into());
    }
    let connection = open_vault_db()?;
    connection
        .execute("DELETE FROM collections WHERE id = ?1", [&id])
        .map_err(|error| format!("Could not delete collection: {error}"))?;
    Ok(())
}

#[tauri::command]
pub(crate) fn list_prompts() -> Result<Vec<Value>, String> {
    let connection = open_vault_db()?;
    let mut stmt = connection
        .prepare(
            "SELECT id, title, prompt, negative_prompt, tags_json, favorite, usage_count, last_used_at, created_at
             FROM prompts ORDER BY COALESCE(last_used_at, created_at) DESC LIMIT 200",
        )
        .map_err(|error| format!("Could not query prompts: {error}"))?;
    let rows = stmt
        .query_map([], |row| {
            let tags_raw: String = row.get(4)?;
            Ok(json!({
                "id": row.get::<_, String>(0)?,
                "title": row.get::<_, String>(1)?,
                "prompt": row.get::<_, String>(2)?,
                "negativePrompt": row.get::<_, String>(3)?,
                "tags": parse_json_or(&tags_raw, json!([])),
                "favorite": row.get::<_, i64>(5)? != 0,
                "usageCount": row.get::<_, i64>(6)?,
                "lastUsedAt": row.get::<_, Option<String>>(7)?,
                "createdAt": row.get::<_, String>(8)?
            }))
        })
        .map_err(|error| format!("Could not map prompts: {error}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Could not read prompts: {error}"))?;
    Ok(rows)
}

#[tauri::command]
pub(crate) fn save_prompt(record: Value) -> Result<Value, String> {
    let title = record
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty() && t.chars().count() <= 120)
        .ok_or_else(|| "Prompt title must be 1 to 120 characters.".to_string())?;
    let prompt = record
        .get("prompt")
        .and_then(Value::as_str)
        .filter(|p| p.chars().count() <= 10_000)
        .ok_or_else(|| "Prompt text is invalid.".to_string())?;
    let negative_prompt = record
        .get("negativePrompt")
        .and_then(Value::as_str)
        .filter(|p| p.chars().count() <= 10_000)
        .unwrap_or("");
    let tags: Vec<String> = record
        .get("tags")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let favorite = record
        .get("favorite")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let id = record
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= 100)
        .map(str::to_owned)
        .unwrap_or_else(|| short_id("pr"));
    let now = chrono_now();
    let tags_json = serde_json::to_string(&tags).unwrap_or_else(|_| "[]".into());
    let connection = open_vault_db()?;
    connection
        .execute(
            "INSERT INTO prompts (id, title, prompt, negative_prompt, tags_json, favorite, usage_count, last_used_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, NULL, ?7)
             ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                prompt = excluded.prompt,
                negative_prompt = excluded.negative_prompt,
                tags_json = excluded.tags_json,
                favorite = excluded.favorite",
            params![&id, title, prompt, negative_prompt, &tags_json, i32::from(favorite), &now],
        )
        .map_err(|error| format!("Could not save prompt: {error}"))?;
    Ok(json!({
        "id": id,
        "title": title,
        "prompt": prompt,
        "negativePrompt": negative_prompt,
        "tags": tags,
        "favorite": favorite,
        "usageCount": 0,
        "lastUsedAt": null,
        "createdAt": now
    }))
}

#[tauri::command]
pub(crate) fn delete_prompt(id: String) -> Result<(), String> {
    if id.is_empty() || id.len() > 100 {
        return Err("Prompt ID is invalid.".into());
    }
    let connection = open_vault_db()?;
    connection
        .execute("DELETE FROM prompts WHERE id = ?1", [&id])
        .map_err(|error| format!("Could not delete prompt: {error}"))?;
    Ok(())
}

#[tauri::command]
pub(crate) fn list_lora_recipes() -> Result<Vec<Value>, String> {
    let connection = open_vault_db()?;
    let mut items_by_recipe: HashMap<String, Vec<Value>> = HashMap::new();
    {
        let mut item_stmt = connection
            .prepare(
                "SELECT recipe_id, position, lora_path, lora_name, architecture,
                        strength_model, strength_clip, enabled, trigger_words_json
                 FROM lora_recipe_items ORDER BY recipe_id, position ASC",
            )
            .map_err(|error| format!("Could not query LoRA recipe items: {error}"))?;
        let item_rows = item_stmt
            .query_map([], |row| {
                let recipe_id: String = row.get(0)?;
                let triggers_raw: String = row.get(8)?;
                Ok((
                    recipe_id,
                    json!({
                        "position": row.get::<_, i64>(1)?,
                        "loraPath": row.get::<_, String>(2)?,
                        "loraName": row.get::<_, String>(3)?,
                        "architecture": row.get::<_, String>(4)?,
                        "strengthModel": row.get::<_, f64>(5)?,
                        "strengthClip": row.get::<_, f64>(6)?,
                        "enabled": row.get::<_, i64>(7)? != 0,
                        "triggerWords": parse_json_or(&triggers_raw, json!([]))
                    }),
                ))
            })
            .map_err(|error| format!("Could not map LoRA recipe items: {error}"))?;
        for row in item_rows.flatten() {
            items_by_recipe.entry(row.0).or_default().push(row.1);
        }
    }

    let mut stmt = connection
        .prepare(
            "SELECT id, name, description, mode, workflow_id, architecture, checkpoint_path,
                    checkpoint_name, base_prompt, negative_prompt, settings_json,
                    cover_image_path, tags_json, favorite, usage_count, last_used_at,
                    created_at, updated_at
             FROM lora_recipes ORDER BY updated_at DESC",
        )
        .map_err(|error| format!("Could not query LoRA recipes: {error}"))?;
    let rows = stmt
        .query_map([], |row| {
            let id: String = row.get(0)?;
            let settings_raw: String = row.get(10)?;
            let tags_raw: String = row.get(12)?;
            Ok(json!({
                "id": id,
                "name": row.get::<_, String>(1)?,
                "description": row.get::<_, String>(2)?,
                "mode": row.get::<_, String>(3)?,
                "workflowId": row.get::<_, Option<String>>(4)?,
                "architecture": row.get::<_, String>(5)?,
                "checkpointPath": row.get::<_, Option<String>>(6)?,
                "checkpointName": row.get::<_, Option<String>>(7)?,
                "basePrompt": row.get::<_, String>(8)?,
                "negativePrompt": row.get::<_, String>(9)?,
                "settings": parse_json_or(&settings_raw, json!({})),
                "coverImagePath": row.get::<_, Option<String>>(11)?,
                "tags": parse_json_or(&tags_raw, json!([])),
                "favorite": row.get::<_, i64>(13)? != 0,
                "usageCount": row.get::<_, i64>(14)?,
                "lastUsedAt": row.get::<_, Option<String>>(15)?,
                "createdAt": row.get::<_, String>(16)?,
                "updatedAt": row.get::<_, String>(17)?,
                "items": items_by_recipe.get(&id).cloned().unwrap_or_default()
            }))
        })
        .map_err(|error| format!("Could not map LoRA recipes: {error}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Could not read LoRA recipes: {error}"))?;
    Ok(rows)
}

#[tauri::command]
pub(crate) fn save_lora_recipe(input: Value) -> Result<Value, String> {
    let name = input
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|n| !n.is_empty() && n.chars().count() <= 120)
        .ok_or_else(|| "Recipe name must be 1 to 120 characters.".to_string())?;
    let id = input
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= 100)
        .map(str::to_owned)
        .unwrap_or_else(|| short_id("rec"));
    let now = chrono_now();
    let mut connection = open_vault_db()?;
    let tx = connection
        .transaction()
        .map_err(|error| format!("Could not start recipe transaction: {error}"))?;

    let settings_json = serde_json::to_string(input.get("settings").unwrap_or(&json!({})))
        .unwrap_or_else(|_| "{}".into());
    let tags_json = serde_json::to_string(input.get("tags").unwrap_or(&json!([])))
        .unwrap_or_else(|_| "[]".into());
    let favorite = i32::from(
        input
            .get("favorite")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    );
    tx.execute(
        "INSERT INTO lora_recipes (
            id, name, description, mode, workflow_id, architecture, checkpoint_path,
            checkpoint_name, base_prompt, negative_prompt, settings_json, cover_image_path,
            tags_json, favorite, usage_count, last_used_at, created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, 0, NULL, ?15, ?15)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name,
            description = excluded.description,
            mode = excluded.mode,
            workflow_id = excluded.workflow_id,
            architecture = excluded.architecture,
            checkpoint_path = excluded.checkpoint_path,
            checkpoint_name = excluded.checkpoint_name,
            base_prompt = excluded.base_prompt,
            negative_prompt = excluded.negative_prompt,
            settings_json = excluded.settings_json,
            cover_image_path = excluded.cover_image_path,
            tags_json = excluded.tags_json,
            favorite = excluded.favorite,
            updated_at = excluded.updated_at",
        params![
            &id,
            name,
            input
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or(""),
            input
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or("txt2img"),
            input.get("workflowId").and_then(Value::as_str),
            input
                .get("architecture")
                .and_then(Value::as_str)
                .unwrap_or("unknown"),
            input.get("checkpointPath").and_then(Value::as_str),
            input.get("checkpointName").and_then(Value::as_str),
            input
                .get("basePrompt")
                .and_then(Value::as_str)
                .unwrap_or(""),
            input
                .get("negativePrompt")
                .and_then(Value::as_str)
                .unwrap_or(""),
            settings_json,
            input.get("coverImagePath").and_then(Value::as_str),
            tags_json,
            favorite,
            &now
        ],
    )
    .map_err(|error| format!("Could not save LoRA recipe: {error}"))?;

    tx.execute("DELETE FROM lora_recipe_items WHERE recipe_id = ?1", [&id])
        .map_err(|error| format!("Could not clear LoRA recipe items: {error}"))?;
    let mut seen_paths = HashSet::new();
    if let Some(items) = input.get("items").and_then(Value::as_array) {
        let mut pos = 0_i64;
        for item in items {
            let Some(lora_path) = item.get("loraPath").and_then(Value::as_str) else {
                continue;
            };
            let norm = lora_path.to_ascii_lowercase();
            if !seen_paths.insert(norm) {
                continue;
            }
            let triggers = serde_json::to_string(item.get("triggerWords").unwrap_or(&json!([])))
                .unwrap_or_else(|_| "[]".into());
            tx.execute(
                "INSERT INTO lora_recipe_items (
                    recipe_id, position, lora_path, lora_name, architecture,
                    strength_model, strength_clip, enabled, trigger_words_json
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    &id,
                    pos,
                    lora_path,
                    item.get("loraName").and_then(Value::as_str).unwrap_or(""),
                    item.get("architecture")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown"),
                    item.get("strengthModel")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.85),
                    item.get("strengthClip")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.85),
                    i32::from(item.get("enabled").and_then(Value::as_bool).unwrap_or(true)),
                    triggers
                ],
            )
            .map_err(|error| format!("Could not save LoRA recipe item: {error}"))?;
            pos += 1;
        }
    }

    tx.commit()
        .map_err(|error| format!("Could not commit LoRA recipe: {error}"))?;

    list_lora_recipes()?
        .into_iter()
        .find(|r| r["id"] == id)
        .ok_or_else(|| "Saved recipe disappeared.".to_string())
}

#[tauri::command]
pub(crate) fn delete_lora_recipe(id: String) -> Result<(), String> {
    if id.is_empty() || id.len() > 100 {
        return Err("Recipe ID is invalid.".into());
    }
    let connection = open_vault_db()?;
    connection
        .execute("DELETE FROM lora_recipes WHERE id = ?1", [&id])
        .map_err(|error| format!("Could not delete LoRA recipe: {error}"))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// M05 + M06: Projects, Asset Versioning, Asset Recovery & Smart Collections
// ---------------------------------------------------------------------------

#[tauri::command]
pub(crate) fn batch_set_library_project(
    ids: Vec<String>,
    story_id: Option<String>,
) -> Result<Value, String> {
    let normalized = story_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if normalized.as_deref().is_some_and(|s| s.len() > 100) {
        return Err("Project ID is invalid.".into());
    }
    let connection = open_vault_db()?;
    let mut updated_count = 0_usize;
    for id in ids {
        if let Some(source_id) = id.strip_prefix("image:") {
            if connection
                .execute(
                    "UPDATE generated_images SET story_id = ?1 WHERE id = ?2",
                    params![normalized, source_id],
                )
                .is_ok_and(|n| n > 0)
            {
                updated_count += 1;
            }
        }
    }
    Ok(json!({ "updatedCount": updated_count }))
}

pub(crate) fn list_image_versions_from_db(
    connection: &Connection,
    id: &str,
) -> Result<Vec<Value>, String> {
    if id.is_empty() || id.len() > 128 {
        return Err("Image ID is invalid.".into());
    }
    // Walk up parent_image_id to locate the root ancestor safely (cycle-guarded).
    let mut root_id = id.to_string();
    let mut seen_up = HashSet::<String>::new();
    seen_up.insert(root_id.clone());
    for _ in 0..MAX_VERSION_CHAIN_NODES {
        let parent: Option<String> = connection
            .query_row(
                "SELECT parent_image_id FROM generated_images WHERE id = ?1",
                [&root_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("Could not traverse image lineage: {e}"))?
            .flatten();
        match parent {
            Some(pid) if !pid.is_empty() && seen_up.insert(pid.clone()) => {
                // Verify parent row actually exists before switching root.
                let exists: Option<i64> = connection
                    .query_row(
                        "SELECT 1 FROM generated_images WHERE id = ?1",
                        [&pid],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| format!("Could not verify parent image: {e}"))?;
                if exists.is_some() {
                    root_id = pid;
                } else {
                    break;
                }
            }
            _ => break,
        }
    }

    // BFS collect all descendants starting at root_id.
    let mut collected_ids = Vec::<String>::new();
    let mut visited = HashSet::<String>::new();
    let mut queue = VecDeque::<String>::new();
    queue.push_back(root_id);
    while let Some(curr) = queue.pop_front() {
        if collected_ids.len() >= MAX_VERSION_CHAIN_NODES || !visited.insert(curr.clone()) {
            continue;
        }
        collected_ids.push(curr.clone());
        let mut stmt = connection
            .prepare("SELECT id FROM generated_images WHERE parent_image_id = ?1 ORDER BY created_at ASC")
            .map_err(|e| format!("Could not query derived versions: {e}"))?;
        let children = stmt
            .query_map([&curr], |row| row.get::<_, String>(0))
            .map_err(|e| format!("Could not map derived versions: {e}"))?;
        for child in children.flatten() {
            if !visited.contains(&child) {
                queue.push_back(child);
            }
        }
    }

    let mut versions = Vec::<Value>::with_capacity(collected_ids.len());
    for vid in &collected_ids {
        if let Some(mut img) = get_image_by_id_from_db(connection, vid)? {
            let file_path = img["filePath"].as_str().unwrap_or_default().to_string();
            let available = check_file_exists_cached(&file_path);
            if let Some(obj) = img.as_object_mut() {
                obj.insert("available".into(), json!(available));
            }
            versions.push(img);
        }
    }
    versions.sort_by(|a, b| {
        a["createdAt"]
            .as_str()
            .unwrap_or_default()
            .cmp(b["createdAt"].as_str().unwrap_or_default())
    });
    Ok(versions)
}

#[tauri::command]
pub(crate) fn list_image_versions(id: String) -> Result<Vec<Value>, String> {
    let connection = open_vault_db()?;
    list_image_versions_from_db(&connection, &id)
}

fn relink_image_file_in_db(
    connection: &Connection,
    id: &str,
    new_path: &Path,
) -> Result<Value, String> {
    let existing = get_image_by_id_from_db(connection, id)?
        .ok_or_else(|| "Image record was not found.".to_string())?;
    let meta =
        fs::metadata(new_path).map_err(|e| format!("Could not inspect replacement file: {e}"))?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_RELINK_IMAGE_BYTES {
        return Err("Replacement file must be a regular image file under 64 MiB.".into());
    }
    let ext = new_path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
        return Err("Replacement file must be a PNG, JPEG, or WebP image.".into());
    }
    let (width, height) = image::image_dimensions(new_path)
        .map_err(|e| format!("Could not read replacement image dimensions: {e}"))?;
    let old_path = existing["filePath"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let plain_path = new_path
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_string();
    let file_name = new_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("relinked.png")
        .to_string();
    let format_norm = if ext == "jpg" { "jpeg" } else { ext.as_str() };

    connection
        .execute(
            "UPDATE generated_images
             SET file_path = ?1, file_name = ?2, format = ?3,
                 size_bytes = ?4, width = ?5, height = ?6
             WHERE id = ?7",
            params![
                plain_path,
                file_name,
                format_norm,
                meta.len() as i64,
                i64::from(width),
                i64::from(height),
                id
            ],
        )
        .map_err(|e| format!("Could not update image file link: {e}"))?;
    invalidate_file_exists_cache(&old_path);
    invalidate_file_exists_cache(&plain_path);
    get_image_by_id_from_db(connection, id)?
        .ok_or_else(|| "Relinked image disappeared.".to_string())
}

#[tauri::command]
pub(crate) fn relink_image_file(
    app: tauri::AppHandle,
    id: String,
    new_path: String,
) -> Result<Value, String> {
    if id.is_empty() || id.len() > 128 {
        return Err("Image ID is invalid.".into());
    }
    let trimmed = new_path.trim();
    if trimmed.is_empty() {
        return Err("Replacement file path is required.".into());
    }
    let canonical = crate::path_safety::canonicalize_existing_path(Path::new(trimmed))
        .map_err(|e| format!("Replacement file is invalid: {e}"))?;
    let connection = open_vault_db()?;
    let updated = relink_image_file_in_db(&connection, &id, &canonical)?;
    crate::approve_input_file(&app, &canonical);
    Ok(updated)
}

#[tauri::command]
pub(crate) fn list_recoverable_jobs(limit: Option<usize>) -> Result<Vec<Value>, String> {
    let cap = limit.unwrap_or(100).clamp(1, 500) as i64;
    with_library_ro_db(|connection| {
        let mut stmt = connection
            .prepare(
                "SELECT j.id, j.prompt, j.negative_prompt, j.checkpoint, j.workflow_id,
                        j.mode, j.settings_json, j.output_paths_json, j.submitted_at,
                        j.completed_at, j.story_id
                 FROM generation_jobs j
                 LEFT JOIN generated_images g ON g.job_id = j.id
                 WHERE j.status = 'COMPLETED'
                   AND j.mode NOT IN ('t2v', 'i2v')
                   AND g.id IS NULL
                 ORDER BY COALESCE(j.completed_at, j.submitted_at) DESC
                 LIMIT ?1",
            )
            .map_err(|e| format!("Could not query recoverable jobs: {e}"))?;
        let rows = stmt
            .query_map([cap], |row| {
                let settings_raw: String = row.get(6)?;
                let output_paths_raw: String = row.get(7)?;
                let output_paths = parse_json_or(&output_paths_raw, json!([]));
                let expected = output_paths
                    .as_array()
                    .and_then(|arr| arr.first())
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let file_exists = !expected.is_empty() && check_file_exists_cached(&expected);
                Ok(json!({
                    "jobId": row.get::<_, String>(0)?,
                    "prompt": row.get::<_, String>(1)?,
                    "negativePrompt": row.get::<_, String>(2)?,
                    "checkpoint": row.get::<_, String>(3)?,
                    "workflowId": row.get::<_, String>(4)?,
                    "mode": row.get::<_, String>(5)?,
                    "settings": parse_json_or(&settings_raw, json!({})),
                    "outputPaths": output_paths,
                    "expectedFilePath": if expected.is_empty() { Value::Null } else { Value::String(expected) },
                    "fileExistsOnDisk": file_exists,
                    "submittedAt": row.get::<_, String>(8)?,
                    "completedAt": row.get::<_, Option<String>>(9)?,
                    "storyId": row.get::<_, Option<String>>(10)?
                }))
            })
            .map_err(|e| format!("Could not map recoverable jobs: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Could not collect recoverable jobs: {e}"))?;
        Ok(rows)
    })
}

pub(crate) fn restore_image_from_job_in_db(
    connection: &mut Connection,
    job_id: &str,
    file_path_override: Option<&str>,
) -> Result<Value, String> {
    if job_id.is_empty() || job_id.len() > 128 {
        return Err("Job ID is invalid.".into());
    }
    // Idempotent: if an image row already exists for this job, return it.
    let existing_id: Option<String> = connection
        .query_row(
            "SELECT id FROM generated_images WHERE job_id = ?1 LIMIT 1",
            [job_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("Could not inspect existing image rows: {e}"))?;
    if let Some(eid) = existing_id {
        if let Some(img) = get_image_by_id_from_db(connection, &eid)? {
            return Ok(img);
        }
    }

    let row = connection
        .query_row(
            "SELECT prompt, negative_prompt, checkpoint, workflow_id, workflow_version, mode,
                    settings_json, output_paths_json, submitted_at, completed_at,
                    character_id, lora_recipe_id, story_id, story_scene_id
             FROM generation_jobs WHERE id = ?1 AND status = 'COMPLETED'",
            [job_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, Option<String>>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, Option<String>>(11)?,
                    r.get::<_, Option<String>>(12)?,
                    r.get::<_, Option<String>>(13)?,
                ))
            },
        )
        .optional()
        .map_err(|e| format!("Could not read completed job: {e}"))?
        .ok_or_else(|| "Completed generation job was not found.".to_string())?;

    let (
        prompt,
        negative_prompt,
        checkpoint,
        workflow_id,
        workflow_version,
        mode,
        settings_raw,
        output_paths_raw,
        submitted_at,
        completed_at,
        character_id,
        lora_recipe_id,
        story_id,
        story_scene_id,
    ) = row;
    let settings = parse_json_or(&settings_raw, json!({}));
    let output_paths = parse_json_or(&output_paths_raw, json!([]));
    let resolved_path = file_path_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            output_paths
                .as_array()
                .and_then(|arr| arr.first())
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_default();

    let path_obj = Path::new(&resolved_path);
    let (width, height, size_bytes) = if !resolved_path.is_empty() && path_obj.is_file() {
        let size = fs::metadata(path_obj).map(|m| m.len() as i64).unwrap_or(0);
        let (w, h) = image::image_dimensions(path_obj).unwrap_or((
            settings.get("width").and_then(Value::as_u64).unwrap_or(0) as u32,
            settings.get("height").and_then(Value::as_u64).unwrap_or(0) as u32,
        ));
        (i64::from(w), i64::from(h), size)
    } else {
        (
            settings.get("width").and_then(Value::as_i64).unwrap_or(0),
            settings.get("height").and_then(Value::as_i64).unwrap_or(0),
            0_i64,
        )
    };
    let file_name = if !resolved_path.is_empty() {
        path_obj
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("recovered.png")
            .to_string()
    } else {
        format!("{job_id}.png")
    };
    let format = path_obj
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .map(|e| if e == "jpg" { "jpeg".into() } else { e })
        .filter(|e| matches!(e.as_str(), "png" | "jpeg" | "webp"))
        .unwrap_or_else(|| "png".into());
    let loras_json = serde_json::to_string(settings.get("loras").unwrap_or(&json!([])))
        .unwrap_or_else(|_| "[]".into());
    let seed = settings.get("seed").and_then(Value::as_i64).unwrap_or(0);
    let sampler = settings
        .get("sampler")
        .and_then(Value::as_str)
        .unwrap_or("euler");
    let scheduler = settings
        .get("scheduler")
        .and_then(Value::as_str)
        .unwrap_or("normal");
    let steps = settings.get("steps").and_then(Value::as_i64).unwrap_or(0);
    let cfg = settings.get("cfg").and_then(Value::as_f64).unwrap_or(1.0);
    let denoise = settings
        .get("denoise")
        .and_then(Value::as_f64)
        .unwrap_or(1.0);
    let created_at = completed_at.unwrap_or(submitted_at);
    let img_id = short_id("img");
    let op_id = short_id("op");

    let tx = connection
        .transaction()
        .map_err(|e| format!("Could not begin image restore transaction: {e}"))?;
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
            ?15, ?16, ?17, ?18, ?19, ?20, 0, '[\"recovered\"]',
            NULL, ?21, ?22, ?23, ?24, ?25, NULL
         )",
        params![
            &img_id,
            job_id,
            &resolved_path,
            &file_name,
            &format,
            width,
            height,
            size_bytes,
            &prompt,
            &negative_prompt,
            seed,
            &checkpoint,
            &loras_json,
            &workflow_id,
            sampler,
            scheduler,
            steps,
            cfg,
            denoise,
            &mode,
            &created_at,
            character_id,
            lora_recipe_id,
            story_id,
            story_scene_id
        ],
    )
    .map_err(|e| format!("Could not restore generated image row: {e}"))?;
    tx.execute(
        "INSERT INTO image_operations (
            id, image_id, sequence, operation, workflow_id, workflow_version,
            checkpoint, prompt, seed, parameters_json, parent_image_id, created_at
         ) VALUES (?1, ?2, 0, 'recovered', ?3, ?4, ?5, ?6, ?7, ?8, NULL, ?9)",
        params![
            &op_id,
            &img_id,
            &workflow_id,
            &workflow_version,
            &checkpoint,
            &prompt,
            seed,
            &settings_raw,
            &created_at
        ],
    )
    .map_err(|e| format!("Could not record recovery lineage entry: {e}"))?;
    tx.commit()
        .map_err(|e| format!("Could not commit restored image: {e}"))?;

    invalidate_file_exists_cache(&resolved_path);
    get_image_by_id_from_db(connection, &img_id)?
        .ok_or_else(|| "Restored image disappeared.".to_string())
}

#[tauri::command]
pub(crate) fn restore_image_from_job(
    app: tauri::AppHandle,
    job_id: String,
    file_path_override: Option<String>,
) -> Result<Value, String> {
    let mut connection = open_vault_db()?;
    let override_owned = file_path_override
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if let Some(ref p) = override_owned {
        if let Ok(canonical) = crate::path_safety::canonicalize_existing_path(Path::new(p)) {
            crate::approve_input_file(&app, &canonical);
        }
    }
    restore_image_from_job_in_db(&mut connection, &job_id, override_owned.as_deref())
}

fn read_smart_collections_from_db(connection: &Connection) -> Result<Vec<Value>, String> {
    let raw: Option<String> = connection
        .query_row(
            "SELECT value_json FROM settings WHERE key = ?1",
            [SMART_COLLECTIONS_KEY],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("Could not read smart collections: {e}"))?;
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    let parsed: Value = serde_json::from_str(&raw).unwrap_or_else(|_| json!([]));
    Ok(parsed.as_array().cloned().unwrap_or_default())
}

fn write_smart_collections_to_db(connection: &Connection, list: &[Value]) -> Result<(), String> {
    let json_text = serde_json::to_string(list).unwrap_or_else(|_| "[]".into());
    let now = chrono_now();
    connection
        .execute(
            "INSERT INTO settings (key, value_json, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
            params![SMART_COLLECTIONS_KEY, json_text, now],
        )
        .map_err(|e| format!("Could not save smart collections: {e}"))?;
    Ok(())
}

fn upsert_smart_collection_in_db(
    connection: &Connection,
    collection: Value,
) -> Result<Vec<Value>, String> {
    let name = collection
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|n| !n.is_empty() && n.chars().count() <= 64)
        .ok_or_else(|| "Smart collection name must be 1 to 64 characters.".to_string())?;
    let query = collection
        .get("query")
        .filter(|q| q.is_object())
        .cloned()
        .ok_or_else(|| "Smart collection query must be an object.".to_string())?;
    let id = collection
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 80)
        .map(str::to_owned)
        .unwrap_or_else(|| short_id("sc"));
    let description = collection
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| s.chars().count() <= 200)
        .map(str::to_owned);
    let created_at = collection
        .get("createdAt")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(chrono_now);

    let entry = json!({
        "id": id,
        "name": name,
        "description": description,
        "query": query,
        "createdAt": created_at
    });

    let mut list = read_smart_collections_from_db(connection)?;
    if let Some(pos) = list.iter().position(|item| item["id"] == id) {
        list[pos] = entry;
    } else {
        if list.len() >= MAX_SMART_COLLECTIONS {
            return Err(format!(
                "At most {MAX_SMART_COLLECTIONS} saved smart collections are allowed."
            ));
        }
        list.push(entry);
    }
    write_smart_collections_to_db(connection, &list)?;
    Ok(list)
}

#[tauri::command]
pub(crate) fn list_smart_collections() -> Result<Vec<Value>, String> {
    let connection = open_vault_db()?;
    read_smart_collections_from_db(&connection)
}

#[tauri::command]
pub(crate) fn save_smart_collection(collection: Value) -> Result<Vec<Value>, String> {
    let connection = open_vault_db()?;
    upsert_smart_collection_in_db(&connection, collection)
}

#[tauri::command]
pub(crate) fn delete_smart_collection(id: String) -> Result<Vec<Value>, String> {
    if id.is_empty() || id.len() > 80 {
        return Err("Smart collection ID is invalid.".into());
    }
    let connection = open_vault_db()?;
    let mut list = read_smart_collections_from_db(&connection)?;
    list.retain(|item| item["id"].as_str() != Some(id.as_str()));
    write_smart_collections_to_db(&connection, &list)?;
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_db() -> Connection {
        let conn = Connection::open_in_memory().expect("in-memory sqlite");
        conn.execute_batch(
            "CREATE TABLE settings (key TEXT PRIMARY KEY, value_json TEXT NOT NULL, updated_at TEXT NOT NULL);
             CREATE TABLE generation_jobs (
                id TEXT PRIMARY KEY, prompt_id TEXT, status TEXT NOT NULL, error_kind TEXT NOT NULL DEFAULT 'NONE',
                error_message TEXT, prompt TEXT NOT NULL, negative_prompt TEXT NOT NULL DEFAULT '',
                checkpoint TEXT NOT NULL DEFAULT '', workflow_id TEXT NOT NULL, workflow_version TEXT NOT NULL DEFAULT '1',
                mode TEXT NOT NULL, settings_json TEXT NOT NULL DEFAULT '{}', progress_step INTEGER DEFAULT 0,
                progress_max INTEGER DEFAULT 1, current_node TEXT, output_paths_json TEXT NOT NULL DEFAULT '[]',
                submitted_at TEXT NOT NULL, started_at TEXT, completed_at TEXT, batch_index INTEGER DEFAULT 1,
                batch_total INTEGER DEFAULT 1, character_id TEXT, lora_recipe_id TEXT, story_id TEXT,
                story_scene_id TEXT, startup_interrupted INTEGER DEFAULT 0
             );
             CREATE TABLE generated_images (
                id TEXT PRIMARY KEY, job_id TEXT NOT NULL, file_path TEXT NOT NULL, file_name TEXT NOT NULL,
                format TEXT NOT NULL, width INTEGER NOT NULL, height INTEGER NOT NULL, size_bytes INTEGER NOT NULL,
                prompt TEXT NOT NULL, negative_prompt TEXT NOT NULL DEFAULT '', seed INTEGER NOT NULL,
                checkpoint TEXT NOT NULL, loras_json TEXT NOT NULL DEFAULT '[]', workflow_id TEXT NOT NULL,
                sampler TEXT NOT NULL, scheduler TEXT NOT NULL, steps INTEGER NOT NULL, cfg REAL NOT NULL,
                denoise REAL NOT NULL, mode TEXT NOT NULL, favorite INTEGER NOT NULL DEFAULT 0,
                tags_json TEXT NOT NULL DEFAULT '[]', collection_id TEXT, created_at TEXT NOT NULL,
                character_id TEXT, lora_recipe_id TEXT, story_id TEXT, story_scene_id TEXT, parent_image_id TEXT
             );
             CREATE TABLE image_operations (
                id TEXT PRIMARY KEY, image_id TEXT NOT NULL, sequence INTEGER NOT NULL, operation TEXT NOT NULL,
                workflow_id TEXT NOT NULL, workflow_version TEXT, checkpoint TEXT NOT NULL, prompt TEXT NOT NULL,
                seed INTEGER NOT NULL, parameters_json TEXT NOT NULL, parent_image_id TEXT, created_at TEXT NOT NULL
             );",
        )
        .expect("create schema");
        conn
    }

    #[test]
    fn formats_deleted_metadata_tombstone_jsonl() {
        let img = json!({ "id": "img_1", "prompt": "studio portrait", "seed": 42 });
        let line = format_archive_line(&img, "user_delete", "2026-12-24T20:00:00Z");
        let parsed: Value = serde_json::from_str(&line).expect("valid json line");
        assert_eq!(parsed["reason"], "user_delete");
        assert_eq!(parsed["image"]["id"], "img_1");
        assert_eq!(parsed["image"]["seed"], 42);
    }

    #[test]
    fn restores_missing_image_metadata_from_completed_job_idempotently() {
        let mut conn = test_db();
        conn.execute(
            "INSERT INTO generation_jobs (id, status, prompt, negative_prompt, checkpoint, workflow_id, workflow_version, mode, settings_json, output_paths_json, submitted_at, completed_at)
             VALUES ('job_rec1', 'COMPLETED', 'anime sunset', 'blur', 'anima.safetensors', 't2i_anima_base', '1', 'txt2img', '{\"width\":832,\"height\":1216,\"seed\":99,\"steps\":20,\"cfg\":4.5,\"sampler\":\"euler\",\"scheduler\":\"simple\"}', '[\"C:\\\\missing\\\\out.png\"]', '2026-12-24T14:00:00Z', '2026-12-24T14:01:00Z')",
            [],
        )
        .expect("insert job");
        let first = restore_image_from_job_in_db(&mut conn, "job_rec1", None).expect("restore");
        assert_eq!(first["jobId"], "job_rec1");
        assert_eq!(first["width"], 832);
        assert_eq!(first["height"], 1216);
        assert_eq!(first["seed"], 99);
        assert_eq!(first["sizeBytes"], 0);
        let second = restore_image_from_job_in_db(&mut conn, "job_rec1", None).expect("idempotent");
        assert_eq!(first["id"], second["id"]);
    }

    #[test]
    fn traverses_version_chain_from_child_to_full_family() {
        let conn = test_db();
        for (id, parent, ts) in [
            ("img_root", None, "2026-12-24T10:00:00Z"),
            ("img_v2", Some("img_root"), "2026-12-24T10:05:00Z"),
            ("img_v3", Some("img_v2"), "2026-12-24T10:10:00Z"),
        ] {
            conn.execute(
                "INSERT INTO generated_images (id, job_id, file_path, file_name, format, width, height, size_bytes, prompt, seed, checkpoint, workflow_id, sampler, scheduler, steps, cfg, denoise, mode, created_at, parent_image_id)
                 VALUES (?1, ?1, 'x.png', 'x.png', 'png', 512, 512, 100, 'p', 1, 'm', 'w', 'euler', 'normal', 10, 5.0, 1.0, 'txt2img', ?2, ?3)",
                params![id, ts, parent],
            )
            .expect("insert image");
        }
        let versions = list_image_versions_from_db(&conn, "img_v3").expect("versions");
        let ids: Vec<&str> = versions.iter().filter_map(|v| v["id"].as_str()).collect();
        assert_eq!(ids, vec!["img_root", "img_v2", "img_v3"]);
    }

    #[test]
    fn relinks_image_file_and_updates_dimensions() {
        let conn = test_db();
        let tmp = std::env::temp_dir().join(format!("kirea-relink-{}.png", std::process::id()));
        let img_buf = image::RgbaImage::new(64, 32);
        img_buf.save(&tmp).expect("write png");
        conn.execute(
            "INSERT INTO generated_images (id, job_id, file_path, file_name, format, width, height, size_bytes, prompt, seed, checkpoint, workflow_id, sampler, scheduler, steps, cfg, denoise, mode, created_at)
             VALUES ('img_rel', 'job_rel', 'old.png', 'old.png', 'png', 512, 512, 0, 'p', 1, 'm', 'w', 'euler', 'normal', 10, 5.0, 1.0, 'txt2img', '2026-12-24T10:00:00Z')",
            [],
        )
        .expect("insert image");
        let updated = relink_image_file_in_db(&conn, "img_rel", &tmp).expect("relink");
        assert_eq!(updated["width"], 64);
        assert_eq!(updated["height"], 32);
        assert!(updated["sizeBytes"].as_i64().unwrap_or(0) > 0);
        let _ = fs::remove_file(tmp);
    }

    #[test]
    fn saves_lists_and_updates_smart_collections() {
        let conn = test_db();
        let saved = upsert_smart_collection_in_db(
            &conn,
            json!({ "id": "sc_1", "name": "Best Anime", "query": { "favoriteOnly": true, "minDimension": 1024 } }),
        )
        .expect("save");
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0]["name"], "Best Anime");
        let updated = upsert_smart_collection_in_db(
            &conn,
            json!({ "id": "sc_1", "name": "Top Anime", "query": { "favoriteOnly": true } }),
        )
        .expect("update");
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0]["name"], "Top Anime");
    }

    #[test]
    fn batch_set_library_collection_rejects_invalid_ids_without_mutating_db() {
        let conn = test_db();
        conn.execute(
            "INSERT INTO generated_images (id, job_id, file_path, file_name, format, width, height, size_bytes, prompt, seed, checkpoint, workflow_id, sampler, scheduler, steps, cfg, denoise, mode, created_at)
             VALUES ('img_1', 'job_1', 'a.png', 'a.png', 'png', 512, 512, 100, 'p', 1, 'm', 'w', 'euler', 'normal', 10, 5.0, 1.0, 'txt2img', '2026-12-24T10:00:00Z')",
            [],
        )
        .expect("insert image");

        for bad_ids in [
            vec!["img_1".to_string()],
            vec!["image:".to_string()],
            vec!["audio:1".to_string()],
            vec!["image:img_1".to_string(), "raw_id".to_string()],
        ] {
            let err = batch_set_library_collection_in_db(&conn, &bad_ids, Some("col_1"))
                .expect_err("invalid ids must fail");
            assert!(
                err.contains("Expected \"image:<id>\" or \"video:<id>\""),
                "unexpected error: {err}"
            );
        }

        let col: Option<String> = conn
            .query_row(
                "SELECT collection_id FROM generated_images WHERE id = 'img_1'",
                [],
                |row| row.get(0),
            )
            .expect("query collection_id");
        assert!(col.is_none());
    }

    #[test]
    fn batch_set_library_collection_updates_valid_images_skips_videos_and_reports_not_found() {
        let conn = test_db();
        conn.execute(
            "INSERT INTO generated_images (id, job_id, file_path, file_name, format, width, height, size_bytes, prompt, seed, checkpoint, workflow_id, sampler, scheduler, steps, cfg, denoise, mode, created_at)
             VALUES ('img_1', 'job_1', 'a.png', 'a.png', 'png', 512, 512, 100, 'p', 1, 'm', 'w', 'euler', 'normal', 10, 5.0, 1.0, 'txt2img', '2026-12-24T10:00:00Z')",
            [],
        )
        .expect("insert image");

        let ids = vec![
            "image:img_1".to_string(),
            "video:vid_1".to_string(),
            "image:missing_1".to_string(),
        ];
        let res =
            batch_set_library_collection_in_db(&conn, &ids, Some("col_1")).expect("batch update");
        assert_eq!(res["updatedCount"], 1);
        assert_eq!(res["skippedCount"], 1);
        assert_eq!(res["notFoundIds"], json!(["image:missing_1"]));

        let col: Option<String> = conn
            .query_row(
                "SELECT collection_id FROM generated_images WHERE id = 'img_1'",
                [],
                |row| row.get(0),
            )
            .expect("query collection_id");
        assert_eq!(col.as_deref(), Some("col_1"));

        let cleared = batch_set_library_collection_in_db(&conn, &["image:img_1".to_string()], None)
            .expect("clear collection");
        assert_eq!(cleared["updatedCount"], 1);
        let col_after: Option<String> = conn
            .query_row(
                "SELECT collection_id FROM generated_images WHERE id = 'img_1'",
                [],
                |row| row.get(0),
            )
            .expect("query collection_id");
        assert!(col_after.is_none());
    }

    #[test]
    fn update_image_meta_returns_updated_record_and_none_for_missing_id() {
        let conn = test_db();
        conn.execute(
            "INSERT INTO generated_images (id, job_id, file_path, file_name, format, width, height, size_bytes, prompt, seed, checkpoint, workflow_id, sampler, scheduler, steps, cfg, denoise, mode, created_at)
             VALUES ('img_meta', 'job_meta', 'm.png', 'm.png', 'png', 512, 512, 100, 'p', 1, 'm', 'w', 'euler', 'normal', 10, 5.0, 1.0, 'txt2img', '2026-12-24T10:00:00Z')",
            [],
        )
        .expect("insert image");

        let updated = update_image_meta_in_db(
            &conn,
            "img_meta",
            &json!({ "tags": ["hero", "portrait"], "collectionId": "col_a", "storyId": "story_b" }),
        )
        .expect("update meta")
        .expect("record exists");
        assert_eq!(updated["id"], "img_meta");
        assert_eq!(updated["tags"], json!(["hero", "portrait"]));
        assert_eq!(updated["collectionId"], "col_a");
        assert_eq!(updated["storyId"], "story_b");

        let missing =
            update_image_meta_in_db(&conn, "img_does_not_exist", &json!({ "tags": ["nope"] }))
                .expect("missing returns Ok(None)");
        assert!(missing.is_none());

        let overlong_col = "x".repeat(101);
        assert!(update_image_meta_in_db(
            &conn,
            "img_meta",
            &json!({ "tags": ["should_not_persist"], "collectionId": overlong_col }),
        )
        .is_err());

        let after_err = get_image_by_id_from_db(&conn, "img_meta")
            .expect("query")
            .expect("exists");
        assert_eq!(after_err["tags"], json!(["hero", "portrait"]));
        assert_eq!(after_err["collectionId"], "col_a");
    }
}
