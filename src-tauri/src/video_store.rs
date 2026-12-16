//! Video library commands ported from Electron `generation-handlers.ts`
//! (`videos:list/toggleFavorite/delete/export`) and `generations-repo.ts`.

use crate::model_vault::open_vault_db;
use crate::native_generation::collision_free_path;
use crate::path_safety::canonicalize_approved_path;
#[cfg(test)]
use crate::path_safety::strip_windows_verbatim_prefix;
use crate::settings_context;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::Manager;

fn map_video_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let loras_raw: String = row.get("loras_json")?;
    let tags_raw: String = row.get("tags_json")?;
    Ok(json!({
        "id": row.get::<_, String>("id")?,
        "jobId": row.get::<_, String>("job_id")?,
        "filePath": row.get::<_, String>("file_path")?,
        "fileName": row.get::<_, String>("file_name")?,
        "container": row.get::<_, String>("container")?,
        "width": row.get::<_, i64>("width")?,
        "height": row.get::<_, i64>("height")?,
        "sizeBytes": row.get::<_, i64>("size_bytes")?,
        "durationSeconds": row.get::<_, f64>("duration_seconds")?,
        "fps": row.get::<_, f64>("fps")?,
        "frameCount": row.get::<_, i64>("frame_count")?,
        "prompt": row.get::<_, String>("prompt")?,
        "negativePrompt": row.get::<_, Option<String>>("negative_prompt")?.unwrap_or_default(),
        "seed": row.get::<_, i64>("seed")?,
        "checkpoint": row.get::<_, String>("checkpoint")?,
        "loras": serde_json::from_str::<Value>(&loras_raw).unwrap_or_else(|_| json!([])),
        "workflowId": row.get::<_, String>("workflow_id")?,
        "sampler": row.get::<_, String>("sampler")?,
        "scheduler": row.get::<_, String>("scheduler")?,
        "steps": row.get::<_, i64>("steps")?,
        "cfg": row.get::<_, f64>("cfg")?,
        "denoise": row.get::<_, Option<f64>>("denoise")?.unwrap_or(1.0),
        "mode": row.get::<_, String>("mode")?,
        "favorite": row.get::<_, i64>("favorite")? != 0,
        "tags": serde_json::from_str::<Value>(&tags_raw).unwrap_or_else(|_| json!([])),
        "createdAt": row.get::<_, String>("created_at")?,
    }))
}

pub(crate) fn get_video_by_id_from_db(
    connection: &Connection,
    id: &str,
) -> Result<Option<Value>, String> {
    connection
        .query_row(
            "SELECT * FROM generated_videos WHERE id = ?1",
            params![id],
            map_video_row,
        )
        .optional()
        .map_err(|error| format!("Could not read video record: {error}"))
}

#[cfg(test)]
fn normalized_path_string(path: &Path) -> String {
    strip_windows_verbatim_prefix(path.to_path_buf())
        .display()
        .to_string()
        .replace('/', "\\")
        .to_ascii_lowercase()
}

pub(crate) fn list_videos_from_db(connection: &Connection) -> Result<Vec<Value>, String> {
    let mut stmt = connection
        .prepare("SELECT * FROM generated_videos ORDER BY created_at DESC LIMIT 500")
        .map_err(|error| format!("Could not query videos: {error}"))?;
    let rows = stmt
        .query_map([], map_video_row)
        .map_err(|error| format!("Could not query videos: {error}"))?;
    let mut videos = Vec::new();
    for row in rows {
        videos.push(row.map_err(|error| format!("Could not map video row: {error}"))?);
    }
    Ok(videos)
}

#[tauri::command]
pub(crate) fn list_videos() -> Result<Vec<Value>, String> {
    let connection = open_vault_db()?;
    list_videos_from_db(&connection)
}

pub(crate) fn delete_video_inner(
    connection: &Connection,
    approved_roots: &[PathBuf],
    id: &str,
) -> Result<bool, String> {
    let Some(video) = get_video_by_id_from_db(connection, id)? else {
        return Ok(false);
    };
    if let Some(file_path) = video["filePath"].as_str() {
        if let Ok(canonical) = canonicalize_approved_path(Path::new(file_path), approved_roots) {
            let _ = fs::remove_file(&canonical);
            let _ = fs::remove_file(format!("{}.json", canonical.display()));
        }
    }
    connection
        .execute("DELETE FROM generated_videos WHERE id = ?1", params![id])
        .map_err(|error| format!("Could not delete video record: {error}"))?;
    Ok(true)
}

#[tauri::command]
pub(crate) fn toggle_video_favorite(id: String) -> Result<Option<Value>, String> {
    if id.is_empty() || id.len() > 128 {
        return Err("Video ID is invalid.".into());
    }
    let connection = open_vault_db()?;
    let current: Option<i64> = connection
        .query_row(
            "SELECT favorite FROM generated_videos WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| format!("Could not read video favorite state: {error}"))?;
    let Some(current) = current else {
        return Ok(None);
    };
    connection
        .execute(
            "UPDATE generated_videos SET favorite = ?1 WHERE id = ?2",
            params![if current != 0 { 0 } else { 1 }, id],
        )
        .map_err(|error| format!("Could not update video favorite: {error}"))?;
    get_video_by_id_from_db(&connection, &id)
}

#[tauri::command]
pub(crate) fn delete_video(app: tauri::AppHandle, id: String) -> Result<(), String> {
    if id.is_empty() || id.len() > 128 {
        return Err("Video ID is invalid.".into());
    }
    let (store, defaults, _) = settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let roots = vec![
        PathBuf::from(settings.output_directory),
        PathBuf::from(defaults.output_directory),
    ];
    let connection = open_vault_db()?;
    delete_video_inner(&connection, &roots, &id)?;
    Ok(())
}

#[tauri::command]
pub(crate) async fn export_video(
    app: tauri::AppHandle,
    id: String,
) -> Result<Option<String>, String> {
    if id.is_empty() || id.len() > 128 {
        return Err("Video ID is invalid.".into());
    }
    let connection = open_vault_db()?;
    let video = get_video_by_id_from_db(&connection, &id)?
        .ok_or_else(|| "Source video file was not found on disk.".to_string())?;
    let source_path = video["filePath"]
        .as_str()
        .filter(|p| Path::new(p).is_file())
        .ok_or_else(|| "Source video file was not found on disk.".to_string())?
        .to_string();
    let container = video["container"]
        .as_str()
        .unwrap_or("mp4")
        .to_ascii_lowercase();
    let file_name = video["fileName"].as_str().unwrap_or("video.mp4");
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    let default_dir = app
        .path()
        .video_dir()
        .unwrap_or_else(|_| PathBuf::from("."));
    let default_name = format!("{stem}.{container}");

    use tauri_plugin_dialog::DialogExt;
    let dialog_app = app.clone();
    let container_filter = container.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        dialog_app
            .dialog()
            .file()
            .set_title("Export Generated Video")
            .set_directory(default_dir)
            .set_file_name(&default_name)
            .add_filter(
                if container_filter == "webm" {
                    "WebM Video"
                } else {
                    "MP4 Video"
                },
                &[&container_filter],
            )
            .blocking_save_file()
    })
    .await
    .map_err(|error| format!("Export dialog failed: {error}"))?;

    let Some(destination) = picked else {
        return Ok(None);
    };
    let mut destination_path = destination
        .into_path()
        .map_err(|error| format!("Invalid export destination: {error}"))?;
    if destination_path.extension().is_none() {
        destination_path.set_extension(&container);
    }
    let destination_path = collision_free_path(&destination_path);
    if let Some(parent) = destination_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create export directory: {error}"))?;
    }
    fs::copy(&source_path, &destination_path)
        .map_err(|error| format!("Could not export video: {error}"))?;
    Ok(Some(destination_path.display().to_string()))
}

#[cfg(test)]
mod tests {
    use super::normalized_path_string;
    use crate::native_generation::detect_video_container;
    use std::path::Path;

    #[test]
    fn path_inside_check_ignores_verbatim_prefix_and_case() {
        let inside = normalized_path_string(Path::new(
            r"\\?\C:\Users\Harris\Pictures\Kirea Studio\2026-01-01\kirea.mp4",
        ));
        let root = normalized_path_string(Path::new(r"C:\Users\Harris\Pictures\Kirea Studio"));
        assert!(inside.starts_with(&root));
    }

    #[test]
    fn container_detection_matches_electron() {
        assert_eq!(detect_video_container("a.MP4"), Some("mp4"));
        assert_eq!(detect_video_container("a.m4v"), Some("mp4"));
        assert_eq!(detect_video_container("a.webm"), Some("webm"));
        assert_eq!(detect_video_container("a.png"), None);
    }
}
