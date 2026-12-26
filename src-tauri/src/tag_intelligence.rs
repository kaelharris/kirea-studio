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
use std::collections::HashSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::State;
use tokenizers::Tokenizer;
use url::Url;

const DEFAULT_OLLAMA_ENDPOINT: &str = "http://127.0.0.1:11434";
const DEFAULT_IDLE_UNLOAD_SECONDS: u64 = 120;
const PROBE_TIMEOUT: Duration = Duration::from_millis(800);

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
    pub(crate) unload_count: u64,
    pub(crate) last_probe_note: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AiSuggestRequest {
    pub(crate) prompt: String,
    pub(crate) architecture: String,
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
    pub(crate) creative_expansion: Option<String>,
    pub(crate) embed_latency_ms: f64,
    pub(crate) llm_latency_ms: f64,
    pub(crate) tokens_generated: usize,
    pub(crate) tokens_per_sec: f64,
    pub(crate) vram_mb: u64,
}

struct LoadedEmbedder {
    model: BertModel,
    tokenizer: Tokenizer,
    cached_tags: Vec<String>,
    cached_matrix: Option<Tensor>, // [N, 384] L2-normalized
}

enum QuantizedLlmWeights {
    Qwen2(Qwen2Weights),
    Qwen3(Qwen3Weights),
}

impl QuantizedLlmWeights {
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

fn has_minilm(root: &Path) -> bool {
    root.join("minilm/model.safetensors").is_file()
        && root.join("minilm/tokenizer.json").is_file()
        && root.join("minilm/config.json").is_file()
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

/// Pure helper deciding whether a loaded LLM should be released based on idle timeout.
pub(crate) fn should_unload_for_idle(
    mode: TagEngineMode,
    elapsed_seconds: u64,
    idle_unload_seconds: u64,
) -> bool {
    mode == TagEngineMode::LlmLoaded && elapsed_seconds >= idle_unload_seconds
}

/// Build the Ollama unload request payload that frees VRAM immediately.
pub(crate) fn ollama_unload_payload(model: &str) -> Value {
    json!({
        "model": model,
        "prompt": "",
        "keep_alive": 0,
        "stream": false
    })
}

/// Extract normalized tag strings from a possibly noisy LLM response and filter against an allowlist.
pub(crate) fn extract_grounded_tags(
    raw_response: &str,
    allowed_vocab: &HashSet<String>,
) -> Vec<String> {
    let trimmed = raw_response.trim();
    // Strip optional <think>...</think> blocks from Qwen3 reasoning output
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

/// Parse freeform comma/line-separated tags from LLM output without strict allowlist
/// (used for natural-language architectures or grounded afterwards by the caller).
pub(crate) fn parse_llm_tag_list(raw_response: &str) -> Vec<String> {
    let trimmed = raw_response.trim();
    let cleaned = if let Some(end_idx) = trimmed.find("</think>") {
        trimmed[end_idx + "</think>".len()..].trim()
    } else {
        trimmed
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for part in cleaned.split([',', '\n', ';']) {
        let t = part
            .trim()
            .trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '*' | '•'))
            .trim()
            .trim_matches(|c: char| matches!(c, '"' | '\'' | '`'))
            .to_ascii_lowercase();
        if t.len() < 2 || t.len() > 48 || t.contains(':') {
            continue;
        }
        if seen.insert(t.clone()) {
            out.push(t);
        }
    }
    out
}

fn load_minilm_embedder(root: &Path) -> Result<LoadedEmbedder, String> {
    let dir = root.join("minilm");
    let config_str = std::fs::read_to_string(dir.join("config.json"))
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
    })
}

fn embed_texts_cpu(embedder: &LoadedEmbedder, texts: &[String]) -> Result<Tensor, String> {
    if texts.is_empty() {
        return Err("No texts to embed.".into());
    }
    let mut rows: Vec<Tensor> = Vec::with_capacity(texts.len());
    for text in texts {
        let encoding = embedder
            .tokenizer
            .encode(text.as_str(), true)
            .map_err(|e| format!("MiniLM tokenize error: {e}"))?;
        let ids = encoding.get_ids();
        let len = ids.len().min(128);
        let token_ids = Tensor::new(&ids[..len], &Device::Cpu)
            .map_err(|e| e.to_string())?
            .unsqueeze(0)
            .map_err(|e| e.to_string())?;
        let token_type_ids = token_ids.zeros_like().map_err(|e| e.to_string())?;
        let attention_mask = Tensor::ones((1, len), DType::U8, &Device::Cpu)
            .map_err(|e| e.to_string())?;
        let hidden = embedder
            .model
            .forward(&token_ids, &token_type_ids, Some(&attention_mask))
            .map_err(|e| format!("MiniLM forward error: {e}"))?;
        // Mean pool over sequence dimension (dim 1) -> [1, 384]
        let summed = hidden.sum(1).map_err(|e| e.to_string())?;
        let mean = (summed / (len as f64)).map_err(|e| e.to_string())?;
        // L2 normalize
        let norm = mean
            .sqr()
            .map_err(|e| e.to_string())?
            .sum_keepdim(1)
            .map_err(|e| e.to_string())?
            .sqrt()
            .map_err(|e| e.to_string())?
            .clamp(1e-9, f64::MAX)
            .map_err(|e| e.to_string())?;
        let normalized = mean.broadcast_div(&norm).map_err(|e| e.to_string())?;
        rows.push(normalized);
    }
    Tensor::cat(&rows, 0).map_err(|e| e.to_string())
}

fn load_gguf_llm(root: &Path, model_id: &str) -> Result<LoadedLlm, String> {
    let dir = root.join(model_id);
    let gguf_path = dir.join("model.gguf");
    let tok_path = dir.join("tokenizer.json");
    let file_size_mb = std::fs::metadata(&gguf_path)
        .map(|m| m.len() / (1024 * 1024))
        .unwrap_or(400);

    let mut file =
        File::open(&gguf_path).map_err(|e| format!("Failed opening {}: {e}", gguf_path.display()))?;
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

fn run_gguf_generation(
    llm: &mut LoadedLlm,
    system_prompt: &str,
    user_prompt: &str,
    max_tokens: usize,
    seed: u64,
) -> Result<(String, usize), String> {
    // Qwen2.5 & Qwen3 ChatML format; for Qwen3 pre-close empty <think> block so it emits tags immediately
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
            p: 0.9,
            temperature: 0.65,
        },
    );

    let input = Tensor::new(prompt_tokens.as_slice(), &Device::Cpu)
        .map_err(|e| e.to_string())?
        .unsqueeze(0)
        .map_err(|e| e.to_string())?;
    let logits = llm
        .weights
        .forward(&input, 0)
        .map_err(|e| format!("LLM prefill forward failed: {e}"))?;
    let logits = logits.squeeze(0).map_err(|e| e.to_string())?;
    let mut next_token = logits_processor
        .sample(&logits)
        .map_err(|e| format!("Sampling failed: {e}"))?;

    let mut generated_ids: Vec<u32> = Vec::with_capacity(max_tokens);
    if next_token != llm.eos_token_id {
        generated_ids.push(next_token);
    }

    let mut index_pos = prompt_tokens.len();
    for _ in 1..max_tokens {
        if next_token == llm.eos_token_id {
            break;
        }
        let step_in = Tensor::new(&[next_token], &Device::Cpu)
            .map_err(|e| e.to_string())?
            .unsqueeze(0)
            .map_err(|e| e.to_string())?;
        let step_logits = llm
            .weights
            .forward(&step_in, index_pos)
            .map_err(|e| format!("LLM decode step failed: {e}"))?;
        let step_logits = step_logits.squeeze(0).map_err(|e| e.to_string())?;
        // Light repeat penalty over generated tokens
        let step_logits = if !generated_ids.is_empty() {
            let start = generated_ids.len().saturating_sub(32);
            candle_transformers::utils::apply_repeat_penalty(
                &step_logits,
                1.12,
                &generated_ids[start..],
            )
            .map_err(|e| e.to_string())?
        } else {
            step_logits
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
            guard.mode = if guard.llm_available || !installed_gguf_models(&models_root_dir()).is_empty() {
                TagEngineMode::LlmIdle
            } else {
                TagEngineMode::SemanticOnly
            };
            guard.last_probe_note = "Released local intelligence models (0 MB RAM/VRAM).".to_string();
            (guard.endpoint.clone(), if is_embedded { None } else { active })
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

    let mut semantic_hits: Vec<SemanticTagHit> = Vec::new();
    let mut embed_latency_ms = 0.0;

    // 1. Embedded MiniLM semantic retrieval on CPU (0 MB VRAM)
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
            let needs_rebuild = embedder.cached_tags != request.candidate_tags
                || embedder.cached_matrix.is_none();
            if needs_rebuild {
                if let Ok(mat) = embed_texts_cpu(embedder, &request.candidate_tags) {
                    embedder.cached_tags = request.candidate_tags.clone();
                    embedder.cached_matrix = Some(mat);
                }
            }
            if let Some(ref mat) = embedder.cached_matrix {
                if let Ok(q_vec) = embed_texts_cpu(embedder, &[request.prompt.clone()]) {
                    if let Ok(sims) = mat.matmul(&q_vec.t().unwrap_or(q_vec)) {
                        if let Ok(flat) = sims.squeeze(1).and_then(|s| s.to_vec1::<f32>()) {
                            let mut scored: Vec<SemanticTagHit> = embedder
                                .cached_tags
                                .iter()
                                .zip(flat.into_iter())
                                .map(|(tag, similarity)| SemanticTagHit {
                                    tag: tag.clone(),
                                    similarity,
                                })
                                .collect();
                            scored.sort_by(|a, b| {
                                b.similarity
                                    .partial_cmp(&a.similarity)
                                    .unwrap_or(std::cmp::Ordering::Equal)
                            });
                            semantic_hits = scored.into_iter().take(12).collect();
                        }
                    }
                }
            }
            guard.last_used_at = Some(Instant::now());
        }
        embed_latency_ms = t0.elapsed().as_secs_f64() * 1000.0;
    }

    // 2. Embedded Qwen GGUF CPU inference (0 MB VRAM)
    let mut llm_tags: Vec<String> = Vec::new();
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
        let ckpt = request.checkpoint_name.as_deref().unwrap_or(arch);
        let direction = request.direction.as_deref().unwrap_or("cinematic");
        let triggers = if request.lora_triggers.is_empty() {
            "none".to_string()
        } else {
            request.lora_triggers.join(", ")
        };
        let top_semantic: Vec<String> = semantic_hits
            .iter()
            .take(6)
            .map(|h| h.tag.clone())
            .collect();
        let seed = 42_u64.wrapping_add(request.variation_index.unwrap_or(0).wrapping_mul(7919));
        let max_toks = request.max_tokens.unwrap_or(48).clamp(16, 96);

        let system_prompt = "You are an expert image-generation prompt director. Output ONLY a single comma-separated list of 8-12 concise, vivid, non-repetitive visual tags (lighting, mood, lens, materials, composition) that elevate the user's scene. No numbering, no quotes, no explanation.";
        let user_prompt = format!(
            "Scene: {}\nCheckpoint: {} ({})\nDirection: {}\nLoRA triggers: {}\nRelated concepts: {}\nOutput 8-12 fresh, specific visual tags:",
            request.prompt,
            ckpt,
            arch,
            direction,
            triggers,
            top_semantic.join(", ")
        );

        if let Some(ref mut llm) = guard.llm {
            let (raw_text, count) =
                run_gguf_generation(llm, system_prompt, &user_prompt, max_toks, seed)?;
            tokens_generated = count;
            active_model_name = Some(llm.model_id.clone());
            let parsed = parse_llm_tag_list(&raw_text);
            if !parsed.is_empty() {
                creative_expansion = Some(parsed.join(", "));
                llm_tags = parsed;
            }
            guard.last_used_at = Some(Instant::now());
            guard.vram_estimate_mb = 0;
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
        creative_expansion,
        embed_latency_ms,
        llm_latency_ms,
        tokens_generated,
        tokens_per_sec,
        vram_mb: 0,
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
        assert!(!should_unload_for_idle(TagEngineMode::SemanticOnly, 999, 120));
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

    /// End-to-end CPU benchmark of embedded MiniLM + Qwen2.5-0.5B / Qwen3-0.6B when models exist locally.
    #[test]
    #[ignore = "run explicitly with --ignored to benchmark local Candle CPU models"]
    fn benchmark_embedded_cpu_models() {
        let root = models_root_dir();
        let state = TagIntelligenceState::default();
        let candidates: Vec<String> = vec![
            "wet pavement", "neon reflections", "bioluminescent", "chiaroscuro",
            "volumetric fog", "brutalist architecture", "dutch angle", "anamorphic lens flare",
            "film grain", "kintsugi", "stained glass", "mossy ruins", "ukiyo-e",
            "subsurface scattering", "rim light", "paper lantern", "overcast",
            "golden hour", "macro photography", "oil painting",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();

        let test_prompts = [
            "solitary clockmaker repairing a porcelain automaton inside a flooded greenhouse",
            "brutalist concrete monastery suspended above storm clouds at twilight",
            "1girl, kimono, rain, neon alley in Kyoto at midnight",
        ];

        for model_id in installed_gguf_models(&root) {
            for (idx, prompt) in test_prompts.iter().enumerate() {
                let res = run_ai_suggest_blocking(
                    &state,
                    AiSuggestRequest {
                        prompt: (*prompt).to_string(),
                        architecture: if idx == 2 { "illustrious".into() } else { "flux".into() },
                        checkpoint_name: Some("Benchmark".into()),
                        lora_triggers: vec![],
                        direction: Some("cinematic".into()),
                        variation_index: Some(idx as u64),
                        candidate_tags: candidates.clone(),
                        preferred_model: Some(model_id.clone()),
                        max_tokens: Some(40),
                    },
                )
                .expect("embedded inference succeeded");
                println!(
                    "[EMBEDDED_BENCH] model={} prompt#={} embed_ms={:.1} llm_ms={:.1} toks={} tok_s={:.1} vram={}MB top_sem={:?} llm_tags={:?}",
                    model_id,
                    idx + 1,
                    res.embed_latency_ms,
                    res.llm_latency_ms,
                    res.tokens_generated,
                    res.tokens_per_sec,
                    res.vram_mb,
                    res.semantic_hits.iter().take(3).map(|h| &h.tag).collect::<Vec<_>>(),
                    res.llm_tags
                );
                assert_eq!(res.vram_mb, 0);
                assert!(!res.llm_tags.is_empty());
            }
        }
    }
}
