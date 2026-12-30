//! Canvas 2.0 non-destructive layered studio persistence, export, and
//! Create-Studio handoff helpers. Documents live under
//! `<legacy_user_data_dir>/canvas-studio/` (zero SQLite migrations, tiny JSON
//! footprint with binary mask PNGs stored alongside docs).

use crate::path_safety::canonicalize_approved_path;
use crate::resolve_legacy_user_data_dir;
use crate::settings_context;
use crate::time_util::chrono_now;
use base64::Engine;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};

const MAX_PNG_BYTES: usize = 64 * 1024 * 1024;
const MAX_LAYERS: usize = 64;
const MAX_HANDOFF_FILES: usize = 48; // 24 comp+mask pairs
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
static NEXT_DOC_SEQ: AtomicU64 = AtomicU64::new(1);

fn short_id(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let seq = NEXT_DOC_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}_{:x}_{seq}", nanos & 0xffff_ffff_ffff)
}

fn is_safe_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 80
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn studio_root(base_user_data: &Path) -> PathBuf {
    base_user_data.join("canvas-studio")
}

fn ensure_studio_dirs(base_user_data: &Path) -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let root = studio_root(base_user_data);
    let docs = root.join("docs");
    let masks = root.join("masks");
    let handoffs = root.join("handoffs");
    fs::create_dir_all(&docs).map_err(|e| format!("Could not create canvas docs dir: {e}"))?;
    fs::create_dir_all(&masks).map_err(|e| format!("Could not create canvas masks dir: {e}"))?;
    fs::create_dir_all(&handoffs)
        .map_err(|e| format!("Could not create canvas handoffs dir: {e}"))?;
    Ok((docs, masks, handoffs))
}

fn decode_png_data_url(data_url: &str) -> Result<Vec<u8>, String> {
    let trimmed = data_url.trim();
    let b64 = trimmed
        .split_once(";base64,")
        .map(|(_, rest)| rest)
        .unwrap_or(trimmed);
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|e| format!("Invalid PNG data URL: {e}"))?;
    if bytes.len() < PNG_SIGNATURE.len() || &bytes[..8] != PNG_SIGNATURE {
        return Err("Export payload is not a valid PNG image.".into());
    }
    if bytes.len() > MAX_PNG_BYTES {
        return Err("PNG image exceeds the 64 MiB safety limit.".into());
    }
    Ok(bytes)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "Destination path has no parent directory.".to_string())?;
    fs::create_dir_all(parent).map_err(|e| format!("Could not create target directory: {e}"))?;
    let tmp = parent.join(format!(
        ".{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("kirea-canvas")
    ));
    fs::write(&tmp, bytes).map_err(|e| format!("Could not write temporary file: {e}"))?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Could not finalize output file: {e}")
    })?;
    Ok(())
}

fn prune_handoff_dir(handoffs_dir: &Path, max_files: usize) {
    let Ok(read_dir) = fs::read_dir(handoffs_dir) else {
        return;
    };
    let mut entries: Vec<(SystemTime, PathBuf)> = read_dir
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let meta = fs::metadata(&path).ok()?;
            if !meta.is_file() {
                return None;
            }
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            Some((modified, path))
        })
        .collect();
    if entries.len() <= max_files {
        return;
    }
    entries.sort_by_key(|(t, _)| *t);
    let drop_count = entries.len().saturating_sub(max_files);
    for (_, path) in entries.into_iter().take(drop_count) {
        let _ = fs::remove_file(path);
    }
}

fn save_document_in_dir(base_user_data: &Path, mut document: Value) -> Result<Value, String> {
    let (docs_dir, masks_dir, _) = ensure_studio_dirs(base_user_data)?;
    let obj = document
        .as_object_mut()
        .ok_or_else(|| "Canvas document must be an object.".to_string())?;

    let id = match obj.get("id").and_then(Value::as_str) {
        Some(existing) if is_safe_id(existing) => existing.to_string(),
        _ => short_id("cdoc"),
    };
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= 120)
        .ok_or_else(|| "Canvas document name must be 1 to 120 characters.".to_string())?
        .to_string();
    let width = obj
        .get("width")
        .and_then(Value::as_u64)
        .filter(|w| (64..=8192).contains(w))
        .ok_or_else(|| "Canvas width must be between 64 and 8192.".to_string())?;
    let height = obj
        .get("height")
        .and_then(Value::as_u64)
        .filter(|h| (64..=8192).contains(h))
        .ok_or_else(|| "Canvas height must be between 64 and 8192.".to_string())?;

    let now = chrono_now();
    obj.insert("id".into(), json!(id));
    obj.insert("name".into(), json!(name));
    obj.insert("width".into(), json!(width));
    obj.insert("height".into(), json!(height));
    obj.entry("createdAt".to_string())
        .or_insert_with(|| json!(now.clone()));
    obj.insert("updatedAt".into(), json!(now));

    let mut active_mask_files = std::collections::HashSet::<PathBuf>::new();
    if let Some(layers) = obj.get_mut("layers").and_then(Value::as_array_mut) {
        if layers.len() > MAX_LAYERS {
            return Err(format!("At most {MAX_LAYERS} layers are supported."));
        }
        for layer in layers.iter_mut() {
            let Some(lobj) = layer.as_object_mut() else {
                continue;
            };
            let lid = match lobj.get("id").and_then(Value::as_str) {
                Some(s) if is_safe_id(s) => s.to_string(),
                _ => {
                    let generated = short_id("lyr");
                    lobj.insert("id".into(), json!(generated));
                    generated
                }
            };
            if let Some(mask_url) = lobj
                .get("maskDataUrl")
                .and_then(Value::as_str)
                .map(str::to_owned)
            {
                if mask_url.starts_with("data:image/png;base64,") {
                    let bytes = decode_png_data_url(&mask_url)?;
                    let mask_path = masks_dir.join(format!("{id}_{lid}.png"));
                    write_atomic(&mask_path, &bytes)?;
                    active_mask_files.insert(mask_path.clone());
                    lobj.insert(
                        "maskFilePath".into(),
                        json!(mask_path.to_string_lossy().into_owned()),
                    );
                }
                // Never persist bulky base64 mask payloads inside JSON docs.
                lobj.remove("maskDataUrl");
            } else if let Some(existing_mask) = lobj
                .get("maskFilePath")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                active_mask_files.insert(PathBuf::from(existing_mask));
            }
        }
    }

    // Remove orphaned mask PNGs belonging to this doc that are no longer referenced.
    if let Ok(entries) = fs::read_dir(&masks_dir) {
        let prefix = format!("{id}_");
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
                if fname.starts_with(&prefix)
                    && fname.ends_with(".png")
                    && !active_mask_files.contains(&path)
                {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }

    let doc_path = docs_dir.join(format!("{id}.json"));
    let serialized = serde_json::to_vec_pretty(&document)
        .map_err(|e| format!("Could not serialize canvas document: {e}"))?;
    write_atomic(&doc_path, &serialized)?;
    Ok(document)
}

fn list_documents_in_dir(base_user_data: &Path) -> Result<Vec<Value>, String> {
    let (docs_dir, _, _) = ensure_studio_dirs(base_user_data)?;
    let mut docs = Vec::<Value>::new();
    let entries =
        fs::read_dir(&docs_dir).map_err(|e| format!("Could not list canvas documents: {e}"))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if val.is_object() {
            docs.push(val);
        }
    }
    docs.sort_by(|a, b| {
        b["updatedAt"]
            .as_str()
            .unwrap_or_default()
            .cmp(a["updatedAt"].as_str().unwrap_or_default())
    });
    Ok(docs)
}

fn delete_document_in_dir(base_user_data: &Path, id: &str) -> Result<bool, String> {
    if !is_safe_id(id) {
        return Err("Canvas document ID is invalid.".into());
    }
    let (docs_dir, masks_dir, _) = ensure_studio_dirs(base_user_data)?;
    let doc_path = docs_dir.join(format!("{id}.json"));
    let existed = doc_path.exists();
    if existed {
        fs::remove_file(&doc_path).map_err(|e| format!("Could not delete canvas document: {e}"))?;
    }
    if let Ok(entries) = fs::read_dir(&masks_dir) {
        let prefix = format!("{id}_");
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
                if fname.starts_with(&prefix) && fname.ends_with(".png") {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }
    Ok(existed)
}

fn approved_export_roots(app: &AppHandle) -> Result<Vec<PathBuf>, String> {
    let (store, defaults, _) = settings_context(app)?;
    let settings = store.load(&defaults).map_err(|e| e.to_string())?;
    let user_data = resolve_legacy_user_data_dir()?;
    let pictures = app
        .path()
        .picture_dir()
        .map_err(|e| format!("Could not resolve Pictures directory: {e}"))?;
    Ok([
        settings.output_directory,
        pictures.join("Kirea Studio").to_string_lossy().into_owned(),
        studio_root(&user_data)
            .join("handoffs")
            .to_string_lossy()
            .into_owned(),
    ]
    .into_iter()
    .filter(|p| !p.trim().is_empty())
    .map(PathBuf::from)
    .collect())
}

fn resolve_target_path(
    app: &AppHandle,
    target_path: &str,
    expected_ext: &str,
) -> Result<PathBuf, String> {
    let candidate = PathBuf::from(target_path);
    let ext = candidate
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if ext != expected_ext {
        return Err(format!(
            "Target export path must use the .{expected_ext} extension."
        ));
    }
    let parent = candidate
        .parent()
        .ok_or_else(|| "Target export path has no parent directory.".to_string())?;
    let file_name = candidate
        .file_name()
        .ok_or_else(|| "Target export path has no filename.".to_string())?;
    let roots = approved_export_roots(app)?;
    fs::create_dir_all(parent).map_err(|e| format!("Could not create export directory: {e}"))?;
    let canonical_parent = canonicalize_approved_path(parent, &roots)
        .map_err(|e| format!("Export target is outside approved directories: {e}"))?;
    Ok(canonical_parent.join(file_name))
}

#[tauri::command]
pub(crate) fn list_canvas_documents() -> Result<Vec<Value>, String> {
    let user_data = resolve_legacy_user_data_dir()?;
    list_documents_in_dir(&user_data)
}

#[tauri::command]
pub(crate) fn save_canvas_document(document: Value) -> Result<Value, String> {
    let user_data = resolve_legacy_user_data_dir()?;
    save_document_in_dir(&user_data, document)
}

#[tauri::command]
pub(crate) fn delete_canvas_document(id: String) -> Result<bool, String> {
    let user_data = resolve_legacy_user_data_dir()?;
    delete_document_in_dir(&user_data, &id)
}

#[tauri::command]
pub(crate) async fn export_canvas_studio_png(
    app: AppHandle,
    png_data_url: String,
    default_name: String,
    target_path: Option<String>,
) -> Result<Option<String>, String> {
    let bytes = decode_png_data_url(&png_data_url)?;
    let dest = if let Some(ref raw_target) = target_path.filter(|s| !s.trim().is_empty()) {
        resolve_target_path(&app, raw_target.trim(), "png")?
    } else {
        use tauri_plugin_dialog::DialogExt;
        let default_dir = app
            .path()
            .picture_dir()
            .map(|p| p.join("Kirea Studio"))
            .unwrap_or_else(|_| PathBuf::from("."));
        let safe_name = if default_name.trim().is_empty() {
            "kirea-canvas.png".to_string()
        } else if default_name.to_ascii_lowercase().ends_with(".png") {
            default_name.trim().to_string()
        } else {
            format!("{}.png", default_name.trim())
        };
        let dialog_app = app.clone();
        let picked = tauri::async_runtime::spawn_blocking(move || {
            dialog_app
                .dialog()
                .file()
                .set_title("Export Canvas PNG")
                .set_directory(default_dir)
                .set_file_name(&safe_name)
                .add_filter("PNG Image", &["png"])
                .blocking_save_file()
        })
        .await
        .map_err(|e| format!("PNG save dialog failed: {e}"))?;
        let Some(picked) = picked else {
            return Ok(None);
        };
        picked
            .into_path()
            .map_err(|e| format!("Invalid PNG destination: {e}"))?
    };
    write_atomic(&dest, &bytes)?;
    Ok(Some(
        dest.to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_string(),
    ))
}

fn build_single_page_pdf_html(title: &str, media_url: &str, width: u32, height: u32) -> String {
    let escaped_title = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;");
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"/><title>{escaped_title}</title>\
         <style>@page{{size:{width}px {height}px;margin:0;}}\
         html,body{{margin:0;padding:0;width:{width}px;height:{height}px;background:#0b0b0f;overflow:hidden;}}\
         img{{display:block;width:100%;height:100%;object-fit:contain;}}</style></head>\
         <body><img src=\"{media_url}\" alt=\"{escaped_title}\"/></body></html>"
    )
}

#[tauri::command]
pub(crate) async fn export_canvas_studio_pdf(
    app: AppHandle,
    png_data_url: String,
    title: String,
    width: u32,
    height: u32,
    default_name: String,
    target_path: Option<String>,
) -> Result<Option<String>, String> {
    #[cfg(not(windows))]
    {
        let _ = (
            app,
            png_data_url,
            title,
            width,
            height,
            default_name,
            target_path,
        );
        return Err("Canvas PDF export currently requires Windows WebView2.".into());
    }
    #[cfg(windows)]
    {
        let bytes = decode_png_data_url(&png_data_url)?;
        let safe_w = width.clamp(64, 8192);
        let safe_h = height.clamp(64, 8192);
        let dest = if let Some(ref raw_target) = target_path.filter(|s| !s.trim().is_empty()) {
            resolve_target_path(&app, raw_target.trim(), "pdf")?
        } else {
            use tauri_plugin_dialog::DialogExt;
            let default_dir = app
                .path()
                .picture_dir()
                .map(|p| p.join("Kirea Studio"))
                .unwrap_or_else(|_| PathBuf::from("."));
            let safe_name = if default_name.trim().is_empty() {
                "kirea-canvas.pdf".to_string()
            } else if default_name.to_ascii_lowercase().ends_with(".pdf") {
                default_name.trim().to_string()
            } else {
                format!("{}.pdf", default_name.trim())
            };
            let dialog_app = app.clone();
            let picked = tauri::async_runtime::spawn_blocking(move || {
                dialog_app
                    .dialog()
                    .file()
                    .set_title("Export Canvas PDF")
                    .set_directory(default_dir)
                    .set_file_name(&safe_name)
                    .add_filter("PDF Document", &["pdf"])
                    .blocking_save_file()
            })
            .await
            .map_err(|e| format!("PDF save dialog failed: {e}"))?;
            let Some(picked) = picked else {
                return Ok(None);
            };
            picked
                .into_path()
                .map_err(|e| format!("Invalid PDF destination: {e}"))?
        };

        let user_data = resolve_legacy_user_data_dir()?;
        let (_, _, handoffs_dir) = ensure_studio_dirs(&user_data)?;
        let temp_png = handoffs_dir.join(format!("{}_pdf_src.png", short_id("exp")));
        write_atomic(&temp_png, &bytes)?;

        let encoded_path: String =
            url::form_urlencoded::byte_serialize(temp_png.to_string_lossy().as_bytes()).collect();
        let media_url = format!("http://kirea-media.localhost/?p={encoded_path}");
        let html = build_single_page_pdf_html(&title, &media_url, safe_w, safe_h);

        let result = crate::canvas_export::print_pages_pdf(
            &app,
            f64::from(safe_w),
            f64::from(safe_h),
            &html,
            &dest,
        )
        .await;
        let _ = fs::remove_file(&temp_png);
        result?;
        Ok(Some(
            dest.to_string_lossy()
                .trim_start_matches(r"\\?\")
                .to_string(),
        ))
    }
}

fn prepare_canvas_handoff_in_dir(
    user_data: &Path,
    png_data_url: &str,
    mask_data_url: Option<&str>,
    doc_id: &str,
) -> Result<Value, String> {
    let (_, _, handoffs_dir) = ensure_studio_dirs(user_data)?;
    let safe_doc = if is_safe_id(doc_id) { doc_id } else { "canvas" };
    let stamp = short_id("hf");
    let comp_bytes = decode_png_data_url(png_data_url)?;
    let comp_path = handoffs_dir.join(format!("{safe_doc}_{stamp}_comp.png"));
    write_atomic(&comp_path, &comp_bytes)?;

    let mask_path = if let Some(murl) = mask_data_url.filter(|s| !s.trim().is_empty()) {
        let mbytes = decode_png_data_url(murl)?;
        let mpath = handoffs_dir.join(format!("{safe_doc}_{stamp}_mask.png"));
        write_atomic(&mpath, &mbytes)?;
        Some(mpath.to_string_lossy().into_owned())
    } else {
        None
    };

    prune_handoff_dir(&handoffs_dir, MAX_HANDOFF_FILES);
    let comp_path_str = comp_path.to_string_lossy().into_owned();
    Ok(json!({
        "inputImagePath": comp_path_str,
        "imagePath": comp_path_str,
        "maskPath": mask_path
    }))
}

#[tauri::command]
pub(crate) fn prepare_canvas_handoff(
    png_data_url: String,
    mask_data_url: Option<String>,
    doc_id: String,
) -> Result<Value, String> {
    let user_data = resolve_legacy_user_data_dir()?;
    prepare_canvas_handoff_in_dir(&user_data, &png_data_url, mask_data_url.as_deref(), &doc_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny_png_data_url() -> String {
        let buf = image::RgbaImage::new(8, 8);
        let mut cursor = std::io::Cursor::new(Vec::new());
        buf.write_to(&mut cursor, image::ImageFormat::Png)
            .expect("encode png");
        format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(cursor.into_inner())
        )
    }

    #[test]
    fn saves_lists_extracts_mask_and_deletes_canvas_document() {
        let tmp = std::env::temp_dir().join(format!(
            "kirea-canvas-studio-test-{}-{}",
            std::process::id(),
            short_id("t")
        ));
        let mask_url = tiny_png_data_url();
        let saved = save_document_in_dir(
            &tmp,
            json!({
                "id": "cdoc_test1",
                "name": "Hero Scene",
                "width": 1024,
                "height": 768,
                "layers": [
                    { "id": "lyr_m1", "kind": "mask", "name": "Mask 1", "visible": true, "opacity": 1.0, "maskDataUrl": mask_url }
                ]
            }),
        )
        .expect("save doc");
        let mask_path = saved["layers"][0]["maskFilePath"]
            .as_str()
            .expect("maskFilePath set");
        assert!(Path::new(mask_path).is_file());
        assert!(saved["layers"][0].get("maskDataUrl").is_none());

        let docs = list_documents_in_dir(&tmp).expect("list docs");
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0]["name"], "Hero Scene");
        assert!(docs[0]["layers"][0].get("maskDataUrl").is_none());

        assert!(delete_document_in_dir(&tmp, "cdoc_test1").expect("delete doc"));
        assert!(!Path::new(mask_path).exists());
        assert!(list_documents_in_dir(&tmp).expect("list empty").is_empty());
        let _ = fs::remove_dir_all(tmp);
    }

    #[test]
    fn rejects_invalid_png_payload_and_prunes_handoffs() {
        assert!(decode_png_data_url("data:image/png;base64,bm90YXBuZw==").is_err());

        let tmp = std::env::temp_dir().join(format!(
            "kirea-canvas-prune-{}-{}",
            std::process::id(),
            short_id("p")
        ));
        fs::create_dir_all(&tmp).expect("create dir");
        for i in 0..6 {
            fs::write(tmp.join(format!("f{i}.png")), b"x").expect("write");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        prune_handoff_dir(&tmp, 3);
        let remaining = fs::read_dir(&tmp).expect("read dir").count();
        assert_eq!(remaining, 3);
        let _ = fs::remove_dir_all(tmp);
    }

    #[test]
    fn prepare_canvas_handoff_returns_both_input_image_path_and_image_path() {
        let tmp = std::env::temp_dir().join(format!(
            "kirea-canvas-handoff-{}-{}",
            std::process::id(),
            short_id("h")
        ));
        let png = tiny_png_data_url();

        let with_mask = prepare_canvas_handoff_in_dir(&tmp, &png, Some(&png), "cdoc_hf1")
            .expect("handoff with mask");
        let input_path = with_mask["inputImagePath"]
            .as_str()
            .expect("inputImagePath present");
        let image_path = with_mask["imagePath"].as_str().expect("imagePath present");
        assert!(!input_path.is_empty());
        assert_eq!(input_path, image_path);
        assert!(Path::new(input_path).is_file());
        let mask_path = with_mask["maskPath"].as_str().expect("maskPath present");
        assert!(Path::new(mask_path).is_file());

        let without_mask =
            prepare_canvas_handoff_in_dir(&tmp, &png, None, "cdoc_hf2").expect("handoff no mask");
        let input_path_no_mask = without_mask["inputImagePath"]
            .as_str()
            .expect("inputImagePath present");
        assert_eq!(
            input_path_no_mask,
            without_mask["imagePath"].as_str().unwrap()
        );
        assert!(without_mask["maskPath"].is_null());
        assert!(Path::new(input_path_no_mask).is_file());

        let _ = fs::remove_dir_all(tmp);
    }
}
