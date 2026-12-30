use candle_core::quantized::gguf_file;
use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::generation::{LogitsProcessor, Sampling};
use candle_transformers::models::bert::{BertModel, Config as BertConfig};
use candle_transformers::models::quantized_qwen2::ModelWeights as Qwen2Weights;
use candle_transformers::models::quantized_qwen3::ModelWeights as Qwen3Weights;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::State;
use tokenizers::Tokenizer;
use url::Url;

const DEFAULT_OLLAMA_ENDPOINT: &str = "http://127.0.0.1:11434";
const DEFAULT_IDLE_UNLOAD_SECONDS: u64 = 120;
const PROBE_TIMEOUT: Duration = Duration::from_millis(800);
const SEMANTIC_FLOOR: f32 = 0.18;
const SEMANTIC_HINT_FLOOR: f32 = 0.36;
const LLM_TAG_RELEVANCE_FLOOR: f32 = 0.05;
const MMR_LAMBDA: f32 = 0.70;
const CACHE_MAGIC: &[u8; 8] = b"KIRVEC02";

struct PackFileSpec {
    rel_path: &'static str,
    url: &'static str,
    size_bytes: u64,
    sha256: &'static str,
}

struct ModelPackSpec {
    id: &'static str,
    name: &'static str,
    role: &'static str,
    license: &'static str,
    source_repo: &'static str,
    default_pack: bool,
    files: &'static [PackFileSpec],
}

const MINILM_FILES: &[PackFileSpec] = &[
    PackFileSpec {
        rel_path: "minilm/model.safetensors",
        url: "https://huggingface.co/sentence-transformers/all-MiniLM-L6-v2/resolve/main/model.safetensors",
        size_bytes: 90_868_376,
        sha256: "53aa51172d142c89d9012cce15ae4d6cc0ca6895895114379cacb4fab128d9db",
    },
    PackFileSpec {
        rel_path: "minilm/tokenizer.json",
        url: "https://huggingface.co/sentence-transformers/all-MiniLM-L6-v2/resolve/main/tokenizer.json",
        size_bytes: 466_247,
        sha256: "be50c3628f2bf5bb5e3a7f17b1f74611b2561a3a27eeab05e5aa30f411572037",
    },
    PackFileSpec {
        rel_path: "minilm/config.json",
        url: "https://huggingface.co/sentence-transformers/all-MiniLM-L6-v2/resolve/main/config.json",
        size_bytes: 612,
        sha256: "953f9c0d463486b10a6871cc2fd59f223b2c70184f49815e7efbcab5d8908b41",
    },
];

const QWEN25_05B_FILES: &[PackFileSpec] = &[
    PackFileSpec {
        rel_path: "qwen2.5-0.5b/model.gguf",
        url: "https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF/resolve/main/qwen2.5-0.5b-instruct-q4_k_m.gguf",
        size_bytes: 491_400_032,
        sha256: "74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db",
    },
    PackFileSpec {
        rel_path: "qwen2.5-0.5b/tokenizer.json",
        url: "https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct/resolve/main/tokenizer.json",
        size_bytes: 7_031_645,
        sha256: "c0382117ea329cdf097041132f6d735924b697924d6f6fc3945713e96ce87539",
    },
];

const QWEN3_06B_FILES: &[PackFileSpec] = &[
    PackFileSpec {
        rel_path: "qwen3-0.6b/model.gguf",
        url: "https://huggingface.co/unsloth/Qwen3-0.6B-GGUF/resolve/main/Qwen3-0.6B-Q4_K_M.gguf",
        size_bytes: 396_705_472,
        sha256: "ac2d97712095a558e31573f62f466a3f9d93990898b0ec79d7c974c1780d524a",
    },
    PackFileSpec {
        rel_path: "qwen3-0.6b/tokenizer.json",
        url: "https://huggingface.co/Qwen/Qwen3-0.6B/resolve/main/tokenizer.json",
        size_bytes: 11_422_654,
        sha256: "aeb13307a71acd8fe81861d94ad54ab689df773318809eed3cbe794b4492dae4",
    },
];

const MODEL_CATALOG: &[ModelPackSpec] = &[
    ModelPackSpec {
        id: "minilm",
        name: "all-MiniLM-L6-v2",
        role: "semantic_retriever",
        license: "Apache-2.0",
        source_repo: "sentence-transformers/all-MiniLM-L6-v2",
        default_pack: true,
        files: MINILM_FILES,
    },
    ModelPackSpec {
        id: "qwen2.5-0.5b",
        name: "Qwen2.5-0.5B-Instruct Q4_K_M",
        role: "local_llm",
        license: "Apache-2.0",
        source_repo: "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
        default_pack: true,
        files: QWEN25_05B_FILES,
    },
    ModelPackSpec {
        id: "qwen3-0.6b",
        name: "Qwen3-0.6B Q4_K_M",
        role: "local_llm",
        license: "Apache-2.0",
        source_repo: "unsloth/Qwen3-0.6B-GGUF",
        default_pack: false,
        files: QWEN3_06B_FILES,
    },
];

/// Common lighting/camera descriptors that are genuinely useful across scenes
/// even when their literal cosine similarity to a scene noun is moderate.
const OPTICAL_UNIVERSAL_TERMS: &[&str] = &[
    "rim light",
    "chiaroscuro",
    "backlighting",
    "soft lighting",
    "hard directional light",
    "dramatic lighting",
    "overcast diffused light",
    "golden hour",
    "blue hour",
    "volumetric lighting",
    "natural lighting",
    "ambient occlusion",
    "shallow depth of field",
    "depth of field",
    "bokeh",
    "35mm lens",
    "50mm lens",
    "85mm lens",
    "24mm wide angle",
    "wide shot",
    "low angle",
    "high angle",
    "dutch angle",
    "macro lens",
    "tilt-shift",
    "film grain",
    "analog film grain",
    "sharp focus",
    "high contrast",
    "muted palette",
    "earthy palette",
    "desaturated tones",
    "atmospheric haze",
    "leading lines",
    "rule of thirds",
    "symmetrical composition",
    "negative space",
    "motion blur",
    "long exposure",
    "silhouette",
    "black and white",
    "monochrome",
    "caustics",
    "shadows",
    "dramatic shadows",
    "soft shadows",
    "natural photography",
];

const TRAILING_FORBIDDEN: &[&str] = &[
    "a", "an", "the", "of", "in", "on", "at", "to", "for", "with", "by", "from", "and", "or",
    "into", "over", "under", "above", "below", "near", "inside", "outside", "while", "during",
    "as", "is", "are", "was", "around", "through", "between",
];

const STOPWORDS: &[&str] = &[
    "a", "an", "the", "of", "in", "on", "at", "to", "for", "with", "by", "from", "and", "or",
    "into", "over", "under", "above", "below", "near", "inside", "outside", "while", "during",
    "as", "is", "are", "was", "very", "around", "through", "between",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TagEngineMode {
    SemanticOnly,
    LlmIdle,
    LlmLoaded,
    LlmReleasing,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TagIntelligenceStatus {
    pub(crate) mode: TagEngineMode,
    pub(crate) endpoint: String,
    pub(crate) llm_available: bool,
    pub(crate) embedded_embedder_installed: bool,
    pub(crate) embedded_llm_installed: bool,
    pub(crate) available_models: Vec<String>,
    pub(crate) active_model: Option<String>,
    pub(crate) idle_unload_seconds: u64,
    pub(crate) vram_estimate_mb: u64,
    pub(crate) ram_estimate_mb: u64,
    pub(crate) process_rss_mb: u64,
    pub(crate) unload_count: u64,
    pub(crate) last_probe_note: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TagModelPackInfo {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) role: String,
    pub(crate) license: String,
    pub(crate) source_repo: String,
    pub(crate) total_bytes: u64,
    pub(crate) installed: bool,
    pub(crate) default_pack: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AiSuggestRequest {
    pub(crate) prompt: String,
    pub(crate) architecture: String,
    #[allow(dead_code)]
    pub(crate) checkpoint_name: Option<String>,
    pub(crate) lora_triggers: Vec<String>,
    pub(crate) direction: Option<String>,
    pub(crate) variation_index: Option<u64>,
    pub(crate) candidate_tags: Vec<String>,
    pub(crate) preferred_model: Option<String>,
    pub(crate) max_tokens: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SemanticTagHit {
    pub(crate) tag: String,
    pub(crate) similarity: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AiSuggestResponse {
    pub(crate) backend: String,
    pub(crate) model_name: Option<String>,
    pub(crate) semantic_hits: Vec<SemanticTagHit>,
    pub(crate) llm_tags: Vec<String>,
    pub(crate) rejected_tags: Vec<String>,
    pub(crate) creative_expansion: Option<String>,
    pub(crate) embed_latency_ms: f64,
    pub(crate) llm_latency_ms: f64,
    pub(crate) cache_hit: bool,
    pub(crate) tokens_generated: usize,
    pub(crate) tokens_per_sec: f64,
    pub(crate) vram_mb: u64,
    pub(crate) process_rss_mb: u64,
}

const META_GENERIC_WORDS: &[&str] = &[
    "color palette",
    "surface texture",
    "atmosphere",
    "lighting",
    "light",
    "texture",
    "mood",
    "weather",
    "lens",
    "composition",
    "style",
    "visual tags",
    "new visual tags",
    "camera",
    "detail",
    "details",
    "colors",
    "palette",
    "background",
    "foreground",
    "quality",
];

struct LoadedEmbedder {
    model: BertModel,
    tokenizer: Tokenizer,
    cached_tags: Vec<String>,
    cached_matrix: Option<Vec<Vec<f32>>>, // Centered & L2-normalized rows for fast MMR + gating
    cached_mean: Option<Vec<f32>>,        // Mean embedding across vocab (removes BERT hubness)
}

enum QuantizedLlmWeights {
    Qwen2(Qwen2Weights),
    Qwen3(Qwen3Weights),
}

impl QuantizedLlmWeights {
    fn clear_kv_cache(&mut self) {
        match self {
            Self::Qwen2(w) => w.clear_kv_cache(),
            Self::Qwen3(w) => w.clear_kv_cache(),
        }
    }

    fn forward(&mut self, input: &Tensor, index_pos: usize) -> candle_core::Result<Tensor> {
        match self {
            Self::Qwen2(w) => w.forward(input, index_pos),
            Self::Qwen3(w) => w.forward(input, index_pos),
        }
    }
}

struct LoadedLlm {
    model_id: String,
    weights: QuantizedLlmWeights,
    tokenizer: Tokenizer,
    eos_token_id: u32,
    ram_mb: u64,
}

struct InnerState {
    mode: TagEngineMode,
    endpoint: String,
    llm_available: bool,
    available_models: Vec<String>,
    active_model: Option<String>,
    last_used_at: Option<Instant>,
    idle_unload_seconds: u64,
    vram_estimate_mb: u64,
    ram_estimate_mb: u64,
    unload_count: u64,
    last_probe_note: String,
    embedder: Option<LoadedEmbedder>,
    llm: Option<LoadedLlm>,
}

impl Default for InnerState {
    fn default() -> Self {
        Self {
            mode: TagEngineMode::SemanticOnly,
            endpoint: DEFAULT_OLLAMA_ENDPOINT.to_string(),
            llm_available: false,
            available_models: Vec::new(),
            active_model: None,
            last_used_at: None,
            idle_unload_seconds: DEFAULT_IDLE_UNLOAD_SECONDS,
            vram_estimate_mb: 0,
            ram_estimate_mb: 0,
            unload_count: 0,
            last_probe_note: "Embedded CPU intelligence ready on demand (0 MB VRAM).".to_string(),
            embedder: None,
            llm: None,
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct TagIntelligenceState(Arc<Mutex<InnerState>>);

pub(crate) fn models_root_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("ai-image-studio-desktop")
        .join("models")
        .join("tag-intelligence")
}

/// Real process resident working-set memory in MiB (Windows K32GetProcessMemoryInfo).
#[cfg(windows)]
pub(crate) fn current_process_rss_mb() -> u64 {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let mut counters: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) != 0 {
            (counters.WorkingSetSize as u64) / (1024 * 1024)
        } else {
            0
        }
    }
}

#[cfg(not(windows))]
pub(crate) fn current_process_rss_mb() -> u64 {
    0
}

fn has_minilm(root: &Path) -> bool {
    root.join("minilm/model.safetensors").is_file()
        && root.join("minilm/tokenizer.json").is_file()
        && root.join("minilm/config.json").is_file()
}

fn is_pack_installed(root: &Path, spec: &ModelPackSpec) -> bool {
    spec.files.iter().all(|f| root.join(f.rel_path).is_file())
}

fn installed_gguf_models(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for id in ["qwen2.5-0.5b", "qwen3-0.6b", "qwen2.5-1.5b", "qwen3-1.7b"] {
        if root.join(id).join("model.gguf").is_file()
            && root.join(id).join("tokenizer.json").is_file()
        {
            out.push(id.to_string());
        }
    }
    out
}

/// Enforce loopback-only endpoints so local tag intelligence never sends prompts to the cloud.
pub(crate) fn validate_loopback_endpoint(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("Endpoint cannot be empty.".into());
    }
    let parsed = Url::parse(trimmed).map_err(|_| "Endpoint is not a valid URL.".to_string())?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("Only HTTP/HTTPS loopback endpoints are allowed.".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Credentials are not allowed in local intelligence endpoints.".into());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "Endpoint must specify a host.".to_string())?;
    let is_loopback = matches!(host, "127.0.0.1" | "localhost" | "::1" | "[::1]");
    if !is_loopback {
        return Err(format!(
            "Refused non-loopback endpoint '{host}'. Tag Intelligence must remain local."
        ));
    }
    Ok(trimmed.to_string())
}

pub(crate) fn should_unload_for_idle(
    mode: TagEngineMode,
    elapsed_seconds: u64,
    idle_unload_seconds: u64,
) -> bool {
    mode == TagEngineMode::LlmLoaded && elapsed_seconds >= idle_unload_seconds
}

pub(crate) fn ollama_unload_payload(model: &str) -> Value {
    json!({
        "model": model,
        "prompt": "",
        "keep_alive": 0,
        "stream": false
    })
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

fn prompt_content_words(prompt: &str) -> HashSet<String> {
    prompt
        .to_ascii_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .filter(|w| w.len() >= 3 && !STOPWORDS.contains(w))
        .map(str::to_string)
        .collect()
}

/// Returns true if a suggested tag echoes the user's prompt verbatim or copies its core nouns.
pub(crate) fn is_prompt_echo(
    tag: &str,
    prompt_lower: &str,
    prompt_words: &HashSet<String>,
) -> bool {
    let t = tag.trim().to_ascii_lowercase();
    if t.is_empty() {
        return true;
    }
    if prompt_lower.contains(&t) {
        return true;
    }
    let tag_words: Vec<&str> = t
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .filter(|w| w.len() >= 3 && !STOPWORDS.contains(w))
        .collect();
    if tag_words.is_empty() {
        return true;
    }
    let overlap = tag_words
        .iter()
        .filter(|w| {
            let s = **w;
            prompt_words.contains(s)
                || prompt_words
                    .iter()
                    .any(|pw| pw.len() >= 5 && (pw.starts_with(s) || s.starts_with(pw.as_str())))
        })
        .count();
    overlap == tag_words.len()
}

/// Select top-k diverse, non-echoing semantic tags using Maximal Marginal Relevance (MMR).
pub(crate) fn mmr_select(
    query_vec: &[f32],
    tags: &[String],
    matrix: &[Vec<f32>],
    prompt_lower: &str,
    prompt_words: &HashSet<String>,
    floor: f32,
    k: usize,
) -> Vec<SemanticTagHit> {
    let mut candidates: Vec<(usize, f32)> = tags
        .iter()
        .enumerate()
        .filter_map(|(i, tag)| {
            if is_prompt_echo(tag, prompt_lower, prompt_words) {
                return None;
            }
            let sim = dot(query_vec, &matrix[i]);
            if sim >= floor {
                Some((i, sim))
            } else {
                None
            }
        })
        .collect();

    candidates.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    // Restrict MMR pool to top 60 candidates for sub-millisecond selection
    candidates.truncate(60);

    let mut selected: Vec<(usize, f32)> = Vec::with_capacity(k);
    while selected.len() < k && !candidates.is_empty() {
        let mut best_pos = 0usize;
        let mut best_mmr = f32::NEG_INFINITY;
        for (pos, &(idx, rel)) in candidates.iter().enumerate() {
            let max_sim_to_sel = selected
                .iter()
                .map(|&(s_idx, _)| dot(&matrix[idx], &matrix[s_idx]))
                .fold(0.0_f32, f32::max);
            let score = MMR_LAMBDA * rel - (1.0 - MMR_LAMBDA) * max_sim_to_sel;
            if score > best_mmr {
                best_mmr = score;
                best_pos = pos;
            }
        }
        let chosen = candidates.remove(best_pos);
        selected.push(chosen);
    }

    selected
        .into_iter()
        .map(|(i, similarity)| SemanticTagHit {
            tag: tags[i].clone(),
            similarity,
        })
        .collect()
}

/// Extract normalized tag strings from a possibly noisy LLM response and filter against an allowlist.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn extract_grounded_tags(
    raw_response: &str,
    allowed_vocab: &HashSet<String>,
) -> Vec<String> {
    let trimmed = raw_response.trim();
    let cleaned = if let Some(end_idx) = trimmed.find("</think>") {
        trimmed[end_idx + "</think>".len()..].trim()
    } else {
        trimmed
    };

    let candidates: Vec<String> = if let Ok(parsed) = serde_json::from_str::<Value>(cleaned) {
        if let Some(arr) = parsed.as_array() {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        } else if let Some(arr) = parsed.get("tags").and_then(Value::as_array) {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        } else {
            Vec::new()
        }
    } else {
        cleaned
            .split([',', ';', '\n'])
            .map(str::to_string)
            .collect()
    };

    let mut seen = HashSet::new();
    let mut grounded = Vec::new();
    for raw in candidates {
        let norm = raw
            .trim()
            .trim_matches(|c: char| matches!(c, '"' | '\'' | '-' | '*' | '`' | '.' | '[' | ']'))
            .replace('_', " ")
            .to_ascii_lowercase();
        if norm.is_empty() || !allowed_vocab.contains(&norm) || !seen.insert(norm.clone()) {
            continue;
        }
        grounded.push(norm);
    }
    grounded
}

/// Parse & sanitize freeform comma/line-separated tags from LLM output:
/// strips punctuation, rejects sentence fragments, possessives, > 4 words, and prompt echoes.
pub(crate) fn parse_llm_tag_list(raw_response: &str, user_prompt: &str) -> Vec<String> {
    let trimmed = raw_response.trim();
    let cleaned = if let Some(end_idx) = trimmed.find("</think>") {
        trimmed[end_idx + "</think>".len()..].trim()
    } else {
        trimmed
    };
    let prompt_lower = user_prompt.to_ascii_lowercase();
    let prompt_words = prompt_content_words(user_prompt);

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for part in cleaned.split([',', '\n', ';']) {
        let t = part
            .trim()
            .trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '*' | '•'))
            .trim()
            .trim_matches(|c: char| {
                matches!(
                    c,
                    '"' | '\'' | '`' | '.' | '!' | '?' | '[' | ']' | '(' | ')'
                )
            })
            .trim()
            .to_ascii_lowercase();
        if t.len() < 3 || t.len() > 38 {
            continue;
        }
        // Disqualify junk meta strings like "no loras required"
        if t.contains(':')
            || t.contains("'s")
            || t.contains("’s")
            || t.contains("output")
            || t.contains("lora")
            || t.contains("tags")
            || t.contains("scene")
        {
            continue;
        }
        let words: Vec<&str> = t.split_whitespace().collect();
        if words.is_empty() || words.len() > 4 {
            continue;
        }
        // Reject trailing prepositions/articles like "fog around" or "illuminated by"
        if let Some(last) = words.last() {
            if TRAILING_FORBIDDEN.contains(last) {
                continue;
            }
        }
        // Reject bare meta-category words echoed from instructions
        if META_GENERIC_WORDS.contains(&t.as_str()) {
            continue;
        }
        // Reject pure prompt echoes (repeating what the user already typed)
        if is_prompt_echo(&t, &prompt_lower, &prompt_words) {
            continue;
        }
        if seen.insert(t.clone()) {
            out.push(t);
        }
    }
    out
}

fn hash_candidate_tags(tags: &[String]) -> String {
    let mut hasher = Sha256::new();
    for t in tags {
        hasher.update(t.as_bytes());
        hasher.update(b"\n");
    }
    let digest = hasher.finalize();
    format!("{:x}", digest)[..16].to_string()
}

fn load_cached_embeddings(cache_file: &Path, expected_rows: usize) -> Option<Vec<Vec<f32>>> {
    let mut buf = Vec::new();
    File::open(cache_file).ok()?.read_to_end(&mut buf).ok()?;
    if buf.len() < 16 || &buf[..8] != CACHE_MAGIC {
        return None;
    }
    let rows = u32::from_le_bytes(buf[8..12].try_into().ok()?) as usize;
    let dim = u32::from_le_bytes(buf[12..16].try_into().ok()?) as usize;
    if rows != expected_rows || dim == 0 || buf.len() != 16 + rows * dim * 4 {
        return None;
    }
    let mut out = Vec::with_capacity(rows);
    let mut off = 16;
    for _ in 0..rows {
        let mut row = Vec::with_capacity(dim);
        for _ in 0..dim {
            let v = f32::from_le_bytes(buf[off..off + 4].try_into().ok()?);
            row.push(v);
            off += 4;
        }
        out.push(row);
    }
    Some(out)
}

fn save_cached_embeddings(cache_file: &Path, matrix: &[Vec<f32>]) {
    let Some(first) = matrix.first() else {
        return;
    };
    let dim = first.len();
    if let Some(parent) = cache_file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = cache_file.with_extension("bin.part");
    let Ok(mut f) = File::create(&tmp) else {
        return;
    };
    let mut ok = f.write_all(CACHE_MAGIC).is_ok()
        && f.write_all(&(matrix.len() as u32).to_le_bytes()).is_ok()
        && f.write_all(&(dim as u32).to_le_bytes()).is_ok();
    if ok {
        for row in matrix {
            for &v in row {
                if f.write_all(&v.to_le_bytes()).is_err() {
                    ok = false;
                    break;
                }
            }
            if !ok {
                break;
            }
        }
    }
    drop(f);
    if ok {
        let _ = fs::rename(&tmp, cache_file);
    } else {
        let _ = fs::remove_file(&tmp);
    }
}

fn compute_mean_vec(matrix: &[Vec<f32>]) -> Option<Vec<f32>> {
    let first = matrix.first()?;
    let dim = first.len();
    let mut mean = vec![0.0_f32; dim];
    for row in matrix {
        for (i, &v) in row.iter().enumerate() {
            mean[i] += v;
        }
    }
    let inv = 1.0 / (matrix.len() as f32);
    for m in &mut mean {
        *m *= inv;
    }
    Some(mean)
}

fn center_and_normalize(vec: &[f32], mean: &[f32]) -> Vec<f32> {
    let centered: Vec<f32> = vec.iter().zip(mean.iter()).map(|(v, m)| v - m).collect();
    let norm = centered.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
    centered.into_iter().map(|v| v / norm).collect()
}

fn load_minilm_embedder(root: &Path) -> Result<LoadedEmbedder, String> {
    let dir = root.join("minilm");
    let config_str = fs::read_to_string(dir.join("config.json"))
        .map_err(|e| format!("Failed reading minilm config.json: {e}"))?;
    let config: BertConfig = serde_json::from_str(&config_str)
        .map_err(|e| format!("Failed parsing minilm config.json: {e}"))?;
    let mut tokenizer = Tokenizer::from_file(dir.join("tokenizer.json"))
        .map_err(|e| format!("Failed loading minilm tokenizer.json: {e}"))?;
    tokenizer.with_padding(None);
    let _ = tokenizer.with_truncation(None);

    let weights_path = dir.join("model.safetensors");
    let vb = unsafe {
        VarBuilder::from_mmaped_safetensors(&[weights_path], DType::F32, &Device::Cpu)
            .map_err(|e| format!("Failed mmap minilm safetensors: {e}"))?
    };
    let model = BertModel::load(vb, &config)
        .map_err(|e| format!("Failed building MiniLM BertModel: {e}"))?;

    Ok(LoadedEmbedder {
        model,
        tokenizer,
        cached_tags: Vec::new(),
        cached_matrix: None,
        cached_mean: None,
    })
}

fn embed_texts_vec(embedder: &LoadedEmbedder, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::with_capacity(texts.len());
    for text in texts {
        let encoding = embedder
            .tokenizer
            .encode(text.as_str(), true)
            .map_err(|e| format!("MiniLM tokenize error: {e}"))?;
        let ids = encoding.get_ids();
        let len = ids.len().min(128).max(1);
        let slice = &ids[..ids.len().min(128)];
        let token_ids = Tensor::new(slice, &Device::Cpu)
            .map_err(|e| e.to_string())?
            .unsqueeze(0)
            .map_err(|e| e.to_string())?;
        let token_type_ids = token_ids.zeros_like().map_err(|e| e.to_string())?;
        let attention_mask =
            Tensor::ones((1, slice.len()), DType::U8, &Device::Cpu).map_err(|e| e.to_string())?;
        let hidden = embedder
            .model
            .forward(&token_ids, &token_type_ids, Some(&attention_mask))
            .map_err(|e| format!("MiniLM forward error: {e}"))?;
        let summed = hidden.sum(1).map_err(|e| e.to_string())?;
        let mean = (summed / (len as f64)).map_err(|e| e.to_string())?;
        let vec = mean
            .squeeze(0)
            .and_then(|t| t.to_vec1::<f32>())
            .map_err(|e| e.to_string())?;
        let norm = vec.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
        out.push(vec.into_iter().map(|v| v / norm).collect());
    }
    Ok(out)
}

fn load_gguf_llm(root: &Path, model_id: &str) -> Result<LoadedLlm, String> {
    let dir = root.join(model_id);
    let gguf_path = dir.join("model.gguf");
    let tok_path = dir.join("tokenizer.json");
    let file_size_mb = fs::metadata(&gguf_path)
        .map(|m| m.len() / (1024 * 1024))
        .unwrap_or(400);

    let mut file = File::open(&gguf_path)
        .map_err(|e| format!("Failed opening {}: {e}", gguf_path.display()))?;
    let content = gguf_file::Content::read(&mut file)
        .map_err(|e| format!("Failed parsing GGUF header: {e}"))?;

    let weights = if model_id.starts_with("qwen3") {
        let w = Qwen3Weights::from_gguf(content, &mut file, &Device::Cpu)
            .map_err(|e| format!("Failed loading Qwen3 GGUF weights: {e}"))?;
        QuantizedLlmWeights::Qwen3(w)
    } else {
        let w = Qwen2Weights::from_gguf(content, &mut file, &Device::Cpu)
            .map_err(|e| format!("Failed loading Qwen2 GGUF weights: {e}"))?;
        QuantizedLlmWeights::Qwen2(w)
    };

    let tokenizer = Tokenizer::from_file(&tok_path)
        .map_err(|e| format!("Failed loading tokenizer {}: {e}", tok_path.display()))?;
    let eos_token_id = tokenizer
        .get_vocab(true)
        .get("<|im_end|>")
        .copied()
        .or_else(|| tokenizer.get_vocab(true).get("<|endoftext|>").copied())
        .unwrap_or(151645);

    Ok(LoadedLlm {
        model_id: model_id.to_string(),
        weights,
        tokenizer,
        eos_token_id,
        ram_mb: file_size_mb + 120,
    })
}

fn sample_non_eos_token(
    logits: &Tensor,
    eos_token_id: u32,
    logits_processor: &mut LogitsProcessor,
) -> Result<u32, String> {
    let mut vals = logits.to_vec1::<f32>().map_err(|e| e.to_string())?;
    let eos = eos_token_id as usize;
    if eos < vals.len() {
        vals[eos] = f32::NEG_INFINITY;
    }
    let masked = Tensor::new(vals.as_slice(), &Device::Cpu).map_err(|e| e.to_string())?;
    logits_processor.sample(&masked).map_err(|e| e.to_string())
}

fn run_gguf_generation(
    llm: &mut LoadedLlm,
    system_prompt: &str,
    user_prompt: &str,
    max_tokens: usize,
    seed: u64,
) -> Result<(String, usize), String> {
    // CRITICAL: clear KV cache before every prompt so unrelated requests never leak
    // memory or bleed previous-scene tokens into new suggestions.
    llm.weights.clear_kv_cache();

    let formatted = if llm.model_id.starts_with("qwen3") {
        format!(
            "<|im_start|>system\n{system_prompt}<|im_end|>\n<|im_start|>user\n{user_prompt}<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n"
        )
    } else {
        format!(
            "<|im_start|>system\n{system_prompt}<|im_end|>\n<|im_start|>user\n{user_prompt}<|im_end|>\n<|im_start|>assistant\n"
        )
    };

    let encoding = llm
        .tokenizer
        .encode(formatted.as_str(), true)
        .map_err(|e| format!("Tokenization failed: {e}"))?;
    let prompt_tokens: Vec<u32> = encoding.get_ids().to_vec();
    if prompt_tokens.is_empty() {
        return Err("Empty tokenized prompt.".into());
    }

    let mut logits_processor = LogitsProcessor::from_sampling(
        seed,
        Sampling::TopP {
            p: 0.88,
            temperature: 0.58,
        },
    );

    let input = Tensor::new(prompt_tokens.as_slice(), &Device::Cpu)
        .map_err(|e| e.to_string())?
        .unsqueeze(0)
        .map_err(|e| e.to_string())?;
    let logits = llm
        .weights
        .forward(&input, 0)
        .map_err(|e| format!("LLM prefill forward failed: {e}"))?
        .squeeze(0)
        .map_err(|e| e.to_string())?;

    // Guard against Qwen3 emitting immediate EOS after pre-closed <think></think>
    let mut next_token = logits_processor
        .sample(&logits)
        .map_err(|e| format!("Sampling failed: {e}"))?;
    if next_token == llm.eos_token_id {
        next_token = sample_non_eos_token(&logits, llm.eos_token_id, &mut logits_processor)?;
    }

    let mut generated_ids: Vec<u32> = Vec::with_capacity(max_tokens);
    generated_ids.push(next_token);

    let mut index_pos = prompt_tokens.len();
    for _ in 1..max_tokens {
        let step_in = Tensor::new(&[next_token], &Device::Cpu)
            .map_err(|e| e.to_string())?
            .unsqueeze(0)
            .map_err(|e| e.to_string())?;
        let step_logits = llm
            .weights
            .forward(&step_in, index_pos)
            .map_err(|e| format!("LLM decode step failed: {e}"))?
            .squeeze(0)
            .map_err(|e| e.to_string())?;
        let step_logits = {
            let start = generated_ids.len().saturating_sub(32);
            candle_transformers::utils::apply_repeat_penalty(
                &step_logits,
                1.18,
                &generated_ids[start..],
            )
            .map_err(|e| e.to_string())?
        };
        next_token = logits_processor
            .sample(&step_logits)
            .map_err(|e| format!("Sampling failed: {e}"))?;
        index_pos += 1;
        if next_token == llm.eos_token_id {
            break;
        }
        generated_ids.push(next_token);
    }

    let text = llm
        .tokenizer
        .decode(&generated_ids, true)
        .map_err(|e| format!("Decode failed: {e}"))?;
    Ok((text, generated_ids.len()))
}

impl TagIntelligenceState {
    fn snapshot(&self) -> TagIntelligenceStatus {
        let root = models_root_dir();
        let embed_ok = has_minilm(&root);
        let ggufs = installed_gguf_models(&root);
        let guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut models = ggufs.clone();
        for m in &guard.available_models {
            if !models.contains(m) {
                models.push(m.clone());
            }
        }
        TagIntelligenceStatus {
            mode: guard.mode,
            endpoint: guard.endpoint.clone(),
            llm_available: !ggufs.is_empty() || guard.llm_available,
            embedded_embedder_installed: embed_ok,
            embedded_llm_installed: !ggufs.is_empty(),
            available_models: models,
            active_model: guard.active_model.clone(),
            idle_unload_seconds: guard.idle_unload_seconds,
            vram_estimate_mb: guard.vram_estimate_mb,
            ram_estimate_mb: guard.ram_estimate_mb,
            process_rss_mb: current_process_rss_mb(),
            unload_count: guard.unload_count,
            last_probe_note: guard.last_probe_note.clone(),
        }
    }

    /// Release any loaded embedded CPU models (and optional Ollama model) if idle or forced.
    /// Called manually or by `ResourceEngine` on its 15-second idle tick.
    pub(crate) async fn release_llm(&self, force: bool) -> Result<TagIntelligenceStatus, String> {
        let should_release = {
            let guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
            let has_loaded = guard.llm.is_some() || guard.embedder.is_some();
            if !has_loaded {
                return Ok(self.snapshot());
            }
            let elapsed = guard
                .last_used_at
                .map(|t| t.elapsed().as_secs())
                .unwrap_or(u64::MAX);
            force || should_unload_for_idle(guard.mode, elapsed, guard.idle_unload_seconds)
        };

        if !should_release {
            return Ok(self.snapshot());
        }

        let (endpoint, ollama_model) = {
            let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
            guard.mode = TagEngineMode::LlmReleasing;
            let is_embedded = guard.llm.is_some();
            guard.llm = None;
            guard.embedder = None;
            guard.ram_estimate_mb = 0;
            guard.vram_estimate_mb = 0;
            guard.last_used_at = None;
            guard.unload_count += 1;
            let active = guard.active_model.take();
            guard.mode =
                if guard.llm_available || !installed_gguf_models(&models_root_dir()).is_empty() {
                    TagEngineMode::LlmIdle
                } else {
                    TagEngineMode::SemanticOnly
                };
            guard.last_probe_note =
                "Released local intelligence models (0 MB RAM/VRAM).".to_string();
            (
                guard.endpoint.clone(),
                if is_embedded { None } else { active },
            )
        };

        if let Some(model) = ollama_model {
            if let Ok(client) = Client::builder().timeout(Duration::from_secs(2)).build() {
                let _ = client
                    .post(format!("{endpoint}/api/generate"))
                    .json(&ollama_unload_payload(&model))
                    .send()
                    .await;
            }
        }

        Ok(self.snapshot())
    }
}

#[tauri::command]
pub(crate) fn get_tag_intelligence_status(
    state: State<'_, TagIntelligenceState>,
) -> TagIntelligenceStatus {
    state.snapshot()
}

#[tauri::command]
pub(crate) fn get_tag_model_catalog() -> Vec<TagModelPackInfo> {
    let root = models_root_dir();
    MODEL_CATALOG
        .iter()
        .map(|spec| TagModelPackInfo {
            id: spec.id.to_string(),
            name: spec.name.to_string(),
            role: spec.role.to_string(),
            license: spec.license.to_string(),
            source_repo: spec.source_repo.to_string(),
            total_bytes: spec.files.iter().map(|f| f.size_bytes).sum(),
            installed: is_pack_installed(&root, spec),
            default_pack: spec.default_pack,
        })
        .collect()
}

#[tauri::command]
pub(crate) async fn download_tag_model_pack(
    pack_id: String,
    state: State<'_, TagIntelligenceState>,
) -> Result<TagIntelligenceStatus, String> {
    let spec = MODEL_CATALOG
        .iter()
        .find(|s| s.id == pack_id)
        .ok_or_else(|| format!("Unknown tag intelligence model pack '{pack_id}'."))?;
    let root = models_root_dir();
    fs::create_dir_all(&root).map_err(|e| format!("Could not create models dir: {e}"))?;

    let client = Client::builder()
        .timeout(Duration::from_secs(300))
        .user_agent("KireaStudio/1.1 (TagIntelligence)")
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    for file_spec in spec.files {
        let dest = root.join(file_spec.rel_path);
        if dest.is_file() {
            continue;
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Could not create dir: {e}"))?;
        }
        let tmp = dest.with_extension("part");
        let resp = client
            .get(file_spec.url)
            .send()
            .await
            .map_err(|e| format!("Failed downloading {}: {e}", file_spec.rel_path))?;
        if !resp.status().is_success() {
            return Err(format!(
                "Download failed for {} (HTTP {}).",
                file_spec.rel_path,
                resp.status().as_u16()
            ));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("Failed reading bytes for {}: {e}", file_spec.rel_path))?;
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        let actual = format!("{:x}", hasher.finalize());
        if actual != file_spec.sha256 {
            return Err(format!(
                "SHA-256 mismatch for {} (expected {}, got {}). Download rejected.",
                file_spec.rel_path, file_spec.sha256, actual
            ));
        }
        fs::write(&tmp, &bytes).map_err(|e| format!("Write failed: {e}"))?;
        fs::rename(&tmp, &dest).map_err(|e| format!("Rename failed: {e}"))?;
    }

    {
        let mut guard = state.0.lock().unwrap_or_else(|e| e.into_inner());
        guard.llm_available = !installed_gguf_models(&root).is_empty();
        if guard.active_model.is_none() && guard.llm_available {
            guard.mode = TagEngineMode::LlmIdle;
        }
        guard.last_probe_note = format!(
            "Installed {} ({}) — SHA-256 verified.",
            spec.name, spec.license
        );
    }

    Ok(state.snapshot())
}

#[tauri::command]
pub(crate) async fn probe_local_tag_llm(
    endpoint: Option<String>,
    state: State<'_, TagIntelligenceState>,
) -> Result<TagIntelligenceStatus, String> {
    let target = match endpoint {
        Some(raw) if !raw.trim().is_empty() => validate_loopback_endpoint(&raw)?,
        _ => DEFAULT_OLLAMA_ENDPOINT.to_string(),
    };

    let root = models_root_dir();
    let ggufs = installed_gguf_models(&root);
    let embed_ok = has_minilm(&root);

    let client = Client::builder()
        .timeout(PROBE_TIMEOUT)
        .build()
        .map_err(|e| format!("Failed to build loopback probe client: {e}"))?;

    let probed_models: Option<Vec<String>> =
        match client.get(format!("{target}/api/tags")).send().await {
            Ok(resp) if resp.status().is_success() => {
                let body: Value = resp.json().await.unwrap_or(Value::Null);
                Some(
                    body.get("models")
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|m| {
                                    m.get("name").and_then(Value::as_str).map(str::to_string)
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                )
            }
            _ => None,
        };

    {
        let mut guard = state.0.lock().unwrap_or_else(|e| e.into_inner());
        guard.endpoint = target;
        if let Some(models) = probed_models {
            guard.available_models = models;
            guard.llm_available = !guard.available_models.is_empty() || !ggufs.is_empty();
        } else {
            guard.available_models.clear();
            guard.llm_available = !ggufs.is_empty();
        }
        if guard.active_model.is_none() {
            guard.mode = if guard.llm_available {
                TagEngineMode::LlmIdle
            } else {
                TagEngineMode::SemanticOnly
            };
        }
        guard.last_probe_note = if !ggufs.is_empty() && embed_ok {
            format!(
                "Embedded CPU runtime ready ({} + MiniLM, idle 0 MB VRAM).",
                ggufs[0]
            )
        } else if embed_ok {
            "Embedded MiniLM semantic retriever ready (CPU, 0 MB VRAM).".to_string()
        } else {
            "Offline semantic ontology active (0 MB VRAM).".to_string()
        };
    }

    Ok(state.snapshot())
}

#[tauri::command]
pub(crate) async fn release_tag_intelligence_llm(
    force: Option<bool>,
    state: State<'_, TagIntelligenceState>,
) -> Result<TagIntelligenceStatus, String> {
    state.release_llm(force.unwrap_or(true)).await
}

#[tauri::command]
pub(crate) async fn ai_suggest_tags(
    request: AiSuggestRequest,
    state: State<'_, TagIntelligenceState>,
) -> Result<AiSuggestResponse, String> {
    let shared = state.inner().clone();
    tokio::task::spawn_blocking(move || run_ai_suggest_blocking(&shared, request))
        .await
        .map_err(|e| format!("Tag intelligence worker panicked: {e}"))?
}

fn run_ai_suggest_blocking(
    state: &TagIntelligenceState,
    request: AiSuggestRequest,
) -> Result<AiSuggestResponse, String> {
    let root = models_root_dir();
    let embed_ok = has_minilm(&root);
    let ggufs = installed_gguf_models(&root);
    let chosen_llm = request
        .preferred_model
        .as_deref()
        .filter(|m| ggufs.iter().any(|g| g == m))
        .map(str::to_string)
        .or_else(|| ggufs.first().cloned());

    let prompt_lower = request.prompt.to_ascii_lowercase();
    let prompt_words = prompt_content_words(&request.prompt);

    let mut semantic_hits: Vec<SemanticTagHit> = Vec::new();
    let mut query_vec_opt: Option<Vec<f32>> = None;
    let mut embed_latency_ms = 0.0;
    let mut cache_hit = false;

    // 1. Embedded MiniLM semantic retrieval on CPU with disk cache + MMR diversity + echo suppression
    if embed_ok && !request.prompt.trim().is_empty() && !request.candidate_tags.is_empty() {
        let t0 = Instant::now();
        let mut guard = state.0.lock().unwrap_or_else(|e| e.into_inner());
        if guard.embedder.is_none() {
            if let Ok(loaded) = load_minilm_embedder(&root) {
                guard.embedder = Some(loaded);
                guard.ram_estimate_mb = guard.ram_estimate_mb.saturating_add(110);
            }
        }
        if let Some(ref mut embedder) = guard.embedder {
            let needs_rebuild =
                embedder.cached_tags != request.candidate_tags || embedder.cached_matrix.is_none();
            if needs_rebuild {
                let cache_path = root.join("cache").join(format!(
                    "minilm-{}.bin",
                    hash_candidate_tags(&request.candidate_tags)
                ));
                if let Some(mat) = load_cached_embeddings(&cache_path, request.candidate_tags.len())
                {
                    embedder.cached_mean = compute_mean_vec(&mat);
                    embedder.cached_matrix = Some(match &embedder.cached_mean {
                        Some(m) => mat.iter().map(|r| center_and_normalize(r, m)).collect(),
                        None => mat,
                    });
                    embedder.cached_tags = request.candidate_tags.clone();
                    cache_hit = true;
                } else if let Ok(mat) = embed_texts_vec(embedder, &request.candidate_tags) {
                    save_cached_embeddings(&cache_path, &mat);
                    embedder.cached_mean = compute_mean_vec(&mat);
                    embedder.cached_matrix = Some(match &embedder.cached_mean {
                        Some(m) => mat.iter().map(|r| center_and_normalize(r, m)).collect(),
                        None => mat,
                    });
                    embedder.cached_tags = request.candidate_tags.clone();
                }
            } else {
                cache_hit = true;
            }
            if let Some(ref mat) = embedder.cached_matrix {
                if let Ok(q_vecs) = embed_texts_vec(embedder, &[request.prompt.clone()]) {
                    if let Some(raw_qv) = q_vecs.into_iter().next() {
                        let qv = match &embedder.cached_mean {
                            Some(m) => center_and_normalize(&raw_qv, m),
                            None => raw_qv,
                        };
                        semantic_hits = mmr_select(
                            &qv,
                            &embedder.cached_tags,
                            mat,
                            &prompt_lower,
                            &prompt_words,
                            SEMANTIC_FLOOR,
                            10,
                        );
                        query_vec_opt = Some(qv);
                    }
                }
            }
            guard.last_used_at = Some(Instant::now());
        }
        embed_latency_ms = t0.elapsed().as_secs_f64() * 1000.0;
    }

    // 2. Embedded Qwen GGUF CPU inference (0 MB VRAM) with strict anti-echo & anti-filler prompt
    let mut llm_tags: Vec<String> = Vec::new();
    let mut rejected_tags: Vec<String> = Vec::new();
    let mut creative_expansion: Option<String> = None;
    let mut llm_latency_ms = 0.0;
    let mut tokens_generated = 0usize;
    let mut active_model_name: Option<String> = None;

    if let Some(model_id) = chosen_llm {
        let t0 = Instant::now();
        let mut guard = state.0.lock().unwrap_or_else(|e| e.into_inner());
        let needs_load = guard
            .llm
            .as_ref()
            .map(|l| l.model_id != model_id)
            .unwrap_or(true);
        if needs_load {
            guard.llm = None;
            let loaded = load_gguf_llm(&root, &model_id)?;
            guard.ram_estimate_mb = loaded.ram_mb + if guard.embedder.is_some() { 110 } else { 0 };
            guard.active_model = Some(model_id.clone());
            guard.mode = TagEngineMode::LlmLoaded;
            guard.llm = Some(loaded);
        }

        let arch = request.architecture.as_str();
        let style_mode = if matches!(arch, "flux" | "krea2" | "moss_image" | "z_image") {
            "natural photographic descriptors"
        } else {
            "concise anime/illustration tags"
        };
        let direction = request.direction.as_deref().unwrap_or("cinematic");
        // Only pass ultra-high-confidence retrieved hints (max 3) to avoid anchoring bias!
        let strong_hints: Vec<String> = semantic_hits
            .iter()
            .filter(|h| h.similarity >= SEMANTIC_HINT_FLOOR)
            .take(3)
            .map(|h| h.tag.clone())
            .collect();
        let seed = 42_u64.wrapping_add(request.variation_index.unwrap_or(0).wrapping_mul(7919));
        let max_toks = request.max_tokens.unwrap_or(48).clamp(16, 96);

        // Zero-shot clean prompt: no 1-shot tags to copy, no internal checkpoint slugs (like "moss_image") to leak.
        let system_prompt = "List 6 short comma-separated visual tags that complement the scene. Do not repeat words from the scene. Reply with ONLY tags, no periods.";
        let trigger_line = if request.lora_triggers.is_empty() {
            String::new()
        } else {
            format!("\nRequired tags: {}", request.lora_triggers.join(", "))
        };
        let hint_line = if strong_hints.is_empty() {
            String::new()
        } else {
            format!("\nRelated: {}", strong_hints.join(", "))
        };
        let user_prompt = format!(
            "Scene: {}\nFormat: {}\nDirection: {}{}{}\nTags:",
            request.prompt, style_mode, direction, trigger_line, hint_line
        );

        let raw_opt = if let Some(ref mut llm) = guard.llm {
            let (raw_text, count) =
                run_gguf_generation(llm, system_prompt, &user_prompt, max_toks, seed)?;
            tokens_generated = count;
            active_model_name = Some(llm.model_id.clone());
            guard.last_used_at = Some(Instant::now());
            guard.vram_estimate_mb = 0;
            Some(raw_text)
        } else {
            None
        };

        if let Some(raw_text) = raw_opt {
            let candidates = parse_llm_tag_list(&raw_text, &request.prompt);
            // 3. Dynamic MiniLM relevance gate on LLM output (no hardcoded prop blacklist!)
            if let (Some(qv), Some(ref embedder)) = (&query_vec_opt, &guard.embedder) {
                if !candidates.is_empty() {
                    if let Ok(tag_vecs) = embed_texts_vec(embedder, &candidates) {
                        for (tag, raw_tv) in candidates.into_iter().zip(tag_vecs.into_iter()) {
                            let tv = match &embedder.cached_mean {
                                Some(m) => center_and_normalize(&raw_tv, m),
                                None => raw_tv,
                            };
                            let sim = dot(qv, &tv);
                            let is_optical = OPTICAL_UNIVERSAL_TERMS
                                .iter()
                                .any(|o| tag.eq_ignore_ascii_case(o) || tag.contains(o));
                            if sim >= LLM_TAG_RELEVANCE_FLOOR || is_optical {
                                llm_tags.push(tag);
                            } else {
                                rejected_tags.push(tag);
                            }
                        }
                    } else {
                        llm_tags = candidates;
                    }
                }
            } else {
                llm_tags = candidates;
            }
            if !llm_tags.is_empty() {
                creative_expansion = Some(llm_tags.join(", "));
            }
        }
        llm_latency_ms = t0.elapsed().as_secs_f64() * 1000.0;
    }

    let tokens_per_sec = if llm_latency_ms > 0.0 {
        (tokens_generated as f64) / (llm_latency_ms / 1000.0)
    } else {
        0.0
    };

    let backend = if active_model_name.is_some() {
        "embedded_candle_cpu".to_string()
    } else if !semantic_hits.is_empty() {
        "embedded_minilm_cpu".to_string()
    } else {
        "semantic_only".to_string()
    };

    Ok(AiSuggestResponse {
        backend,
        model_name: active_model_name,
        semantic_hits,
        llm_tags,
        rejected_tags,
        creative_expansion,
        embed_latency_ms,
        llm_latency_ms,
        cache_hit,
        tokens_generated,
        tokens_per_sec,
        vram_mb: 0,
        process_rss_mb: current_process_rss_mb(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_guard_allows_only_local_endpoints() {
        assert_eq!(
            validate_loopback_endpoint("http://127.0.0.1:11434/").unwrap(),
            "http://127.0.0.1:11434"
        );
        assert_eq!(
            validate_loopback_endpoint("http://localhost:11434").unwrap(),
            "http://localhost:11434"
        );
        assert_eq!(
            validate_loopback_endpoint("http://[::1]:11434").unwrap(),
            "http://[::1]:11434"
        );
        assert!(validate_loopback_endpoint("https://api.openai.com/v1").is_err());
        assert!(validate_loopback_endpoint("http://192.168.1.50:11434").is_err());
        assert!(validate_loopback_endpoint("http://user:pass@127.0.0.1:11434").is_err());
        assert!(validate_loopback_endpoint("file:///etc/passwd").is_err());
    }

    #[test]
    fn idle_unload_triggers_only_when_loaded_and_expired() {
        assert!(!should_unload_for_idle(
            TagEngineMode::SemanticOnly,
            999,
            120
        ));
        assert!(!should_unload_for_idle(TagEngineMode::LlmIdle, 999, 120));
        assert!(!should_unload_for_idle(TagEngineMode::LlmLoaded, 60, 120));
        assert!(should_unload_for_idle(TagEngineMode::LlmLoaded, 120, 120));
        assert!(should_unload_for_idle(TagEngineMode::LlmLoaded, 180, 120));
    }

    #[test]
    fn ollama_unload_payload_sets_keep_alive_zero() {
        let payload = ollama_unload_payload("qwen2.5:1.5b");
        assert_eq!(payload["model"], "qwen2.5:1.5b");
        assert_eq!(payload["keep_alive"], 0);
        assert_eq!(payload["stream"], false);
    }

    #[test]
    fn grounded_tag_extraction_filters_hallucinations_and_strips_think() {
        let vocab: HashSet<String> = ["wet pavement", "reflection", "umbrella", "rain"]
            .into_iter()
            .map(str::to_string)
            .collect();
        let raw = "<think>let me think</think> wet_pavement, hallucinated neon dragon, Reflection, rain, rain";
        let grounded = extract_grounded_tags(raw, &vocab);
        assert_eq!(grounded, vec!["wet pavement", "reflection", "rain"]);
    }

    #[test]
    fn parse_llm_tag_list_strips_echoes_and_fragments() {
        let prompt =
            "solitary clockmaker repairing a porcelain automaton inside a flooded greenhouse";
        let raw = "flooded greenhouse, clockmaker, brass gears, verdigris patina, fog around, girl's movements, ambient lighting., overcast diffused light, shallow depth of field";
        let parsed = parse_llm_tag_list(raw, prompt);
        assert!(!parsed.contains(&"flooded greenhouse".to_string()));
        assert!(!parsed.contains(&"clockmaker".to_string()));
        assert!(!parsed.contains(&"fog around".to_string()));
        assert!(!parsed.contains(&"girl's movements".to_string()));
        assert!(parsed.contains(&"brass gears".to_string()));
        assert!(parsed.contains(&"verdigris patina".to_string()));
        assert!(parsed.contains(&"ambient lighting".to_string()));
        assert!(parsed.contains(&"overcast diffused light".to_string()));
    }

    #[test]
    fn catalog_matches_apache2_license_and_hashes() {
        let catalog = get_tag_model_catalog();
        assert_eq!(catalog.len(), 3);
        for pack in &catalog {
            assert_eq!(pack.license, "Apache-2.0");
            assert!(pack.total_bytes > 0);
        }
    }

    #[test]
    fn mmr_suppresses_echoes_and_enforces_floor() {
        let tags = vec![
            "rain".to_string(),
            "wet pavement".to_string(),
            "desert dunes".to_string(),
        ];
        let matrix = vec![vec![1.0, 0.0], vec![0.8, 0.6], vec![0.05, 0.99]];
        let q = vec![1.0, 0.0];
        let pw = prompt_content_words("rain street");
        let hits = mmr_select(&q, &tags, &matrix, "rain street", &pw, 0.22, 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].tag, "wet pavement");
    }

    /// Full 55-prompt qualification benchmark across diverse domains, checking
    /// filler recurrence, input-echo rate, diversity, cold/warm latency, peak RSS & reclamation.
    #[test]
    #[ignore = "run explicitly with --ignored to execute 55-prompt Tag Intelligence qualification"]
    fn benchmark_50_prompts_full_audit() {
        use std::collections::HashMap;
        let root = models_root_dir();
        let state = TagIntelligenceState::default();

        // Representative full architecture-aware tag pool mirroring MagicPromptModal
        let candidates: Vec<String> = vec![
            "rim light",
            "backlighting",
            "soft lighting",
            "hard directional light",
            "dramatic lighting",
            "overcast diffused light",
            "chiaroscuro",
            "volumetric lighting",
            "dappled sunlight",
            "golden hour lighting",
            "blue hour lighting",
            "warm lighting",
            "candlelight",
            "window light",
            "subsurface scattering",
            "atmospheric haze",
            "bioluminescent",
            "neon reflections",
            "underwater caustics",
            "catchlight",
            "35mm lens",
            "50mm lens",
            "85mm lens",
            "24mm wide angle",
            "macro photography",
            "tilt-shift lens",
            "shallow depth of field",
            "depth of field",
            "bokeh",
            "wide shot",
            "low angle",
            "high angle",
            "dutch angle",
            "overhead flat lay",
            "leading lines",
            "rule of thirds",
            "symmetrical composition",
            "negative space",
            "minimalist composition",
            "motion blur",
            "sharp focus",
            "analog film grain",
            "high contrast",
            "muted palette",
            "desaturated tones",
            "earthy palette",
            "teal and orange",
            "brushed metal",
            "weathered concrete",
            "brutalist architecture",
            "oxidized copper",
            "porcelain texture",
            "botanical specimen",
            "industrial machinery",
            "carbon fiber",
            "gouache painting",
            "impasto brushwork",
            "linocut print",
            "oil painting",
            "watercolor",
            "ink wash",
            "ukiyo-e",
            "retro anime",
            "concept art",
            "editorial photography",
            "desert dunes",
            "storm clouds",
            "steam rising",
            "mechanical clockwork",
            "starfield backdrop",
            "ceramic glaze",
            "frosted glass",
            "cracked stone",
            "velvet texture",
            "wood grain",
            "wet pavement",
            "reflection",
            "overcast",
            "mist",
            "snow",
            "cherry blossoms",
            "paper lantern",
            "stained glass",
            "mossy ruins",
            "falling petals",
            "dust motes",
            "japanese garden",
            "torii",
            "kimono",
            "trench coat",
            "cyberpunk",
            "hologram",
            "glowing particles",
            "melancholic mood",
            "serene",
            "cozy atmosphere",
            "mysterious",
            "tense atmosphere",
            "dreamy",
            "epic scale",
            "natural skin texture",
            "high dynamic range",
            "chromatic subtlety",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();

        let prompts: &[(&str, &str)] = &[
            ("flux", "brutalist concrete monastery suspended above storm clouds at twilight"),
            ("flux", "solitary clockmaker repairing a porcelain automaton inside a flooded greenhouse"),
            ("illustrious", "1girl, kimono, rain, neon alley in Kyoto at midnight"),
            ("flux", "macro photograph of morning dew on a spider web across pine needles"),
            ("moss_image", "elderly baker pulling crusty sourdough loaves from a brick wood-fired oven"),
            ("krea2", "minimalist ceramic tea bowl on pale linen beside a single camellia stem"),
            ("flux", "deep sea submersible illuminating hydrothermal vents on the abyssal plain"),
            ("illustrious", "1boy, cyberpunk courier riding a hoverbike across a foggy highway overpass"),
            ("anima", "anime witch studying star charts inside an astronomical dome filled with brass astrolabes"),
            ("flux", "aerial drone view of turquoise glacial rivers braiding through black volcanic sand in Iceland"),
            ("flux", "vintage Leica street photograph of a jazz saxophonist under a railway bridge"),
            ("krea2", "high-fashion editorial portrait in stark monochrome wearing sculptural pleated wool"),
            ("flux", "abandoned Soviet radar dish overgrown with wildflowers on a windswept steppe"),
            ("illustrious", "1girl, knight, broken silver armor kneeling in a snowy pine forest"),
            ("moss_image", "overhead flat lay of handmade ramen bowl with soft-boiled egg, scallions, and chili oil"),
            ("flux", "Saharan sand dunes at first light showing sharp wind-carved ripples"),
            ("flux", "restoration workshop with dismantled 1960s mechanical wristwatch gears on green cutting mat"),
            ("anima", "magical apothecary shop lined with dried herbs, glass alembics, and handwritten scrolls"),
            ("krea2", "glass perfume bottle standing on wet black basalt stone under crisp studio strobe"),
            ("flux", "nomadic shepherd herding cashmere goats across misty Mongolian highlands"),
            ("flux", "bioluminescent jellyfish drifting beneath floating Arctic sea ice"),
            ("illustrious", "1girl, violinist performing on a rain-slicked rooftop overlooking European spires"),
            ("flux", "mid-century modern living room bathed in late afternoon shadow stripes through blinds"),
            ("flux", "Formula 1 pit stop sparks flying during a night endurance race in the rain"),
            ("moss_image", "calligrapher grinding black ink stick on a carved slate stone in silence"),
            ("flux", "weathered wooden fishing boat beached at low tide on a pebbled Cornish coast"),
            ("flux", "tiny astronaut exploring a crystalline cavern on an icy exoplanet moon"),
            ("illustrious", "2girls, school rooftop at sunset sharing headphones beside chain-link fence"),
            ("krea2", "architectural interior of a cantilevered timber library overlooking a cedar valley"),
            ("flux", "close-up portrait of a golden eagle against dark stormy alpine crags"),
            ("flux", "steam locomotive crossing a stone viaduct wrapped in autumn mountain fog"),
            ("anima", "samurai standing motionless inside a bamboo grove during quiet snowfall"),
            ("flux", "botanical greenhouse conservatory filled with giant Victoria amazonica lily pads"),
            ("moss_image", "artisan glassblower shaping molten amber vessel at the edge of a glowing furnace"),
            ("flux", "salt flats mirror reflection of a lone acacia tree beneath the Milky Way"),
            ("krea2", "sculptural matte black espresso machine on travertine counter in morning sun"),
            ("flux", "ancient carved stone temple half-swallowed by strangler fig roots in Cambodia"),
            ("illustrious", "1girl, florist carrying kraft paper bouquet along a sunlit Parisian cobblestone lane"),
            ("flux", "cross-section diorama of a subterranean ant colony carved into terracotta soil"),
            ("flux", "boxing ring corner between rounds, sweat droplets frozen in harsh overhead spotlight"),
            ("anima", "mecha hangar bay with technicians inspecting a damaged cobalt exosuit"),
            ("flux", "misty Venetian canal at dawn with moored gondolas and peeling ochre plaster walls"),
            ("flux", "desert observatory domes silhouetted against a deep violet zodiacal twilight"),
            ("moss_image", "luthier carving spruce violin scroll with brass thumb plane surrounded by wood shavings"),
            ("krea2", "editorial portrait of a ceramicist with clay-dusted hands beside unfired stoneware vases"),
            ("flux", "coral reef drop-off teeming with schooling anthias bathed in shimmering surface caustics"),
            ("flux", "brushed steel subway car interior at 3am with harsh fluorescent flicker and empty seats"),
            ("illustrious", "1boy, alchemist measuring glowing mercury droplets inside a vaulted stone cellar"),
            ("flux", "winter solstice bonfire casting long amber shadows across fresh meadow snow"),
            ("flux", "macro shot of iridescent butterfly wing scales catching oblique studio rim light"),
            ("krea2", "minimalist concrete gallery courtyard framing a single windswept olive tree"),
            ("flux", "cargo container ship punching through towering North Atlantic slate-grey swells"),
            ("moss_image", "freshly ground matcha whisked into frothy emerald foam in a black raku chawan"),
            ("flux", "Victorian wrought-iron train shed filled with rising coal smoke and shafts of daylight"),
            ("anima", "fantasy sky-harbor with wooden airships moored to cliffside bronze cranes"),
        ];

        let rss_baseline = current_process_rss_mb();
        let watched_fillers = ["paper lantern", "stained glass", "cherry blossoms", "neon"];

        let mut model_list = installed_gguf_models(&root);
        // Fast qualification: test default qualified model (qwen2.5-0.5b); skip disqualified qwen3-0.6b unless requested
        model_list.retain(|m| m == "qwen2.5-0.5b");
        for model_id in model_list {
            let mut sem_counts: HashMap<String, usize> = HashMap::new();
            let mut llm_counts: HashMap<String, usize> = HashMap::new();
            let mut filler_hits: HashMap<&str, usize> = HashMap::new();
            let mut embed_ms_all = Vec::new();
            let mut llm_ms_all = Vec::new();
            let mut total_llm_tags = 0usize;
            let mut total_rejected = 0usize;
            let mut peak_rss = rss_baseline;
            let mut empty_count = 0usize;

            let limit: usize = std::env::var("BENCH_LIMIT")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(prompts.len())
                .min(prompts.len());
            for (idx, (arch, prompt)) in prompts.iter().take(limit).enumerate() {
                let res = run_ai_suggest_blocking(
                    &state,
                    AiSuggestRequest {
                        prompt: (*prompt).to_string(),
                        architecture: (*arch).to_string(),
                        checkpoint_name: Some((*arch).to_string()),
                        lora_triggers: vec![],
                        direction: Some("cinematic".into()),
                        variation_index: Some((idx % 4) as u64),
                        candidate_tags: candidates.clone(),
                        preferred_model: Some(model_id.clone()),
                        max_tokens: Some(42),
                    },
                )
                .expect("benchmark inference ok");

                if idx < 12 {
                    println!(
                        "  [sample#{}] arch={} prompt=\"{}\" | sem={:?} | llm={:?} | rej={:?}",
                        idx + 1,
                        arch,
                        prompt,
                        res.semantic_hits
                            .iter()
                            .take(4)
                            .map(|h| &h.tag)
                            .collect::<Vec<_>>(),
                        res.llm_tags,
                        res.rejected_tags
                    );
                }
                peak_rss = peak_rss.max(res.process_rss_mb);
                embed_ms_all.push(res.embed_latency_ms);
                llm_ms_all.push(res.llm_latency_ms);
                total_llm_tags += res.llm_tags.len();
                total_rejected += res.rejected_tags.len();
                if res.llm_tags.is_empty() {
                    empty_count += 1;
                }
                for h in &res.semantic_hits {
                    *sem_counts.entry(h.tag.clone()).or_insert(0) += 1;
                }
                let p_low = prompt.to_ascii_lowercase();
                for t in &res.llm_tags {
                    *llm_counts.entry(t.clone()).or_insert(0) += 1;
                    for &f in &watched_fillers {
                        if t.contains(f) && !p_low.contains(f) {
                            *filler_hits.entry(f).or_insert(0) += 1;
                        }
                    }
                }
            }

            let cold_embed = embed_ms_all[0];
            let cold_llm = llm_ms_all[0];
            let warm_embed_avg: f64 =
                embed_ms_all[1..].iter().sum::<f64>() / ((embed_ms_all.len() - 1) as f64);
            let warm_llm_avg: f64 =
                llm_ms_all[1..].iter().sum::<f64>() / ((llm_ms_all.len() - 1) as f64);
            let mut top_llm: Vec<_> = llm_counts.into_iter().collect();
            top_llm.sort_by(|a, b| b.1.cmp(&a.1));
            top_llm.truncate(8);
            let mut top_sem: Vec<_> = sem_counts.into_iter().collect();
            top_sem.sort_by(|a, b| b.1.cmp(&a.1));
            top_sem.truncate(8);

            // Reclaim memory and measure post-unload RSS
            let rt = tokio::runtime::Runtime::new().unwrap();
            let _ = rt.block_on(state.release_llm(true));
            let rss_after_release = current_process_rss_mb();

            println!(
                "[55_PROMPT_BENCH] model={} prompts={} empty={} avg_tags={:.2} rejected={} cold_embed={:.1}ms warm_embed={:.1}ms cold_llm={:.0}ms warm_llm={:.0}ms rss_base={}MB rss_peak={}MB rss_after={}MB",
                model_id,
                prompts.len(),
                empty_count,
                (total_llm_tags as f64) / (prompts.len() as f64),
                total_rejected,
                cold_embed,
                warm_embed_avg,
                cold_llm,
                warm_llm_avg,
                rss_baseline,
                peak_rss,
                rss_after_release
            );
            println!("  unprompted_filler_hits={:?}", filler_hits);
            println!("  top_8_llm_tags={:?}", top_llm);
            println!("  top_8_semantic_hits={:?}", top_sem);
        }
    }
}
