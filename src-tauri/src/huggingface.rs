use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use reqwest::header::{HeaderMap, HeaderValue, CONTENT_LENGTH, USER_AGENT};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};

use crate::comfy_client::ComfyApiClient;
use crate::credential_store::CredentialKind;
use crate::download_manager::{
    build_download_client, collapse_whitespace, fetch_with_safe_redirects,
    resolve_civitai_models_root, sanitize_model_file_name, truncate_chars, write_file_atomic,
    DownloadManager, DownloadTask, SafeFetchAuth, StartDownloadInput,
};
use crate::hardware_stats::{drive_root_key, GpuStats};
use crate::model_vault::ModelRecord;
use crate::settings_store::AppSettings;

pub(crate) const HUGGINGFACE_API_BASE: &str = "https://huggingface.co";
const USER_AGENT_TEXT: &str = "KireaStudio/1.1 (Tauri)";
const MAX_TEXT_BYTES: usize = 512 * 1024;
const MAX_SAFETENSORS_HEADER_BYTES: usize = 16 * 1024 * 1024;
const REPO_CACHE_TTL_SECS: u64 = 120;
const PROBE_CACHE_TTL_SECS: u64 = 600;
const NODE_CACHE_TTL_SECS: u64 = 30;
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

// ---------------------------------------------------------------------------
// Shared types (mirrors src/shared/huggingface.ts)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub(crate) enum HfGated {
    Mode(String),
    No(bool),
}

impl HfGated {
    fn is_truthy(&self) -> bool {
        matches!(self, HfGated::Mode(_))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HfFile {
    pub path: String,
    pub size_bytes: u64,
    pub sha256: Option<String>,
    pub format: String,
    pub quantization: Option<String>,
    pub kind: String,
    pub selectable: bool,
    pub primary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HfRepoSummary {
    pub id: String,
    pub author: Option<String>,
    pub downloads: u64,
    pub likes: u64,
    pub pipeline_tag: Option<String>,
    pub tags: Vec<String>,
    pub last_modified: Option<String>,
    pub gated: HfGated,
    pub private: bool,
    pub license: Option<String>,
    pub thumbnail_url: Option<String>,
    pub architecture: String,
    pub architecture_label: String,
    pub runnable: bool,
    pub support_reason: String,
    pub workflow_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HfRequiredComponent {
    pub category: String,
    pub file_name: String,
    pub label: String,
    #[serde(rename = "approxSizeGB")]
    pub approx_size_gb: f64,
    pub installed: bool,
    pub available_in_repo: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HfRepoDetails {
    pub id: String,
    pub author: Option<String>,
    pub downloads: u64,
    pub likes: u64,
    pub pipeline_tag: Option<String>,
    pub tags: Vec<String>,
    pub last_modified: Option<String>,
    pub gated: HfGated,
    pub private: bool,
    pub license: Option<String>,
    pub thumbnail_url: Option<String>,
    pub architecture: String,
    pub architecture_label: String,
    pub runnable: bool,
    pub support_reason: String,
    pub workflow_id: Option<String>,
    pub revision: String,
    pub description: Option<String>,
    pub card_data: Value,
    pub config: Value,
    pub model_index: Value,
    pub files: Vec<HfFile>,
    pub required_components: Vec<HfRequiredComponent>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HfSearchResult {
    pub items: Vec<HfRepoSummary>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct HfSearchInput {
    pub query: Option<String>,
    pub task: Option<String>,
    pub architecture: Option<String>,
    pub sort: Option<String>,
    pub limit: Option<f64>,
    pub cursor: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct HfCompatibilityInput {
    pub repo_id: String,
    pub revision: Option<String>,
    pub selected_paths: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct HfStartFileInput {
    pub path: String,
    pub category: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct HfStartInput {
    pub repo_id: String,
    pub revision: Option<String>,
    pub files: Vec<HfStartFileInput>,
    pub acknowledge_conditional: Option<bool>,
    #[serde(rename = "override")]
    pub override_flag: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HfCheck {
    pub id: String,
    pub category: String,
    pub status: String,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HfDetected {
    pub gpu_name: String,
    #[serde(rename = "vramTotalMB")]
    pub vram_total_mb: u64,
    #[serde(rename = "vramFreeMB")]
    pub vram_free_mb: u64,
    #[serde(rename = "systemRamTotalMB")]
    pub system_ram_total_mb: u64,
    #[serde(rename = "systemRamFreeMB")]
    pub system_ram_free_mb: u64,
    #[serde(rename = "diskFreeGB")]
    pub disk_free_gb: Option<f64>,
    pub comfy_version: Option<String>,
    pub runtime_connected: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HfSuggestedPreset {
    pub width: u32,
    pub height: u32,
    pub frame_count: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HfRequirements {
    pub workflow_id: Option<String>,
    pub workflow_name: Option<String>,
    #[serde(rename = "minVramMB")]
    pub min_vram_mb: u64,
    #[serde(rename = "recommendedVramMB")]
    pub recommended_vram_mb: u64,
    #[serde(rename = "estimatedPeakVramMB")]
    pub estimated_peak_vram_mb: u64,
    #[serde(rename = "estimatedRamGB")]
    pub estimated_ram_gb: f64,
    pub download_bytes: u64,
    pub required_free_bytes: u64,
    pub suggested_preset: Option<HfSuggestedPreset>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HfMissingComponent {
    pub category: String,
    pub file_name: String,
    pub label: String,
    #[serde(rename = "approxSizeGB")]
    pub approx_size_gb: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HfCompatibilityReport {
    pub status: String,
    pub summary: String,
    pub checks: Vec<HfCheck>,
    pub architecture: String,
    pub workflow_id: Option<String>,
    pub workflow_name: Option<String>,
    pub detected: HfDetected,
    pub requirements: HfRequirements,
    pub selected_files: Vec<HfFile>,
    pub missing_components: Vec<HfMissingComponent>,
    pub missing_nodes: Vec<String>,
    pub recommendations: Vec<String>,
    pub blocking_reasons: Vec<String>,
    pub duplicate_of: Option<String>,
    pub evaluated_at: String,
}

// ---------------------------------------------------------------------------
// Workflow specs used by the compatibility engine
// (mirrors the video sections of src/shared/workflow-templates.ts)
// ---------------------------------------------------------------------------

pub(crate) struct CompanionSpec {
    pub category: &'static str,
    pub file_name: &'static str,
    pub label: &'static str,
    pub approx_size_gb: f64,
}

pub(crate) struct WorkflowSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub required_nodes: &'static [&'static str],
    pub companions: &'static [CompanionSpec],
    pub min_vram_mb: u64,
    pub recommended_vram_mb: u64,
    pub default_frame_count: u32,
    pub first_preset: (u32, u32),
}

const WAN_COMPANIONS: &[CompanionSpec] = &[
    CompanionSpec {
        category: "text_encoder",
        file_name: "umt5_xxl_fp8_e4m3fn_scaled.safetensors",
        label: "Wan UMT5-XXL text encoder (fp8)",
        approx_size_gb: 6.74,
    },
    CompanionSpec {
        category: "vae",
        file_name: "wan_2.1_vae.safetensors",
        label: "Wan 2.1 VAE",
        approx_size_gb: 0.25,
    },
];

const LTX_COMPANIONS: &[CompanionSpec] = &[CompanionSpec {
    category: "text_encoder",
    file_name: "t5xxl_fp16.safetensors",
    label: "T5-XXL text encoder (fp16)",
    approx_size_gb: 9.79,
}];

pub(crate) const HF_WORKFLOW_SPECS: &[WorkflowSpec] = &[
    WorkflowSpec {
        id: "t2v_wan21_1_3b",
        name: "Wan 2.1 1.3B Text-to-Video",
        required_nodes: &[
            "UNETLoader",
            "CLIPLoader",
            "VAELoader",
            "CLIPTextEncode",
            "ModelSamplingSD3",
            "EmptyHunyuanLatentVideo",
            "KSampler",
            "VAEDecode",
            "CreateVideo",
            "SaveVideo",
        ],
        companions: WAN_COMPANIONS,
        min_vram_mb: 8192,
        recommended_vram_mb: 12288,
        default_frame_count: 33,
        first_preset: (832, 480),
    },
    WorkflowSpec {
        id: "t2v_ltx_2b",
        name: "LTX-Video 2B Text-to-Video",
        required_nodes: &[
            "CheckpointLoaderSimple",
            "CLIPLoader",
            "CLIPTextEncode",
            "EmptyLTXVLatentVideo",
            "LTXVConditioning",
            "KSampler",
            "VAEDecode",
            "CreateVideo",
            "SaveVideo",
        ],
        companions: LTX_COMPANIONS,
        min_vram_mb: 10240,
        recommended_vram_mb: 16384,
        default_frame_count: 97,
        first_preset: (768, 512),
    },
    WorkflowSpec {
        id: "i2v_ltx_2b",
        name: "LTX-Video 2B Image-to-Video",
        required_nodes: &[
            "CheckpointLoaderSimple",
            "CLIPLoader",
            "LoadImage",
            "ImageScale",
            "CLIPTextEncode",
            "LTXVImgToVideo",
            "KSampler",
            "VAEDecode",
            "CreateVideo",
            "SaveVideo",
        ],
        companions: LTX_COMPANIONS,
        min_vram_mb: 10240,
        recommended_vram_mb: 16384,
        default_frame_count: 97,
        first_preset: (768, 512),
    },
];

pub(crate) fn workflow_by_id(id: Option<&str>) -> Option<&'static WorkflowSpec> {
    let id = id?;
    HF_WORKFLOW_SPECS.iter().find(|spec| spec.id == id)
}

pub(crate) fn workflow_label_for_id(id: Option<&str>) -> Option<&'static str> {
    match id {
        Some("t2v_wan21_1_3b") => Some("Wan 2.1 1.3B Text-to-Video"),
        Some("t2v_ltx_2b") => Some("LTX-Video 2B Text-to-Video"),
        Some("i2v_ltx_2b") => Some("LTX-Video 2B Image-to-Video"),
        _ => None,
    }
}

pub(crate) fn hugging_face_repo_url(repo_id: &str) -> String {
    format!("{HUGGINGFACE_API_BASE}/{repo_id}")
}

// ---------------------------------------------------------------------------
// Pure helpers (mirrors src/shared/huggingface.ts)
// ---------------------------------------------------------------------------

fn is_repo_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')
}

fn valid_repo_component(component: &str) -> bool {
    let mut chars = component.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    let mut count = 1;
    for c in chars {
        if !is_repo_name_char(c) {
            return false;
        }
        count += 1;
        if count > 96 {
            return false;
        }
    }
    true
}

fn percent_decode_strict(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            let value = u8::from_str_radix(hex, 16).ok()?;
            out.push(value);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hostname_is_huggingface(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    let host = host.split(':').next().unwrap_or(&host);
    host == "huggingface.co" || host.ends_with(".huggingface.co")
}

fn strip_origin_part(path: &str) -> String {
    // Drop ?query and #fragment (JS replace(/[?#].*$/, "")).
    let mut end = path.len();
    for (idx, c) in path.char_indices() {
        if c == '?' || c == '#' {
            end = idx;
            break;
        }
    }
    path[..end].to_string()
}

pub(crate) fn normalize_hugging_face_repo_id(raw: &str) -> Option<String> {
    let value = raw.trim();
    if value.is_empty() {
        return None;
    }
    let mut candidate = value.to_string();
    let lower = value.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let parsed = url::Url::parse(value).ok()?;
        if !hostname_is_huggingface(parsed.host_str().unwrap_or("")) {
            return None;
        }
        candidate = percent_decode_strict(parsed.path())?;
    }
    candidate = strip_origin_part(&candidate);
    while candidate.ends_with('/') {
        candidate.pop();
    }
    let parts: Vec<&str> = candidate
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() < 2 {
        return None;
    }
    let owner = parts[0];
    let repo = parts[1];
    if !valid_repo_component(owner) || !valid_repo_component(repo) {
        return None;
    }
    Some(format!("{owner}/{repo}"))
}

pub(crate) fn is_safe_repo_file_path(file_path: &str) -> bool {
    if file_path.is_empty() || file_path.chars().count() > 512 {
        return false;
    }
    if file_path.starts_with('/') || file_path.contains('\\') || file_path.contains('\0') {
        return false;
    }
    file_path.split('/').all(|segment| {
        !segment.is_empty()
            && segment != "."
            && segment != ".."
            && segment
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric())
            && segment.chars().all(|c| {
                c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '_' | '(' | ')' | '-' | '+')
            })
    })
}

fn find_subsequence(hay: &[char], needle: &[char]) -> Option<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return None;
    }
    hay.windows(needle.len())
        .position(|window| window == needle)
}

pub(crate) fn detect_hugging_face_quantization(file_name: &str) -> Option<String> {
    let value = file_name.to_lowercase();
    let chars: Vec<char> = value.chars().collect();
    if regex_quant_k().is_match(&value) || find_subsequence(&chars, &['g', 'g', 'u', 'f']).is_some()
    {
        if let Some(m) = regex_quant_k().find(&value) {
            return Some(m.as_str().to_uppercase());
        }
        return Some("GGUF".to_string());
    }
    if let Some(m) = regex_quant_int().find(&value) {
        return Some(m.as_str().to_uppercase());
    }
    if ["fp8", "f8_e4m3", "e4m3", "e5m2"]
        .iter()
        .any(|needle| value.contains(*needle))
    {
        return Some("FP8".to_string());
    }
    if ["bf16", "bfloat16"]
        .iter()
        .any(|needle| value.contains(*needle))
    {
        return Some("BF16".to_string());
    }
    if ["fp16", "f16"].iter().any(|needle| value.contains(*needle)) {
        return Some("FP16".to_string());
    }
    if ["fp32", "f32"].iter().any(|needle| value.contains(*needle)) {
        return Some("FP32".to_string());
    }
    None
}

pub(crate) fn is_unsupported_hugging_face_quantization(quantization: Option<&str>) -> bool {
    let Some(quantization) = quantization else {
        return false;
    };
    let upper = quantization.to_uppercase();
    if upper.contains("GGUF") {
        return true;
    }
    let chars: Vec<char> = upper.chars().collect();
    for i in 0..chars.len().saturating_sub(1) {
        if chars[i] == 'Q' && matches!(chars[i + 1], '2'..='8') {
            return true;
        }
    }
    ["INT2", "INT4", "INT8", "FP4"]
        .iter()
        .any(|needle| upper.contains(needle))
}

pub(crate) fn detect_hugging_face_format(file_path: &str) -> String {
    if is_diffusers_weight_path(file_path) {
        return "diffusers".to_string();
    }
    let value = file_path.to_lowercase();
    match value.rfind('.') {
        Some(idx) => {
            let ext = &value[idx + 1..];
            if ext.is_empty() || !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
                "unknown".to_string()
            } else {
                ext.to_string()
            }
        }
        None => "unknown".to_string(),
    }
}

fn normalized_path(file_path: &str) -> String {
    file_path.replace('\\', "/").to_lowercase()
}

pub(crate) fn is_diffusers_weight_path(file_path: &str) -> bool {
    let value = normalized_path(file_path);
    if regex_diffusers_dpm().is_match(&value) {
        return true;
    }
    if regex_diffusers_transformer_unet().is_match(&value)
        && regex_weight_ext_safetensors_bin().is_match(&value)
    {
        return true;
    }
    if regex_diffusers_text_encoder().is_match(&value) {
        return true;
    }
    if regex_diffusers_vae().is_match(&value) {
        return true;
    }
    false
}

pub(crate) fn is_diffusers_shard_path(file_path: &str) -> bool {
    let value = normalized_path(file_path);
    if regex_diffusers_shard_dpm().is_match(&value) {
        return true;
    }
    regex_diffusers_component_dir().is_match(&value)
        && regex_weight_ext_safetensors_bin().is_match(&value)
}

pub(crate) fn classify_hugging_face_file(file_path: &str) -> String {
    let value = file_path.to_lowercase();
    let base = value.rsplit('/').next().unwrap_or(&value);
    if base == "config.json" || base == "model_index.json" || base.ends_with(".json") {
        return "config".to_string();
    }
    let is_weight_ext = [".safetensors", ".ckpt", ".pt", ".pth", ".bin", ".gguf"]
        .iter()
        .any(|ext| base.ends_with(ext));
    if !is_weight_ext {
        return "other".to_string();
    }
    if value.contains("lora") {
        return "lora".to_string();
    }
    if regex_classify_vae().is_match(&value) {
        return "vae".to_string();
    }
    if ["text_encoder", "text-encoder", "umt5", "t5xxl", "clip_"]
        .iter()
        .any(|needle| value.contains(needle))
        || value.contains("clip.")
    {
        return "text_encoder".to_string();
    }
    if regex_classify_diffusion().is_match(&value) {
        return "diffusion_model".to_string();
    }
    if regex_classify_checkpoint().is_match(&value) {
        return "checkpoint".to_string();
    }
    "other".to_string()
}

pub(crate) fn is_hugging_face_weight_file(file_path: &str) -> bool {
    if is_diffusers_shard_path(file_path) {
        return false;
    }
    matches!(
        classify_hugging_face_file(file_path).as_str(),
        "diffusion_model" | "checkpoint" | "vae" | "text_encoder" | "lora"
    )
}

// --- guarded token scanners (JS regexes with negative lookaheads) ----------

fn guarded_token_match(hay: &str, tokens: &[&str], next_forbidden: CharPred) -> bool {
    for token in tokens {
        let mut search_from = 0usize;
        while let Some(offset) = hay[search_from..].find(token) {
            let start = search_from + offset;
            let end = start + token.len();
            let prev_ok = match hay[..start].chars().last() {
                None => true,
                Some(prev) => !(prev.is_ascii_digit()),
            };
            let next_ok = match hay[end..].chars().next() {
                None => true,
                Some(next) => !next_forbidden(next),
            };
            if prev_ok && next_ok {
                return true;
            }
            search_from = start + 1;
        }
    }
    false
}

type CharPred = fn(char) -> bool;

fn is_ascii_digit_char(c: char) -> bool {
    c.is_ascii_digit()
}

fn is_ascii_lower_alnum(c: char) -> bool {
    c.is_ascii_digit() || c.is_ascii_lowercase()
}

fn is_14b_blob(blob: &str) -> bool {
    guarded_token_match(blob, &["14b", "14-b", "14000m"], is_ascii_digit_char)
}

fn is_13b_blob(blob: &str) -> bool {
    guarded_token_match(
        blob,
        &["1.3b", "1_3b", "1-3b", "1300m"],
        is_ascii_digit_char,
    )
}

fn is_2b_blob(blob: &str) -> bool {
    guarded_token_match(blob, &["2b", "2-b"], is_ascii_lower_alnum)
        || guarded_token_match(blob, &["2000m"], is_ascii_digit_char)
}

fn is_large_ltx_blob(blob: &str) -> bool {
    guarded_token_match(
        blob,
        &["13b", "14b", "19b", "20b", "22b"],
        is_ascii_digit_char,
    )
}

fn is_ltx_next_gen(blob: &str) -> bool {
    // ltx[-_ ]?2(\.\d+)?(?![0-9a-z]) — the greedy digit group only shrinks the
    // window; a candidate matches as soon as the char after "ltx[sep]2" is not
    // [0-9a-z] (backtracking drops the optional group entirely).
    let mut search_from = 0usize;
    while let Some(offset) = blob[search_from..].find("ltx") {
        let start = search_from + offset;
        let after_ltx = &blob[start + 3..];
        let mut chars = after_ltx.chars();
        let first = chars.next();
        let has_sep = matches!(first, Some('-') | Some('_') | Some(' '));
        let after = if has_sep { chars.next() } else { first };
        if after == Some('2') {
            // Byte offset just past the '2': "ltx" + optional separator + '2'.
            let consumed = 3 + if has_sep { 1 } else { 0 } + 1;
            let rest = &blob[start + consumed..];
            match rest.chars().next() {
                None => return true,
                Some(next) if !is_ascii_lower_alnum(next) => return true,
                Some(_) => {}
            }
        }
        search_from = start + 1;
    }
    false
}

#[derive(Debug, Clone)]
pub(crate) struct ArchitectureAssessment {
    pub architecture: String,
    pub label: String,
    pub runnable: bool,
    pub reason: String,
    pub workflow_id: Option<String>,
}

pub(crate) fn assess_hugging_face_architecture(
    repo_id: &str,
    pipeline_tag: Option<&str>,
    tags: &[String],
    file_path: Option<&str>,
    config: Option<&Value>,
    model_index: Option<&Value>,
) -> ArchitectureAssessment {
    let combined = [
        repo_id.to_lowercase(),
        pipeline_tag.unwrap_or("").to_lowercase(),
        tags.join(" ").to_lowercase(),
        file_path.unwrap_or("").to_lowercase(),
        config.map(json_to_string).unwrap_or_else(|| "{}".into()),
        model_index
            .map(json_to_string)
            .unwrap_or_else(|| "{}".into()),
    ]
    .join(" ");
    let combined = combined.to_lowercase();
    let variant_blob = format!(
        "{} {}",
        repo_id.to_lowercase(),
        file_path.unwrap_or("").to_lowercase()
    );
    let pipeline_lower = pipeline_tag.unwrap_or("").to_lowercase();
    let i2v_blob = format!("{variant_blob} {pipeline_lower}");
    let repo_lower = repo_id.to_lowercase();
    let is_i2v = regex_i2v().is_match(&i2v_blob) || repo_lower.contains("i2v");
    let is_wan = regex_wan().is_match(&combined);
    let is_ltx = regex_ltx().is_match(&combined);
    let is_14b = is_14b_blob(&variant_blob);
    let is_13b = is_13b_blob(&variant_blob);
    let is_2b = is_2b_blob(&variant_blob);
    let is_large_ltx = is_large_ltx_blob(&variant_blob);
    let is_ltx_next_gen = is_ltx_next_gen(&variant_blob);
    let is_wan22 = regex_wan22().is_match(&variant_blob);
    let is_wan_special = regex_wan_special().is_match(&variant_blob);

    if is_wan {
        let reason = if is_wan22 {
            "This is a Wan 2.2 repository. Kirea's validated workflow targets Wan 2.1 1.3B and does not claim support for Wan 2.2."
        } else if is_wan_special {
            "This is a Wan Fun/VACE/Control or other specialized variant, not the Wan 2.1 1.3B text-to-video model that Kirea's shipped workflow targets."
        } else if is_i2v {
            "This repository is an image-to-video Wan variant. Kirea currently ships only the Wan 2.1 1.3B text-to-video workflow."
        } else if is_14b {
            "This is a Wan 14B model. Kirea's validated workflow targets Wan 2.1 1.3B and does not claim support for 14B VRAM requirements."
        } else if !is_13b {
            "Kirea can only size Wan support from a 1.3B checkpoint; this repository does not identify a 1.3B T2V variant."
        } else {
            return ArchitectureAssessment {
                architecture: "wan_video".into(),
                label: "Wan Video".into(),
                runnable: true,
                reason: "Wan 2.1 1.3B text-to-video maps to Kirea's installed Wan workflow.".into(),
                workflow_id: Some("t2v_wan21_1_3b".into()),
            };
        };
        return ArchitectureAssessment {
            architecture: "wan_video".into(),
            label: "Wan Video".into(),
            runnable: false,
            reason: reason.into(),
            workflow_id: None,
        };
    }

    if is_ltx {
        let reason = if is_ltx_next_gen {
            "This is an LTX-2.x generation model. Kirea's shipped workflows target the earlier LTX-Video 2B checkpoints and do not claim support for LTX-2.x."
        } else if regex_ltx_upscaler().is_match(&variant_blob) {
            "This file is an LTX upscaler, not the LTX-Video 2B base model. Kirea's shipped LTX workflows load the base checkpoint."
        } else if variant_blob.contains("lora") {
            "This file is an LTX LoRA. Kirea's shipped LTX workflows do not enable external LoRAs."
        } else if is_14b || is_large_ltx || (!is_2b && variant_blob.contains("0.9.8")) {
            "This is a larger LTX-Video variant. Kirea's validated workflow targets the 2B model."
        } else if !is_2b {
            "Kirea only supports the LTX-Video 2B family; this file does not identify a 2B variant."
        } else {
            return ArchitectureAssessment {
                architecture: "ltx_video".into(),
                label: "LTX Video".into(),
                runnable: true,
                reason: "LTX-Video 2B maps to Kirea's installed LTX workflows.".into(),
                workflow_id: Some(if is_i2v {
                    "i2v_ltx_2b".into()
                } else {
                    "t2v_ltx_2b".into()
                }),
            };
        };
        return ArchitectureAssessment {
            architecture: "ltx_video".into(),
            label: "LTX Video".into(),
            runnable: false,
            reason: reason.into(),
            workflow_id: None,
        };
    }

    if regex_unsupported_video().is_match(&combined) {
        return ArchitectureAssessment {
            architecture: "unknown".into(),
            label: "Unsupported video architecture".into(),
            runnable: false,
            reason: "Kirea has no shipped, validated ComfyUI workflow for this video architecture. Weights remain visible for discovery only.".into(),
            workflow_id: None,
        };
    }

    ArchitectureAssessment {
        architecture: "unknown".into(),
        label: "Unclassified".into(),
        runnable: false,
        reason: "Kirea could not identify a shipped workflow for this repository. Compatibility cannot be claimed from metadata alone.".into(),
        workflow_id: None,
    }
}

// ---------------------------------------------------------------------------
// Regex helpers
// ---------------------------------------------------------------------------

fn cached_re(slot: &'static OnceLock<regex::Regex>, pattern: &str) -> &'static regex::Regex {
    slot.get_or_init(|| regex::Regex::new(pattern).expect("valid regex"))
}

macro_rules! static_re {
    ($name:ident, $pattern:expr) => {
        fn $name() -> &'static regex::Regex {
            static SLOT: OnceLock<regex::Regex> = OnceLock::new();
            cached_re(&SLOT, $pattern)
        }
    };
}

static_re!(regex_quant_k, r"q[2-8]_k(_[sml])?");
static_re!(
    regex_classify_vae,
    r"(^|[/_-])vae([/_.-]|$)|(^|/)ae\.safetensors$|qwen_image_vae"
);
static_re!(
    regex_classify_diffusion,
    r"diffusion_models?/|(^|/)unet/|wan2\.1|wan_2\.1|diffusion_pytorch_model"
);
static_re!(regex_classify_checkpoint, r"checkpoints?/|ltx|checkpoint");
static_re!(
    regex_model_ext_file,
    r"(?i)\.(safetensors|gguf|ckpt|pt|pth|bin)$"
);
static_re!(regex_wan_unet_diffusion, r"(?i)wan|unet|diffusion");
static_re!(regex_i2v, r"image[-_ ]?to[-_ ]?video|\bi2v\b");
static_re!(regex_wan, r"wan[._-]?2\.?[12]|wan2|wan-2");
static_re!(regex_ltx, r"ltx[-_ ]?video|ltxv|ltx-2");
static_re!(regex_wan22, r"wan[._-]?2\.2|wan2\.2|wan22");
static_re!(
    regex_wan_special,
    r"\bfun\b|fun[._-]?camera|vace|control|flf2v|magref|inpaint|\binp\b|infinitetalk|animate|s2v"
);
static_re!(
    regex_ltx_upscaler,
    r"upscaler|spatial[-_]?upscaler|temporal[-_]?upscaler"
);
static_re!(
    regex_unsupported_video,
    r"hunyuan.?video|mochi|cogvideo|animate.?diff|svd|stable.?video"
);
static_re!(regex_pick_13b, r"1\.3b|1_3b|1-3b|1300m");
static_re!(regex_pick_t2v, r"t2v|text[-_]?to[-_]?video");
static_re!(regex_pick_i2v_file, r"i2v|image[-_]?to[-_]?video");
static_re!(
    regex_pick_special,
    r"\bfun\b|vace|control|flf2v|magref|inpaint|\binp\b|infinitetalk|animate|s2v"
);
static_re!(regex_pick_2b, r"2b|2-b|2000m");
static_re!(regex_pick_095, r"0\.9\.[5-9]");
static_re!(regex_pick_ltx_bad, r"13b|14b|upscaler|lora");
static_re!(regex_wan_file, r"(?i)wan");
static_re!(regex_ltx_file, r"(?i)ltx");
static_re!(regex_front_matter, r"(?s)^---.*?---\s*");
static_re!(regex_md_image, r"!\[[^\]]*\]\([^)]*\)");
static_re!(regex_md_link, r"\[([^\]]+)\]\([^)]*\)");
static_re!(regex_code_fence, r"(?s)```.*?```");
static_re!(regex_html_tag, r"<[^>]+>");
static_re!(regex_numeric_apos, r"(?i)&#(?:39|x27);");
static_re!(regex_heading, r"(?m)^#{1,6}\s+");
static_re!(regex_special_chars, r"[*_>{}\[\]]");
static_re!(regex_whitespace, r"\s+");
static_re!(
    regex_first_image_md,
    r#"!\[[^\]]*\]\(([^)\s]+)(?:\s+"[^"]*")?\)"#
);
static_re!(
    regex_first_image_html,
    r#"(?i)<img[^>]+src=["']([^"']+)["']"#
);
static_re!(
    regex_bare_prefix,
    r"^(blocks|transformer_blocks|single_transformer_blocks|double_blocks)\."
);
static_re!(regex_blocks_self_attn, r"blocks\.\d+\.self_attn");
static_re!(regex_sha256, r"(?i)^[a-f0-9]{64}$");
static_re!(regex_quant_int, r"int8|int4|nvfp4|fp4");
static_re!(
    regex_diffusers_dpm,
    r"(^|/)diffusion_pytorch_model(-\d+-of-\d+)?\.(safetensors|bin)$"
);
static_re!(regex_diffusers_transformer_unet, r"^(transformer|unet)/");
static_re!(
    regex_diffusers_text_encoder,
    r"^text_encoder/model(-\d+-of-\d+)?\.(safetensors|bin)$"
);
static_re!(
    regex_diffusers_vae,
    r"^vae/(diffusion_pytorch_model|model)(-\d+-of-\d+)?\.(safetensors|bin)$"
);
static_re!(regex_weight_ext_safetensors_bin, r"\.(safetensors|bin)$");
static_re!(
    regex_diffusers_shard_dpm,
    r"(^|/)diffusion_pytorch_model-\d+-of-\d+\.(safetensors|bin)$"
);
static_re!(
    regex_diffusers_component_dir,
    r"^(transformer|unet|text_encoder|vae)/"
);

// ---------------------------------------------------------------------------
// Small utilities
// ---------------------------------------------------------------------------

fn json_to_string(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

/// JS `Number.prototype.toFixed` semantics: round the exact binary double at
/// `digits` decimals with ties away from zero, always emitting `digits`
/// fraction digits. Integer mantissa scaling avoids the float-multiply drift
/// (e.g. `2.675 * 100 == 267.5` while `(2.675).toFixed(2) === "2.67"`).
pub(crate) fn js_to_fixed(value: f64, digits: u32) -> String {
    if !value.is_finite() {
        return if digits == 0 {
            "0".to_string()
        } else {
            format!("0.{}", "0".repeat(digits as usize))
        };
    }
    let negative = value < 0.0;
    let abs = value.abs();
    let factor = 10u128.pow(digits);
    let bits = abs.to_bits();
    let raw_exp = ((bits >> 52) & 0x7FF) as i32;
    let mantissa = (bits & ((1u64 << 52) - 1)) as u128;
    let (m, e) = if raw_exp == 0 {
        (mantissa, 1 - 1075)
    } else {
        (mantissa | (1u128 << 52), raw_exp - 1075)
    };
    let rounded = m
        .checked_mul(factor)
        .and_then(|num| {
            if e >= 0 {
                num.checked_shl(e as u32)
            } else {
                let den = 1u128.checked_shl((-e) as u32)?;
                let q = num / den;
                let r = num % den;
                Some(if den > 1 && r >= den / 2 { q + 1 } else { q })
            }
        })
        .map(|q| {
            let whole = q / factor;
            let frac = q % factor;
            if digits == 0 {
                format!("{whole}")
            } else {
                format!("{whole}.{frac:0width$}", width = digits as usize)
            }
        })
        .unwrap_or_else(|| format!("{:.width$}", abs, width = digits as usize));
    if negative {
        format!("-{rounded}")
    } else {
        rounded
    }
}

fn encode_uri_component(part: &str) -> String {
    let mut out = String::new();
    for byte in part.as_bytes() {
        let c = *byte as char;
        if c.is_ascii_alphanumeric()
            || matches!(c, '-' | '_' | '.' | '!' | '~' | '*' | '\'' | '(' | ')')
        {
            out.push(c);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn form_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        let c = *byte as char;
        if c.is_ascii_alphanumeric() || matches!(c, '*' | '-' | '.' | '_') {
            out.push(c);
        } else if c == ' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub(crate) fn hugging_face_resolve_url(repo_id: &str, revision: &str, file_path: &str) -> String {
    let encoded_path = file_path
        .split('/')
        .map(encode_uri_component)
        .collect::<Vec<_>>()
        .join("/");
    format!(
        "{HUGGINGFACE_API_BASE}/{repo_id}/resolve/{}/{}",
        encode_uri_component(revision),
        encoded_path
    )
}

fn normalize_revision(raw: Option<&str>) -> String {
    let value = raw.unwrap_or("main").trim();
    if value.is_empty()
        || value.chars().count() > 120
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return "main".to_string();
    }
    value.to_string()
}

fn parse_json_object(text: Option<&str>) -> Value {
    let Some(text) = text else {
        return Value::Null;
    };
    match serde_json::from_str::<Value>(text) {
        Ok(value @ Value::Object(_)) => value,
        _ => Value::Null,
    }
}

fn parse_next_cursor(link_header: Option<&str>) -> Option<String> {
    let link_header = link_header?;
    let next = link_header
        .split(',')
        .map(|part| part.trim())
        .find(|part| part.contains("rel=\"next") || part.contains("rel=next"))?;
    let after = next
        .find("?cursor=")
        .map(|idx| &next[idx + "?cursor=".len()..])
        .or_else(|| {
            next.find("&cursor=")
                .map(|idx| &next[idx + "&cursor=".len()..])
        })?;
    let value: String = after
        .chars()
        .take_while(|c| *c != '&' && *c != '>')
        .collect();
    if value.is_empty() {
        return None;
    }
    match percent_decode_strict(&value) {
        Some(decoded) if !decoded.is_empty() => Some(decoded),
        Some(_) => None,
        None => Some(value),
    }
}

fn sanitize_error_detail(text: &str) -> String {
    truncate_chars(&collapse_whitespace(text), 240)
}

fn unique(values: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for value in values {
        if !value.is_empty() && !out.contains(&value) {
            out.push(value);
        }
    }
    out
}

fn path_basename(file_path: &str) -> String {
    file_path
        .replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or(file_path)
        .to_string()
}

fn normalize_name(value: &str) -> String {
    value
        .replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or(value)
        .to_lowercase()
}

fn json_string_field(obj: &Map<String, Value>, key: &str) -> Option<String> {
    obj.get(key).and_then(Value::as_str).map(str::to_string)
}

/// Coerces a JSON value like JS `Number(value ?? 0)` for the scalar types the
/// HF API returns; non-finite results map to 0 the way `|| 0` does in TS.
fn js_number_of(value: Option<&Value>) -> f64 {
    match value {
        None | Some(Value::Null) => 0.0,
        Some(Value::Number(number)) => number.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                0.0
            } else {
                trimmed.parse::<f64>().unwrap_or(f64::NAN)
            }
        }
        Some(Value::Bool(flag)) => {
            if *flag {
                1.0
            } else {
                0.0
            }
        }
        Some(_) => f64::NAN,
    }
}

fn number_field(obj: &Map<String, Value>, key: &str) -> f64 {
    let raw = js_number_of(obj.get(key));
    if raw.is_finite() {
        raw
    } else {
        0.0
    }
}

pub(crate) fn strip_markdown(value: &str) -> String {
    let mut text = regex_front_matter().replace(value, "").to_string();
    text = regex_md_image().replace_all(&text, " ").to_string();
    text = regex_md_link().replace_all(&text, "$1").to_string();
    text = regex_code_fence().replace_all(&text, " ").to_string();
    text = regex_html_tag().replace_all(&text, " ").to_string();
    text = replace_all_case_insensitive(&text, "&amp;", "&");
    text = replace_all_case_insensitive(&text, "&nbsp;", " ");
    text = replace_all_case_insensitive(&text, "&nbsp", " ");
    text = replace_all_case_insensitive(&text, "&lt;", "<");
    text = replace_all_case_insensitive(&text, "&gt;", ">");
    text = replace_all_case_insensitive(&text, "&quot;", "\"");
    text = regex_numeric_apos().replace_all(&text, "'").to_string();
    text = regex_heading().replace_all(&text, "").to_string();
    text = regex_special_chars().replace_all(&text, "").to_string();
    text = regex_whitespace().replace_all(&text, " ").to_string();
    text.trim().to_string()
}

fn replace_all_case_insensitive(hay: &str, needle: &str, replacement: &str) -> String {
    let lower_hay = hay.to_lowercase();
    let lower_needle = needle.to_lowercase();
    let mut out = String::new();
    let mut last = 0;
    let mut search = 0;
    while let Some(offset) = lower_hay[search..].find(&lower_needle) {
        let start = search + offset;
        let end = start + needle.len();
        out.push_str(&hay[last..start]);
        out.push_str(replacement);
        last = end;
        search = end;
    }
    out.push_str(&hay[last..]);
    out
}

fn extract_first_image(readme: &str, repo_id: &str, revision: &str) -> Option<String> {
    let markdown = regex_first_image_md().captures(readme);
    let html = regex_first_image_html().captures(readme);
    let candidate = markdown
        .as_ref()
        .and_then(|caps| caps.get(1))
        .or_else(|| html.as_ref().and_then(|caps| caps.get(1)))
        .map(|m| m.as_str().to_string())?;
    let lower = candidate.to_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(candidate);
    }
    if candidate.starts_with("data:") {
        return None;
    }
    let clean = candidate.strip_prefix("./").unwrap_or(&candidate);
    Some(hugging_face_resolve_url(repo_id, revision, clean))
}

// ---------------------------------------------------------------------------
// Raw model mapping
// ---------------------------------------------------------------------------

pub(crate) fn map_files(raw: &Map<String, Value>, repo_id_for_scoring: &str) -> Vec<HfFile> {
    let siblings = raw
        .get("siblings")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut files: Vec<HfFile> = Vec::new();
    for sibling in siblings {
        let Some(sibling) = sibling.as_object() else {
            continue;
        };
        let file_path = json_string_field(sibling, "rfilename")
            .map(|value| value.trim().to_string())
            .unwrap_or_default();
        if file_path.is_empty() || !is_safe_repo_file_path(&file_path) {
            continue;
        }
        let diffusers_shard = is_diffusers_shard_path(&file_path);
        let mut kind = classify_hugging_face_file(&file_path);
        if !diffusers_shard && kind == "other" && regex_model_ext_file().is_match(&file_path) {
            kind = if regex_wan_unet_diffusion().is_match(&file_path) {
                "diffusion_model".to_string()
            } else {
                "checkpoint".to_string()
            };
        }
        if diffusers_shard {
            kind = "other".to_string();
        }
        let is_weight = !diffusers_shard
            && matches!(
                kind.as_str(),
                "diffusion_model" | "checkpoint" | "vae" | "text_encoder" | "lora"
            );
        if kind == "other" && !diffusers_shard && !regex_model_ext_file().is_match(&file_path) {
            continue;
        }
        let lfs = sibling.get("lfs").and_then(Value::as_object);
        let sha256 = lfs
            .and_then(|lfs| json_string_field(lfs, "oid"))
            .filter(|oid| regex_sha256().is_match(oid))
            .map(|oid| oid.to_lowercase());
        let size_value = match sibling.get("size") {
            Some(value) if !value.is_null() => Some(value),
            _ => lfs
                .and_then(|lfs| lfs.get("size"))
                .filter(|value| !value.is_null()),
        };
        let raw_size = js_number_of(size_value);
        let size_bytes = if raw_size.is_finite() && raw_size > 0.0 {
            raw_size.floor() as u64
        } else {
            0
        };
        files.push(HfFile {
            path: file_path.clone(),
            size_bytes,
            sha256,
            format: detect_hugging_face_format(&file_path),
            quantization: detect_hugging_face_quantization(&file_path),
            kind,
            selectable: is_weight,
            primary: false,
        });
    }

    if let Some(primary_idx) = pick_primary_file(&files, repo_id_for_scoring) {
        files[primary_idx].primary = true;
    }
    files.sort_by(|a, b| {
        if a.primary != b.primary {
            return if a.primary {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
        if a.selectable != b.selectable {
            return if a.selectable {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
        a.path.cmp(&b.path)
    });
    files
}

pub(crate) fn pick_primary_file(files: &[HfFile], repo_id: &str) -> Option<usize> {
    let main_indexes: Vec<usize> = files
        .iter()
        .enumerate()
        .filter(|(_, file)| {
            file.selectable && (file.kind == "checkpoint" || file.kind == "diffusion_model")
        })
        .map(|(idx, _)| idx)
        .collect();
    if main_indexes.is_empty() {
        return None;
    }
    let id = repo_id.to_lowercase();
    let is_wan = id.contains("wan")
        || main_indexes
            .iter()
            .any(|idx| regex_wan_file().is_match(&files[*idx].path));
    let is_ltx = id.contains("ltx")
        || main_indexes
            .iter()
            .any(|idx| regex_ltx_file().is_match(&files[*idx].path));

    let mut scored: Vec<(usize, i64, u64)> = main_indexes
        .iter()
        .map(|idx| {
            let file = &files[*idx];
            let value = file.path.to_lowercase();
            let mut score: i64 = 0;
            if is_diffusers_weight_path(&file.path) {
                score -= 100;
            }
            if is_wan {
                if regex_pick_13b().is_match(&value) {
                    score += 100;
                }
                if regex_pick_t2v().is_match(&value) {
                    score += 60;
                }
                if value.contains("fp16") || value.contains("bf16") {
                    score += 10;
                }
                if regex_pick_i2v_file().is_match(&value) {
                    score -= 120;
                }
                if regex_pick_special().is_match(&value) {
                    score -= 120;
                }
                if value.contains("14b") || value.contains("720p") {
                    score -= 120;
                }
            } else if is_ltx {
                if regex_pick_2b().is_match(&value) {
                    score += 100;
                }
                if regex_pick_095().is_match(&value) {
                    score += 10;
                }
                if regex_pick_ltx_bad().is_match(&value) {
                    score -= 120;
                }
            }
            (*idx, score, file.size_bytes)
        })
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)));
    scored.first().map(|(idx, _, _)| *idx)
}

fn extract_license(raw: &Map<String, Value>) -> Option<String> {
    let card_license = raw
        .get("cardData")
        .and_then(Value::as_object)
        .and_then(|card| json_string_field(card, "license"))
        .filter(|value| !value.trim().is_empty())
        .map(|value| value.trim().to_string());
    if card_license.is_some() {
        return card_license;
    }
    raw.get("tags")
        .and_then(Value::as_array)
        .map(|tags| {
            tags.iter()
                .filter_map(Value::as_str)
                .find(|tag| tag.to_lowercase().starts_with("license:"))
                .and_then(|tag| {
                    let value = tag["license:".len()..].trim();
                    (!value.is_empty()).then(|| value.to_string())
                })
        })
        .unwrap_or(None)
}

fn normalize_gated(raw: Option<&Value>) -> HfGated {
    match raw {
        Some(Value::String(value)) if value == "auto" || value == "manual" => {
            HfGated::Mode(value.clone())
        }
        _ => HfGated::No(false),
    }
}

fn format_unsupported_reason(file: Option<&HfFile>) -> Option<String> {
    let file = file?;
    if is_diffusers_weight_path(&file.path) {
        return Some("This repository exposes Diffusers-format weights (a transformer/diffusion_pytorch_model file or a sharded pipeline). Kirea's UNETLoader and CheckpointLoaderSimple require a single ComfyUI-format safetensors/checkpoint file, so it cannot be loaded as-is.".to_string());
    }
    if is_unsupported_hugging_face_quantization(file.quantization.as_deref()) {
        return Some(format!(
            "This file is quantized as {}. Kirea's shipped loaders use safetensors FP16/BF16/FP8, not GGUF or INT quantized checkpoints, so it cannot be run without a custom loader.",
            file.quantization.as_deref().unwrap_or("")
        ));
    }
    None
}

pub(crate) fn map_summary(raw: &Map<String, Value>) -> Option<HfRepoSummary> {
    let id = json_string_field(raw, "id")
        .or_else(|| json_string_field(raw, "modelId"))
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())?;
    let tags: Vec<String> = raw
        .get("tags")
        .and_then(Value::as_array)
        .map(|tags| {
            tags.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let files = map_files(raw, &id);
    let primary = files.iter().find(|file| file.primary);
    // TS passes `raw.pipeline_tag ?? null` (raw, untrimmed) to the assessment and
    // stores `(raw.pipeline_tag ?? "").trim() || null` on the summary field.
    let pipeline_tag_raw = raw.get("pipeline_tag").and_then(Value::as_str);
    let assessment = assess_hugging_face_architecture(
        &id,
        pipeline_tag_raw,
        &tags,
        primary.map(|file| file.path.as_str()),
        raw.get("config").filter(|value| !value.is_null()),
        None,
    );
    let format_reason = format_unsupported_reason(primary);
    let diffusers_only = primary.is_none()
        && files
            .iter()
            .any(|file| is_diffusers_weight_path(&file.path));
    let sharded_only =
        diffusers_only && files.iter().any(|file| is_diffusers_shard_path(&file.path));
    let final_reason = match (&format_reason, sharded_only, diffusers_only) {
        (Some(reason), _, _) => reason.clone(),
        (None, true, _) => "This repository contains only sharded Diffusers-format weights. Kirea's ComfyUI loaders require one self-contained single-file checkpoint; choose a ComfyUI repackaged repository.".to_string(),
        (None, false, true) => "This repository contains Diffusers-format weights but no standalone ComfyUI single-file checkpoint that Kirea can load.".to_string(),
        _ => assessment.reason.clone(),
    };
    let downloads = number_field(raw, "downloads").max(0.0);
    let likes = number_field(raw, "likes").max(0.0);
    let author = raw
        .get("author")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| id.split('/').next().map(str::to_string))
        .filter(|value| !value.is_empty());
    let pipeline_tag = json_string_field(raw, "pipeline_tag")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    Some(HfRepoSummary {
        id,
        author,
        downloads: downloads as u64,
        likes: likes as u64,
        pipeline_tag,
        tags: tags.into_iter().take(24).collect(),
        last_modified: json_string_field(raw, "lastModified"),
        gated: normalize_gated(raw.get("gated")),
        private: raw.get("private").and_then(Value::as_bool) == Some(true),
        license: extract_license(raw),
        thumbnail_url: None,
        architecture: assessment.architecture,
        architecture_label: assessment.label,
        runnable: assessment.runnable
            && format_reason.is_none()
            && !sharded_only
            && !diffusers_only,
        support_reason: final_reason,
        workflow_id: if format_reason.is_some() || sharded_only || diffusers_only {
            None
        } else {
            assessment.workflow_id
        },
    })
}

// ---------------------------------------------------------------------------
// Safetensors probe
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub(crate) struct SafetensorsProbe {
    pub ok: bool,
    pub reason: Option<String>,
    pub tensor_count: usize,
    pub dtypes: HashMap<String, usize>,
    pub has_krea2_signature: bool,
    pub has_wan_signature: bool,
    pub has_ltx_signature: bool,
    pub native_format: String,
    pub metadata: Option<serde_json::Map<String, Value>>,
}

impl SafetensorsProbe {
    fn empty(reason: Option<String>) -> Self {
        Self {
            ok: false,
            reason,
            tensor_count: 0,
            dtypes: HashMap::new(),
            has_krea2_signature: false,
            has_wan_signature: false,
            has_ltx_signature: false,
            native_format: "unknown".to_string(),
            metadata: None,
        }
    }
}

fn json_to_js_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => "null".to_string(),
        Value::Bool(true) => "true".to_string(),
        Value::Bool(false) => "false".to_string(),
        other => other.to_string(),
    }
}

// ---------------------------------------------------------------------------
// HTTP client
// ---------------------------------------------------------------------------

fn base_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static(USER_AGENT_TEXT));
    headers
}

fn auth_value(token: Option<&str>) -> Option<String> {
    token.map(|token| format!("Bearer {token}"))
}

async fn fetch_bytes_range(
    client: &Client,
    url: &str,
    range: &str,
    token: Option<&str>,
) -> Result<Vec<u8>, String> {
    let mut headers = base_headers();
    headers.insert(
        reqwest::header::RANGE,
        HeaderValue::from_str(range).map_err(|_| "Invalid range header.".to_string())?,
    );
    let auth_value = auth_value(token);
    let response = fetch_with_safe_redirects(
        client,
        url,
        &headers,
        auth_value.as_deref().map(|value| SafeFetchAuth {
            name: "authorization",
            value,
        }),
        5,
        "Hugging Face redirected too many times.",
    )
    .await?;
    let status = response.status().as_u16();
    if status == 401 || status == 403 {
        return Err(if status == 401 {
            "Hugging Face requires a valid token for this file.".to_string()
        } else {
            "Hugging Face refused access; the repository may be gated or restricted.".to_string()
        });
    }
    if !(200..300).contains(&status) {
        return Err(format!("Hugging Face returned HTTP {status}."));
    }
    let declared = response
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    if status != 206 && declared > MAX_SAFETENSORS_HEADER_BYTES as u64 {
        return Err(
            "The server ignored the Range request; weights were not downloaded.".to_string(),
        );
    }
    let bytes = read_limited_bytes(response, MAX_SAFETENSORS_HEADER_BYTES + 1).await?;
    if bytes.len() > MAX_SAFETENSORS_HEADER_BYTES {
        return Err(
            "The server returned more data than the safetensors header allows.".to_string(),
        );
    }
    Ok(bytes)
}

async fn read_limited_bytes(
    response: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    use futures_util::StreamExt;
    let mut stream = response.bytes_stream();
    let mut out: Vec<u8> = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk =
            chunk.map_err(|error| format!("Could not read the Hugging Face response: {error}"))?;
        if out.len() + chunk.len() > max_bytes {
            out.extend_from_slice(&chunk[..max_bytes.saturating_sub(out.len())]);
            return Ok(out);
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

async fn read_text_file(
    client: &Client,
    repo_id: &str,
    revision: &str,
    file_path: &str,
    token: Option<&str>,
) -> Option<String> {
    if !is_safe_repo_file_path(file_path) {
        return None;
    }
    let url = hugging_face_resolve_url(repo_id, revision, file_path);
    let result: Result<Option<String>, String> = async {
        let mut headers = base_headers();
        headers.insert(
            reqwest::header::ACCEPT,
            HeaderValue::from_static("text/plain, */*"),
        );
        let auth_value = auth_value(token);
        let response = fetch_with_safe_redirects(
            client,
            &url,
            &headers,
            auth_value.as_deref().map(|value| SafeFetchAuth {
                name: "authorization",
                value,
            }),
            5,
            "Hugging Face redirected too many times.",
        )
        .await?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            return Ok(None);
        }
        let declared = response
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        if declared > MAX_TEXT_BYTES as u64 {
            return Ok(None);
        }
        let bytes = read_limited_bytes(response, MAX_TEXT_BYTES).await?;
        let text = String::from_utf8_lossy(&bytes).to_string();
        Ok(Some(truncate_chars(&text, MAX_TEXT_BYTES)))
    }
    .await;
    result.unwrap_or(None)
}

async fn probe_safetensors(
    client: &Client,
    repo_id: &str,
    revision: &str,
    file_path: &str,
    token: Option<&str>,
) -> SafetensorsProbe {
    if !is_safe_repo_file_path(file_path) || !file_path.to_lowercase().ends_with(".safetensors") {
        return SafetensorsProbe::empty(Some("Not a safetensors file.".to_string()));
    }
    let url = hugging_face_resolve_url(repo_id, revision, file_path);
    let first = match fetch_bytes_range(client, &url, "bytes=0-7", token).await {
        Ok(bytes) => bytes,
        Err(reason) => return SafetensorsProbe::empty(Some(reason)),
    };
    if first.len() != 8 {
        return SafetensorsProbe::empty(Some("Safetensors header is too short.".to_string()));
    }
    let header_length = u64::from_le_bytes([
        first[0], first[1], first[2], first[3], first[4], first[5], first[6], first[7],
    ]);
    if header_length <= 1 || header_length > MAX_SAFETENSORS_HEADER_BYTES as u64 {
        return SafetensorsProbe::empty(Some(
            "Safetensors header length is invalid or too large.".to_string(),
        ));
    }
    let header = match fetch_bytes_range(
        client,
        &url,
        &format!("bytes=8-{}", 8 + header_length - 1),
        token,
    )
    .await
    {
        Ok(bytes) => bytes,
        Err(reason) => return SafetensorsProbe::empty(Some(reason)),
    };
    if header.len() as u64 != header_length {
        return SafetensorsProbe::empty(Some(
            "Safetensors header was truncated by the server.".to_string(),
        ));
    }
    let parsed: Value = match serde_json::from_slice(&header) {
        Ok(parsed) => parsed,
        Err(_) => {
            return SafetensorsProbe::empty(Some(
                "Safetensors header is not valid JSON.".to_string(),
            ));
        }
    };
    let Some(object) = parsed.as_object() else {
        return SafetensorsProbe::empty(Some("Safetensors header is not valid JSON.".to_string()));
    };
    let mut dtypes: HashMap<String, usize> = HashMap::new();
    let mut tensor_count = 0usize;
    let mut keys: Vec<String> = Vec::new();
    for (key, value) in object {
        if key == "__metadata__" {
            continue;
        }
        tensor_count += 1;
        keys.push(key.clone());
        if let Some(dtype) = value.get("dtype").and_then(Value::as_str) {
            *dtypes.entry(dtype.to_string()).or_insert(0) += 1;
        }
    }
    let key_blob = keys.join(" ").to_lowercase();
    let prefixed = keys
        .iter()
        .filter(|key| key.starts_with("model.diffusion_model."))
        .count();
    let bare = keys
        .iter()
        .filter(|key| regex_bare_prefix().is_match(key))
        .count();
    let native_format = if prefixed > 0 && prefixed >= bare {
        "comfyui"
    } else if bare > 0 {
        "diffusers"
    } else {
        "unknown"
    };
    let metadata = object
        .get("__metadata__")
        .and_then(Value::as_object)
        .map(|meta| {
            let mut out = serde_json::Map::new();
            for (key, value) in meta {
                out.insert(key.clone(), Value::String(json_to_js_string(value)));
            }
            out
        });
    SafetensorsProbe {
        ok: tensor_count > 0,
        reason: if tensor_count > 0 {
            None
        } else {
            Some("No tensors found in the header.".to_string())
        },
        tensor_count,
        dtypes,
        has_krea2_signature: key_blob.contains("txtfusion.projector.weight"),
        has_wan_signature: regex_blocks_self_attn().is_match(&key_blob)
            && key_blob.contains("patch_embedding"),
        has_ltx_signature: key_blob.contains("adaln_single")
            || key_blob.contains("caption_projection"),
        native_format: native_format.to_string(),
        metadata,
    }
}

async fn search_models(
    client: &Client,
    token: Option<&str>,
    input: &HfSearchInput,
) -> Result<HfSearchResult, String> {
    let limit = (input.limit.unwrap_or(24.0).floor().clamp(1.0, 50.0)) as i64;
    let mut search = input.query.clone().unwrap_or_default().trim().to_string();
    if search.is_empty() && input.architecture.as_deref() == Some("wan_video") {
        search = "wan".to_string();
    }
    if search.is_empty() && input.architecture.as_deref() == Some("ltx_video") {
        search = "ltx video".to_string();
    }
    let mut params: Vec<(String, String)> = Vec::new();
    if !search.is_empty() {
        params.push(("search".to_string(), search));
    }
    if let Some(task) = input
        .task
        .as_deref()
        .filter(|task| !task.is_empty() && *task != "all")
    {
        params.push(("filter".to_string(), task.to_string()));
    }
    params.push((
        "sort".to_string(),
        input
            .sort
            .clone()
            .unwrap_or_else(|| "downloads".to_string()),
    ));
    params.push(("direction".to_string(), "-1".to_string()));
    params.push(("limit".to_string(), limit.to_string()));
    params.push(("full".to_string(), "true".to_string()));
    if let Some(cursor) = input.cursor.as_deref().filter(|cursor| !cursor.is_empty()) {
        params.push(("cursor".to_string(), cursor.to_string()));
    }
    let query_string = params
        .iter()
        .map(|(key, value)| format!("{}={}", form_encode(key), form_encode(value)))
        .collect::<Vec<_>>()
        .join("&");
    let url = format!("{HUGGINGFACE_API_BASE}/api/models?{query_string}");
    let (link_header, data) = request_json_with_link(client, &url, token).await?;
    let items_raw = data.as_array().cloned().unwrap_or_default();
    let mut items: Vec<HfRepoSummary> = items_raw
        .iter()
        .filter_map(Value::as_object)
        .filter_map(map_summary)
        .collect();
    if let Some(architecture) = input
        .architecture
        .as_deref()
        .filter(|architecture| !architecture.is_empty() && *architecture != "all")
    {
        items.retain(|item| {
            if architecture == "other" {
                item.architecture == "unknown"
            } else {
                item.architecture == architecture
            }
        });
    }
    Ok(HfSearchResult {
        items,
        next_cursor: parse_next_cursor(link_header.as_deref()),
    })
}

async fn request_json_with_link(
    client: &Client,
    url: &str,
    token: Option<&str>,
) -> Result<(Option<String>, Value), String> {
    let mut headers = base_headers();
    headers.insert(
        reqwest::header::ACCEPT,
        HeaderValue::from_static("application/json"),
    );
    let auth_value = auth_value(token);
    let response = fetch_with_safe_redirects(
        client,
        url,
        &headers,
        auth_value.as_deref().map(|value| SafeFetchAuth {
            name: "authorization",
            value,
        }),
        5,
        "Hugging Face redirected too many times.",
    )
    .await?;
    let status = response.status().as_u16();
    let link = response
        .headers()
        .get("link")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let text = response
        .text()
        .await
        .map_err(|error| format!("Could not read the Hugging Face response: {error}"))?;
    if !(200..300).contains(&status) {
        let detail = sanitize_error_detail(&text);
        return Err(format!(
            "Hugging Face request failed (HTTP {}){}",
            status,
            if detail.is_empty() {
                ".".to_string()
            } else {
                format!(": {detail}")
            }
        ));
    }
    let data = if text.trim().is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&text).map_err(|_| "Hugging Face returned invalid JSON.")?
    };
    Ok((link, data))
}

async fn get_repo_details(
    client: &Client,
    token: Option<&str>,
    repo_id: &str,
    revision: &str,
) -> Result<HfRepoDetails, String> {
    let url = format!("{HUGGINGFACE_API_BASE}/api/models/{repo_id}?blobs=true");
    let (_link, data) = request_json_with_link(client, &url, token).await?;
    let Some(raw) = data.as_object().cloned() else {
        return Err(format!(
            "Hugging Face returned no metadata for '{repo_id}'."
        ));
    };
    let mut raw = raw;
    if matches!(raw.get("id"), None | Some(Value::Null)) {
        raw.insert("id".to_string(), Value::String(repo_id.to_string()));
    }
    let summary = map_summary(&raw)
        .ok_or_else(|| format!("Hugging Face returned an invalid repository for '{repo_id}'."))?;
    let files = map_files(&raw, repo_id);
    let primary = files.iter().find(|file| file.primary);
    let assessment = assess_hugging_face_architecture(
        repo_id,
        summary.pipeline_tag.as_deref(),
        &summary.tags,
        primary.map(|file| file.path.as_str()),
        raw.get("config"),
        None,
    );
    let format_reason = format_unsupported_reason(primary);
    let diffusers_only = primary.is_none()
        && files
            .iter()
            .any(|file| is_diffusers_weight_path(&file.path));
    let format_reason_final = format_reason.or_else(|| {
        diffusers_only.then(|| "This repository contains only Diffusers-format weights and no standalone ComfyUI single-file checkpoint. Kirea's loaders cannot assemble a sharded Diffusers pipeline; use a ComfyUI repackaged repository instead.".to_string())
    });

    let readme_future = read_text_file(client, repo_id, revision, "README.md", token);
    let config_future = read_text_file(client, repo_id, revision, "config.json", token);
    let model_index_future = read_text_file(client, repo_id, revision, "model_index.json", token);
    let (readme, config_text, model_index_text) =
        tokio::join!(readme_future, config_future, model_index_future);

    let card_data = raw
        .get("cardData")
        .filter(|value| value.is_object())
        .cloned()
        .unwrap_or(Value::Null);

    Ok(HfRepoDetails {
        id: summary.id,
        author: summary.author,
        downloads: summary.downloads,
        likes: summary.likes,
        pipeline_tag: summary.pipeline_tag,
        tags: summary.tags,
        last_modified: summary.last_modified,
        gated: summary.gated,
        private: summary.private,
        license: summary.license,
        thumbnail_url: readme
            .as_deref()
            .and_then(|text| extract_first_image(text, repo_id, revision)),
        architecture: assessment.architecture.clone(),
        architecture_label: assessment.label.clone(),
        runnable: assessment.runnable && format_reason_final.is_none(),
        support_reason: format_reason_final.clone().unwrap_or(assessment.reason),
        workflow_id: if format_reason_final.is_some() {
            None
        } else {
            assessment.workflow_id.clone()
        },
        revision: revision.to_string(),
        description: readme
            .as_deref()
            .filter(|text| !text.is_empty())
            .map(|text| truncate_chars(&strip_markdown(text), 6000)),
        card_data,
        config: parse_json_object(config_text.as_deref()),
        model_index: parse_json_object(model_index_text.as_deref()),
        files,
        required_components: Vec::new(),
    })
}

pub(crate) fn enrich_hugging_face_repo(
    details: &HfRepoDetails,
    installed_models: &[ModelRecord],
) -> HfRepoDetails {
    let template = workflow_by_id(details.workflow_id.as_deref());
    let requirements: &[CompanionSpec] = template.map(|spec| spec.companions).unwrap_or(&[]);
    let repo_names: HashSet<String> = details
        .files
        .iter()
        .map(|file| normalize_name(&file.path))
        .collect();
    let mut enriched = details.clone();
    enriched.required_components = requirements
        .iter()
        .map(|requirement| HfRequiredComponent {
            category: requirement.category.to_string(),
            file_name: requirement.file_name.to_string(),
            label: requirement.label.to_string(),
            approx_size_gb: requirement.approx_size_gb,
            installed: installed_models.iter().any(|model| {
                model.category == requirement.category
                    && normalize_name(&model.relative_path) == normalize_name(requirement.file_name)
            }),
            available_in_repo: repo_names.contains(&normalize_name(requirement.file_name)),
        })
        .collect();
    enriched
}

// ---------------------------------------------------------------------------
// Compatibility engine (mirrors src/main/huggingface/compatibility.ts)
// ---------------------------------------------------------------------------

pub(crate) struct RuntimeCapabilities {
    pub connected: bool,
    pub comfy_version: Option<String>,
    pub node_classes: Option<HashSet<String>>,
}

pub(crate) struct CompatEvalInput<'a> {
    pub details: &'a HfRepoDetails,
    pub selected_paths: Vec<String>,
    pub hardware: &'a GpuStats,
    pub runtime: &'a RuntimeCapabilities,
    pub installed_models: &'a [ModelRecord],
    pub disk_free_bytes: Option<u64>,
    pub probe: Option<&'a SafetensorsProbe>,
}

fn is_main_model_file(file: &HfFile) -> bool {
    file.kind == "checkpoint" || file.kind == "diffusion_model"
}

fn resolve_probe_quantization(probe: Option<&SafetensorsProbe>) -> Option<String> {
    let probe = probe.filter(|probe| probe.ok)?;
    if probe.dtypes.get("F8_E4M3").copied().unwrap_or(0) > 0
        || probe.dtypes.get("F8_E5M2").copied().unwrap_or(0) > 0
    {
        return Some("FP8".to_string());
    }
    if probe.dtypes.get("BF16").copied().unwrap_or(0) > 0 {
        return Some("BF16".to_string());
    }
    if probe.dtypes.get("F16").copied().unwrap_or(0) > 0 {
        return Some("FP16".to_string());
    }
    if probe.dtypes.get("F32").copied().unwrap_or(0) > 0 {
        return Some("FP32".to_string());
    }
    None
}

pub(crate) fn category_for_selected_file(file: &HfFile, architecture: &str) -> String {
    match file.kind.as_str() {
        "vae" => "vae".to_string(),
        "text_encoder" => "text_encoder".to_string(),
        "lora" => "lora".to_string(),
        "diffusion_model" => "diffusion_model".to_string(),
        "checkpoint" if architecture == "wan_video" => "diffusion_model".to_string(),
        "checkpoint" => "checkpoint".to_string(),
        _ => "checkpoint".to_string(),
    }
}

fn duplicate_of_primary(primary: &HfFile, installed_models: &[ModelRecord]) -> Option<String> {
    let primary_name = normalize_name(&primary.path);
    for model in installed_models {
        if !model.installed {
            continue;
        }
        if let (Some(sha), Some(model_sha)) = (&primary.sha256, &model.sha256) {
            if !sha.is_empty() && !model_sha.is_empty() && model_sha.to_lowercase() == *sha {
                return Some(model.name.clone());
            }
        }
        if normalize_name(&model.relative_path) == primary_name
            && (primary.size_bytes == 0 || model.size_bytes.abs_diff(primary.size_bytes) <= 4096)
        {
            return Some(model.name.clone());
        }
    }
    None
}

fn status_from_checks(checks: &[HfCheck]) -> String {
    if checks.iter().any(|check| check.status == "fail") {
        return "INCOMPATIBLE".to_string();
    }
    if checks.iter().any(|check| check.status == "unknown") {
        return "UNKNOWN".to_string();
    }
    let relevant_warnings = checks.iter().any(|check| {
        check.status == "warn" && check.category != "duplicate" && check.category != "auth"
    });
    if relevant_warnings {
        "CONDITIONAL".to_string()
    } else {
        "COMPATIBLE".to_string()
    }
}

fn summary_for(status: &str, checks: &[HfCheck]) -> String {
    let pick = |wanted: &str, categories: Option<&[&str]>| -> Vec<String> {
        unique(
            checks
                .iter()
                .filter(|check| {
                    check.status == wanted
                        && match categories {
                            Some(categories) => categories.contains(&check.category.as_str()),
                            None => true,
                        }
                })
                .map(|check| check.title.clone())
                .collect(),
        )
    };
    match status {
        "INCOMPATIBLE" => pick("fail", None).join(" · "),
        "CONDITIONAL" => pick("warn", None).join(" · "),
        "UNKNOWN" => pick("unknown", None).join(" · "),
        _ => "Architecture, ComfyUI nodes, model components, hardware and disk all passed."
            .to_string(),
    }
}

pub(crate) fn evaluate_hugging_face_compatibility(
    input: CompatEvalInput<'_>,
) -> HfCompatibilityReport {
    let details = input.details;
    let hardware = input.hardware;
    let runtime = input.runtime;
    let installed_models = input.installed_models;
    let probe = input.probe;
    let mut checks: Vec<HfCheck> = Vec::new();
    let mut recommendations: Vec<String> = Vec::new();
    let mut blocking_reasons: Vec<String> = Vec::new();

    let selected_files: Vec<HfFile> = details
        .files
        .iter()
        .filter(|file| input.selected_paths.contains(&file.path))
        .cloned()
        .collect();
    let selected_weights: Vec<HfFile> = selected_files
        .iter()
        .filter(|file| {
            file.selectable
                || matches!(
                    file.kind.as_str(),
                    "diffusion_model" | "checkpoint" | "vae" | "text_encoder" | "lora"
                )
        })
        .cloned()
        .collect();
    let selected_main_weights: Vec<HfFile> = selected_weights
        .iter()
        .filter(|file| is_main_model_file(file))
        .cloned()
        .collect();
    let primary: Option<&HfFile> = selected_main_weights
        .iter()
        .find(|file| file.primary)
        .or(selected_main_weights.first())
        .or(None);
    let primary_path = primary.map(|file| file.path.as_str());

    let assessment = assess_hugging_face_architecture(
        &details.id,
        details.pipeline_tag.as_deref(),
        &details.tags,
        primary_path,
        if details.config.is_object() {
            Some(&details.config)
        } else {
            None
        },
        if details.model_index.is_object() {
            Some(&details.model_index)
        } else {
            None
        },
    );
    let template = workflow_by_id(assessment.workflow_id.as_deref());

    // --- Architecture / workflow support -----------------------------------
    if primary.is_none() {
        let only_companions = !selected_weights.is_empty();
        checks.push(HfCheck {
            id: "weights".into(),
            category: "metadata".into(),
            status: "fail".into(),
            title: if only_companions {
                "No main model file selected".into()
            } else {
                "No loadable model weight selected".into()
            },
            detail: if only_companions {
                "Select the main checkpoint or diffusion-model file, not only a VAE, text encoder, or LoRA.".into()
            } else {
                "This repository has no selectable single-file checkpoint or diffusion model. Select a file or use a ComfyUI repackaged repository.".into()
            },
        });
        blocking_reasons.push(if only_companions {
            "No main model weight file was selected.".into()
        } else {
            "No loadable model weight file was selected.".into()
        });
    } else if !assessment.runnable || template.is_none() {
        checks.push(HfCheck {
            id: "architecture".into(),
            category: "architecture".into(),
            status: "fail".into(),
            title: "No shipped Kirea workflow".into(),
            detail: assessment.reason.clone(),
        });
        blocking_reasons.push(assessment.reason.clone());
    } else if selected_main_weights.len() > 1 {
        checks.push(HfCheck {
            id: "architecture".into(),
            category: "architecture".into(),
            status: "fail".into(),
            title: "Multiple main model files selected".into(),
            detail: "Select exactly one checkpoint or diffusion-model file. Companion VAE/text-encoder files can be added alongside it, but Kirea cannot run two main weights in one download set.".into(),
        });
        blocking_reasons.push("More than one main model weight was selected.".into());
    } else {
        checks.push(HfCheck {
            id: "architecture".into(),
            category: "architecture".into(),
            status: "pass".into(),
            title: format!("Maps to {}", template.unwrap().name),
            detail: assessment.reason.clone(),
        });
    }

    // --- Weight format / loader compatibility --------------------------------
    if let Some(primary) = primary {
        let diffusers_path = is_diffusers_weight_path(&primary.path);
        let probe_format = probe
            .filter(|probe| probe.ok)
            .map(|probe| probe.native_format.as_str());
        if diffusers_path || probe_format == Some("diffusers") {
            checks.push(HfCheck {
                id: "format".into(),
                category: "loader".into(),
                status: "fail".into(),
                title: "Diffusers-format weights cannot be loaded".into(),
                detail: "This file is a Diffusers transformer or sharded pipeline. Kirea's UNETLoader and CheckpointLoaderSimple expect one ComfyUI-format checkpoint with native keys; they cannot assemble Diffusers components. Choose a ComfyUI repackaged single-file model.".into(),
            });
            blocking_reasons.push(
                "Kirea cannot load Diffusers-format weights with its shipped ComfyUI loaders."
                    .into(),
            );
        } else if probe_format == Some("unknown") && primary.format == "safetensors" {
            checks.push(HfCheck {
                id: "format".into(),
                category: "loader".into(),
                status: "warn".into(),
                title: "Weight key format was not recognized".into(),
                detail: "The safetensors header does not match Kirea's known ComfyUI key layouts. It may still load, but loader compatibility cannot be confirmed from the header.".into(),
            });
        }
    }

    // --- Quantization / loader support ---------------------------------------
    let unsupported_companion = selected_weights.iter().find(|file| {
        file.path != primary_path.unwrap_or("")
            && is_unsupported_hugging_face_quantization(
                file.quantization
                    .as_deref()
                    .filter(|quantization| !quantization.is_empty())
                    .or(if file.format == "gguf" {
                        Some("GGUF")
                    } else {
                        None
                    }),
            )
    });
    if let Some(companion) = unsupported_companion {
        checks.push(HfCheck {
            id: "quantization_companion".into(),
            category: "loader".into(),
            status: "fail".into(),
            title: "Unsupported companion quantization".into(),
            detail: format!(
                "{} is {}; the shipped VAE/text-encoder loaders expect safetensors.",
                companion.path,
                companion
                    .quantization
                    .clone()
                    .unwrap_or_else(|| "GGUF".to_string())
            ),
        });
        blocking_reasons
            .push("A selected companion file uses a loader Kirea does not ship.".into());
    }

    let quantization = primary.and_then(|primary| {
        primary
            .quantization
            .clone()
            .or_else(|| resolve_probe_quantization(probe))
    });
    if primary.is_some() {
        if is_unsupported_hugging_face_quantization(quantization.as_deref()) {
            checks.push(HfCheck {
                id: "quantization".into(),
                category: "loader".into(),
                status: "fail".into(),
                title: format!("Unsupported quantization: {}", quantization.clone().unwrap_or_default()),
                detail: "Kirea's shipped loaders do not use GGUF/INT quantized loader nodes for this architecture. Install a safetensors FP16/BF16/FP8 variant instead.".into(),
            });
            blocking_reasons.push(format!(
                "{} weights require a loader Kirea does not ship.",
                quantization.unwrap_or_default()
            ));
        } else if quantization.is_none() {
            checks.push(HfCheck {
                id: "quantization".into(),
                category: "loader".into(),
                status: "warn".into(),
                title: "Quantization could not be verified".into(),
                detail: "The filename and safetensors header did not identify a quantization. The model may still load, but memory estimates are less certain.".into(),
            });
        } else if quantization.as_deref() == Some("FP32") {
            checks.push(HfCheck {
                id: "quantization".into(),
                category: "loader".into(),
                status: "warn".into(),
                title: "FP32 weights".into(),
                detail: "FP32 weights load, but need substantially more VRAM and RAM than FP16."
                    .into(),
            });
        } else {
            checks.push(HfCheck {
                id: "quantization".into(),
                category: "loader".into(),
                status: "pass".into(),
                title: format!("{} weights", quantization.clone().unwrap_or_default()),
                detail: "The shipped safetensors loaders support this weight format.".into(),
            });
        }
    }

    // --- ComfyUI loader nodes -------------------------------------------------
    let mut missing_nodes: Vec<String> = Vec::new();
    if let Some(template) = template {
        let node_classes = if runtime.connected {
            runtime.node_classes.as_ref()
        } else {
            None
        };
        match node_classes {
            None => {
                checks.push(HfCheck {
                    id: "nodes".into(),
                    category: "loader".into(),
                    status: "unknown".into(),
                    title: "ComfyUI is not connected".into(),
                    detail: "Kirea could not inspect the live ComfyUI node registry. Connect the runtime to verify loader and video nodes before running.".into(),
                });
            }
            Some(node_classes) => {
                for node_class in template.required_nodes {
                    if !node_classes.contains(*node_class) {
                        missing_nodes.push(node_class.to_string());
                    }
                }
                if !missing_nodes.is_empty() {
                    checks.push(HfCheck {
                        id: "nodes".into(),
                        category: "loader".into(),
                        status: "fail".into(),
                        title: format!("Missing ComfyUI nodes: {}", missing_nodes.join(", ")),
                        detail: "These nodes must be provided by the installed ComfyUI version. Kirea never installs custom nodes automatically.".into(),
                    });
                    blocking_reasons.push(format!(
                        "ComfyUI is missing required nodes: {}.",
                        missing_nodes.join(", ")
                    ));
                } else {
                    checks.push(HfCheck {
                        id: "nodes".into(),
                        category: "loader".into(),
                        status: "pass".into(),
                        title: "All required ComfyUI nodes are present".into(),
                        detail: format!(
                            "Verified {} node classes on ComfyUI {}.",
                            template.required_nodes.len(),
                            runtime
                                .comfy_version
                                .clone()
                                .unwrap_or_else(|| "(version unknown)".to_string())
                        ),
                    });
                }
            }
        }
    }

    // --- Companion components --------------------------------------------------
    let mut missing_components: Vec<HfMissingComponent> = Vec::new();
    if let Some(template) = template {
        let selected_names: HashSet<String> = selected_files
            .iter()
            .map(|file| normalize_name(&file.path))
            .collect();
        for requirement in template.companions {
            let installed = installed_models.iter().any(|model| {
                model.category == requirement.category
                    && normalize_name(&model.relative_path) == normalize_name(requirement.file_name)
            });
            let selected = selected_names.contains(&normalize_name(requirement.file_name));
            if !installed && !selected {
                missing_components.push(HfMissingComponent {
                    category: requirement.category.to_string(),
                    file_name: requirement.file_name.to_string(),
                    label: requirement.label.to_string(),
                    approx_size_gb: requirement.approx_size_gb,
                });
            }
        }
        if !missing_components.is_empty() {
            let count = missing_components.len();
            checks.push(HfCheck {
                id: "components".into(),
                category: "dependencies".into(),
                status: "warn".into(),
                title: format!(
                    "{count} required component{} missing",
                    if count == 1 { "" } else { "s" }
                ),
                detail: missing_components
                    .iter()
                    .map(|component| format!("{} ({})", component.label, component.file_name))
                    .collect::<Vec<_>>()
                    .join(" · "),
            });
            recommendations.push(format!(
                "Install the required companion files before generating: {}.",
                missing_components
                    .iter()
                    .map(|component| component.file_name.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        } else {
            let total = template.companions.len();
            checks.push(HfCheck {
                id: "components".into(),
                category: "dependencies".into(),
                status: "pass".into(),
                title: "All required model components are available".into(),
                detail: format!(
                    "{total} companion component{} installed or selected.",
                    if total == 1 { "" } else { "s" }
                ),
            });
        }
    }

    // --- Hardware ---------------------------------------------------------------
    let vram_total_mb = hardware.vram_total_mb;
    let vram_free_mb = hardware.vram_free_mb;
    let ram_total_mb = hardware.system_ram_total_mb;
    let ram_free_mb = hardware.system_ram_free_mb;

    if !hardware.available || vram_total_mb == 0 {
        checks.push(HfCheck {
            id: "gpu".into(),
            category: "hardware".into(),
            status: "fail".into(),
            title: "No compatible GPU detected".into(),
            detail: "Kirea could not detect an NVIDIA GPU with VRAM. Video workflows are not viable on CPU-only execution.".into(),
        });
        blocking_reasons.push("No NVIDIA GPU was detected.".into());
    } else if let Some(template) = template {
        if vram_total_mb < template.min_vram_mb {
            checks.push(HfCheck {
                id: "vram".into(),
                category: "hardware".into(),
                status: "fail".into(),
                title: format!(
                    "VRAM below workflow minimum ({} GB < {} GB)",
                    js_round(vram_total_mb as f64 / 1024.0) as i64,
                    js_round(template.min_vram_mb as f64 / 1024.0) as i64
                ),
                detail: format!(
                    "Kirea's {} graph does not expose CPU offloading controls, so this workflow cannot be claimed as viable on this GPU.",
                    template.name
                ),
            });
            blocking_reasons.push("Total VRAM is below the workflow minimum.".into());
        } else if vram_total_mb < template.recommended_vram_mb {
            checks.push(HfCheck {
                id: "vram".into(),
                category: "hardware".into(),
                status: "warn".into(),
                title: "VRAM is at the workflow minimum".into(),
                detail: format!(
                    "Detected {} GB; recommended is {} GB. Use the lightest preset and one active job.",
                    js_round(vram_total_mb as f64 / 1024.0) as i64,
                    js_round(template.recommended_vram_mb as f64 / 1024.0) as i64
                ),
            });
            recommendations.push(
                "Use the lightest validated resolution and frame count for this workflow.".into(),
            );
        } else {
            checks.push(HfCheck {
                id: "vram".into(),
                category: "hardware".into(),
                status: "pass".into(),
                title: "VRAM meets the recommended target".into(),
                detail: format!(
                    "Detected {} GB; recommended {} GB.",
                    js_round(vram_total_mb as f64 / 1024.0) as i64,
                    js_round(template.recommended_vram_mb as f64 / 1024.0) as i64
                ),
            });
        }
        if vram_free_mb > 0 && vram_free_mb < template.min_vram_mb {
            checks.push(HfCheck {
                id: "vram_free".into(),
                category: "hardware".into(),
                status: "warn".into(),
                title: "Free VRAM is currently low".into(),
                detail: format!(
                    "Only {} GB is free right now. Close other GPU applications before generating.",
                    js_to_fixed(vram_free_mb as f64 / 1024.0, 1)
                ),
            });
        }
    }

    if let Some(template) = template {
        if ram_total_mb > 0 {
            let weight_gb = primary
                .map(|file| file.size_bytes as f64 / GIB)
                .unwrap_or(0.0);
            let companion_gb = template
                .companions
                .iter()
                .map(|component| component.approx_size_gb)
                .chain(std::iter::once(0.0))
                .fold(f64::NEG_INFINITY, f64::max);
            let estimated_ram_gb = js_round((weight_gb + companion_gb + 6.0) * 10.0) / 10.0;
            if (ram_total_mb as f64 / 1024.0) < estimated_ram_gb {
                checks.push(HfCheck {
                    id: "ram".into(),
                    category: "hardware".into(),
                    status: "warn".into(),
                    title: "System RAM may be tight".into(),
                    detail: format!(
                        "Estimated need is about {} GB (rough estimate); detected {} GB total, {} GB free. ComfyUI may use memory mapping and swap.",
                        estimated_ram_gb,
                        js_to_fixed(ram_total_mb as f64 / 1024.0, 1),
                        js_to_fixed(ram_free_mb as f64 / 1024.0, 1)
                    ),
                });
            } else {
                checks.push(HfCheck {
                    id: "ram".into(),
                    category: "hardware".into(),
                    status: "pass".into(),
                    title: "System RAM is sufficient".into(),
                    detail: format!(
                        "Estimated need about {} GB (rough estimate); detected {} GB.",
                        estimated_ram_gb,
                        js_to_fixed(ram_total_mb as f64 / 1024.0, 1)
                    ),
                });
            }
        }
    }

    // --- Disk -------------------------------------------------------------------
    let download_bytes: u64 = selected_files.iter().map(|file| file.size_bytes).sum();
    let required_free_bytes = ((download_bytes as f64) * 1.05).ceil() as u64;
    match input.disk_free_bytes {
        None => checks.push(HfCheck {
            id: "disk".into(),
            category: "disk".into(),
            status: "unknown".into(),
            title: "Disk space could not be verified".into(),
            detail: "Kirea could not read free space for the active ComfyUI models drive.".into(),
        }),
        Some(disk_free_bytes) if disk_free_bytes < required_free_bytes => {
            checks.push(HfCheck {
                id: "disk".into(),
                category: "disk".into(),
                status: "fail".into(),
                title: "Insufficient free disk space".into(),
                detail: format!(
                    "Needs about {} GB with temporary headroom; {} GB free.",
                    js_to_fixed(required_free_bytes as f64 / GIB, 2),
                    js_to_fixed(disk_free_bytes as f64 / GIB, 2)
                ),
            });
            blocking_reasons.push("Not enough free disk space for the selected files.".into());
        }
        Some(disk_free_bytes) => {
            let headroom = disk_free_bytes.saturating_sub(required_free_bytes);
            let tight = (headroom as f64) < 2.0 * GIB;
            checks.push(HfCheck {
                id: "disk".into(),
                category: "disk".into(),
                status: if tight { "warn" } else { "pass" }.to_string(),
                title: if tight {
                    "Disk headroom is tight".to_string()
                } else {
                    "Disk space is sufficient".to_string()
                },
                detail: format!(
                    "Download needs about {} GB; {} GB free.",
                    js_to_fixed(required_free_bytes as f64 / GIB, 2),
                    js_to_fixed(disk_free_bytes as f64 / GIB, 2)
                ),
            });
        }
    }

    // --- Duplicate ---------------------------------------------------------------
    let duplicate = primary.and_then(|primary| duplicate_of_primary(primary, installed_models));
    if let Some(duplicate_name) = &duplicate {
        checks.push(HfCheck {
            id: "duplicate".into(),
            category: "duplicate".into(),
            status: "warn".into(),
            title: format!("Already installed as {duplicate_name}"),
            detail: "A matching file or SHA-256 is already in the Kirea model library. Normal download is blocked; use an explicit override to re-download.".into(),
        });
        recommendations
            .push("Use the installed copy, or explicitly override to re-download.".into());
    } else {
        checks.push(HfCheck {
            id: "duplicate".into(),
            category: "duplicate".into(),
            status: "pass".into(),
            title: "No duplicate detected".into(),
            detail: "No installed model matched the selected file by SHA-256 or filename and size."
                .into(),
        });
    }

    // --- Metadata / gated access --------------------------------------------------
    let has_config = details.config.is_object();
    let has_model_index = details.model_index.is_object();
    let probe_ok = probe.map(|probe| probe.ok).unwrap_or(false);
    if !has_config && !has_model_index && !probe_ok {
        checks.push(HfCheck {
            id: "metadata".into(),
            category: "metadata".into(),
            status: "warn".into(),
            title: "Repository metadata is limited".into(),
            detail: "No config, model_index, or safetensors header was available. Classification is based on repository tags and filenames.".into(),
        });
    } else {
        checks.push(HfCheck {
            id: "metadata".into(),
            category: "metadata".into(),
            status: "pass".into(),
            title: "Repository metadata inspected".into(),
            detail: if probe_ok {
                format!(
                    "Safetensors header read without downloading weights ({} tensors).",
                    probe.map(|probe| probe.tensor_count).unwrap_or(0)
                )
            } else {
                "Configuration files were inspected.".to_string()
            },
        });
    }

    if details.gated.is_truthy() {
        checks.push(HfCheck {
            id: "auth".into(),
            category: "auth".into(),
            status: "warn".into(),
            title: "Gated repository".into(),
            detail: "This repository requires a Hugging Face token with access granted on the repository page. Kirea stores the token with OS encryption and never logs it.".into(),
        });
    }

    let status = status_from_checks(&checks);
    let summary = summary_for(&status, &checks);
    let estimated_peak_vram_mb = match (primary, template) {
        (Some(primary), Some(template)) => js_round(
            ((primary.size_bytes as f64 / GIB
                + template
                    .companions
                    .iter()
                    .map(|component| component.approx_size_gb)
                    .chain(std::iter::once(0.0))
                    .fold(f64::NEG_INFINITY, f64::max))
                * 1024.0
                * 0.7)
                + 1536.0,
        ) as u64,
        _ => 0,
    };
    let estimated_ram_gb = match (primary, template) {
        (Some(primary), Some(template)) => {
            js_round(
                (primary.size_bytes as f64 / GIB
                    + template
                        .companions
                        .iter()
                        .map(|component| component.approx_size_gb)
                        .chain(std::iter::once(0.0))
                        .fold(f64::NEG_INFINITY, f64::max)
                    + 6.0)
                    * 10.0,
            ) / 10.0
        }
        _ => 0.0,
    };

    HfCompatibilityReport {
        status,
        summary,
        checks,
        architecture: assessment.architecture,
        workflow_id: assessment.workflow_id.clone(),
        workflow_name: template
            .map(|template| template.name.to_string())
            .or_else(|| {
                workflow_label_for_id(assessment.workflow_id.as_deref()).map(str::to_string)
            }),
        detected: HfDetected {
            gpu_name: hardware.name.clone(),
            vram_total_mb,
            vram_free_mb,
            system_ram_total_mb: ram_total_mb,
            system_ram_free_mb: ram_free_mb,
            disk_free_gb: input
                .disk_free_bytes
                .map(|bytes| js_round((bytes as f64 / GIB) * 100.0) / 100.0),
            comfy_version: runtime.comfy_version.clone(),
            runtime_connected: runtime.connected,
        },
        requirements: HfRequirements {
            workflow_id: assessment.workflow_id.clone(),
            workflow_name: template.map(|template| template.name.to_string()),
            min_vram_mb: template.map(|template| template.min_vram_mb).unwrap_or(0),
            recommended_vram_mb: template
                .map(|template| template.recommended_vram_mb)
                .unwrap_or(0),
            estimated_peak_vram_mb,
            estimated_ram_gb,
            download_bytes,
            required_free_bytes,
            suggested_preset: template.map(|template| HfSuggestedPreset {
                width: template.first_preset.0,
                height: template.first_preset.1,
                frame_count: template.default_frame_count,
            }),
        },
        selected_files,
        missing_components,
        missing_nodes,
        recommendations: unique(recommendations),
        blocking_reasons: unique(blocking_reasons),
        duplicate_of: duplicate,
        evaluated_at: crate::download_manager::chrono_now(),
    }
}

// ---------------------------------------------------------------------------
// Process-local caches (mirrors the Electron HuggingFaceService caches)
// ---------------------------------------------------------------------------

struct Timed<T> {
    at: Instant,
    value: T,
}

fn repo_cache() -> &'static Mutex<HashMap<String, Timed<HfRepoDetails>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Timed<HfRepoDetails>>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn probe_cache() -> &'static Mutex<HashMap<String, Timed<SafetensorsProbe>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Timed<SafetensorsProbe>>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn node_cache() -> &'static Mutex<Option<Timed<std::sync::Arc<RuntimeCapabilitiesArc>>>> {
    static CACHE: OnceLock<Mutex<Option<Timed<std::sync::Arc<RuntimeCapabilitiesArc>>>>> =
        OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// Cache-friendly owned variant of RuntimeCapabilities.
pub(crate) struct RuntimeCapabilitiesArc {
    pub connected: bool,
    pub comfy_version: Option<String>,
    pub node_classes: Option<HashSet<String>>,
}

impl From<&RuntimeCapabilitiesArc> for RuntimeCapabilities {
    fn from(value: &RuntimeCapabilitiesArc) -> Self {
        RuntimeCapabilities {
            connected: value.connected,
            comfy_version: value.comfy_version.clone(),
            node_classes: value.node_classes.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// Command context helpers
// ---------------------------------------------------------------------------

pub(crate) fn hf_token_for(_app: &tauri::AppHandle) -> Option<String> {
    let user_data_dir = crate::resolve_legacy_user_data_dir().ok()?;
    let credentials = crate::credential_store::CredentialStore::new(user_data_dir);
    credentials
        .get(CredentialKind::HuggingFace)
        .ok()
        .flatten()
        .map(|secret| secret.expose_secret().to_string())
}

fn installed_models() -> Vec<ModelRecord> {
    crate::model_vault::open_vault_db()
        .ok()
        .and_then(|connection| crate::model_vault::list_models_from_db(&connection, None).ok())
        .unwrap_or_default()
}

fn category_folder(category: &str) -> &'static str {
    match category {
        "checkpoint" => "checkpoints",
        "lora" => "loras",
        "vae" => "vae",
        "embedding" => "embeddings",
        "controlnet" => "controlnet",
        "upscale" => "upscale_models",
        "diffusion_model" => "diffusion_models",
        "text_encoder" => "text_encoders",
        _ => "checkpoints",
    }
}

pub(crate) fn hugging_face_task_id(repo_id: &str, revision: &str, file_path: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(format!("{repo_id}@{revision}:{file_path}").as_bytes());
    let digest = hasher.finalize();
    let hex = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("hf_{}", &hex[..12])
}

fn sidecar_target_path(target_path: &Path) -> PathBuf {
    let file_name = target_path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    let stem = match file_name.rfind('.') {
        Some(idx) if idx > 0 => &file_name[..idx],
        _ => &file_name,
    };
    target_path.with_file_name(format!("{stem}.hf.json"))
}

pub(crate) fn build_sidecar_payload(
    details: &HfRepoDetails,
    file: &HfFile,
    downloaded_at: &str,
) -> Value {
    let mut payload = Map::new();
    payload.insert("source".into(), json!("huggingface"));
    payload.insert("repo_id".into(), json!(details.id));
    payload.insert("revision".into(), json!(details.revision));
    payload.insert("file_path".into(), json!(file.path));
    payload.insert(
        "sha256".into(),
        file.sha256
            .clone()
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    payload.insert(
        "license".into(),
        details
            .license
            .clone()
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    payload.insert(
        "pipeline_tag".into(),
        details
            .pipeline_tag
            .clone()
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    payload.insert("architecture".into(), json!(details.architecture));
    payload.insert("base_model".into(), json!(details.architecture_label));
    payload.insert(
        "description".into(),
        details
            .description
            .clone()
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    payload.insert("modelUrl".into(), json!(hugging_face_repo_url(&details.id)));
    payload.insert("downloadedAt".into(), json!(downloaded_at));
    Value::Object(payload)
}

pub(crate) fn sidecar_json_string(payload: &Value) -> String {
    // Key order must follow the Electron sidecar exactly; serde_json maps sort
    // keys, so build the document from an ordered field list instead.
    let ordered: &[&str] = &[
        "source",
        "repo_id",
        "revision",
        "file_path",
        "sha256",
        "license",
        "pipeline_tag",
        "architecture",
        "base_model",
        "description",
        "modelUrl",
        "downloadedAt",
    ];
    let object = payload.as_object().expect("sidecar payload is an object");
    let mut lines = Vec::new();
    for key in ordered {
        let value = object.get(*key).cloned().unwrap_or(Value::Null);
        lines.push(format!(
            "  {}: {}",
            json_to_string_key(key),
            serde_json::to_string(&value).unwrap_or("null".into())
        ));
    }
    format!("{{\n{}\n}}", lines.join(",\n"))
}

fn json_to_string_key(key: &str) -> String {
    serde_json::to_string(key).unwrap_or_else(|_| format!("\"{key}\""))
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub(crate) async fn search_huggingface_models(
    app: tauri::AppHandle,
    query: HfSearchInput,
) -> Result<HfSearchResult, String> {
    let token = hf_token_for(&app);
    let client = build_download_client(Some(Duration::from_secs(25)))?;
    search_models(&client, token.as_deref(), &query).await
}

async fn get_repo_cached(
    app: &tauri::AppHandle,
    settings: &AppSettings,
    repo_id_raw: &str,
    revision_raw: Option<&str>,
) -> Result<HfRepoDetails, String> {
    let repo_id = normalize_hugging_face_repo_id(repo_id_raw).ok_or_else(|| {
        "Enter a Hugging Face repository ID or URL such as 'Wan-AI/Wan2.1-T2V-1.3B'.".to_string()
    })?;
    let revision = normalize_revision(revision_raw);
    // The Electron cache key uses the raw `revision ?? "main"` value, not the
    // fetch-normalized revision.
    let key = format!("{repo_id}@{}", revision_raw.unwrap_or("main"));
    if let Some(cached) = repo_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
    {
        if cached.at.elapsed().as_secs() < REPO_CACHE_TTL_SECS {
            return Ok(cached.value.clone());
        }
    }
    let _ = settings;
    let token = hf_token_for(app);
    let client = build_download_client(Some(Duration::from_secs(25)))?;
    let details = get_repo_details(&client, token.as_deref(), &repo_id, &revision).await?;
    let models = installed_models();
    let enriched = enrich_hugging_face_repo(&details, &models);
    repo_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            key,
            Timed {
                at: Instant::now(),
                value: enriched.clone(),
            },
        );
    Ok(enriched)
}

#[tauri::command]
pub(crate) async fn get_huggingface_repo(
    app: tauri::AppHandle,
    repo_id: String,
    revision: Option<String>,
) -> Result<HfRepoDetails, String> {
    let (store, defaults, _) = crate::settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    get_repo_cached(&app, &settings, &repo_id, revision.as_deref()).await
}

async fn cached_probe(
    app: &tauri::AppHandle,
    details: &HfRepoDetails,
    file_path: &str,
) -> Option<SafetensorsProbe> {
    let key = format!("{}@{}:{file_path}", details.id, details.revision);
    if let Some(cached) = probe_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
    {
        if cached.at.elapsed().as_secs() < PROBE_CACHE_TTL_SECS {
            return Some(cached.value.clone());
        }
    }
    let token = hf_token_for(app);
    let client = build_download_client(Some(Duration::from_secs(25))).ok()?;
    let probe = probe_safetensors(
        &client,
        &details.id,
        &details.revision,
        file_path,
        token.as_deref(),
    )
    .await;
    probe_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            key,
            Timed {
                at: Instant::now(),
                value: probe.clone(),
            },
        );
    Some(probe)
}

async fn runtime_capabilities(settings: &AppSettings, force: bool) -> RuntimeCapabilities {
    if !force {
        if let Some(cached) = node_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            if cached.at.elapsed().as_secs() < NODE_CACHE_TTL_SECS {
                return RuntimeCapabilities::from(&*cached.value);
            }
        }
    }
    let client = match ComfyApiClient::new(&settings.comfy_host, settings.comfy_port) {
        Ok(client) => client,
        Err(_) => {
            return RuntimeCapabilities {
                connected: false,
                comfy_version: None,
                node_classes: None,
            }
        }
    };
    let system_stats = client.get_system_stats().await;
    let Ok(system_stats) = system_stats else {
        return RuntimeCapabilities {
            connected: false,
            comfy_version: None,
            node_classes: None,
        };
    };
    let comfy_version = system_stats.comfy_version.clone();
    match client.list_node_classes().await {
        Ok(nodes) => {
            let capabilities = RuntimeCapabilitiesArc {
                connected: true,
                comfy_version,
                node_classes: Some(nodes),
            };
            *node_cache().lock().unwrap_or_else(|e| e.into_inner()) = Some(Timed {
                at: Instant::now(),
                value: std::sync::Arc::new(capabilities),
            });
            RuntimeCapabilities::from(
                node_cache()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_ref()
                    .expect("just cached")
                    .value
                    .as_ref(),
            )
        }
        Err(_) => RuntimeCapabilities {
            connected: true,
            comfy_version,
            node_classes: None,
        },
    }
}

fn resolve_disk_free_bytes(hardware: &GpuStats, models_root: &Path) -> Option<u64> {
    let (drive_root, _) = drive_root_key(models_root);
    let free_gb = hardware.disk_free_gb.get(&drive_root).copied()?;
    if !free_gb.is_finite() {
        return None;
    }
    Some((free_gb * GIB) as u64)
}

async fn run_compatibility_check(
    app: &tauri::AppHandle,
    settings: &AppSettings,
    repo_id_raw: &str,
    revision_raw: Option<&str>,
    selected_paths: &[String],
    force_refresh: bool,
) -> Result<(HfRepoDetails, HfCompatibilityReport), String> {
    let details = get_repo_cached(app, settings, repo_id_raw, revision_raw).await?;
    let mut deduped: Vec<String> = Vec::new();
    for path in selected_paths {
        if !deduped.contains(path) {
            deduped.push(path.clone());
        }
    }
    if deduped.is_empty() {
        return Err("Select at least one file to evaluate.".to_string());
    }
    let selected_files: Vec<&HfFile> = details
        .files
        .iter()
        .filter(|file| deduped.contains(&file.path))
        .collect();
    if selected_files.len() != deduped.len() {
        return Err(
            "One or more selected files do not exist in this Hugging Face repository.".to_string(),
        );
    }
    if selected_files
        .iter()
        .any(|file| !is_hugging_face_weight_file(&file.path))
    {
        return Err(
            "Only model weight files can be selected for download or compatibility.".to_string(),
        );
    }
    let primary = selected_files
        .iter()
        .find(|file| file.primary && is_main_model_file(file))
        .or_else(|| selected_files.iter().find(|file| is_main_model_file(file)));
    let probe = match primary {
        Some(file) if file.format == "safetensors" => cached_probe(app, &details, &file.path).await,
        _ => None,
    };

    let user_data_dir = crate::resolve_legacy_user_data_dir()?;
    let models_root = resolve_civitai_models_root(settings, &user_data_dir.join("models"));
    let hardware = crate::hardware_stats::detect_hardware_stats(&[
        settings.output_directory.clone(),
        settings.download_directory.clone(),
        settings.external_comfy_path.clone(),
        settings.managed_comfy_path.clone(),
        models_root.to_string_lossy().to_string(),
    ])
    .await;
    let runtime = runtime_capabilities(settings, force_refresh).await;
    let disk_free_bytes = resolve_disk_free_bytes(&hardware, &models_root);
    let installed_models = installed_models();

    let report = evaluate_hugging_face_compatibility(CompatEvalInput {
        details: &details,
        selected_paths: deduped,
        hardware: &hardware,
        runtime: &runtime,
        installed_models: &installed_models,
        disk_free_bytes,
        probe: probe.as_ref(),
    });
    Ok((details, report))
}

#[tauri::command]
pub(crate) async fn check_huggingface_compatibility(
    app: tauri::AppHandle,
    request: HfCompatibilityInput,
) -> Result<HfCompatibilityReport, String> {
    let (store, defaults, _) = crate::settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let (_details, report) = run_compatibility_check(
        &app,
        &settings,
        &request.repo_id,
        request.revision.as_deref(),
        &request.selected_paths,
        false,
    )
    .await?;
    Ok(report)
}

#[tauri::command]
pub(crate) async fn start_huggingface_downloads(
    app: tauri::AppHandle,
    manager: tauri::State<'_, DownloadManager>,
    request: HfStartInput,
) -> Result<Vec<DownloadTask>, String> {
    let (store, defaults, _) = crate::settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let selected_paths: Vec<String> = request.files.iter().map(|file| file.path.clone()).collect();
    let (details, report) = run_compatibility_check(
        &app,
        &settings,
        &request.repo_id,
        request.revision.as_deref(),
        &selected_paths,
        true,
    )
    .await?;

    if report.status == "INCOMPATIBLE" {
        return Err(format!(
            "Cannot download: {}",
            if report.blocking_reasons.is_empty() {
                report.summary.clone()
            } else {
                report.blocking_reasons.join(" ")
            }
        ));
    }
    if report.status == "CONDITIONAL" && request.acknowledge_conditional != Some(true) {
        return Err(
            "This download is conditional. Review and acknowledge the compatibility limitations first."
                .to_string(),
        );
    }
    if report.status == "UNKNOWN" && request.override_flag != Some(true) {
        return Err(
            "Compatibility could not be verified. Explicitly acknowledge the unverified state before downloading."
                .to_string(),
        );
    }
    if let Some(duplicate) = &report.duplicate_of {
        if request.override_flag != Some(true) {
            return Err(format!(
                "This file is already installed as '{duplicate}'. Use the installed copy or explicitly override."
            ));
        }
    }

    let user_data_dir = crate::resolve_legacy_user_data_dir()?;
    let models_root = resolve_civitai_models_root(&settings, &user_data_dir.join("models"));

    struct Plan {
        file: HfFile,
        derived_category: String,
        file_name: String,
        target_path: PathBuf,
    }
    let mut plans: Vec<Plan> = Vec::new();
    for requested in &request.files {
        let file = details
            .files
            .iter()
            .find(|candidate| candidate.path == requested.path)
            .ok_or_else(|| {
                format!(
                    "Repository file '{}' is no longer available.",
                    requested.path
                )
            })?;
        if !is_hugging_face_weight_file(&file.path) {
            return Err(format!("'{}' is not a model weight file.", file.path));
        }
        let derived_category = category_for_selected_file(file, &report.architecture);
        if derived_category != requested.category {
            return Err(format!(
                "File '{}' must be installed as '{derived_category}', not '{}'.",
                file.path, requested.category
            ));
        }
        let fallback = format!("{}.safetensors", details.id.replace(['/', '\\'], "-"));
        let file_name = sanitize_model_file_name(Some(&path_basename(&file.path)), &fallback);
        let target_path = models_root
            .join(category_folder(&derived_category))
            .join(&file_name);
        if target_path.exists() {
            let existing_bytes = std::fs::metadata(&target_path)
                .map(|meta| meta.len())
                .unwrap_or(0);
            if existing_bytes > 0 {
                return Err(format!(
                    "A file already exists at '{}'. Kirea will not overwrite an installed model; use it or move it out of the models folder first.",
                    target_path.to_string_lossy()
                ));
            }
            let _ = std::fs::remove_file(&target_path);
        }
        plans.push(Plan {
            file: file.clone(),
            derived_category,
            file_name,
            target_path,
        });
    }

    let mut tasks: Vec<DownloadTask> = Vec::new();
    for plan in plans {
        let task_id = hugging_face_task_id(&details.id, &details.revision, &plan.file.path);
        let sidecar_path = sidecar_target_path(&plan.target_path);
        let payload =
            build_sidecar_payload(&details, &plan.file, &crate::download_manager::chrono_now());
        if let Some(parent) = sidecar_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("Could not create the model directory: {error}"))?;
        }
        write_file_atomic(&sidecar_path, sidecar_json_string(&payload).as_bytes())
            .await
            .map_err(|error| format!("Could not write the Hugging Face sidecar: {error}"))?;
        let input = StartDownloadInput {
            id: Some(task_id),
            kind: "model".to_string(),
            title: format!("{} · {}", details.id, plan.file_name),
            url: hugging_face_resolve_url(&details.id, &details.revision, &plan.file.path),
            target_path: plan.target_path.to_string_lossy().to_string(),
            category: Some(plan.derived_category),
            source_name: Some("huggingface".to_string()),
            license_name: Some(
                details
                    .license
                    .clone()
                    .unwrap_or_else(|| "Unknown".to_string()),
            ),
            expected_sha256: plan.file.sha256.clone(),
            expected_bytes: (plan.file.size_bytes > 0).then_some(plan.file.size_bytes),
            extract_to_dir: None,
        };
        match manager.start_download(input).await {
            Ok(task) => tasks.push(task),
            Err(error) => {
                let _ = std::fs::remove_file(&sidecar_path);
                return Err(if tasks.is_empty() {
                    error
                } else {
                    format!(
                        "{error} {} download(s) were already started and will continue.",
                        tasks.len()
                    )
                });
            }
        }
    }
    Ok(tasks)
}

#[cfg(test)]
mod tests {
    use super::{
        detect_hugging_face_quantization, hugging_face_task_id, is_ltx_next_gen,
        is_safe_repo_file_path, js_to_fixed, normalize_hugging_face_repo_id,
    };

    #[test]
    fn task_id_matches_electron_sha1_prefix() {
        assert_eq!(
            hugging_face_task_id(
                "Wan-AI/Wan2.1-T2V-1.3B",
                "main",
                "wan2.1_t2v_1.3b.safetensors"
            ),
            "hf_b7d1dc00269f"
        );
    }

    #[test]
    fn repo_id_normalization_mirrors_electron() {
        assert_eq!(
            normalize_hugging_face_repo_id("https://huggingface.co/Wan-AI/Wan2.1-T2V-1.3B")
                .as_deref(),
            Some("Wan-AI/Wan2.1-T2V-1.3B")
        );
        assert_eq!(
            normalize_hugging_face_repo_id("  Lightricks/LTX-Video/  ").as_deref(),
            Some("Lightricks/LTX-Video")
        );
        assert_eq!(normalize_hugging_face_repo_id("not a repo"), None);
        assert_eq!(normalize_hugging_face_repo_id("single"), None);
        assert_eq!(
            normalize_hugging_face_repo_id("https://example.com/a/b"),
            None
        );
    }

    #[test]
    fn quantization_uses_leftmost_alternation_match() {
        assert_eq!(
            detect_hugging_face_quantization("flux-nvfp4-fp4.safetensors").as_deref(),
            Some("NVFP4")
        );
        assert_eq!(
            detect_hugging_face_quantization("model-fp4.safetensors").as_deref(),
            Some("FP4")
        );
        assert_eq!(
            detect_hugging_face_quantization("weights-q5_k_m.gguf").as_deref(),
            Some("Q5_K_M")
        );
        assert_eq!(
            detect_hugging_face_quantization("anything.gguf").as_deref(),
            Some("GGUF")
        );
        assert_eq!(
            detect_hugging_face_quantization("plain.safetensors").as_deref(),
            None
        );
    }

    #[test]
    fn ltx_next_gen_detects_negative_lookahead() {
        assert!(is_ltx_next_gen("ltx-2-19b-distilled"));
        assert!(is_ltx_next_gen("ltx2"));
        assert!(is_ltx_next_gen("ltx-2.3-dev"));
        assert!(!is_ltx_next_gen("ltx-23"));
        assert!(!is_ltx_next_gen("ltxv"));
    }

    #[test]
    fn js_to_fixed_matches_v8_tofixed_for_ported_values() {
        assert_eq!(js_to_fixed(0.25, 1), "0.3");
        assert_eq!(js_to_fixed(2.675, 2), "2.67");
        assert_eq!(js_to_fixed(0.125, 2), "0.13");
        assert_eq!(js_to_fixed(10.0, 2), "10.00");
        assert_eq!(js_to_fixed(0.0, 1), "0.0");
        assert_eq!(js_to_fixed(-0.001, 2), "-0.00");
    }

    #[test]
    fn safe_repo_file_path_rules() {
        assert!(is_safe_repo_file_path("models/x.safetensors"));
        assert!(!is_safe_repo_file_path("../x.safetensors"));
        assert!(!is_safe_repo_file_path("a\\b"));
        assert!(!is_safe_repo_file_path("/abs"));
        assert!(!is_safe_repo_file_path(""));
    }

    #[test]
    fn requirements_and_detected_use_capitalised_unit_names() {
        let requirements = super::HfRequirements {
            workflow_id: Some("t2v_wan21_1_3b".into()),
            workflow_name: None,
            min_vram_mb: 8192,
            recommended_vram_mb: 12288,
            estimated_peak_vram_mb: 8262,
            estimated_ram_gb: 15.4,
            download_bytes: 1,
            required_free_bytes: 2,
            suggested_preset: None,
        };
        let json = serde_json::to_string(&requirements).unwrap();
        for key in [
            "\"minVramMB\"",
            "\"recommendedVramMB\"",
            "\"estimatedPeakVramMB\"",
            "\"estimatedRamGB\"",
        ] {
            assert!(json.contains(key), "missing {key} in {json}");
        }
        let detected = super::HfDetected {
            gpu_name: "GPU".into(),
            vram_total_mb: 1,
            vram_free_mb: 2,
            system_ram_total_mb: 3,
            system_ram_free_mb: 4,
            disk_free_gb: Some(5.0),
            comfy_version: None,
            runtime_connected: false,
        };
        let json = serde_json::to_string(&detected).unwrap();
        for key in [
            "\"vramTotalMB\"",
            "\"vramFreeMB\"",
            "\"systemRamTotalMB\"",
            "\"systemRamFreeMB\"",
            "\"diskFreeGB\"",
        ] {
            assert!(json.contains(key), "missing {key} in {json}");
        }
        let component = super::HfRequiredComponent {
            category: "vae".into(),
            file_name: "v.safetensors".into(),
            label: "VAE".into(),
            approx_size_gb: 0.25,
            installed: false,
            available_in_repo: true,
        };
        let json = serde_json::to_string(&component).unwrap();
        assert!(json.contains("\"approxSizeGB\""), "{json}");
        let missing = super::HfMissingComponent {
            category: "vae".into(),
            file_name: "v.safetensors".into(),
            label: "VAE".into(),
            approx_size_gb: 0.25,
        };
        let json = serde_json::to_string(&missing).unwrap();
        assert!(json.contains("\"approxSizeGB\""), "{json}");
    }
}
