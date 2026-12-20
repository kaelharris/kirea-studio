use std::collections::{HashMap, HashSet};
use std::time::Duration;

use reqwest::redirect::Policy;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model_vault::ModelRecord;

pub(crate) const CIVITAI_HUB_IMAGE_WIDTH: i64 = 450;
pub(crate) const CIVITAI_HUB_IMAGE_QUALITY: i64 = 80;
pub(crate) const CIVITAI_SAMPLE_IMAGE_WIDTH: i64 = 768;
pub(crate) const CIVITAI_SAMPLE_IMAGE_QUALITY: i64 = 80;
pub(crate) const CIVITAI_API_BASE: &str = "https://civitai.com/api/v1";
pub(crate) const CIVITAI_DOWNLOAD_BASE: &str = "https://civitai.com/api/download/models";
pub(crate) const CIVITAI_USER_AGENT: &str = "KireaStudio/1.1.1 (Windows Desktop)";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CivitaiVersion {
    pub id: i64,
    pub name: String,
    pub base_model: String,
    pub architecture: String,
    pub availability: Option<String>,
    pub file_name: String,
    pub download_url: String,
    pub downloadable: bool,
    pub size_bytes: u64,
    pub sha256: Option<String>,
    pub trained_words: Vec<String>,
    pub release_notes: Option<String>,
    pub primary_preview_url: Option<String>,
    pub sample_image_urls: Vec<String>,
    pub published_at: Option<String>,
    pub installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CivitaiStats {
    pub downloads: f64,
    pub thumbs_up: f64,
    pub rating: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CivitaiModelSummary {
    pub id: i64,
    pub name: String,
    pub creator: Option<String>,
    #[serde(rename = "type")]
    pub model_type: String,
    pub nsfw: bool,
    pub description: Option<String>,
    pub tags: Vec<String>,
    pub stats: CivitaiStats,
    pub versions: Vec<CivitaiVersion>,
    pub primary_preview_url: Option<String>,
    pub installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CivitaiSearchResult {
    pub items: Vec<CivitaiModelSummary>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CivitaiConnectionTest {
    pub ok: bool,
    pub authenticated: bool,
    pub message: String,
}

#[derive(Debug, Default)]
pub(crate) struct LocalModelIndex {
    pub file_names: HashSet<String>,
    pub sha256: HashSet<String>,
}

fn path_basename(raw: &str) -> String {
    raw.replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or(raw)
        .to_string()
}

pub(crate) fn build_local_model_index(models: &[ModelRecord]) -> LocalModelIndex {
    let mut file_names = HashSet::new();
    let mut sha256 = HashSet::new();
    for model in models {
        if !model.installed {
            continue;
        }
        if !model.file_path.is_empty() {
            file_names.insert(path_basename(&model.file_path).to_ascii_lowercase());
        }
        if let Some(hash) = model.sha256.as_ref().filter(|h| !h.is_empty()) {
            sha256.insert(hash.to_ascii_lowercase());
        }
    }
    LocalModelIndex { file_names, sha256 }
}

pub(crate) fn is_version_installed(
    file_name: &str,
    sha256: Option<&str>,
    index: &LocalModelIndex,
) -> bool {
    if let Some(hash) = sha256.filter(|h| !h.is_empty()) {
        if index.sha256.contains(&hash.to_ascii_lowercase()) {
            return true;
        }
    }
    index
        .file_names
        .contains(&path_basename(file_name).to_ascii_lowercase())
}

fn is_civitai_image_host(host: &str) -> bool {
    let lower = host.trim().to_ascii_lowercase();
    lower == "image.civitai.com" || lower.ends_with(".image.civitai.com")
}

fn is_civitai_transform_segment(segment: &str) -> bool {
    let lower = segment.to_ascii_lowercase();
    if lower == "original=true" || lower == "anim=true" {
        return true;
    }
    if let Some(rest) = lower.strip_prefix("width=") {
        return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
    }
    // /(^|,)width=\d+/i
    let bytes = lower.as_bytes();
    let mut pos = 0;
    while let Some(found) = lower[pos..].find("width=") {
        let idx = pos + found;
        let boundary_ok = idx == 0 || bytes[idx - 1] == b',';
        if boundary_ok {
            let rest = &lower[idx + "width=".len()..];
            let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
            if digits > 0 {
                return true;
            }
        }
        pos = idx + "width=".len();
    }
    false
}

pub(crate) fn transform_civitai_image_url(raw_url: &str, width: i64, quality: i64) -> String {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return raw_url.to_string();
    }
    let Ok(mut parsed) = url::Url::parse(trimmed) else {
        return raw_url.to_string();
    };
    if !is_civitai_image_host(parsed.host_str().unwrap_or_default()) {
        return raw_url.to_string();
    }
    let path = parsed.path().to_string();
    let mut segments: Vec<String> = path.split('/').map(str::to_string).collect();
    let transform_index = segments
        .iter()
        .enumerate()
        .find(|(index, segment)| *index >= 3 && is_civitai_transform_segment(segment))
        .map(|(index, _)| index);
    let Some(index) = transform_index else {
        return raw_url.to_string();
    };
    let safe_width = width.max(64);
    let safe_quality = quality.clamp(40, 100);
    segments[index] = format!("width={safe_width},quality={safe_quality}");
    parsed.set_path(&segments.join("/"));
    parsed.to_string()
}

fn has_video_extension(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    for ext in [".mp4", ".webm", ".mov", ".m4v"] {
        let mut pos = 0;
        while let Some(found) = lower[pos..].find(ext) {
            let end = pos + found + ext.len();
            let next = lower[end..].chars().next();
            match next {
                None => return true,
                Some('?') | Some('#') => return true,
                _ => {}
            }
            pos = end;
        }
    }
    false
}

pub(crate) fn is_civitai_image_usable(url: Option<&str>, image_type: Option<&str>) -> bool {
    let Some(url) = url.map(str::trim).filter(|value| !value.is_empty()) else {
        return false;
    };
    if let Some(kind) = image_type.map(str::trim).filter(|value| !value.is_empty()) {
        if !kind.eq_ignore_ascii_case("image") {
            return false;
        }
    }
    !has_video_extension(url)
}

pub(crate) fn normalize_civitai_base_model(raw: Option<&str>) -> String {
    let value = raw.unwrap_or("").trim().to_ascii_lowercase();
    if value.is_empty() {
        return "unknown".into();
    }
    if value.contains("illustrious") || value.contains("noobai") {
        return "illustrious".into();
    }
    if value.contains("pony") {
        return "pony".into();
    }
    if value.contains("flux") {
        return "flux".into();
    }
    if value.contains("anima") {
        return "anima".into();
    }
    if value.contains("moss") {
        return "moss_image".into();
    }
    if value.contains("krea") {
        return "krea2".into();
    }
    if value.contains("wan") {
        return "wan_video".into();
    }
    if value.contains("ltx") {
        return "ltx_video".into();
    }
    if value.contains("z image") || value.contains("z-image") || value.contains("zimage") {
        return "z_image".into();
    }
    if value.contains("sd 1.5")
        || value.contains("sd1.5")
        || value.contains("stable diffusion 1")
        || value == "1.5"
    {
        return "sd15".into();
    }
    if value.contains("sdxl") || value.contains("sd xl") || value.contains("stable diffusion xl") {
        return "sdxl".into();
    }
    if value.contains("sd 2") || value.contains("stable diffusion 2") {
        return "sdxl".into();
    }
    "unknown".into()
}

pub(crate) fn map_civitai_base_model_query(base_model: Option<&str>) -> Option<String> {
    let trimmed = base_model?.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "moss-image" | "moss_image" | "moss image" | "moss"
    ) {
        return Some("MOSS Image".into());
    }
    if matches!(lower.as_str(), "krea-2" | "krea_2" | "krea 2" | "krea") {
        return Some("Krea 2".into());
    }
    Some(trimmed.to_string())
}

pub(crate) fn map_civitai_type(raw: Option<&str>) -> Option<String> {
    let value = raw.unwrap_or("").trim().to_ascii_lowercase();
    if value.starts_with("checkpoint") {
        return Some("Checkpoint".into());
    }
    if matches!(value.as_str(), "lora" | "locon" | "dora" | "lycoris") {
        return Some("LORA".into());
    }
    if matches!(
        value.as_str(),
        "textualinversion" | "embedding" | "textual inversion"
    ) {
        return Some("TextualInversion".into());
    }
    if value == "vae" {
        return Some("VAE".into());
    }
    if value == "controlnet" {
        return Some("Controlnet".into());
    }
    if value == "upscaler" {
        return Some("Upscaler".into());
    }
    if matches!(value.as_str(), "motionmodel" | "motion") {
        return Some("MotionModel".into());
    }
    if matches!(value.as_str(), "other" | "wildcards" | "poses") {
        return Some("Other".into());
    }
    None
}

fn remove_case_insensitive_block(input: &str, open: &str, close: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut pos = 0;
    while let Some(found) = lower[pos..].find(open) {
        let start = pos + found;
        out.push_str(&input[pos..start]);
        if let Some(close_found) = lower[start..].find(close) {
            let end = start + close_found + close.len();
            out.push(' ');
            pos = end;
        } else {
            out.push_str(&input[start..]);
            pos = input.len();
            break;
        }
    }
    out.push_str(&input[pos..]);
    out
}

fn replace_case_insensitive(input: &str, needle: &str, replacement: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let needle_lower = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut pos = 0;
    while let Some(found) = lower[pos..].find(&needle_lower) {
        let start = pos + found;
        out.push_str(&input[pos..start]);
        out.push_str(replacement);
        pos = start + needle.len();
    }
    out.push_str(&input[pos..]);
    out
}

fn replace_br_tags(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' && i + 3 <= bytes.len() {
            let b1 = bytes[i + 1].to_ascii_lowercase();
            let b2 = bytes[i + 2].to_ascii_lowercase();
            if b1 == b'b' && b2 == b'r' {
                let mut j = i + 3;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'/' {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'>' {
                    out.push('\n');
                    i = j + 1;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap_or('\u{fffd}');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn replace_closing_block_tags(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' && i + 3 < bytes.len() && bytes[i + 1] == b'/' {
            let rest = &bytes[i + 2..];
            let lower: Vec<u8> = rest.iter().map(|b| b.to_ascii_lowercase()).collect();
            let matched_len = if lower.starts_with(b"div>") {
                Some(4)
            } else if lower.starts_with(b"li>") {
                Some(3)
            } else if lower.starts_with(b"p>") {
                Some(2)
            } else if lower.len() >= 3
                && lower[0] == b'h'
                && (b'1'..=b'6').contains(&lower[1])
                && lower[2] == b'>'
            {
                Some(3)
            } else {
                None
            };
            if let Some(len) = matched_len {
                out.push('\n');
                i = i + 2 + len;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap_or('\u{fffd}');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn replace_unknown_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let ch = input[i..].chars().next().unwrap_or('\u{fffd}');
        if ch == '<' {
            if let Some(close_rel) = input[i + 1..].find('>') {
                out.push(' ');
                i = i + 1 + close_rel + 1;
                continue;
            }
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn collapse_whitespace_and_trim(raw: &str) -> String {
    // JS: .replace(/[ \t]+/g, " ").replace(/\n{3,}/g, "\n\n").trim()
    let mut spaced = String::with_capacity(raw.len());
    let mut in_spaces = false;
    for ch in raw.chars() {
        if ch == ' ' || ch == '\t' {
            if !in_spaces {
                spaced.push(' ');
                in_spaces = true;
            }
        } else {
            in_spaces = false;
            spaced.push(ch);
        }
    }
    let mut newlines = String::with_capacity(spaced.len());
    let mut run = 0usize;
    for ch in spaced.chars() {
        if ch == '\n' {
            run += 1;
            if run <= 2 {
                newlines.push(ch);
            }
        } else {
            run = 0;
            newlines.push(ch);
        }
    }
    newlines.trim().to_string()
}

pub(crate) fn strip_civitai_html(raw: Option<&str>) -> Option<String> {
    let raw = raw?;
    if raw.is_empty() {
        return None;
    }
    let mut text = remove_case_insensitive_block(raw, "<script", "</script>");
    text = remove_case_insensitive_block(&text, "<style", "</style>");
    text = replace_br_tags(&text);
    text = replace_closing_block_tags(&text);
    text = replace_unknown_tags(&text);
    for (entity, replacement) in [
        ("&nbsp;", " "),
        ("&amp;", "&"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
    ] {
        text = replace_case_insensitive(&text, entity, replacement);
    }
    let stripped = collapse_whitespace_and_trim(&text);
    if stripped.is_empty() {
        None
    } else {
        Some(stripped)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCivitaiFile {
    name: Option<String>,
    download_url: Option<String>,
    #[serde(rename = "sizeKB")]
    size_kb: Option<f64>,
    hashes: Option<HashMap<String, Option<String>>>,
    #[serde(rename = "type")]
    file_type: Option<String>,
    primary: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCivitaiImage {
    url: Option<String>,
    #[serde(rename = "type")]
    image_type: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCivitaiVersion {
    id: Option<i64>,
    name: Option<String>,
    base_model: Option<String>,
    availability: Option<String>,
    description: Option<String>,
    published_at: Option<String>,
    trained_words: Option<Vec<Value>>,
    files: Option<Vec<RawCivitaiFile>>,
    images: Option<Vec<RawCivitaiImage>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCreator {
    username: Option<String>,
    name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawModelStats {
    download_count: Option<Value>,
    thumbs_up_count: Option<Value>,
    rating: Option<Value>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawCivitaiModel {
    id: Option<i64>,
    name: Option<String>,
    #[serde(rename = "type")]
    model_type: Option<String>,
    nsfw: Option<bool>,
    description: Option<String>,
    tags: Option<Vec<Value>>,
    creator: Option<RawCreator>,
    stats: Option<RawModelStats>,
    model_versions: Option<Vec<RawCivitaiVersion>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSearchMetadata {
    next_cursor: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSearchResponse {
    items: Option<Vec<Value>>,
    metadata: Option<RawSearchMetadata>,
}

fn has_usable_model_extension(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    [".safetensors", ".ckpt", ".pt", ".pth", ".bin", ".gguf"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

fn is_primary_model_file(file: &RawCivitaiFile) -> bool {
    let kind = file
        .file_type
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if kind.is_empty() {
        return true;
    }
    !matches!(
        kind.as_str(),
        "vae" | "config" | "text encoder" | "clip" | "training data" | "archive"
    )
}

fn pick_file(files: Option<&[RawCivitaiFile]>) -> Option<&RawCivitaiFile> {
    let files = files?;
    let usable: Vec<&RawCivitaiFile> = files
        .iter()
        .filter(|file| has_usable_model_extension(file.name.as_deref().unwrap_or("")))
        .collect();
    usable
        .iter()
        .copied()
        .find(|file| file.primary == Some(true) && is_primary_model_file(file))
        .or_else(|| {
            usable
                .iter()
                .copied()
                .find(|file| is_primary_model_file(file))
        })
        .or_else(|| usable.first().copied())
}

fn file_sha256(file: Option<&RawCivitaiFile>) -> Option<String> {
    let hashes = file?.hashes.as_ref()?;
    let raw = hashes
        .get("SHA256")
        .and_then(|v| v.as_deref())
        .or_else(|| hashes.get("sha256").and_then(|v| v.as_deref()))?;
    Some(raw.to_ascii_lowercase())
}

fn map_version(raw: &RawCivitaiVersion, index: &LocalModelIndex) -> Option<CivitaiVersion> {
    let id = raw.id?;
    let file = pick_file(raw.files.as_deref());
    let file_name = file
        .and_then(|f| f.name.as_deref())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("civitai-model-v{id}.safetensors"));
    let download_url = match file {
        Some(f) => {
            let explicit = f
                .download_url
                .as_deref()
                .map(str::trim)
                .filter(|url| !url.is_empty());
            explicit
                .map(str::to_string)
                .unwrap_or_else(|| format!("{CIVITAI_DOWNLOAD_BASE}/{id}"))
        }
        None => String::new(),
    };
    let base_model = raw.base_model.as_deref().unwrap_or("").trim().to_string();
    let images = raw.images.as_deref().unwrap_or(&[]);
    let image_urls: Vec<String> = images
        .iter()
        .filter(|image| is_civitai_image_usable(image.url.as_deref(), image.image_type.as_deref()))
        .map(|image| image.url.as_deref().unwrap_or("").trim().to_string())
        .filter(|url| url.starts_with("http"))
        .collect();
    let hub_image_urls: Vec<String> = image_urls
        .iter()
        .map(|url| {
            transform_civitai_image_url(url, CIVITAI_HUB_IMAGE_WIDTH, CIVITAI_HUB_IMAGE_QUALITY)
        })
        .collect();
    let sample_image_urls: Vec<String> = image_urls
        .iter()
        .take(6)
        .map(|url| {
            transform_civitai_image_url(
                url,
                CIVITAI_SAMPLE_IMAGE_WIDTH,
                CIVITAI_SAMPLE_IMAGE_QUALITY,
            )
        })
        .collect();
    let size_kb = file.and_then(|f| f.size_kb).unwrap_or(0.0);
    let size_bytes = if size_kb > 0.0 {
        (size_kb * 1024.0).round() as u64
    } else {
        0
    };
    let sha256 = file_sha256(file);
    let trained_words = raw
        .trained_words
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter_map(Value::as_str)
        .filter(|word| !word.trim().is_empty())
        .map(str::to_string)
        .collect();
    let availability = raw
        .availability
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    let version = CivitaiVersion {
        id,
        name: raw
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("Version {id}")),
        base_model: base_model.clone(),
        architecture: normalize_civitai_base_model(Some(&base_model)),
        availability,
        file_name: file_name.clone(),
        download_url: download_url.clone(),
        downloadable: file.is_some() && !download_url.is_empty(),
        size_bytes,
        sha256: sha256.clone(),
        trained_words,
        release_notes: strip_civitai_html(raw.description.as_deref()),
        primary_preview_url: hub_image_urls.first().cloned(),
        sample_image_urls,
        published_at: raw.published_at.clone(),
        installed: false,
    };
    let installed = is_version_installed(&version.file_name, version.sha256.as_deref(), index);
    Some(CivitaiVersion {
        installed,
        ..version
    })
}

fn js_number(value: Option<&Value>) -> f64 {
    match value {
        None | Some(Value::Null) => 0.0,
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
        Some(Value::String(text)) => text.trim().parse::<f64>().unwrap_or(0.0),
        Some(Value::Bool(flag)) => {
            if *flag {
                1.0
            } else {
                0.0
            }
        }
        Some(_) => 0.0,
    }
}

pub(crate) fn map_civitai_model(
    raw: &RawCivitaiModel,
    index: &LocalModelIndex,
) -> Option<CivitaiModelSummary> {
    let id = raw.id?;
    let model_type = map_civitai_type(raw.model_type.as_deref())?;
    let versions: Vec<CivitaiVersion> = raw
        .model_versions
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter_map(|version| map_version(version, index))
        .take(12)
        .collect();
    if versions.is_empty() {
        return None;
    }
    let primary_preview_url = versions
        .iter()
        .filter_map(|version| version.primary_preview_url.clone())
        .find(|url| !url.is_empty());
    let creator = raw.creator.as_ref().and_then(|creator| {
        creator
            .username
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .or_else(|| {
                creator
                    .name
                    .as_deref()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
            })
    });
    let tags = raw
        .tags
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter_map(Value::as_str)
        .take(12)
        .map(str::to_string)
        .collect();
    let stats = CivitaiStats {
        downloads: js_number(raw.stats.as_ref().and_then(|s| s.download_count.as_ref())).max(0.0),
        thumbs_up: js_number(raw.stats.as_ref().and_then(|s| s.thumbs_up_count.as_ref())).max(0.0),
        rating: js_number(raw.stats.as_ref().and_then(|s| s.rating.as_ref())).max(0.0),
    };
    let installed = versions.iter().any(|version| version.installed);
    Some(CivitaiModelSummary {
        id,
        name: raw
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("Civitai Model {id}")),
        creator,
        model_type,
        nsfw: raw.nsfw == Some(true),
        description: strip_civitai_html(raw.description.as_deref()),
        tags,
        stats,
        versions,
        primary_preview_url,
        installed,
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct CivitaiSearchQuery {
    pub query: Option<String>,
    #[serde(rename = "type")]
    pub model_type: Option<String>,
    pub types: Option<String>,
    pub base_model: Option<String>,
    pub base_models: Option<Value>,
    pub tag: Option<String>,
    pub page: Option<i64>,
    pub sort: Option<String>,
    pub period: Option<String>,
    pub nsfw: Option<bool>,
    pub cursor: Option<String>,
    pub limit: Option<i64>,
}

fn validate_optional_len(value: Option<&String>, field: &str, max: usize) -> Result<(), String> {
    if let Some(text) = value {
        if text.encode_utf16().count() > max {
            return Err(format!("Invalid query: {field} exceeds {max} characters."));
        }
    }
    Ok(())
}

impl CivitaiSearchQuery {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if let Some(text) = &self.query {
            if text.encode_utf16().count() > 200 {
                return Err("Invalid query: query exceeds 200 characters.".into());
            }
        }
        validate_optional_len(self.model_type.as_ref(), "type", 100)?;
        validate_optional_len(self.types.as_ref(), "types", 100)?;
        validate_optional_len(self.base_model.as_ref(), "baseModel", 120)?;
        validate_optional_len(self.tag.as_ref(), "tag", 100)?;
        validate_optional_len(self.cursor.as_ref(), "cursor", 2048)?;
        if let Some(base_models) = &self.base_models {
            match base_models {
                Value::Null => {}
                Value::String(text) => {
                    if text.trim().encode_utf16().count() > 120 {
                        return Err("Invalid query: baseModels exceeds 120 characters.".into());
                    }
                }
                Value::Array(items) => {
                    for item in items {
                        let Some(text) = item.as_str() else {
                            return Err("Invalid query: baseModels must contain strings.".into());
                        };
                        if text.trim().encode_utf16().count() > 120 {
                            return Err("Invalid query: baseModels exceeds 120 characters.".into());
                        }
                    }
                }
                _ => {
                    return Err(
                        "Invalid query: baseModels must be a string or string array.".into(),
                    )
                }
            }
        }
        if let Some(page) = self.page {
            if page < 1 {
                return Err("Invalid query: page must be at least 1.".into());
            }
        }
        if let Some(limit) = self.limit {
            if !(1..=50).contains(&limit) {
                return Err("Invalid query: limit must be between 1 and 50.".into());
            }
        }
        if let Some(sort) = &self.sort {
            if !matches!(
                sort.as_str(),
                "Most Downloaded" | "Most Liked" | "Most Discussed" | "Highest Rated" | "Newest"
            ) {
                return Err("Invalid query: unsupported sort value.".into());
            }
        }
        if let Some(period) = &self.period {
            if !matches!(
                period.as_str(),
                "Day" | "Week" | "Month" | "Year" | "AllTime"
            ) {
                return Err("Invalid query: unsupported period value.".into());
            }
        }
        Ok(())
    }
}

pub(crate) fn build_search_url(query: &CivitaiSearchQuery) -> String {
    let mut params = url::form_urlencoded::Serializer::new(String::new());
    let limit = query.limit.unwrap_or(24).clamp(1, 50);
    params.append_pair("limit", &limit.to_string());
    params.append_pair("sort", query.sort.as_deref().unwrap_or("Most Downloaded"));
    params.append_pair("period", query.period.as_deref().unwrap_or("Month"));
    params.append_pair(
        "nsfw",
        if query.nsfw == Some(true) {
            "true"
        } else {
            "false"
        },
    );

    if let Some(tag) = query
        .tag
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        params.append_pair("tag", tag);
    }
    if let Some(types) = query
        .types
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        params.append_pair("types", types);
    } else if let Some(model_type) = query.model_type.as_deref().filter(|t| !t.is_empty()) {
        params.append_pair("types", model_type);
    }

    let mut handled_base_models = false;
    if let Some(base_models) = &query.base_models {
        match base_models {
            Value::Array(items) => {
                handled_base_models = true;
                for item in items {
                    if let Some(mapped) = map_civitai_base_model_query(item.as_str()) {
                        params.append_pair("baseModels", &mapped);
                    }
                }
            }
            Value::String(text) if !text.is_empty() => {
                handled_base_models = true;
                if let Some(mapped) = map_civitai_base_model_query(Some(text)) {
                    params.append_pair("baseModels", &mapped);
                }
            }
            _ => {}
        }
    }
    if !handled_base_models {
        if let Some(mapped) = map_civitai_base_model_query(query.base_model.as_deref()) {
            params.append_pair("baseModels", &mapped);
        }
    }

    let trimmed_query = query.query.as_deref().map(str::trim).unwrap_or("");
    if !trimmed_query.is_empty() {
        params.append_pair("query", trimmed_query);
        if let Some(cursor) = query.cursor.as_deref().filter(|c| !c.is_empty()) {
            params.append_pair("cursor", cursor);
        }
    } else if let Some(cursor) = query.cursor.as_deref().filter(|c| !c.is_empty()) {
        params.append_pair("cursor", cursor);
    } else if let Some(page) = query.page {
        params.append_pair("page", &page.to_string());
    }

    format!("{CIVITAI_API_BASE}/models?{}", params.finish())
}

pub(crate) fn build_http_client(timeout: Option<Duration>) -> Result<Client, String> {
    let mut builder = Client::builder()
        .redirect(Policy::limited(10))
        .connect_timeout(Duration::from_secs(10));
    if let Some(timeout) = timeout {
        builder = builder.timeout(timeout);
    }
    builder
        .build()
        .map_err(|error| format!("Could not initialize HTTPS client: {error}"))
}

fn request_headers(api_key: Option<&str>) -> reqwest::header::HeaderMap {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::ACCEPT,
        reqwest::header::HeaderValue::from_static("application/json"),
    );
    headers.insert(
        reqwest::header::USER_AGENT,
        reqwest::header::HeaderValue::from_static(CIVITAI_USER_AGENT),
    );
    if let Some(key) = api_key.filter(|key| !key.is_empty()) {
        if let Ok(value) = reqwest::header::HeaderValue::from_str(&format!("Bearer {key}")) {
            headers.insert(reqwest::header::AUTHORIZATION, value);
        }
    }
    headers
}

pub(crate) async fn request_json(
    client: &Client,
    url: &str,
    context: &str,
    api_key: Option<&str>,
) -> Result<Value, String> {
    let response = client
        .get(url)
        .headers(request_headers(api_key))
        .send()
        .await
        .map_err(|error| format!("Unable to reach Civitai while {context}. {error}"))?;
    let status = response.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(if api_key.is_some() {
            "Civitai rejected the stored API key. Update it in Settings → Civitai Hub.".into()
        } else {
            "Civitai requires an API key for this model. Add one in Settings → Civitai Hub.".into()
        });
    }
    if status.as_u16() == 429 {
        return Err("Civitai rate limit reached. Wait a moment before searching again.".into());
    }
    if status.as_u16() == 404 {
        return Err(format!(
            "Civitai could not find the requested {context} (HTTP 404)."
        ));
    }
    if !status.is_success() {
        let status_text = status.canonical_reason().unwrap_or("");
        return Err(format!(
            "Civitai request failed (HTTP {} {}).",
            status.as_u16(),
            status_text
        ));
    }
    response
        .json::<Value>()
        .await
        .map_err(|error| error.to_string())
}

pub(crate) async fn search_models(
    client: &Client,
    query: &CivitaiSearchQuery,
    local_models: &[ModelRecord],
    api_key: Option<&str>,
) -> Result<CivitaiSearchResult, String> {
    let url = build_search_url(query);
    let payload = request_json(client, &url, "searching models", api_key).await?;
    let payload: RawSearchResponse =
        serde_json::from_value(payload).map_err(|error| error.to_string())?;
    let index = build_local_model_index(local_models);
    let items = payload
        .items
        .unwrap_or_default()
        .iter()
        .filter_map(|value| {
            serde_json::from_value::<RawCivitaiModel>(value.clone())
                .ok()
                .and_then(|raw| map_civitai_model(&raw, &index))
        })
        .collect();
    Ok(CivitaiSearchResult {
        items,
        next_cursor: payload.metadata.and_then(|meta| meta.next_cursor),
    })
}

pub(crate) async fn get_model_details(
    client: &Client,
    model_id: i64,
    local_models: &[ModelRecord],
    api_key: Option<&str>,
) -> Result<CivitaiModelSummary, String> {
    let url = format!("{CIVITAI_API_BASE}/models/{model_id}");
    let payload = request_json(client, &url, "loading model details", api_key).await?;
    let raw: RawCivitaiModel =
        serde_json::from_value(payload).map_err(|error| error.to_string())?;
    let index = build_local_model_index(local_models);
    map_civitai_model(&raw, &index).ok_or_else(|| {
        format!(
            "Civitai model {model_id} has no downloadable Checkpoint, LoRA, VAE, or Upscaler versions."
        )
    })
}

pub(crate) async fn test_connection(api_key: Option<&str>) -> CivitaiConnectionTest {
    let authenticated = api_key.is_some();
    let client = match build_http_client(Some(Duration::from_secs(12))) {
        Ok(client) => client,
        Err(error) => {
            return CivitaiConnectionTest {
                ok: false,
                authenticated,
                message: error,
            };
        }
    };
    let url = format!("{CIVITAI_API_BASE}/models?limit=1");
    match client
        .get(&url)
        .headers(request_headers(api_key))
        .send()
        .await
    {
        Ok(response) => {
            let status = response.status();
            if status.as_u16() == 401 || status.as_u16() == 403 {
                CivitaiConnectionTest {
                    ok: false,
                    authenticated: false,
                    message: if authenticated {
                        "Civitai rejected the stored API key.".into()
                    } else {
                        "Civitai requires an API key for this request.".into()
                    },
                }
            } else if !status.is_success() {
                CivitaiConnectionTest {
                    ok: false,
                    authenticated,
                    message: format!("Civitai returned HTTP {}.", status.as_u16()),
                }
            } else {
                CivitaiConnectionTest {
                    ok: true,
                    authenticated,
                    message: if authenticated {
                        "Authenticated. Gated and early-access models are available.".into()
                    } else {
                        "Public browsing works. Add an API key to unlock gated models.".into()
                    },
                }
            }
        }
        Err(error) => CivitaiConnectionTest {
            ok: false,
            authenticated,
            message: error.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn transforms_civitai_cdn_images_without_touching_other_urls() {
        assert_eq!(
            transform_civitai_image_url(
                "https://image.civitai.com/abc/model/width=450/example.jpeg",
                450,
                80
            ),
            "https://image.civitai.com/abc/model/width=450,quality=80/example.jpeg"
        );
        assert_eq!(
            transform_civitai_image_url(
                "https://image.civitai.com/abc/model/original=true/example.png?foo=1",
                768,
                85
            ),
            "https://image.civitai.com/abc/model/width=768,quality=85/example.png?foo=1"
        );
        assert_eq!(
            transform_civitai_image_url("https://example.com/abc/width=450/example.jpeg", 450, 80),
            "https://example.com/abc/width=450/example.jpeg"
        );
        assert_eq!(
            transform_civitai_image_url("not a url", 450, 80),
            "not a url"
        );
    }

    #[test]
    fn rejects_video_and_non_image_civitai_entries() {
        assert!(is_civitai_image_usable(
            Some("https://image.civitai.com/a/example.jpeg"),
            Some("image")
        ));
        assert!(!is_civitai_image_usable(
            Some("https://image.civitai.com/a/example.mp4"),
            Some("image")
        ));
        assert!(!is_civitai_image_usable(
            Some("https://image.civitai.com/a/example.jpeg"),
            Some("video")
        ));
        assert!(!is_civitai_image_usable(Some("   "), None));
        assert!(!is_civitai_image_usable(
            Some("https://x.test/a.webm?x=1"),
            None
        ));
    }

    #[test]
    fn maps_base_models_and_types_like_electron() {
        assert_eq!(
            normalize_civitai_base_model(Some("Illustrious")),
            "illustrious"
        );
        assert_eq!(normalize_civitai_base_model(Some("NoobAI")), "illustrious");
        assert_eq!(
            normalize_civitai_base_model(Some("MOSS-Image")),
            "moss_image"
        );
        assert_eq!(normalize_civitai_base_model(Some("Krea 2")), "krea2");
        assert_eq!(
            normalize_civitai_base_model(Some("Z-Image Turbo")),
            "z_image"
        );
        assert_eq!(normalize_civitai_base_model(Some("SD 1.5")), "sd15");
        assert_eq!(normalize_civitai_base_model(Some("SDXL 1.0")), "sdxl");
        assert_eq!(normalize_civitai_base_model(Some("Pony")), "pony");
        assert_eq!(normalize_civitai_base_model(None), "unknown");
        assert_eq!(
            map_civitai_base_model_query(Some("MOSS-Image")).as_deref(),
            Some("MOSS Image")
        );
        assert_eq!(
            map_civitai_base_model_query(Some("krea")).as_deref(),
            Some("Krea 2")
        );
        assert_eq!(
            map_civitai_type(Some("Checkpoint")),
            Some("Checkpoint".into())
        );
        assert_eq!(map_civitai_type(Some("LoCon")), Some("LORA".into()));
        assert_eq!(
            map_civitai_type(Some("TextualInversion")),
            Some("TextualInversion".into())
        );
        assert_eq!(map_civitai_type(Some("Workflows")), None);
    }

    #[test]
    fn strips_civitai_html_and_collapses_whitespace() {
        let html = r#"<p>Hello <strong>world</strong></p><script>alert(1)</script><br/>Next &amp; &lt;b&gt; "x"<div>End</div>"#;
        assert_eq!(
            strip_civitai_html(Some(html)).as_deref(),
            Some("Hello world \n \nNext & <b> \"x\" End")
        );
        assert_eq!(strip_civitai_html(Some("")), None);
        assert_eq!(strip_civitai_html(None), None);
    }

    #[test]
    fn builds_search_query_with_cursor_rules_and_base_model_aliases() {
        let query = CivitaiSearchQuery {
            query: Some("  anime  ".into()),
            limit: Some(12),
            cursor: Some("abc".into()),
            page: Some(3),
            base_models: Some(json!(["MOSS-Image", "Krea 2"])),
            types: Some(" LORA ".into()),
            ..Default::default()
        };
        query.validate().expect("valid query");
        let url = build_search_url(&query);
        assert!(url.contains("limit=12"));
        assert!(url.contains("sort=Most+Downloaded"));
        assert!(url.contains("period=Month"));
        assert!(url.contains("nsfw=false"));
        assert!(url.contains("types=LORA"));
        assert!(url.contains("baseModels=MOSS+Image"));
        assert!(url.contains("baseModels=Krea+2"));
        assert!(url.contains("query=anime"));
        assert!(url.contains("cursor=abc"));
        assert!(!url.contains("page="));

        let page_query = CivitaiSearchQuery {
            page: Some(2),
            ..Default::default()
        };
        let page_url = build_search_url(&page_query);
        assert!(page_url.contains("page=2"));
        assert!(!page_url.contains("cursor="));
        assert!(!page_url.contains("query="));
    }

    #[test]
    fn maps_model_versions_with_optimized_images_and_installed_state() {
        let raw: RawCivitaiModel = serde_json::from_value(json!({
            "id": 123,
            "name": " Demo Model ",
            "type": "Checkpoint",
            "nsfw": false,
            "description": "<p>Desc &amp; more</p>",
            "tags": ["a", 5, "b"],
            "creator": { "username": " artist ", "name": "Artist Name" },
            "stats": { "downloadCount": 10, "thumbsUpCount": 3, "rating": 4.5 },
            "modelVersions": [
                {
                    "id": 456,
                    "name": "v1",
                    "baseModel": "Illustrious",
                    "availability": "Public",
                    "description": "<p>Notes</p>",
                    "trainedWords": [" trigger ", "", 4],
                    "publishedAt": "2026-01-01T00:00:00Z",
                    "files": [
                        { "name": "config.json", "sizeKB": 5, "type": "Config" },
                        {
                            "name": "demo.safetensors",
                            "downloadUrl": "",
                            "sizeKB": 100,
                            "type": "Model",
                            "primary": true,
                            "hashes": { "SHA256": "ABCDEF" }
                        }
                    ],
                    "images": [
                        { "url": "https://image.civitai.com/x/y/width=450/a.jpeg", "type": "image" },
                        { "url": "https://image.civitai.com/x/y/original=true/clip.mp4", "type": "image" },
                        { "url": "https://example.com/b.jpeg", "type": "image" }
                    ]
                }
            ]
        }))
        .expect("parse raw model");

        let local = ModelRecord {
            id: "id".into(),
            name: "demo".into(),
            relative_path: "demo.safetensors".into(),
            file_path: "C:\\models\\Demo.safetensors".into(),
            category: "checkpoint".into(),
            architecture: "illustrious".into(),
            size_bytes: 1,
            sha256: None,
            source_root: "C:\\models".into(),
            is_duplicate: false,
            duplicate_of: None,
            is_incomplete: false,
            compatible_workflows: vec![],
            license: None,
            description: None,
            installed: true,
            last_seen_at: "".into(),
            metadata: None,
            discovery: None,
        };
        let index = build_local_model_index(&[local]);
        let mapped = map_civitai_model(&raw, &index).expect("map model");
        assert_eq!(mapped.name, "Demo Model");
        assert_eq!(mapped.creator.as_deref(), Some("artist"));
        assert_eq!(mapped.tags, vec!["a".to_string(), "b".to_string()]);
        assert_eq!(mapped.description.as_deref(), Some("Desc & more"));
        assert_eq!(mapped.model_type, "Checkpoint");
        assert!(mapped.installed);
        let version = &mapped.versions[0];
        assert_eq!(version.file_name, "demo.safetensors");
        assert_eq!(
            version.download_url,
            "https://civitai.com/api/download/models/456"
        );
        assert_eq!(version.sha256.as_deref(), Some("abcdef"));
        assert_eq!(version.size_bytes, 102_400);
        assert_eq!(version.architecture, "illustrious");
        assert_eq!(version.trained_words, vec![" trigger ".to_string()]);
        assert_eq!(version.release_notes.as_deref(), Some("Notes"));
        assert_eq!(
            version.primary_preview_url.as_deref(),
            Some("https://image.civitai.com/x/y/width=450,quality=80/a.jpeg")
        );
        assert_eq!(version.sample_image_urls.len(), 2);
        assert!(version.installed);
    }
}
