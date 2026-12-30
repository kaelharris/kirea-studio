use crate::comfy_client::ComfyApiClient;
use crate::path_safety::{
    canonicalize_approved_path, canonicalize_existing_path, is_reparse_point,
    strip_windows_verbatim_prefix,
};
use crate::settings_store::{AppSettings, SettingsStore};
use crate::{resolve_legacy_user_data_dir, settings_context};
use image::codecs::webp::WebPEncoder;
use image::imageops::FilterType;
use image::{ColorType, ImageEncoder};
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha1::{Digest, Sha1};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

const ACCEPTED_MODEL_EXTS: &[&str] = &["safetensors", "ckpt", "pt", "pth", "bin", "gguf"];
const INCOMPLETE_EXTS: &[&str] = &["part", "tmp", "crdownload"];
const PREVIEW_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp"];
const SIDECAR_SUFFIXES: &[&str] = &[".hf.json", ".json", ".civitai.info"];
const MAX_SAFETENSORS_HEADER_BYTES: usize = 8 * 1024 * 1024;
const MAX_SIDECAR_BYTES: u64 = 2 * 1024 * 1024;

const CATEGORY_TO_FOLDERS: &[(&str, &[&str])] = &[
    ("checkpoint", &["checkpoints"]),
    ("lora", &["loras"]),
    ("vae", &["vae"]),
    ("embedding", &["embeddings"]),
    ("controlnet", &["controlnet"]),
    ("upscale", &["upscale_models"]),
    ("diffusion_model", &["diffusion_models", "unet"]),
    ("text_encoder", &["text_encoders", "clip"]),
];

fn folder_to_category(folder_key: &str) -> Option<&'static str> {
    match folder_key {
        "checkpoints" => Some("checkpoint"),
        "loras" => Some("lora"),
        "vae" => Some("vae"),
        "embeddings" => Some("embedding"),
        "controlnet" => Some("controlnet"),
        "upscale_models" => Some("upscale"),
        "diffusion_models" | "unet" => Some("diffusion_model"),
        "text_encoders" | "clip" => Some("text_encoder"),
        _ => None,
    }
}

fn chrono_now() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".into())
}

pub(crate) fn open_vault_db() -> Result<Connection, String> {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelSource {
    pub(crate) provider: String,
    pub(crate) model_id: Option<i64>,
    pub(crate) version_id: Option<i64>,
    pub(crate) model_name: Option<String>,
    pub(crate) version_name: Option<String>,
    pub(crate) url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelDiscovery {
    pub(crate) model_id: String,
    pub(crate) file_path: String,
    pub(crate) description: Option<String>,
    pub(crate) base_model: Option<String>,
    pub(crate) preview_path: Option<String>,
    pub(crate) trigger_words: Vec<String>,
    pub(crate) source: Option<ModelSource>,
    pub(crate) embedded_title: Option<String>,
    pub(crate) discovered_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelMetadata {
    pub(crate) model_id: String,
    pub(crate) file_path: String,
    pub(crate) display_name: Option<String>,
    pub(crate) description: String,
    pub(crate) architecture_override: Option<String>,
    pub(crate) base_model: Option<String>,
    pub(crate) preview_mode: String,
    pub(crate) preview_path: Option<String>,
    pub(crate) trigger_words: Vec<String>,
    pub(crate) tags: Vec<String>,
    pub(crate) notes: String,
    pub(crate) favorite: bool,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelRecord {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) relative_path: String,
    pub(crate) file_path: String,
    pub(crate) category: String,
    pub(crate) architecture: String,
    pub(crate) size_bytes: u64,
    pub(crate) sha256: Option<String>,
    pub(crate) source_root: String,
    pub(crate) is_duplicate: bool,
    pub(crate) duplicate_of: Option<String>,
    pub(crate) is_incomplete: bool,
    pub(crate) compatible_workflows: Vec<String>,
    pub(crate) license: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) installed: bool,
    pub(crate) last_seen_at: String,
    pub(crate) metadata: Option<ModelMetadata>,
    pub(crate) discovery: Option<ModelDiscovery>,
}

// JSON `null` must clear a nullable field, while a missing key preserves it
// (Electron's `patch.field !== undefined` semantics).
fn deserialize_nullable_patch<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelMetadataPatch {
    #[serde(default, deserialize_with = "deserialize_nullable_patch")]
    pub(crate) display_name: Option<Option<String>>,
    pub(crate) description: Option<String>,
    #[serde(default, deserialize_with = "deserialize_nullable_patch")]
    pub(crate) architecture_override: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_nullable_patch")]
    pub(crate) base_model: Option<Option<String>>,
    pub(crate) preview_mode: Option<String>,
    #[serde(default, deserialize_with = "deserialize_nullable_patch")]
    pub(crate) preview_path: Option<Option<String>>,
    pub(crate) trigger_words: Option<Vec<String>>,
    pub(crate) tags: Option<Vec<String>>,
    pub(crate) notes: Option<String>,
    pub(crate) favorite: Option<bool>,
}

pub(crate) fn stable_model_id(file_path: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(file_path.to_ascii_lowercase().as_bytes());
    let digest = hasher.finalize();
    digest
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
}

pub(crate) fn infer_model_architecture(filename: &str) -> &'static str {
    let lower = filename.to_ascii_lowercase();
    if lower.contains("ltxv") || lower.contains("ltx-") {
        return "ltx_video";
    }
    if [
        "wan2.1", "wan2.2", "wan_2.1", "wan_2.2", "wan2-", "wan21", "wan22",
    ]
    .iter()
    .any(|p| lower.contains(p))
    {
        return "wan_video";
    }
    if [
        "z_image", "z-image", "z_turbo", "zturbo", "zimage", "-izt-", "_izt_",
    ]
    .iter()
    .any(|p| lower.contains(p))
    {
        return "z_image";
    }
    if lower.contains("krea") {
        return "krea2";
    }
    if lower.contains("moss") {
        return "moss_image";
    }
    if has_delimited_word(&lower, "anima")
        || lower.contains("anima_base")
        || lower.contains("animabase")
        || lower.contains("atomico")
        || lower.contains("dinamus")
        || lower.contains("novaanimeam")
    {
        return "anima";
    }
    if ["illustrious", "ilxl", "ixl", "_ilv"]
        .iter()
        .any(|p| lower.contains(p))
    {
        return "illustrious";
    }
    if lower.contains("pony") {
        return "pony";
    }
    if lower.contains("flux") || lower.contains("t5xxl") {
        return "flux";
    }
    if ["v1-5", "sd15", "sd1.5", "1.5"]
        .iter()
        .any(|p| lower.contains(p))
    {
        return "sd15";
    }
    if [
        "xl",
        "juggernaut",
        "prisma",
        "miraimix",
        "gemcollection",
        "stein",
        "jiko",
    ]
    .iter()
    .any(|p| lower.contains(p))
    {
        return "sdxl";
    }
    "unknown"
}

fn has_delimited_word(haystack: &str, word: &str) -> bool {
    let bytes = haystack.as_bytes();
    let is_delim = |b: u8| matches!(b, b'.' | b'_' | b'-' | b' ' | b'\\' | b'/');
    for (idx, _) in haystack.match_indices(word) {
        let before_ok = idx == 0 || is_delim(bytes[idx - 1]);
        let after_idx = idx + word.len();
        let after_ok = after_idx == bytes.len() || is_delim(bytes[after_idx]);
        if before_ok && after_ok {
            return true;
        }
    }
    false
}

fn infer_architecture_from_category_name(file_name: &str, category: &str) -> Option<&'static str> {
    let lower = file_name.to_ascii_lowercase();
    if lower.contains("moss") {
        return Some("moss_image");
    }
    if category == "text_encoder" {
        if lower.contains("qwen3.5-9b")
            || lower.contains("qwen3_5_9b")
            || lower.contains("qwen35_9b")
        {
            return Some("moss_image");
        }
        if lower.contains("qwen_3_06b") || lower.contains("qwen3_06b") {
            return Some("anima");
        }
        if lower.contains("qwen_3_4b") || lower.contains("qwen3_4b") {
            return Some("z_image");
        }
        if lower.contains("qwen3vl") || lower.contains("qwen3_vl") {
            return Some("krea2");
        }
        if lower.contains("t5xxl") {
            return Some("flux");
        }
        return None;
    }
    if category == "vae" {
        if lower.contains("flux2-vae_small")
            || lower.contains("flux2_vae_small")
            || lower.contains("flux2-vae-small")
        {
            return Some("moss_image");
        }
        if lower.contains("qwen_image_vae") {
            return Some("anima");
        }
        if lower == "ae" || lower.starts_with("ae.") {
            return Some("flux");
        }
        if lower.contains("sdxl_vae") || lower.contains("sdxl-vae") {
            return Some("sdxl");
        }
        if lower.contains("vae-ft-mse") || lower.contains("kl-f8") || lower.contains("blessed2") {
            return Some("sd15");
        }
        return None;
    }
    None
}

fn read_safetensors_header(file_path: &Path) -> Option<String> {
    if file_path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
        != Some("safetensors")
    {
        return None;
    }
    let mut file = File::open(file_path).ok()?;
    let mut len_buf = [0_u8; 8];
    file.read_exact(&mut len_buf).ok()?;
    let header_len = u64::from_le_bytes(len_buf);
    if header_len <= 1 || header_len > 64 * 1024 * 1024 {
        return None;
    }
    let read_len = (header_len as usize).min(MAX_SAFETENSORS_HEADER_BYTES);
    let mut buf = vec![0_u8; read_len];
    file.seek(SeekFrom::Start(8)).ok()?;
    file.read_exact(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn classify_safetensors_header(header_lower: &str) -> Option<&'static str> {
    if header_lower.contains("modelspec.architecture\":\"moss_image")
        || header_lower.contains("modelspec.architecture\":\"moss")
        || header_lower.contains("\"image_model\": \"moss_image\"")
        || header_lower.contains("\"image_model\":\"moss_image\"")
        || (header_lower.contains("shared_block_modulation")
            && (header_lower.contains("layers.0.proj.ffn_up_gate")
                || header_lower.contains("layers.0.proj.q")
                || header_lower.contains("final_linear_video")))
        || header_lower.contains("layers.0.proj.q.lora_")
        || header_lower.contains("layers.0.proj.ffn_up_gate.lora_")
        || header_lower.contains(".layers.0.proj.q.")
    {
        return Some("moss_image");
    }
    if header_lower.contains("modelspec.architecture\":\"anima")
        || header_lower.contains("networks.lora_anima")
    {
        return Some("anima");
    }
    if header_lower.contains("final_linear_video")
        || header_lower.contains("final_norm_video")
        || header_lower.contains("wan2.1")
        || header_lower.contains("wan_video")
    {
        return Some("wan_video");
    }
    if header_lower.contains("adaln_modulation_cross_attn")
        || header_lower.contains("llm_adapter.blocks")
        || header_lower.contains("lora_unet_blocks_") && header_lower.contains("adaln_modulation")
    {
        return Some("anima");
    }
    if (header_lower.contains("attn.gate") || header_lower.contains("attn_gate"))
        && header_lower.contains("blocks")
    {
        return Some("krea2");
    }
    if header_lower.contains("lora_unet_blocks_") && header_lower.contains("cross_attn_")
        || (header_lower.contains("lora_te")
            && header_lower.contains("_layers_")
            && (header_lower.contains("_mlp_") || header_lower.contains("_self_attn_o_proj")))
    {
        return Some("anima");
    }
    if (header_lower.contains("lora_unet_layers_") && header_lower.contains("adaln_modulation"))
        || header_lower.contains(".layers.0.adaln_modulation")
        || header_lower.contains(".layers.1.adaln_modulation")
        || (header_lower.contains("context_refiner") && header_lower.contains("cap_embedder"))
        || (header_lower.contains("noise_refiner") && header_lower.contains("x_embedder"))
    {
        return Some("z_image");
    }
    if header_lower.contains("double_blocks.0")
        || header_lower.contains("single_blocks.0")
        || header_lower.contains("lora_unet_double_blocks")
    {
        return Some("flux");
    }
    if let Some(pos) = header_lower.find("attn2_to_k.lora_down.weight") {
        let slice = &header_lower[pos..header_lower.len().min(pos + 200)];
        if let Some(shape_pos) = slice.find("\"shape\":[") {
            let after = &slice[shape_pos + 9..];
            if let Some(end) = after.find(']') {
                let dims: Vec<&str> = after[..end].split(',').collect();
                if let Some(dim) = dims.get(1).and_then(|s| s.trim().parse::<u32>().ok()) {
                    return Some(if dim >= 1024 { "sdxl" } else { "sd15" });
                }
            }
        }
    }
    if header_lower.contains("conditioner.embedders.1")
        || header_lower.contains("lora_te2_")
        || (header_lower.contains("lora_te1_") && header_lower.contains("lora_unet_input_blocks"))
    {
        return Some("sdxl");
    }
    if header_lower.contains("conditioner.embedders.0")
        || (header_lower.contains("lora_te_") && header_lower.contains("lora_unet_input_blocks"))
    {
        return Some("sd15");
    }
    None
}

fn refine_sdxl_family(arch: &'static str, combined: &str) -> &'static str {
    if arch != "sdxl" {
        return arch;
    }
    let refined = infer_model_architecture(combined);
    if refined == "unknown" {
        "sdxl"
    } else {
        refined
    }
}

fn infer_category_context_architecture(
    file_name: &str,
    relative_path: &str,
    category: &str,
    file_path: Option<&Path>,
    header: Option<&str>,
) -> &'static str {
    let combined = format!("{relative_path} {file_name}");
    if let Some(name_hint) = infer_architecture_from_category_name(file_name, category) {
        return refine_sdxl_family(name_hint, &combined);
    }
    let hint = infer_model_architecture(&combined);
    if hint != "unknown" {
        return refine_sdxl_family(hint, &combined);
    }
    let owned_header;
    let header_ref = match header {
        Some(h) => Some(h),
        None => {
            owned_header = file_path.and_then(read_safetensors_header);
            owned_header.as_deref()
        }
    };
    if let Some(raw_header) = header_ref {
        if let Some(sniffed) = classify_safetensors_header(&raw_header.to_ascii_lowercase()) {
            return refine_sdxl_family(sniffed, &combined);
        }
    }
    if category == "diffusion_model" {
        let lower = combined.to_ascii_lowercase();
        if lower.contains("z_image")
            || lower.contains("z-image")
            || lower.contains("zturbo")
            || lower.contains("zimage")
        {
            return "z_image";
        }
    }
    "unknown"
}

fn normalize_model_title(raw: &str) -> Option<String> {
    let mut cleaned = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => {
                in_tag = true;
                cleaned.push(' ');
            }
            '>' => {
                in_tag = false;
                cleaned.push(' ');
            }
            '_' if !in_tag => cleaned.push(' '),
            _ if !in_tag => cleaned.push(ch),
            _ => {}
        }
    }
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '–' | '—' | ':'))
        .trim()
        .to_string();
    if trimmed.is_empty() || trimmed.len() > 160 {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "lora" | "model" | "checkpoint" | "unknown" | "none" | "untitled" | "safetensors"
    ) || lower.starts_with("epoch")
        || lower.starts_with("training ")
        || lower.starts_with("training_")
        || lower.starts_with("my first lora")
        || lower.starts_with("copy ")
        || (trimmed.len() >= 8 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()))
        || trimmed.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Some(trimmed)
}

fn read_safetensors_embedded_title(header: Option<&str>) -> Option<String> {
    let raw = header?;
    let parsed: Value = serde_json::from_str(raw).ok()?;
    let meta = parsed.get("__metadata__")?.as_object()?;
    for key in ["modelspec.title", "ss_output_name"] {
        if let Some(val) = meta.get(key).and_then(Value::as_str) {
            if let Some(title) = normalize_model_title(val) {
                return Some(title);
            }
        }
    }
    None
}

fn get_compatible_workflow_ids(category: &str, arch: &str) -> Vec<String> {
    let all_ckpt_t2i = [
        ("t2i_illustrious_base", &["illustrious"][..]),
        ("t2i_sdxl_base", &["sdxl", "illustrious", "pony", "unknown"]),
        ("t2i_sd15_base", &["sd15", "unknown"]),
        ("i2i_illustrious_base", &["illustrious"]),
        ("i2i_sdxl_base", &["sdxl", "illustrious", "pony", "unknown"]),
        ("i2i_sd15_base", &["sd15", "unknown"]),
    ];

    if arch == "ltx_video" {
        return match category {
            "checkpoint" => vec!["t2v_ltx_2b".into(), "i2v_ltx_2b".into()],
            "diffusion_model" => vec!["t2v_ltx25_distilled".into(), "i2v_ltx25_distilled".into()],
            _ => Vec::new(),
        };
    }
    if arch == "wan_video" {
        return if category == "diffusion_model" || category == "checkpoint" {
            vec!["t2v_wan21_1_3b".into(), "t2v_wan21_14b".into()]
        } else {
            Vec::new()
        };
    }

    match category {
        "checkpoint" => {
            if arch == "anima" {
                return vec!["t2i_anima_base".into(), "i2i_anima_base".into()];
            }
            if arch == "krea2" {
                return vec!["t2i_krea2_base".into(), "i2i_krea2_base".into()];
            }
            all_ckpt_t2i
                .iter()
                .filter(|(_, supported)| {
                    if arch == "unknown" {
                        supported.contains(&"unknown")
                    } else {
                        supported.contains(&arch)
                    }
                })
                .map(|(id, _)| (*id).to_string())
                .collect()
        }
        "diffusion_model" => match arch {
            "z_image" => vec!["t2i_z_image_turbo".into()],
            "anima" => vec!["t2i_anima_base".into(), "i2i_anima_base".into()],
            "krea2" => vec!["t2i_krea2_base".into(), "i2i_krea2_base".into()],
            "moss_image" => vec![
                "t2i_moss_image".into(),
                "t2i_moss_image_turbo".into(),
                "t2i_moss_image_base".into(),
                "t2i_moss_image_layout".into(),
                "i2i_moss_image_edit".into(),
                "i2i_moss_image_color_control".into(),
                "i2i_moss_image_depth_control".into(),
            ],
            _ => Vec::new(),
        },
        "upscale" => vec!["upscale_model_v1".into(), "upscale_refiner_v1".into()],
        "lora" | "vae" => {
            let mut ids = all_ckpt_t2i
                .iter()
                .filter(|(_, supported)| arch == "unknown" || supported.contains(&arch))
                .map(|(id, _)| (*id).to_string())
                .collect::<Vec<_>>();
            for (id, sup) in [
                ("t2i_z_image_turbo", "z_image"),
                ("t2i_anima_base", "anima"),
                ("i2i_anima_base", "anima"),
                ("t2i_krea2_base", "krea2"),
                ("i2i_krea2_base", "krea2"),
                ("t2i_moss_image", "moss_image"),
            ] {
                if arch == "unknown" || arch == sup {
                    ids.push(id.to_string());
                }
            }
            ids
        }
        _ => Vec::new(),
    }
}

fn push_extra_model_path(
    by_category: &mut HashMap<&'static str, Vec<PathBuf>>,
    base_path: &Path,
    cat: &'static str,
    raw_val: &str,
) {
    let cleaned = raw_val.trim().trim_matches(|c| c == '"' || c == '\'');
    if cleaned.is_empty() || cleaned == "|" {
        return;
    }
    let candidate = Path::new(cleaned);
    let resolved = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        base_path.join(candidate)
    };
    let list = by_category.entry(cat).or_default();
    if !list.contains(&resolved) {
        list.push(resolved);
    }
}

pub(crate) fn parse_comfy_extra_model_paths_yaml(
    yaml_content: &str,
    yaml_dir: &Path,
) -> HashMap<&'static str, Vec<PathBuf>> {
    let mut by_category: HashMap<&'static str, Vec<PathBuf>> = HashMap::new();
    let mut base_path = yaml_dir.to_path_buf();
    let mut active_key: Option<&'static str> = None;
    let mut active_block_indent: Option<usize> = None;

    for raw_line in yaml_content.lines() {
        let without_comment = match raw_line.find('#') {
            Some(idx) if idx == 0 || raw_line.as_bytes()[idx - 1].is_ascii_whitespace() => {
                &raw_line[..idx]
            }
            _ => raw_line,
        };
        if without_comment.trim().is_empty() {
            continue;
        }
        let indent = without_comment
            .bytes()
            .take_while(|b| b.is_ascii_whitespace())
            .count();
        let trimmed = without_comment.trim();

        if let (Some(cat), Some(block_indent)) = (active_key, active_block_indent) {
            if indent > block_indent {
                let item = trimmed.strip_prefix('-').map(str::trim).unwrap_or(trimmed);
                push_extra_model_path(&mut by_category, &base_path, cat, item);
                continue;
            }
        }
        active_key = None;
        active_block_indent = None;

        if indent == 0 && trimmed.ends_with(':') && !trimmed.contains(' ') {
            base_path = yaml_dir.to_path_buf();
            continue;
        }
        let Some((k, v)) = trimmed.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        if key == "base_path" {
            let cleaned = val.trim_matches(|c| c == '"' || c == '\'');
            if !cleaned.is_empty() {
                let candidate = Path::new(cleaned);
                base_path = if candidate.is_absolute() {
                    candidate.to_path_buf()
                } else {
                    yaml_dir.join(candidate)
                };
            }
            continue;
        }
        if let Some(cat) = folder_to_category(&key) {
            if matches!(val, "|" | "|-" | ">") {
                active_key = Some(cat);
                active_block_indent = Some(indent);
            } else if !val.is_empty() {
                push_extra_model_path(&mut by_category, &base_path, cat, val);
            }
        }
    }

    by_category
}

fn add_category_dir(
    map: &mut BTreeMap<&'static str, Vec<PathBuf>>,
    category: &'static str,
    dir: &Path,
) {
    if !dir.is_dir() {
        return;
    }
    // Scanners and Electron-compatible model IDs expect normal `C:\...` paths.
    let normalized = strip_windows_verbatim_prefix(
        canonicalize_existing_path(dir).unwrap_or_else(|_| dir.to_path_buf()),
    );
    let list = map.entry(category).or_default();
    if !list.iter().any(|existing| {
        existing
            .to_string_lossy()
            .eq_ignore_ascii_case(&normalized.to_string_lossy())
    }) {
        list.push(normalized);
    }
}

fn resolve_scan_roots(
    settings: &AppSettings,
    managed_models_dir: &Path,
) -> BTreeMap<&'static str, Vec<PathBuf>> {
    let mut dir_map: BTreeMap<&'static str, Vec<PathBuf>> = BTreeMap::new();

    let add_models_base = |map: &mut BTreeMap<&'static str, Vec<PathBuf>>, root: &Path| {
        if !root.is_dir() {
            return;
        }
        for (cat, folders) in CATEGORY_TO_FOLDERS {
            for folder in *folders {
                add_category_dir(map, cat, &root.join(folder));
            }
        }
    };

    let read_yaml = |map: &mut BTreeMap<&'static str, Vec<PathBuf>>, yaml_path: &Path| {
        let Ok(content) = fs::read_to_string(yaml_path) else {
            return;
        };
        let Some(yaml_dir) = yaml_path.parent() else {
            return;
        };
        let parsed = parse_comfy_extra_model_paths_yaml(&content, yaml_dir);
        for (cat, dirs) in parsed {
            for dir in dirs {
                add_category_dir(map, cat, &dir);
            }
        }
    };

    add_models_base(&mut dir_map, managed_models_dir);

    let comfy_root = if settings.runtime_mode == "managed" {
        &settings.managed_comfy_path
    } else {
        &settings.external_comfy_path
    };
    if !comfy_root.trim().is_empty() {
        let root = PathBuf::from(comfy_root);
        if root.is_dir() {
            add_models_base(&mut dir_map, &root.join("models"));
            read_yaml(&mut dir_map, &root.join("extra_model_paths.yaml"));
            read_yaml(&mut dir_map, &root.join("extra_models_config.yaml"));
            add_models_base(&mut dir_map, &root.join("ComfyUI").join("models"));
            read_yaml(
                &mut dir_map,
                &root.join("ComfyUI").join("extra_model_paths.yaml"),
            );
        }
    }

    if let Some(app_data) = std::env::var_os("APPDATA").map(PathBuf::from) {
        read_yaml(
            &mut dir_map,
            &app_data.join("ComfyUI").join("extra_models_config.yaml"),
        );
        read_yaml(
            &mut dir_map,
            &app_data
                .join("Comfy Desktop")
                .join("shared_model_paths.yaml"),
        );
    }

    for extra_dir in &settings.extra_model_dirs {
        if extra_dir.trim().is_empty() {
            continue;
        }
        let path = PathBuf::from(extra_dir);
        if path.is_dir() {
            add_models_base(&mut dir_map, &path);
            add_models_base(&mut dir_map, &path.join("models"));
        }
    }

    dir_map
}

fn first_string(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| {
        obj.get(*k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    })
}

fn first_string_array(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Vec<String> {
    for key in keys {
        let Some(val) = obj.get(*key) else {
            continue;
        };
        if let Some(arr) = val.as_array() {
            let mut out = Vec::new();
            for item in arr {
                if let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    if !out.contains(&s.to_string()) {
                        out.push(s.to_string());
                    }
                }
            }
            if !out.is_empty() {
                return out;
            }
        } else if let Some(s) = val.as_str() {
            let mut out = Vec::new();
            for part in s
                .split([',', '\n'])
                .map(str::trim)
                .filter(|p| !p.is_empty())
            {
                if !out.contains(&part.to_string()) {
                    out.push(part.to_string());
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
    }
    Vec::new()
}

fn first_number(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<i64> {
    for key in keys {
        let Some(val) = obj.get(*key) else {
            continue;
        };
        if let Some(n) = val.as_i64() {
            return Some(n);
        }
        if let Some(s) = val.as_str() {
            if let Ok(n) = s.trim().parse::<i64>() {
                return Some(n);
            }
        }
    }
    None
}

fn strip_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn find_adjacent_preview(model_path: &Path) -> Option<String> {
    let dir = model_path.parent()?;
    let stem = model_path.file_stem()?.to_string_lossy();
    for suffix in [
        ".preview",
        ".thumb",
        ".thumbnail",
        ".civitai",
        ".poster",
        "",
    ] {
        for ext in PREVIEW_EXTS {
            let candidate = dir.join(format!("{stem}{suffix}.{ext}"));
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
    }
    None
}

fn discover_model_metadata(
    model_path: &Path,
    model_id: &str,
    now_iso: &str,
    safetensors_header: Option<&str>,
) -> Option<ModelDiscovery> {
    let dir = model_path.parent()?;
    let stem = model_path.file_stem()?.to_string_lossy();
    let base_without_ext = dir.join(stem.as_ref());

    let mut description: Option<String> = None;
    let mut base_model: Option<String> = None;
    let mut trigger_words: Vec<String> = Vec::new();
    let mut preview_path: Option<String> = None;
    let mut source: Option<ModelSource> = None;

    for suffix in SIDECAR_SUFFIXES {
        let sidecar_path =
            PathBuf::from(format!("{}{}", base_without_ext.to_string_lossy(), suffix));
        let Ok(meta) = fs::metadata(&sidecar_path) else {
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_SIDECAR_BYTES {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&sidecar_path) else {
            continue;
        };
        let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };

        if description.is_none() {
            if let Some(raw_desc) =
                first_string(&obj, &["description", "modelDescription", "about", "notes"])
            {
                let stripped = strip_html(&raw_desc);
                if !stripped.is_empty() {
                    description = Some(stripped);
                }
            }
        }
        if base_model.is_none() {
            base_model = first_string(&obj, &["baseModel", "base_model", "base", "modelType"]);
        }
        if trigger_words.is_empty() {
            trigger_words = first_string_array(
                &obj,
                &[
                    "triggerWords",
                    "trigger_words",
                    "trainedWords",
                    "trained_words",
                    "activationWords",
                ],
            );
        }
        if source.is_none() {
            let model_name = first_string(
                &obj,
                &[
                    "modelName",
                    "model_name",
                    "repo_id",
                    "repoId",
                    "huggingface_repo",
                ],
            );
            let model_id_num = first_number(&obj, &["modelId", "model_id"]);
            if model_name.is_some() || model_id_num.is_some() {
                let provider = first_string(&obj, &["source", "provider"]).unwrap_or_else(|| {
                    if model_name.as_deref().is_some_and(|n| n.contains('/')) {
                        "huggingface".into()
                    } else {
                        "civitai".into()
                    }
                });
                let version_id = first_number(
                    &obj,
                    &[
                        "modelVersionId",
                        "model_version_id",
                        "versionId",
                        "version_id",
                    ],
                );
                let version_name =
                    first_string(&obj, &["name", "versionName", "version_name", "revision"]);
                let url = first_string(&obj, &["modelUrl", "model_url"]).or_else(|| {
                    if provider.eq_ignore_ascii_case("civitai") {
                        model_id_num.map(|mid| match version_id {
                            Some(vid) => {
                                format!("https://civitai.com/models/{mid}?modelVersionId={vid}")
                            }
                            None => format!("https://civitai.com/models/{mid}"),
                        })
                    } else if provider.eq_ignore_ascii_case("huggingface") {
                        model_name
                            .as_ref()
                            .map(|repo| format!("https://huggingface.co/{repo}"))
                    } else {
                        None
                    }
                });
                source = Some(ModelSource {
                    provider,
                    model_id: model_id_num,
                    version_id,
                    model_name,
                    version_name,
                    url,
                });
            }
        }
        if preview_path.is_none() {
            if let Some(raw_preview) = first_string(
                &obj,
                &[
                    "previewPath",
                    "preview_path",
                    "preview",
                    "thumbnail",
                    "image",
                    "cover",
                ],
            ) {
                if !raw_preview.to_ascii_lowercase().starts_with("http") {
                    let candidate = if Path::new(&raw_preview).is_absolute() {
                        PathBuf::from(&raw_preview)
                    } else {
                        dir.join(&raw_preview)
                    };
                    if candidate.is_file()
                        && candidate
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(str::to_ascii_lowercase)
                            .is_some_and(|ext| PREVIEW_EXTS.contains(&ext.as_str()))
                    {
                        preview_path = Some(candidate.to_string_lossy().into_owned());
                    }
                }
            }
        }
    }

    if preview_path.is_none() {
        preview_path = find_adjacent_preview(model_path);
    }

    let embedded_title = if source
        .as_ref()
        .and_then(|s| s.model_name.as_ref())
        .is_some()
    {
        None
    } else {
        read_safetensors_embedded_title(safetensors_header)
    };

    if description.is_none()
        && base_model.is_none()
        && trigger_words.is_empty()
        && preview_path.is_none()
        && source.is_none()
        && embedded_title.is_none()
    {
        return None;
    }

    Some(ModelDiscovery {
        model_id: model_id.to_string(),
        file_path: model_path.to_string_lossy().into_owned(),
        description,
        base_model,
        preview_path,
        trigger_words,
        source,
        embedded_title,
        discovered_at: now_iso.to_string(),
    })
}

fn walk_category_dir(
    base_dir: &Path,
    current_dir: &Path,
    category: &str,
    now_iso: &str,
    seen_paths: &mut HashSet<String>,
    out_records: &mut Vec<ModelRecord>,
) {
    let Ok(entries) = fs::read_dir(current_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            if file_name.starts_with('.') {
                continue;
            }
            walk_category_dir(base_dir, &path, category, now_iso, seen_paths, out_records);
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let lower_name = file_name.to_ascii_lowercase();
        if lower_name.starts_with("put_") && lower_name.contains("_here") {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let is_incomplete = INCOMPLETE_EXTS.contains(&ext.as_str());
        let is_accepted = ACCEPTED_MODEL_EXTS.contains(&ext.as_str());
        if !is_incomplete && !is_accepted {
            continue;
        }

        let full_path = path.to_string_lossy().into_owned();
        let canonical_key = full_path.to_ascii_lowercase();
        if !seen_paths.insert(canonical_key) {
            continue;
        }
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if !is_incomplete && meta.len() == 0 {
            continue;
        }

        let relative_path = path
            .strip_prefix(base_dir)
            .unwrap_or(&path)
            .to_string_lossy()
            .into_owned();
        let clean_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&file_name)
            .to_string();
        let id = stable_model_id(&full_path);

        let safetensors_header = if !is_incomplete && ext == "safetensors" {
            read_safetensors_header(&path)
        } else {
            None
        };
        let discovery = if is_incomplete {
            None
        } else {
            discover_model_metadata(&path, &id, now_iso, safetensors_header.as_deref())
        };
        let name_with_base = format!(
            "{} {}",
            file_name,
            discovery
                .as_ref()
                .and_then(|d| d.base_model.as_deref())
                .unwrap_or("")
        );
        let architecture = infer_category_context_architecture(
            &name_with_base,
            &relative_path,
            category,
            Some(&path),
            safetensors_header.as_deref(),
        );
        let compatible_workflows = if is_incomplete {
            Vec::new()
        } else {
            get_compatible_workflow_ids(category, architecture)
        };

        out_records.push(ModelRecord {
            id,
            name: clean_name,
            relative_path,
            file_path: full_path,
            category: category.to_string(),
            architecture: architecture.to_string(),
            size_bytes: meta.len(),
            sha256: None,
            source_root: base_dir.to_string_lossy().into_owned(),
            is_duplicate: false,
            duplicate_of: None,
            is_incomplete,
            compatible_workflows,
            license: None,
            description: discovery.as_ref().and_then(|d| d.description.clone()),
            installed: !is_incomplete,
            last_seen_at: now_iso.to_string(),
            metadata: None,
            discovery,
        });
    }
}

async fn merge_live_comfy_models(
    client: &ComfyApiClient,
    records: &mut Vec<ModelRecord>,
    now_iso: &str,
) {
    let existing: HashSet<String> = records
        .iter()
        .map(|r| {
            format!(
                "{}|{}",
                r.category,
                r.relative_path.replace('/', "\\").to_ascii_lowercase()
            )
        })
        .collect();

    for (category, folder) in [
        ("checkpoint", "checkpoints"),
        ("lora", "loras"),
        ("vae", "vae"),
        ("embedding", "embeddings"),
        ("controlnet", "controlnet"),
        ("upscale", "upscale_models"),
        ("diffusion_model", "diffusion_models"),
        ("text_encoder", "text_encoders"),
    ] {
        let Ok(names) = client.list_models_in_folder(folder).await else {
            continue;
        };
        for rel_name in names {
            let norm = rel_name.replace('/', "\\").to_ascii_lowercase();
            if existing.contains(&format!("{category}|{norm}")) {
                continue;
            }
            let base = Path::new(&rel_name)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&rel_name);
            let clean_name = Path::new(base)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(base)
                .to_string();
            let architecture =
                infer_category_context_architecture(base, &rel_name, category, None, None);
            let synthetic_path = format!("comfy-api://{folder}/{rel_name}");
            records.push(ModelRecord {
                id: stable_model_id(&synthetic_path),
                name: clean_name,
                relative_path: rel_name,
                file_path: synthetic_path,
                category: category.to_string(),
                architecture: architecture.to_string(),
                size_bytes: 0,
                sha256: None,
                source_root: "ComfyUI Live API".into(),
                is_duplicate: false,
                duplicate_of: None,
                is_incomplete: false,
                compatible_workflows: get_compatible_workflow_ids(category, architecture),
                license: None,
                description: Some("Discovered via connected ComfyUI API".into()),
                installed: true,
                last_seen_at: now_iso.to_string(),
                metadata: None,
                discovery: None,
            });
        }
    }
}

pub(crate) fn replace_scanned_models_in_db(
    connection: &mut Connection,
    models: &[ModelRecord],
) -> Result<(), String> {
    let tx = connection
        .transaction()
        .map_err(|error| format!("Could not start model scan transaction: {error}"))?;
    tx.execute("DELETE FROM models", [])
        .map_err(|error| format!("Could not clear model cache: {error}"))?;
    tx.execute("DELETE FROM model_discovery", [])
        .map_err(|error| format!("Could not clear model discovery cache: {error}"))?;

    {
        let mut upsert = tx
            .prepare(
                "INSERT INTO models (
                    id, name, relative_path, file_path, category, architecture, size_bytes,
                    sha256, source_root, is_duplicate, duplicate_of, is_incomplete,
                    compatible_workflows_json, license, description, installed, last_seen_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
                 ON CONFLICT(file_path) DO UPDATE SET
                    id = excluded.id,
                    name = excluded.name,
                    relative_path = excluded.relative_path,
                    category = excluded.category,
                    architecture = excluded.architecture,
                    size_bytes = excluded.size_bytes,
                    sha256 = COALESCE(excluded.sha256, models.sha256),
                    source_root = excluded.source_root,
                    is_duplicate = excluded.is_duplicate,
                    duplicate_of = excluded.duplicate_of,
                    is_incomplete = excluded.is_incomplete,
                    compatible_workflows_json = excluded.compatible_workflows_json,
                    installed = excluded.installed,
                    last_seen_at = excluded.last_seen_at",
            )
            .map_err(|error| format!("Could not prepare model insert: {error}"))?;
        let mut disc = tx
            .prepare(
                "INSERT INTO model_discovery (
                    model_id, file_path, description, base_model, preview_path,
                    trigger_words_json, source_json, embedded_title, discovered_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(model_id) DO UPDATE SET
                    file_path = excluded.file_path,
                    description = excluded.description,
                    base_model = excluded.base_model,
                    preview_path = excluded.preview_path,
                    trigger_words_json = excluded.trigger_words_json,
                    source_json = excluded.source_json,
                    embedded_title = excluded.embedded_title,
                    discovered_at = excluded.discovered_at",
            )
            .map_err(|error| format!("Could not prepare discovery insert: {error}"))?;

        for m in models {
            let workflows_json =
                serde_json::to_string(&m.compatible_workflows).unwrap_or_else(|_| "[]".into());
            upsert
                .execute(params![
                    m.id,
                    m.name,
                    m.relative_path,
                    m.file_path,
                    m.category,
                    m.architecture,
                    m.size_bytes as i64,
                    m.sha256,
                    m.source_root,
                    i32::from(m.is_duplicate),
                    m.duplicate_of,
                    i32::from(m.is_incomplete),
                    workflows_json,
                    m.license,
                    m.description,
                    i32::from(m.installed),
                    m.last_seen_at
                ])
                .map_err(|error| format!("Could not insert scanned model: {error}"))?;
            if let Some(d) = &m.discovery {
                let triggers_json =
                    serde_json::to_string(&d.trigger_words).unwrap_or_else(|_| "[]".into());
                let source_json = d
                    .source
                    .as_ref()
                    .and_then(|s| serde_json::to_string(s).ok());
                disc.execute(params![
                    m.id,
                    m.file_path,
                    d.description,
                    d.base_model,
                    d.preview_path,
                    triggers_json,
                    source_json,
                    d.embedded_title,
                    d.discovered_at
                ])
                .map_err(|error| format!("Could not insert model discovery: {error}"))?;
            }
        }
    }

    tx.commit()
        .map_err(|error| format!("Could not commit scanned models: {error}"))?;
    Ok(())
}

pub(crate) fn list_models_from_db(
    connection: &Connection,
    category: Option<&str>,
) -> Result<Vec<ModelRecord>, String> {
    let mut metadata_map: HashMap<String, ModelMetadata> = HashMap::new();
    {
        let mut stmt = connection
            .prepare(
                "SELECT model_id, file_path, display_name, description, architecture_override,
                        base_model, preview_mode, preview_path, trigger_words_json, tags_json,
                        notes, favorite, created_at, updated_at
                 FROM model_metadata",
            )
            .map_err(|error| format!("Could not query model metadata: {error}"))?;
        let rows = stmt
            .query_map([], |row| {
                let triggers: String = row.get(8)?;
                let tags: String = row.get(9)?;
                Ok(ModelMetadata {
                    model_id: row.get(0)?,
                    file_path: row.get(1)?,
                    display_name: row.get(2)?,
                    description: row.get(3)?,
                    architecture_override: row.get(4)?,
                    base_model: row.get(5)?,
                    preview_mode: row.get(6)?,
                    preview_path: row.get(7)?,
                    trigger_words: serde_json::from_str(&triggers).unwrap_or_default(),
                    tags: serde_json::from_str(&tags).unwrap_or_default(),
                    notes: row.get(10)?,
                    favorite: row.get::<_, i64>(11)? != 0,
                    created_at: row.get(12)?,
                    updated_at: row.get(13)?,
                })
            })
            .map_err(|error| format!("Could not map model metadata: {error}"))?;
        for meta in rows.flatten() {
            metadata_map.insert(meta.model_id.clone(), meta);
        }
    }

    let mut discovery_map: HashMap<String, ModelDiscovery> = HashMap::new();
    {
        let mut stmt = connection
            .prepare(
                "SELECT model_id, file_path, description, base_model, preview_path,
                        trigger_words_json, source_json, embedded_title, discovered_at
                 FROM model_discovery",
            )
            .map_err(|error| format!("Could not query model discovery: {error}"))?;
        let rows = stmt
            .query_map([], |row| {
                let triggers: String = row.get(5)?;
                let source_raw: Option<String> = row.get(6)?;
                Ok(ModelDiscovery {
                    model_id: row.get(0)?,
                    file_path: row.get(1)?,
                    description: row.get(2)?,
                    base_model: row.get(3)?,
                    preview_path: row.get(4)?,
                    trigger_words: serde_json::from_str(&triggers).unwrap_or_default(),
                    source: source_raw.and_then(|s| serde_json::from_str(&s).ok()),
                    embedded_title: row.get(7)?,
                    discovered_at: row.get(8)?,
                })
            })
            .map_err(|error| format!("Could not map model discovery: {error}"))?;
        for disc in rows.flatten() {
            discovery_map.insert(disc.model_id.clone(), disc);
        }
    }

    let sql = if category.is_some() {
        "SELECT id, name, relative_path, file_path, category, architecture, size_bytes,
                sha256, source_root, is_duplicate, duplicate_of, is_incomplete,
                compatible_workflows_json, license, description, installed, last_seen_at
         FROM models WHERE category = ?1 ORDER BY name COLLATE NOCASE ASC"
    } else {
        "SELECT id, name, relative_path, file_path, category, architecture, size_bytes,
                sha256, source_root, is_duplicate, duplicate_of, is_incomplete,
                compatible_workflows_json, license, description, installed, last_seen_at
         FROM models ORDER BY category ASC, name COLLATE NOCASE ASC"
    };
    let mut stmt = connection
        .prepare(sql)
        .map_err(|error| format!("Could not query models: {error}"))?;

    let mapper = |row: &rusqlite::Row<'_>| -> rusqlite::Result<ModelRecord> {
        let id: String = row.get(0)?;
        let workflows_raw: String = row.get(12)?;
        Ok(ModelRecord {
            metadata: metadata_map.get(&id).cloned(),
            discovery: discovery_map.get(&id).cloned(),
            id,
            name: row.get(1)?,
            relative_path: row.get(2)?,
            file_path: row.get(3)?,
            category: row.get(4)?,
            architecture: row.get(5)?,
            size_bytes: row.get::<_, i64>(6)?.max(0) as u64,
            sha256: row.get(7)?,
            source_root: row.get(8)?,
            is_duplicate: row.get::<_, i64>(9)? != 0,
            duplicate_of: row.get(10)?,
            is_incomplete: row.get::<_, i64>(11)? != 0,
            compatible_workflows: serde_json::from_str(&workflows_raw).unwrap_or_default(),
            license: row.get(13)?,
            description: row.get(14)?,
            installed: row.get::<_, i64>(15)? != 0,
            last_seen_at: row.get(16)?,
        })
    };

    let rows = if let Some(cat) = category {
        stmt.query_map([cat], mapper)
    } else {
        stmt.query_map([], mapper)
    }
    .map_err(|error| format!("Could not map models: {error}"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Could not read models: {error}"))
}

#[tauri::command]
pub(crate) async fn scan_models(app: tauri::AppHandle) -> Result<Vec<ModelRecord>, String> {
    scan_models_for_app(&app).await
}

pub(crate) async fn scan_models_for_app(
    app: &tauri::AppHandle,
) -> Result<Vec<ModelRecord>, String> {
    let (store, defaults, _) = settings_context(app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let user_data_dir = resolve_legacy_user_data_dir()?;
    let managed_models_dir = user_data_dir.join("models");
    let roots = resolve_scan_roots(&settings, &managed_models_dir);
    let now_iso = chrono_now();

    let mut records = tokio::task::spawn_blocking(move || {
        let mut records = Vec::new();
        let mut seen = HashSet::new();
        for (cat, dirs) in roots {
            for dir in dirs {
                walk_category_dir(&dir, &dir, cat, &now_iso, &mut seen, &mut records);
            }
        }
        records
    })
    .await
    .map_err(|error| format!("Model scan failed: {error}"))?;

    if let Ok(client) = ComfyApiClient::new(&settings.comfy_host, settings.comfy_port) {
        if client.get_system_stats().await.is_ok() {
            merge_live_comfy_models(&client, &mut records, &chrono_now()).await;
        }
    }

    let mut by_sig: HashMap<String, usize> = HashMap::new();
    for idx in 0..records.len() {
        if records[idx].is_incomplete || records[idx].size_bytes == 0 {
            continue;
        }
        let base = Path::new(&records[idx].file_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let key = format!(
            "{}|{}|{}",
            records[idx].category, base, records[idx].size_bytes
        );
        if let Some(&canonical_idx) = by_sig.get(&key) {
            records[idx].is_duplicate = true;
            records[idx].duplicate_of = Some(records[canonical_idx].file_path.clone());
        } else {
            by_sig.insert(key, idx);
        }
    }

    let mut connection = open_vault_db()?;
    replace_scanned_models_in_db(&mut connection, &records)?;
    list_models_from_db(&connection, None)
}

#[tauri::command]
pub(crate) fn list_models(category: Option<String>) -> Result<Vec<ModelRecord>, String> {
    let connection = open_vault_db()?;
    list_models_from_db(&connection, category.as_deref())
}

fn resolve_effective_preview_path(model: &ModelRecord) -> Option<String> {
    let mode = model
        .metadata
        .as_ref()
        .map(|m| m.preview_mode.as_str())
        .unwrap_or("auto");
    if mode == "none" {
        return None;
    }
    if mode == "custom" {
        return model
            .metadata
            .as_ref()
            .and_then(|m| m.preview_path.clone())
            .filter(|p| !p.is_empty());
    }
    model
        .discovery
        .as_ref()
        .and_then(|d| d.preview_path.clone())
        .filter(|p| !p.is_empty())
        .or_else(|| {
            model
                .metadata
                .as_ref()
                .and_then(|m| m.preview_path.clone())
                .filter(|p| !p.is_empty())
        })
}

fn generate_webp_thumbnail(source: &Path, dest: &Path) -> Result<Vec<u8>, String> {
    let img = image::open(source)
        .map_err(|error| format!("Could not decode model preview image: {error}"))?;
    let resized = if img.width() > 720 || img.height() > 720 {
        img.resize(720, 720, FilterType::Lanczos3)
    } else {
        img
    };
    let rgba = resized.to_rgba8();
    let mut buf = Vec::new();
    WebPEncoder::new_lossless(&mut buf)
        .write_image(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
            ColorType::Rgba8.into(),
        )
        .map_err(|error| format!("Could not encode WebP thumbnail: {error}"))?;
    if let Some(parent) = dest.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(dest, &buf);
    Ok(buf)
}

#[tauri::command]
pub(crate) fn get_model_preview(model_id: String) -> Result<Option<String>, String> {
    if model_id.is_empty() || model_id.len() > 64 {
        return Err("Model ID is invalid.".into());
    }
    let connection = open_vault_db()?;
    let models = list_models_from_db(&connection, None)?;
    let model = models
        .into_iter()
        .find(|m| m.id == model_id)
        .ok_or_else(|| format!("Unknown model id: {model_id}"))?;
    let Some(preview_raw) = resolve_effective_preview_path(&model) else {
        return Ok(None);
    };
    let user_data_dir = resolve_legacy_user_data_dir()?;
    let preview_cache_dir = user_data_dir.join("model-previews");
    let mut approved_roots = vec![preview_cache_dir.clone(), user_data_dir.clone()];
    if !model.source_root.is_empty() && model.source_root != "ComfyUI Live API" {
        approved_roots.push(PathBuf::from(&model.source_root));
    }
    let Ok(resolved) = canonicalize_approved_path(Path::new(&preview_raw), &approved_roots) else {
        return Ok(None);
    };
    let Ok(meta) = fs::metadata(&resolved) else {
        return Ok(None);
    };
    if !meta.is_file() {
        return Ok(None);
    }
    let mtime_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let cache_path = preview_cache_dir.join(format!("{}-{mtime_ms}.webp", model.id));
    if !cache_path.is_file() && generate_webp_thumbnail(&resolved, &cache_path).is_err() {
        return Ok(None);
    }
    if !cache_path.is_file() {
        return Ok(None);
    }
    let cache_path = cache_path.to_string_lossy().into_owned();
    Ok(Some(format!(
        "kirea-media://image/?p={}",
        encode_uri_component(&cache_path)
    )))
}

fn encode_uri_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 3 / 2);
    for byte in input.as_bytes() {
        let ch = *byte as char;
        if ch.is_ascii_alphanumeric()
            || matches!(ch, '-' | '_' | '.' | '!' | '~' | '*' | '\'' | '(' | ')')
        {
            out.push(ch);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

fn update_model_metadata_inner(
    connection: &Connection,
    user_data_dir: &Path,
    model_id: &str,
    patch: ModelMetadataPatch,
) -> Result<ModelRecord, String> {
    let models = list_models_from_db(connection, None)?;
    let model = models
        .into_iter()
        .find(|m| m.id == model_id)
        .ok_or_else(|| format!("Unknown model id: {model_id}"))?;

    if let Some(Some(ref preview_path)) = patch.preview_path {
        if !preview_path.trim().is_empty() {
            let preview_cache = user_data_dir.join("model-previews");
            canonicalize_approved_path(
                Path::new(preview_path),
                &[preview_cache, user_data_dir.to_path_buf()],
            )
            .map_err(|_| {
                "Custom previews must live inside the Kirea Studio app data directory.".to_string()
            })?;
        }
    }

    let current = model.metadata.as_ref();
    let now = chrono_now();
    let display_name = match patch.display_name {
        Some(v) => v,
        None => current.and_then(|c| c.display_name.clone()),
    };
    let description = patch
        .description
        .unwrap_or_else(|| current.map(|c| c.description.clone()).unwrap_or_default());
    let architecture_override = match patch.architecture_override {
        Some(v) => v,
        None => current.and_then(|c| c.architecture_override.clone()),
    };
    let base_model = match patch.base_model {
        Some(v) => v,
        None => current.and_then(|c| c.base_model.clone()),
    };
    let preview_mode = patch.preview_mode.unwrap_or_else(|| {
        current
            .map(|c| c.preview_mode.clone())
            .unwrap_or_else(|| "auto".into())
    });
    if !matches!(preview_mode.as_str(), "auto" | "custom" | "none") {
        return Err("Invalid preview mode.".into());
    }
    let preview_path = match patch.preview_path {
        Some(v) => v,
        None => current.and_then(|c| c.preview_path.clone()),
    };
    let trigger_words = patch
        .trigger_words
        .unwrap_or_else(|| current.map(|c| c.trigger_words.clone()).unwrap_or_default());
    let tags = patch
        .tags
        .unwrap_or_else(|| current.map(|c| c.tags.clone()).unwrap_or_default());
    let notes = patch
        .notes
        .unwrap_or_else(|| current.map(|c| c.notes.clone()).unwrap_or_default());
    let favorite = patch
        .favorite
        .unwrap_or_else(|| current.map(|c| c.favorite).unwrap_or(false));
    let created_at = current
        .map(|c| c.created_at.clone())
        .unwrap_or_else(|| now.clone());

    connection
        .execute(
            "INSERT INTO model_metadata (
                model_id, file_path, display_name, description, architecture_override,
                base_model, preview_mode, preview_path, trigger_words_json, tags_json,
                notes, favorite, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(model_id) DO UPDATE SET
                file_path = excluded.file_path,
                display_name = excluded.display_name,
                description = excluded.description,
                architecture_override = excluded.architecture_override,
                base_model = excluded.base_model,
                preview_mode = excluded.preview_mode,
                preview_path = excluded.preview_path,
                trigger_words_json = excluded.trigger_words_json,
                tags_json = excluded.tags_json,
                notes = excluded.notes,
                favorite = excluded.favorite,
                updated_at = excluded.updated_at",
            params![
                model_id,
                model.file_path,
                display_name,
                description,
                architecture_override,
                base_model,
                preview_mode,
                preview_path,
                serde_json::to_string(&trigger_words).unwrap_or_else(|_| "[]".into()),
                serde_json::to_string(&tags).unwrap_or_else(|_| "[]".into()),
                notes,
                i32::from(favorite),
                created_at,
                now
            ],
        )
        .map_err(|error| format!("Could not update model metadata: {error}"))?;

    list_models_from_db(connection, None)?
        .into_iter()
        .find(|m| m.id == model_id)
        .ok_or_else(|| format!("Model disappeared while updating metadata: {model_id}"))
}

#[tauri::command]
pub(crate) fn update_model_metadata(model_id: String, patch: Value) -> Result<ModelRecord, String> {
    if model_id.is_empty() || model_id.len() > 64 {
        return Err("Model ID is invalid.".into());
    }
    let parsed_patch: ModelMetadataPatch = serde_json::from_value(patch)
        .map_err(|error| format!("Invalid model metadata patch: {error}"))?;
    let user_data_dir = resolve_legacy_user_data_dir()?;
    let connection = open_vault_db()?;
    update_model_metadata_inner(&connection, &user_data_dir, &model_id, parsed_patch)
}

#[tauri::command]
pub(crate) async fn import_model_preview(
    app: tauri::AppHandle,
    model_id: String,
    source_file_path: Option<String>,
) -> Result<Option<ModelRecord>, String> {
    if model_id.is_empty() || model_id.len() > 64 {
        return Err("Model ID is invalid.".into());
    }
    let connection = open_vault_db()?;
    let model = list_models_from_db(&connection, None)?
        .into_iter()
        .find(|m| m.id == model_id)
        .ok_or_else(|| format!("Unknown model id: {model_id}"))?;

    let source = if let Some(raw_path) = source_file_path.filter(|s| !s.trim().is_empty()) {
        canonicalize_existing_path(Path::new(raw_path.trim()))
            .map_err(|error| format!("Source preview image not found: {error}"))?
    } else {
        use tauri_plugin_dialog::DialogExt;
        let dialog_app = app.clone();
        let title = format!("Choose preview image for {}", model.name);
        let picked = tauri::async_runtime::spawn_blocking(move || {
            dialog_app
                .dialog()
                .file()
                .set_title(&title)
                .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                .blocking_pick_file()
        })
        .await
        .map_err(|error| format!("Preview picker failed: {error}"))?;
        let Some(picked) = picked else {
            return Ok(None);
        };
        let path = picked
            .into_path()
            .map_err(|error| format!("Preview picker returned invalid path: {error}"))?;
        canonicalize_existing_path(&path).map_err(|error| error.to_string())?
    };

    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|e| PREVIEW_EXTS.contains(&e.as_str()))
        .ok_or_else(|| "Unsupported image format for model preview.".to_string())?;

    let user_data_dir = resolve_legacy_user_data_dir()?;
    let preview_cache_dir = user_data_dir.join("model-previews");
    let originals_dir = preview_cache_dir.join("originals");
    fs::create_dir_all(&originals_dir)
        .map_err(|error| format!("Could not create preview cache directory: {error}"))?;

    if let Ok(entries) = fs::read_dir(&preview_cache_dir) {
        let prefix = format!("{model_id}-");
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(&prefix) && name.ends_with(".webp") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    let target_filename = format!("{model_id}.{ext}");
    if let Ok(entries) = fs::read_dir(&originals_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if (name == model_id || name.starts_with(&format!("{model_id}.")))
                && name != target_filename
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    let destination = originals_dir.join(target_filename);
    fs::copy(&source, &destination)
        .map_err(|error| format!("Could not copy model preview image: {error}"))?;
    let mtime_ms = fs::metadata(&destination)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let cache_path = preview_cache_dir.join(format!("{model_id}-{mtime_ms}.webp"));
    let _ = generate_webp_thumbnail(&destination, &cache_path);

    let dest_str = destination.to_string_lossy().into_owned();
    let updated = update_model_metadata_inner(
        &connection,
        &user_data_dir,
        &model_id,
        ModelMetadataPatch {
            preview_mode: Some("custom".into()),
            preview_path: Some(Some(dest_str)),
            ..Default::default()
        },
    )?;
    Ok(Some(updated))
}

#[tauri::command]
pub(crate) fn delete_model(app: tauri::AppHandle, file_path: String) -> Result<(), String> {
    if file_path.is_empty() || file_path.encode_utf16().count() > 1024 {
        return Err("Model path must contain 1 to 1024 characters.".into());
    }
    let requested = PathBuf::from(&file_path);
    if requested
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err("Model path is invalid.".into());
    }
    let (store, defaults, _) = settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let user_data_dir = resolve_legacy_user_data_dir()?;
    let managed_models_dir = user_data_dir.join("models");
    let mut managed_roots = vec![managed_models_dir];
    if !settings.download_directory.trim().is_empty() {
        managed_roots.push(PathBuf::from(&settings.download_directory));
    }

    let canonical = canonicalize_approved_path(&requested, &managed_roots).map_err(|_| {
        "Refused to delete external ComfyUI model file. Kirea Studio only deletes models stored inside its own managed directories.".to_string()
    })?;
    if let Ok(meta) = fs::symlink_metadata(&canonical) {
        if is_reparse_point(&meta) || !meta.is_file() {
            return Err("Model path is not a regular file.".into());
        }
        fs::remove_file(&canonical)
            .map_err(|error| format!("Could not delete model file: {error}"))?;
    }

    let mut connection = open_vault_db()?;
    let tx = connection
        .transaction()
        .map_err(|error| format!("Could not start model delete transaction: {error}"))?;
    tx.execute("DELETE FROM models WHERE file_path = ?1", [&file_path])
        .map_err(|error| format!("Could not delete model record: {error}"))?;
    tx.execute(
        "DELETE FROM model_metadata WHERE file_path = ?1",
        [&file_path],
    )
    .map_err(|error| format!("Could not delete model metadata: {error}"))?;
    tx.execute(
        "DELETE FROM model_discovery WHERE file_path = ?1",
        [&file_path],
    )
    .map_err(|error| format!("Could not delete model discovery: {error}"))?;
    tx.commit()
        .map_err(|error| format!("Could not commit model deletion: {error}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        add_category_dir, infer_model_architecture, parse_comfy_extra_model_paths_yaml,
        stable_model_id, ModelMetadataPatch,
    };
    use std::collections::BTreeMap;
    use std::path::Path;

    #[test]
    fn metadata_patch_distinguishes_missing_from_clearing_null() {
        let patch: ModelMetadataPatch = serde_json::from_value(serde_json::json!({
            "tags": ["parity"],
            "displayName": null,
            "previewPath": "C:\\previews\\a.png"
        }))
        .expect("parse metadata patch");
        assert_eq!(patch.tags, Some(vec!["parity".to_string()]));
        assert_eq!(patch.display_name, Some(None));
        assert_eq!(patch.preview_path, Some(Some("C:\\previews\\a.png".into())));
        assert_eq!(patch.base_model, None);
        assert_eq!(patch.architecture_override, None);
        assert_eq!(patch.description, None);
    }

    #[cfg(windows)]
    #[test]
    fn scan_root_keeps_electron_compatible_non_verbatim_paths() {
        let dir = std::env::temp_dir().join(format!("kirea-scan-root-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp scan root");
        let mut map: BTreeMap<&'static str, Vec<std::path::PathBuf>> = BTreeMap::new();
        add_category_dir(&mut map, "checkpoint", &dir);
        let stored = &map.get("checkpoint").expect("category dir")[0];
        assert!(
            !stored.to_string_lossy().starts_with(r"\\?\"),
            "scan root must not be verbatim: {stored:?}"
        );
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn computes_sha1_model_id_matching_electron_scanner() {
        let id = stable_model_id("C:\\Models\\Checkpoints\\Demo.safetensors");
        assert_eq!(id.len(), 16);
        assert_eq!(
            id,
            stable_model_id("c:\\models\\checkpoints\\demo.safetensors")
        );
    }

    #[test]
    fn infers_supported_model_architectures_from_filenames() {
        assert_eq!(
            infer_model_architecture("illustrious\\NovaCartoonILV6.safetensors"),
            "illustrious"
        );
        assert_eq!(
            infer_model_architecture("anima\\2.9V8.safetensors"),
            "anima"
        );
        assert_eq!(
            infer_model_architecture("krea2\\Krea2cocoamix004.safetensors"),
            "krea2"
        );
        assert_eq!(
            infer_model_architecture("moss_image\\PornMaster_Moss_MIX.safetensors"),
            "moss_image"
        );
        assert_eq!(
            infer_model_architecture("z_image_turbo.safetensors"),
            "z_image"
        );
    }

    #[test]
    fn parses_comfy_extra_model_paths_yaml_blocks() {
        let yaml = r#"
comfyui:
    base_path: C:\SharedModels
    checkpoints: models/checkpoints
    loras: |
        models/loras
        D:\ExtraLoras
"#;
        let parsed = parse_comfy_extra_model_paths_yaml(yaml, Path::new("C:\\Comfy"));
        assert_eq!(
            parsed.get("checkpoint").expect("checkpoints"),
            &vec![Path::new("C:\\SharedModels\\models/checkpoints").to_path_buf()]
        );
        assert_eq!(parsed.get("lora").expect("loras").len(), 2);
    }
}
