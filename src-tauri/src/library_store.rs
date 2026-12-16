use crate::image_export::export_image_to_destination;
use crate::model_vault::open_vault_db;
use crate::path_safety::canonicalize_approved_path;
use crate::settings_context;
use crate::video_store::{delete_video_inner, get_video_by_id_from_db, list_videos_from_db};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::Manager;

static NEXT_REC_ID: AtomicU64 = AtomicU64::new(0);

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
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LibraryMediaQuery {
    pub(crate) media_type: Option<String>,
    pub(crate) search: Option<String>,
    pub(crate) favorite_only: Option<bool>,
    pub(crate) collection_id: Option<String>,
    pub(crate) sort_by: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) aspect_ratio: Option<String>,
}

fn attach_operation_lineage(connection: &Connection, records: &mut [Value]) -> Result<(), String> {
    if records.is_empty() {
        return Ok(());
    }
    let mut parent_stmt = connection
        .prepare("SELECT id, parent_image_id FROM generated_images")
        .map_err(|error| format!("Could not query image lineage parents: {error}"))?;
    let mut parents: HashMap<String, Option<String>> = HashMap::new();
    let parent_rows = parent_stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .map_err(|error| format!("Could not map image parents: {error}"))?;
    for row in parent_rows.flatten() {
        parents.insert(row.0, row.1);
    }

    let mut op_stmt = connection
        .prepare(
            "SELECT id, image_id, sequence, operation, workflow_id, workflow_version,
                    checkpoint, prompt, seed, parameters_json, parent_image_id, created_at
             FROM image_operations ORDER BY sequence ASC",
        )
        .map_err(|error| format!("Could not query image operations: {error}"))?;
    let mut operations: HashMap<String, Vec<Value>> = HashMap::new();
    let op_rows = op_stmt
        .query_map([], |row| {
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
        "sourceImagePath": row.get::<_, Option<String>>(29)?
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
                json_extract(j.settings_json, '$.inputImagePath') AS source_image_path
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
                    json_extract(j.settings_json, '$.inputImagePath') AS source_image_path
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
    let connection = open_vault_db()?;
    query_images(&connection, &parsed, 500)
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
    let connection = open_vault_db()?;
    let images = query_images(&connection, &LibraryFilters::default(), 5000)?;

    let mut all_items = Vec::<Value>::new();
    let mut models_set = HashSet::<String>::new();

    for img in images {
        let file_path = img["filePath"].as_str().unwrap_or_default().to_string();
        let available = !file_path.is_empty() && Path::new(&file_path).is_file();
        let prompt = img["prompt"].as_str().unwrap_or_default();
        let file_name = img["fileName"].as_str().unwrap_or_default();
        let checkpoint = img["checkpoint"].as_str().unwrap_or_default().trim();
        if !checkpoint.is_empty() {
            models_set.insert(checkpoint.to_string());
        }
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

    for video in list_videos_from_db(&connection)? {
        let file_path = video["filePath"].as_str().unwrap_or_default().to_string();
        let available = !file_path.is_empty() && Path::new(&file_path).is_file();
        let prompt = video["prompt"].as_str().unwrap_or_default();
        let file_name = video["fileName"].as_str().unwrap_or_default();
        let checkpoint = video["checkpoint"].as_str().unwrap_or_default().trim();
        if !checkpoint.is_empty() {
            models_set.insert(checkpoint.to_string());
        }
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

    let search_lower = q
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let model_lower = q
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all")
        .map(str::to_ascii_lowercase);
    let collection_filter = q
        .collection_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let fav_only = q.favorite_only == Some(true);
    let aspect = q.aspect_ratio.as_deref().unwrap_or("all");

    let mut filtered: Vec<Value> = all_items
        .into_iter()
        .filter(|item| {
            if fav_only && item["favorite"].as_bool() != Some(true) {
                return false;
            }
            if let Some(cid) = collection_filter {
                if item["collectionId"].as_str() != Some(cid) {
                    return false;
                }
            }
            if let Some(ref m) = model_lower {
                let item_model = item["model"]
                    .as_str()
                    .map(str::to_ascii_lowercase)
                    .unwrap_or_default();
                if !item_model.contains(m) {
                    return false;
                }
            }
            if aspect != "all" {
                let w = item["width"].as_i64().unwrap_or(0);
                let h = item["height"].as_i64().unwrap_or(0);
                if w <= 0 || h <= 0 {
                    return false;
                }
                match aspect {
                    "landscape" if w <= h => return false,
                    "portrait" if h <= w => return false,
                    "square" if w != h => return false,
                    _ => {}
                }
            }
            if let Some(ref s) = search_lower {
                let title = item["title"]
                    .as_str()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let desc = item["description"]
                    .as_str()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let model = item["model"]
                    .as_str()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let tags_match = item["tags"].as_array().is_some_and(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .any(|t| t.to_ascii_lowercase().contains(s))
                });
                if !title.contains(s) && !desc.contains(s) && !model.contains(s) && !tags_match {
                    return false;
                }
            }
            true
        })
        .collect();

    match q.sort_by.as_deref() {
        Some("name") => filtered.sort_by(|a, b| {
            a["title"]
                .as_str()
                .unwrap_or_default()
                .cmp(b["title"].as_str().unwrap_or_default())
        }),
        Some("oldest") => filtered.sort_by(|a, b| {
            a["createdAt"]
                .as_str()
                .unwrap_or_default()
                .cmp(b["createdAt"].as_str().unwrap_or_default())
        }),
        _ => filtered.sort_by(|a, b| {
            b["createdAt"]
                .as_str()
                .unwrap_or_default()
                .cmp(a["createdAt"].as_str().unwrap_or_default())
        }),
    }

    let image_count = filtered
        .iter()
        .filter(|item| item["mediaType"].as_str() == Some("image"))
        .count();
    let video_count = filtered
        .iter()
        .filter(|item| item["mediaType"].as_str() == Some("video"))
        .count();
    let requested_type = q.media_type.as_deref().unwrap_or("all");
    let items: Vec<Value> = filtered
        .into_iter()
        .filter(|item| {
            requested_type == "all" || item["mediaType"].as_str() == Some(requested_type)
        })
        .collect();

    let mut models: Vec<String> = models_set.into_iter().collect();
    models.sort();

    Ok(json!({
        "items": items,
        "counts": {
            "all": image_count + video_count,
            "image": image_count,
            "video": video_count,
            "pixel": 0,
            "character": 0,
            "animation": 0
        },
        "models": models
    }))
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

#[tauri::command]
pub(crate) fn update_image_meta(id: String, updates: Value) -> Result<(), String> {
    if id.is_empty() || id.len() > 128 {
        return Err("Image ID is invalid.".into());
    }
    let obj = updates
        .as_object()
        .ok_or_else(|| "Image metadata updates must be an object.".to_string())?;
    let connection = open_vault_db()?;
    if let Some(tags_val) = obj.get("tags") {
        let tags: Vec<String> = serde_json::from_value(tags_val.clone())
            .map_err(|_| "Tags must be an array of strings.".to_string())?;
        if tags.len() > 24 || tags.iter().any(|t| t.chars().count() > 64) {
            return Err("At most 24 tags of 64 characters each are allowed.".into());
        }
        let tags_json = serde_json::to_string(&tags).unwrap_or_else(|_| "[]".into());
        connection
            .execute(
                "UPDATE generated_images SET tags_json = ?1 WHERE id = ?2",
                params![tags_json, &id],
            )
            .map_err(|error| format!("Could not update image tags: {error}"))?;
    }
    if let Some(collection_val) = obj.get("collectionId") {
        let collection_id: Option<String> = match collection_val {
            Value::Null => None,
            Value::String(s) if s.len() <= 100 => Some(s.clone()),
            _ => return Err("Collection ID is invalid.".into()),
        };
        connection
            .execute(
                "UPDATE generated_images SET collection_id = ?1 WHERE id = ?2",
                params![collection_id, &id],
            )
            .map_err(|error| format!("Could not update image collection: {error}"))?;
    }
    Ok(())
}

fn delete_image_inner(
    connection: &Connection,
    approved_output_roots: &[PathBuf],
    id: &str,
) -> Result<bool, String> {
    let Some(img) = get_image_by_id_from_db(connection, id)? else {
        return Ok(false);
    };
    if let Some(file_path) = img["filePath"].as_str() {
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

#[tauri::command]
pub(crate) fn batch_set_library_collection(
    ids: Vec<String>,
    collection_id: Option<String>,
) -> Result<Value, String> {
    let connection = open_vault_db()?;
    let mut updated_count = 0_usize;
    for id in ids {
        if let Some(source_id) = id.strip_prefix("image:") {
            if connection
                .execute(
                    "UPDATE generated_images SET collection_id = ?1 WHERE id = ?2",
                    params![collection_id, source_id],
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
