use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::{ColorType, ImageEncoder};
use serde::Serialize;
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};

use crate::path_safety::{canonicalize_existing_path, strip_windows_verbatim_prefix};

const PNG_SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SavedImageResult {
    pub(crate) file_path: String,
    pub(crate) file_name: String,
    pub(crate) format: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) size_bytes: usize,
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut c = 0xffff_ffff_u32;
    for &byte in bytes {
        c ^= u32::from(byte);
        for _ in 0..8 {
            if c & 1 != 0 {
                c = 0xedb8_8320 ^ (c >> 1);
            } else {
                c >>= 1;
            }
        }
    }
    !c
}

/// Inserts an uncompressed PNG `tEXt` chunk right before `IEND` so ComfyUI's
/// existing `prompt` and `workflow` chunks stay intact alongside Kirea Studio's
/// `kirea_meta` JSON chunk.
pub(crate) fn inject_png_text_chunk(png_bytes: &[u8], keyword: &str, text: &str) -> Vec<u8> {
    if png_bytes.len() < 24 || png_bytes[..8] != PNG_SIG {
        return png_bytes.to_vec();
    }

    let mut offset = 8_usize;
    let mut iend_offset = None;
    while offset + 12 <= png_bytes.len() {
        let len = u32::from_be_bytes([
            png_bytes[offset],
            png_bytes[offset + 1],
            png_bytes[offset + 2],
            png_bytes[offset + 3],
        ]) as usize;
        let total = 12_usize.saturating_add(len);
        if offset.saturating_add(total) > png_bytes.len() {
            break;
        }
        if &png_bytes[offset + 4..offset + 8] == b"IEND" {
            iend_offset = Some(offset);
            break;
        }
        offset += total;
    }

    let Some(iend) = iend_offset else {
        return png_bytes.to_vec();
    };

    let clean_keyword: String = keyword.chars().filter(|c| *c != '\0').take(79).collect();
    let mut data = Vec::with_capacity(clean_keyword.len() + 1 + text.len());
    data.extend_from_slice(clean_keyword.as_bytes());
    data.push(0);
    data.extend_from_slice(text.as_bytes());

    let Ok(data_len) = u32::try_from(data.len()) else {
        return png_bytes.to_vec();
    };
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(b"tEXt");
    crc_input.extend_from_slice(&data);
    let crc = crc32(&crc_input);

    let mut output = Vec::with_capacity(png_bytes.len() + 12 + data.len());
    output.extend_from_slice(&png_bytes[..iend]);
    output.extend_from_slice(&data_len.to_be_bytes());
    output.extend_from_slice(b"tEXt");
    output.extend_from_slice(&data);
    output.extend_from_slice(&crc.to_be_bytes());
    output.extend_from_slice(&png_bytes[iend..]);
    output
}

#[cfg(test)]
pub(crate) fn extract_png_text_chunks(
    png_bytes: &[u8],
) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    if png_bytes.len() < 24 || png_bytes[..8] != PNG_SIG {
        return out;
    }
    let mut offset = 8_usize;
    while offset + 12 <= png_bytes.len() {
        let len = u32::from_be_bytes([
            png_bytes[offset],
            png_bytes[offset + 1],
            png_bytes[offset + 2],
            png_bytes[offset + 3],
        ]) as usize;
        let total = 12_usize.saturating_add(len);
        if offset.saturating_add(total) > png_bytes.len() {
            break;
        }
        if &png_bytes[offset + 4..offset + 8] == b"tEXt" {
            let payload = &png_bytes[offset + 8..offset + 8 + len];
            if let Some(sep) = payload.iter().position(|b| *b == 0) {
                let k = String::from_utf8_lossy(&payload[..sep]).into_owned();
                let v = String::from_utf8_lossy(&payload[sep + 1..]).into_owned();
                out.insert(k, v);
            }
        }
        offset += total;
    }
    out
}

pub(crate) fn get_collision_free_path(target_path: &Path) -> PathBuf {
    if !target_path.exists() {
        return target_path.to_path_buf();
    }
    let dir = target_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = target_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("image");
    let ext = target_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();

    let mut counter = 1_u32;
    loop {
        let candidate = dir.join(format!("{stem}-{counter}{ext}"));
        if !candidate.exists() {
            return candidate;
        }
        counter += 1;
    }
}

pub(crate) fn ensure_safe_output_directory(raw_dir: &str) -> Result<PathBuf, String> {
    if raw_dir.trim().is_empty() {
        return Err("The Kirea output directory is not configured.".into());
    }
    let directory = PathBuf::from(raw_dir);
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
    Ok(strip_windows_verbatim_prefix(canonical))
}

fn encode_image_bytes(
    raw_bytes: &[u8],
    format: &str,
    meta_json: Option<&str>,
) -> Result<(Vec<u8>, u32, u32), String> {
    let decoded = image::load_from_memory(raw_bytes)
        .map_err(|error| format!("Could not decode image bytes: {error}"))?;
    let width = decoded.width();
    let height = decoded.height();

    match format {
        "png" => {
            if raw_bytes.len() >= 24 && raw_bytes[..8] == PNG_SIG {
                let output = match meta_json {
                    Some(meta) => inject_png_text_chunk(raw_bytes, "kirea_meta", meta),
                    None => {
                        // Strip metadata by re-encoding RGBA pixels cleanly
                        let rgba = decoded.to_rgba8();
                        let mut buf = Vec::new();
                        PngEncoder::new(&mut buf)
                            .write_image(rgba.as_raw(), width, height, ColorType::Rgba8.into())
                            .map_err(|error| format!("Could not encode PNG: {error}"))?;
                        buf
                    }
                };
                Ok((output, width, height))
            } else {
                let rgba = decoded.to_rgba8();
                let mut buf = Vec::new();
                PngEncoder::new(&mut buf)
                    .write_image(rgba.as_raw(), width, height, ColorType::Rgba8.into())
                    .map_err(|error| format!("Could not encode PNG: {error}"))?;
                let output = match meta_json {
                    Some(meta) => inject_png_text_chunk(&buf, "kirea_meta", meta),
                    None => buf,
                };
                Ok((output, width, height))
            }
        }
        "jpeg" | "jpg" => {
            let rgb = decoded.to_rgb8();
            let mut buf = Vec::new();
            JpegEncoder::new_with_quality(&mut buf, 94)
                .write_image(rgb.as_raw(), width, height, ColorType::Rgb8.into())
                .map_err(|error| format!("Could not encode JPEG: {error}"))?;
            Ok((buf, width, height))
        }
        "webp" => {
            let rgba = decoded.to_rgba8();
            let mut buf = Vec::new();
            WebPEncoder::new_lossless(&mut buf)
                .write_image(rgba.as_raw(), width, height, ColorType::Rgba8.into())
                .map_err(|error| format!("Could not encode WebP: {error}"))?;
            Ok((buf, width, height))
        }
        _ => Err(format!("Unsupported output format '{format}'.")),
    }
}

fn atomic_write_file(target_path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = target_path
        .parent()
        .ok_or_else(|| "Target image path has no parent directory.".to_string())?;
    let name = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("image");
    let temp_path = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let mut temp = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp_path)
        .map_err(|error| format!("Could not create temporary image file: {error}"))?;
    if let Err(error) = temp.write_all(bytes).and_then(|_| temp.sync_all()) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("Could not write image file: {error}"));
    }
    drop(temp);
    if let Err(error) = fs::rename(&temp_path, target_path) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("Could not finalize image file: {error}"));
    }
    Ok(())
}

pub(crate) fn save_generated_image(
    raw_png_bytes: &[u8],
    output_root_dir: &str,
    format: &str,
    meta: &Value,
    seed: i64,
    image_index: usize,
    created_at: &str,
) -> Result<SavedImageResult, String> {
    if raw_png_bytes.len() > MAX_IMAGE_BYTES {
        return Err("Generated image exceeds the 64 MiB limit.".into());
    }
    let root = ensure_safe_output_directory(output_root_dir)?;
    let date_folder = if created_at.len() >= 10 {
        &created_at[..10]
    } else {
        "1970-01-01"
    };
    let target_dir = root.join(date_folder);
    fs::create_dir_all(&target_dir)
        .map_err(|error| format!("Could not create date output directory: {error}"))?;

    let stamp = created_at
        .chars()
        .take(19)
        .map(|c| if c == ':' || c == '.' { '-' } else { c })
        .collect::<String>();
    let normalized_format = match format {
        "jpeg" | "jpg" => "jpeg",
        "webp" => "webp",
        _ => "png",
    };
    let ext = if normalized_format == "jpeg" {
        "jpg"
    } else {
        normalized_format
    };
    let base_name = format!("kirea_{stamp}_s{seed}_{}.{ext}", image_index + 1);
    let target_path = get_collision_free_path(&target_dir.join(base_name));

    let meta_json = serde_json::to_string(meta)
        .map_err(|error| format!("Could not serialize image metadata: {error}"))?;
    let (output_bytes, width, height) =
        encode_image_bytes(raw_png_bytes, normalized_format, Some(&meta_json))?;
    atomic_write_file(&target_path, &output_bytes)?;

    Ok(SavedImageResult {
        file_path: target_path.to_string_lossy().into_owned(),
        file_name: target_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string(),
        format: normalized_format.to_string(),
        width,
        height,
        size_bytes: output_bytes.len(),
    })
}

pub(crate) fn export_image_to_destination(
    source_path: &Path,
    destination_path: &Path,
    format: &str,
    strip_metadata: bool,
) -> Result<String, String> {
    let source = canonicalize_existing_path(source_path)
        .map_err(|error| format!("Source image is inaccessible: {error}"))?;
    let input_bytes =
        fs::read(&source).map_err(|error| format!("Could not read source image: {error}"))?;
    if input_bytes.len() > MAX_IMAGE_BYTES {
        return Err("Source image exceeds the 64 MiB export limit.".into());
    }
    if let Some(parent) = destination_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create export directory: {error}"))?;
    }
    let safe_dest = get_collision_free_path(destination_path);
    let source_ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let normalized_format = match format {
        "jpeg" | "jpg" => "jpeg",
        "webp" => "webp",
        _ => "png",
    };

    if normalized_format == "png" && !strip_metadata && source_ext == "png" {
        atomic_write_file(&safe_dest, &input_bytes)?;
        return Ok(safe_dest.to_string_lossy().into_owned());
    }

    let (output_bytes, _, _) = encode_image_bytes(&input_bytes, normalized_format, None)?;
    atomic_write_file(&safe_dest, &output_bytes)?;
    Ok(safe_dest.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::{
        export_image_to_destination, extract_png_text_chunks, inject_png_text_chunk,
        save_generated_image,
    };
    use image::{ImageEncoder, Rgba, RgbaImage};
    use serde_json::json;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

    fn make_png_bytes(width: u32, height: u32) -> Vec<u8> {
        let img = RgbaImage::from_pixel(width, height, Rgba([120, 180, 240, 255]));
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out)
            .write_image(img.as_raw(), width, height, image::ColorType::Rgba8.into())
            .expect("encode test PNG");
        out
    }

    #[test]
    fn injects_kirea_meta_while_preserving_existing_png_text_chunks() {
        let base = make_png_bytes(8, 8);
        let with_comfy = inject_png_text_chunk(&base, "prompt", "{\"1\":{}}");
        let with_kirea = inject_png_text_chunk(&with_comfy, "kirea_meta", "{\"seed\":42}");
        let chunks = extract_png_text_chunks(&with_kirea);

        assert_eq!(chunks.get("prompt").map(String::as_str), Some("{\"1\":{}}"));
        assert_eq!(
            chunks.get("kirea_meta").map(String::as_str),
            Some("{\"seed\":42}")
        );
    }

    #[test]
    fn saves_generated_png_in_date_folder_and_exports_jpeg_and_stripped_png() {
        let root = std::env::temp_dir().join(format!(
            "kirea-image-export-test-{}-{}",
            std::process::id(),
            NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).expect("create temp dir");
        let png = inject_png_text_chunk(&make_png_bytes(16, 12), "prompt", "{\"1\":{}}");

        let saved = save_generated_image(
            &png,
            root.to_str().expect("utf8 path"),
            "png",
            &json!({"seed": 99}),
            99,
            0,
            "2026-12-15T21:30:00Z",
        )
        .expect("save generated image");
        assert_eq!(saved.width, 16);
        assert_eq!(saved.height, 12);
        assert!(saved.file_path.contains("2026-12-15"));
        assert!(!saved.file_path.starts_with(r"\\?\"));
        let chunks = extract_png_text_chunks(&fs::read(&saved.file_path).expect("read saved png"));
        assert!(chunks.contains_key("prompt"));
        assert!(chunks.contains_key("kirea_meta"));

        let stripped_path = root.join("stripped.png");
        let exported_stripped = export_image_to_destination(
            std::path::Path::new(&saved.file_path),
            &stripped_path,
            "png",
            true,
        )
        .expect("export stripped PNG");
        let stripped_chunks =
            extract_png_text_chunks(&fs::read(&exported_stripped).expect("read stripped png"));
        assert!(stripped_chunks.is_empty());

        let jpg_path = root.join("exported.jpg");
        let exported_jpg = export_image_to_destination(
            std::path::Path::new(&saved.file_path),
            &jpg_path,
            "jpeg",
            false,
        )
        .expect("export JPEG");
        assert!(std::path::Path::new(&exported_jpg).is_file());

        fs::remove_dir_all(&root).expect("cleanup");
    }
}
