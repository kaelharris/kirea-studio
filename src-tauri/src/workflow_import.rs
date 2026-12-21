// Mirror of src/main/workflows/workflow-importer.ts — ComfyUI workflow
// analysis/installation for the Tauri parity bridge. Electron remains the
// fallback; user-visible error strings are reproduced verbatim.
#![allow(dead_code)]

use crate::character_store::chrono_now;
use crate::comfy_client::ComfyApiClient;
use crate::model_vault::open_vault_db;
use crate::native_runtime::resolve_comfy_install_layout;
use crate::pixel_recipe::OrderedMap;
use crate::settings_context;
use crate::settings_store::AppSettings;
use crate::story_store::new_uuid;
use crate::workflow_archive::{
    inspect_workflow_archive, read_workflow_archive_json, WorkflowArchiveEntry,
};
use crate::workflow_ledger::{lexical_resolve, WorkflowImportLedger, WorkflowImportRecord};
use serde::de::{MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const CIVITAI_API_BASE: &str = "https://civitai.com/api/v1";
const CIVITAI_DOWNLOAD_BASE: &str = "https://civitai.com/api/download/models";
const USER_AGENT: &str = "KireaStudio/1.0.1 (Windows Desktop)";
const MAX_WORKFLOW_BYTES: u64 = 5 * 1024 * 1024;
const MAX_ARCHIVE_BYTES: u64 = 20 * 1024 * 1024;
const MAX_ARCHIVE_WORKFLOWS: usize = 20;
const PREVIEW_TTL: Duration = Duration::from_secs(30 * 60);
const MAX_PREVIEWS: usize = 20;
const AVAILABILITY_CACHE_TTL: Duration = Duration::from_secs(15);

const MODEL_EXTENSIONS: &[&str] = &["safetensors", "ckpt", "pt", "pth", "bin", "gguf"];

const FRONTEND_NODE_TYPES: &[&str] = &[
    "Note",
    "MarkdownNote",
    "Reroute",
    "PrimitiveNode",
    "Comment",
    "Frame",
];

const VIDEO_NODE_TYPES: &[&str] = &[
    "CreateVideo",
    "SaveVideo",
    "SaveWEBM",
    "SaveAnimatedWEBP",
    "EmptyHunyuanLatentVideo",
    "EmptyLTXVLatentVideo",
    "LTXVImgToVideo",
    "LTXVImgToVideoInplace",
    "LTXVConditioning",
    "WanImageToVideo",
];

fn model_input_binding(class_type: &str) -> Option<(&'static str, &'static str)> {
    Some(match class_type {
        "CheckpointLoaderSimple" => ("ckpt_name", "checkpoint"),
        "CheckpointLoader" => ("ckpt_name", "checkpoint"),
        "unCLIPCheckpointLoader" => ("ckpt_name", "checkpoint"),
        "ImageOnlyCheckpointLoader" => ("ckpt_name", "checkpoint"),
        "UNETLoader" => ("unet_name", "diffusion_model"),
        "CLIPLoader" => ("clip_name", "text_encoder"),
        "DualCLIPLoader" => ("clip_name1", "text_encoder"),
        "TripleCLIPLoader" => ("clip_name1", "text_encoder"),
        "VAELoader" => ("vae_name", "vae"),
        "LoraLoader" => ("lora_name", "lora"),
        "LoraLoaderModelOnly" => ("lora_name", "lora"),
        "UpscaleModelLoader" => ("model_name", "upscale"),
        "ControlNetLoader" => ("control_net_name", "controlnet"),
        _ => return None,
    })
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
        _ => "models",
    }
}

// ---------------------------------------------------------------------------
// Order-preserving JSON value (JS Object.entries order drives node/inputs
// iteration; serde_json's default BTreeMap would alphabetize them).
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) enum WorkflowValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<WorkflowValue>),
    Object(OrderedMap<WorkflowValue>),
}

impl WorkflowValue {
    fn as_str(&self) -> Option<&str> {
        match self {
            WorkflowValue::String(value) => Some(value),
            _ => None,
        }
    }

    fn as_object(&self) -> Option<&OrderedMap<WorkflowValue>> {
        match self {
            WorkflowValue::Object(map) => Some(map),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&Vec<WorkflowValue>> {
        match self {
            WorkflowValue::Array(items) => Some(items),
            _ => None,
        }
    }

    fn get(&self, key: &str) -> Option<&WorkflowValue> {
        self.as_object().and_then(|map| map.get(key))
    }

    fn as_f64(&self) -> Option<f64> {
        match self {
            WorkflowValue::Number(value) => Some(*value),
            WorkflowValue::String(value) => value.trim().parse::<f64>().ok(),
            _ => None,
        }
    }

    /// JS `String(value)` for the primitive shapes workflows use.
    fn js_string(&self) -> Option<String> {
        Some(match self {
            WorkflowValue::String(value) => value.clone(),
            WorkflowValue::Number(value) => {
                if value.fract() == 0.0 && value.abs() < (i64::MAX as f64) {
                    format!("{}", *value as i64)
                } else {
                    value.to_string()
                }
            }
            WorkflowValue::Bool(true) => "true".into(),
            WorkflowValue::Bool(false) => "false".into(),
            WorkflowValue::Null => "null".into(),
            _ => return None,
        })
    }
}

struct WorkflowValueVisitor;

impl<'de> Visitor<'de> for WorkflowValueVisitor {
    type Value = WorkflowValue;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<Self::Value, E> {
        Ok(WorkflowValue::Bool(v))
    }

    fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
        Ok(WorkflowValue::Number(v as f64))
    }

    fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
        Ok(WorkflowValue::Number(v as f64))
    }

    fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
        Ok(WorkflowValue::Number(v))
    }

    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
        Ok(WorkflowValue::String(v.to_string()))
    }

    fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
        Ok(WorkflowValue::Null)
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
        Ok(WorkflowValue::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element::<WorkflowValue>()? {
            items.push(item);
        }
        Ok(WorkflowValue::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut out = OrderedMap::new();
        while let Some((key, value)) = map.next_entry::<String, WorkflowValue>()? {
            out.insert(key, value);
        }
        Ok(WorkflowValue::Object(out))
    }
}

impl<'de> Deserialize<'de> for WorkflowValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(WorkflowValueVisitor)
    }
}

impl Serialize for WorkflowValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            WorkflowValue::Null => serializer.serialize_none(),
            WorkflowValue::Bool(value) => serializer.serialize_bool(*value),
            WorkflowValue::Number(value) => {
                if value.fract() == 0.0 && value.abs() < (i64::MAX as f64) {
                    serializer.serialize_i64(*value as i64)
                } else {
                    serializer.serialize_f64(*value)
                }
            }
            WorkflowValue::String(value) => serializer.serialize_str(value),
            WorkflowValue::Array(items) => items.serialize(serializer),
            WorkflowValue::Object(map) => map.serialize(serializer),
        }
    }
}

// ---------------------------------------------------------------------------
// Parsed workflow model
// ---------------------------------------------------------------------------

pub(crate) struct ParsedWorkflowNode {
    pub id: String,
    pub class_type: String,
    pub inputs: Vec<(String, WorkflowValue)>,
    pub widget_values: Option<Vec<WorkflowValue>>,
}

pub(crate) struct ParsedWorkflow {
    pub format: &'static str,
    pub nodes: Vec<ParsedWorkflowNode>,
    pub subgraph_count: usize,
}

fn has_model_extension(file_name: &str) -> bool {
    let lower = file_name.to_lowercase();
    MODEL_EXTENSIONS
        .iter()
        .any(|ext| lower.ends_with(&format!(".{ext}")))
}

pub(crate) fn js_basename(raw: &str) -> String {
    // Node path.basename on win32 treats both separators as boundaries,
    // strips trailing separators, and drops a leading drive prefix
    // ("/x/y/" -> "y", "C:a" -> "a", root-only shapes -> "").
    let trimmed = raw.trim_end_matches(['/', '\\']);
    let bytes = trimmed.as_bytes();
    let body = if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        &trimmed[2..]
    } else {
        trimmed
    };
    match body.rfind(['/', '\\']) {
        Some(index) => body[index + 1..].to_string(),
        None => body.to_string(),
    }
}

/// Parses both ComfyUI formats: the editor's UI workflow document and the
/// API prompt object accepted by /prompt.
pub(crate) fn parse_workflow_json(text: &str) -> Result<ParsedWorkflow, String> {
    let stripped = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let root: WorkflowValue = serde_json::from_str(stripped)
        .map_err(|_| "The downloaded file is not valid JSON.".to_string())?;

    if let Some(nodes_raw) = root.get("nodes").and_then(|value| value.as_array()) {
        if root.as_object().is_some() {
            let mut nodes = Vec::new();
            for raw in nodes_raw {
                let Some(class_type) = raw.get("type").and_then(|value| value.as_str()) else {
                    continue;
                };
                let widgets = match raw.get("widgets_values") {
                    Some(WorkflowValue::Array(items)) => Some(items.clone()),
                    Some(WorkflowValue::Object(map)) => {
                        Some(map.values().cloned().collect::<Vec<_>>())
                    }
                    _ => None,
                };
                let id = raw
                    .get("id")
                    .filter(|value| !matches!(value, WorkflowValue::Null))
                    .and_then(|value| value.js_string())
                    .unwrap_or_else(|| "?".into());
                nodes.push(ParsedWorkflowNode {
                    id,
                    class_type: class_type.to_string(),
                    inputs: Vec::new(),
                    widget_values: widgets,
                });
            }
            if nodes.is_empty() {
                return Err("This UI workflow does not contain any nodes.".into());
            }
            let subgraph_count = root
                .get("definitions")
                .and_then(|definitions| definitions.get("subgraphs"))
                .and_then(|subgraphs| subgraphs.as_array())
                .map(|subgraphs| subgraphs.len())
                .unwrap_or(0);
            return Ok(ParsedWorkflow {
                format: "ui",
                nodes,
                subgraph_count,
            });
        }
    }

    if let Some(map) = root.as_object() {
        let entries: Vec<(&String, &WorkflowValue)> = map.iter().collect();
        let is_api_prompt = !entries.is_empty()
            && entries.iter().all(|(_key, entry)| {
                entry.as_object().is_some_and(|node| {
                    node.get("class_type")
                        .and_then(|value| value.as_str())
                        .is_some()
                        && node
                            .get("inputs")
                            .and_then(|value| value.as_object())
                            .is_some()
                })
            });
        if is_api_prompt {
            let nodes = entries
                .iter()
                .map(|(key, entry)| {
                    let node = entry.as_object().expect("checked above");
                    let class_type = node
                        .get("class_type")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .to_string();
                    let inputs = node
                        .get("inputs")
                        .and_then(|value| value.as_object())
                        .map(|map| {
                            map.iter()
                                .map(|(key, value)| (key.clone(), value.clone()))
                                .collect()
                        })
                        .unwrap_or_default();
                    ParsedWorkflowNode {
                        id: (*key).clone(),
                        class_type,
                        inputs,
                        widget_values: None,
                    }
                })
                .collect();
            return Ok(ParsedWorkflow {
                format: "api",
                nodes,
                subgraph_count: 0,
            });
        }
    }

    Err(
        "This file is not a ComfyUI workflow. Expected a UI workflow (nodes/links) or an API prompt (class_type/inputs)."
            .into(),
    )
}

pub(crate) fn classify_model(class_type: &str, input_name: &str, filename: &str) -> &'static str {
    if let Some((bound_input, category)) = model_input_binding(class_type) {
        if bound_input == input_name {
            return category;
        }
    }
    if class_type.contains("Lora") {
        return "lora";
    }
    if class_type.contains("VAE") {
        return "vae";
    }
    if class_type.contains("Upscale") {
        return "upscale";
    }
    if class_type.contains("ControlNet") {
        return "controlnet";
    }
    if class_type.contains("CLIP") {
        return "text_encoder";
    }
    if class_type.contains("Checkpoint") {
        return "checkpoint";
    }
    if class_type.contains("UNET") {
        return "diffusion_model";
    }

    let lower = filename.to_lowercase();
    if lower.contains("control") {
        return "controlnet";
    }
    if lower.contains("lora") {
        return "lora";
    }
    if lower.contains("vae") {
        return "vae";
    }
    if lower.ends_with(".pt") || lower.ends_with(".pth") {
        return "upscale";
    }
    fn re_test(hay: &str, pattern: &str) -> bool {
        regex::Regex::new(pattern)
            .map(|re| re.is_match(hay))
            .unwrap_or(false)
    }
    if re_test(&lower, r"(umt5|t5xxl|t5|clip|qwen)") {
        return "text_encoder";
    }
    if re_test(&lower, r"(wan|ltx|unet|diffusion)") {
        return "diffusion_model";
    }
    if re_test(&lower, r"(xl|sd15|illustrious|pony)") {
        return "checkpoint";
    }
    "unknown"
}

fn expected_folder(category: &str) -> &'static str {
    category_folder(category)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkflowModelReference {
    pub node_id: String,
    pub node_class: String,
    pub input_name: String,
    pub filename: String,
    pub category: String,
    pub expected_folder: String,
    pub installed: bool,
}

#[derive(Clone)]
struct InstalledModelBucket {
    category: String,
}

pub(crate) fn collect_model_references(
    parsed: &ParsedWorkflow,
    models: &[crate::model_vault::ModelRecord],
) -> (Vec<WorkflowModelReference>, Vec<String>) {
    let mut by_basename: HashMap<String, Vec<InstalledModelBucket>> = HashMap::new();
    for model in models {
        if !model.installed {
            continue;
        }
        let source = if model.file_path.is_empty() {
            model.relative_path.clone()
        } else {
            model.file_path.clone()
        };
        let basename = js_basename(&source).to_lowercase();
        by_basename
            .entry(basename)
            .or_default()
            .push(InstalledModelBucket {
                category: model.category.clone(),
            });
    }

    let mut references: Vec<WorkflowModelReference> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let mut add_reference = |node: &ParsedWorkflowNode, input_name: &str, filename_raw: &str| {
        let filename = filename_raw.trim();
        if filename.is_empty() || !has_model_extension(filename) {
            return;
        }
        let category = classify_model(&node.class_type, input_name, filename);
        let key = format!("{}:{}:{}", node.id, category, filename.to_lowercase());
        if seen.contains(&key) {
            return;
        }
        seen.insert(key);

        let candidates = by_basename
            .get(&js_basename(filename).to_lowercase())
            .cloned()
            .unwrap_or_default();
        let mut match_index: Option<usize> = None;
        if let Some(index) = candidates
            .iter()
            .position(|candidate| category == "unknown" || candidate.category == category)
        {
            match_index = Some(index);
        } else if category != "unknown" && !candidates.is_empty() {
            match_index = Some(0);
            let found = candidates[0].category.clone();
            warnings.push(format!(
                "'{filename}' is installed as a {found}, but {} expects it in {}.",
                node.class_type,
                expected_folder(category)
            ));
        }
        if category == "unknown" && !candidates.is_empty() {
            warnings.push(format!(
                "Could not classify '{filename}' from {}; verify it sits in the correct ComfyUI model folder.",
                node.class_type
            ));
        }

        references.push(WorkflowModelReference {
            node_id: node.id.clone(),
            node_class: node.class_type.clone(),
            input_name: input_name.to_string(),
            filename: filename.to_string(),
            category: category.to_string(),
            expected_folder: expected_folder(category).to_string(),
            installed: match_index.is_some(),
        });
    };

    for node in &parsed.nodes {
        if let Some((expected_input, _category)) = model_input_binding(&node.class_type) {
            let from_input = node
                .inputs
                .iter()
                .find(|(key, _)| key == expected_input)
                .map(|(_, value)| value);
            if let Some(value) = from_input.and_then(|value| value.as_str()) {
                add_reference(node, expected_input, value);
            } else if let Some(widgets) = &node.widget_values {
                let widget = widgets
                    .iter()
                    .filter_map(|value| value.as_str())
                    .find(|value| has_model_extension(value));
                if let Some(widget) = widget {
                    add_reference(node, expected_input, widget);
                }
            }
        }

        for (input_name, value) in &node.inputs {
            if let Some(string) = value.as_str() {
                add_reference(node, input_name, string);
            }
        }

        if let Some(widgets) = &node.widget_values {
            for (index, value) in widgets.iter().enumerate() {
                let Some(string) = value.as_str() else {
                    continue;
                };
                if !has_model_extension(string) {
                    continue;
                }
                let input_name = if model_input_binding(&node.class_type).is_some() && index == 0 {
                    model_input_binding(&node.class_type).unwrap().0
                } else {
                    "widget"
                };
                add_reference(node, input_name, string);
            }
        }
    }

    (references, warnings)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkflowNodeClassReport {
    pub class_type: String,
    pub count: i64,
    pub available: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkflowImportReport {
    pub preview_id: String,
    pub name: String,
    pub format: String,
    pub source_kind: String,
    pub source_label: String,
    pub size_bytes: i64,
    pub node_count: i64,
    pub video: bool,
    pub runtime_checked: bool,
    pub installable: bool,
    pub node_classes: Vec<WorkflowNodeClassReport>,
    pub missing_node_classes: Vec<String>,
    pub model_references: Vec<WorkflowModelReference>,
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
    pub civitai_model_id: Option<i64>,
    pub civitai_version_id: Option<i64>,
    pub original_file_name: Option<String>,
    pub source_url: Option<String>,
    pub archive_entry: Option<String>,
}

pub(crate) struct WorkflowAnalysisOptions {
    pub name: String,
    pub source_kind: String,
    pub source_label: String,
    pub available_node_classes: Option<HashSet<String>>,
    pub runtime_checked: bool,
    pub civitai_model_id: Option<i64>,
    pub civitai_version_id: Option<i64>,
    pub original_file_name: Option<String>,
    pub source_url: Option<String>,
    pub archive_entry: Option<String>,
}

/// Approximates JS `String.prototype.localeCompare` for the ASCII class names
/// workflows carry: primary order is case-insensitive, ties break by bytes.
fn locale_like_compare(left: &str, right: &str) -> std::cmp::Ordering {
    let lower_left = left.to_lowercase();
    let lower_right = right.to_lowercase();
    lower_left.cmp(&lower_right).then_with(|| left.cmp(right))
}

pub(crate) fn analyze_workflow_text(
    text: &str,
    options: &WorkflowAnalysisOptions,
    models: &[crate::model_vault::ModelRecord],
) -> Result<WorkflowImportReport, String> {
    let parsed = parse_workflow_json(text)?;
    let mut warnings: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();

    let mut backend_classes: Vec<(String, i64)> = Vec::new();
    for node in &parsed.nodes {
        if FRONTEND_NODE_TYPES.contains(&node.class_type.as_str()) {
            continue;
        }
        if node.class_type.contains('>') {
            continue; // subgraph instance placeholder
        }
        if let Some(entry) = backend_classes
            .iter_mut()
            .find(|(class_type, _)| *class_type == node.class_type)
        {
            entry.1 += 1;
        } else {
            backend_classes.push((node.class_type.clone(), 1));
        }
    }

    let mut node_classes: Vec<WorkflowNodeClassReport> = backend_classes
        .into_iter()
        .map(|(class_type, count)| {
            let available = options
                .available_node_classes
                .as_ref()
                .map(|availability| availability.contains(&class_type));
            WorkflowNodeClassReport {
                class_type,
                count,
                available,
            }
        })
        .collect();
    node_classes.sort_by(|left, right| locale_like_compare(&left.class_type, &right.class_type));

    let missing_node_classes: Vec<String> = options
        .available_node_classes
        .as_ref()
        .map(|_| {
            node_classes
                .iter()
                .filter(|node| !node.available.unwrap_or(false))
                .map(|node| node.class_type.clone())
                .collect()
        })
        .unwrap_or_default();

    let (references, model_warnings) = collect_model_references(&parsed, models);
    warnings.extend(model_warnings);
    let missing_models = references
        .iter()
        .filter(|reference| !reference.installed)
        .count();
    if missing_models > 0 {
        warnings.push(format!(
            "{missing_models} referenced model file(s) were not found in Kirea's scanned model folders."
        ));
    }
    if references.is_empty() {
        notes.push(
            "No model file references were detected; verify the workflow's loader nodes.".into(),
        );
    }
    if parsed.subgraph_count > 0 {
        warnings.push(format!(
            "This workflow defines {} subgraph(s); confirm they open in your ComfyUI version.",
            parsed.subgraph_count
        ));
    }

    let video = parsed
        .nodes
        .iter()
        .any(|node| VIDEO_NODE_TYPES.contains(&node.class_type.as_str()))
        || parsed
            .nodes
            .iter()
            .any(|node| node.class_type.to_lowercase().contains("video"));

    if parsed.format == "ui" {
        notes.push(
            "UI-format workflow: it can be installed into ComfyUI's workflow browser.".into(),
        );
    } else {
        notes.push(
            "API prompt format: this is a /prompt graph, not a ComfyUI editor workflow, so it can be validated but not installed into the workflow browser."
                .into(),
        );
    }
    if !options.runtime_checked {
        notes.push("ComfyUI node availability was not verified.".into());
    }
    if video {
        notes
            .push("Video workflow: ComfyUI 0.3.30+ is required for the native video nodes.".into());
    }

    Ok(WorkflowImportReport {
        preview_id: String::new(),
        name: options.name.clone(),
        format: parsed.format.to_string(),
        source_kind: options.source_kind.clone(),
        source_label: options.source_label.clone(),
        size_bytes: text.len() as i64,
        node_count: parsed.nodes.len() as i64,
        video,
        runtime_checked: options.runtime_checked,
        installable: parsed.format == "ui",
        node_classes,
        missing_node_classes,
        model_references: references,
        warnings,
        notes,
        civitai_model_id: options.civitai_model_id,
        civitai_version_id: options.civitai_version_id,
        original_file_name: options.original_file_name.clone(),
        source_url: options.source_url.clone(),
        archive_entry: options.archive_entry.clone(),
    })
}

pub(crate) fn resolve_workflows_dir(settings: &AppSettings) -> Option<String> {
    if settings.runtime_mode == "managed" {
        return Some(
            Path::new(&settings.cache_directory)
                .join("comfy-user")
                .join("default")
                .join("workflows")
                .to_string_lossy()
                .into_owned(),
        );
    }
    let layout = resolve_comfy_install_layout(&settings.external_comfy_path)?;
    Some(
        layout
            .comfy_dir
            .join("user")
            .join("default")
            .join("workflows")
            .to_string_lossy()
            .into_owned(),
    )
}

pub(crate) fn sanitize_workflow_file_base(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| {
            if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
                || (ch as u32) < 0x20
            {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let collapsed = cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(' ')
        .to_string();
    let collapsed = collapsed.trim_start_matches('.').to_string();
    let collapsed = collapsed.trim_end_matches(['.', ' ']).to_string();
    let base = if collapsed.is_empty() {
        "imported-workflow".to_string()
    } else {
        collapsed
    };
    base.chars().take(120).collect()
}

fn normalized_parts(path: &Path) -> Vec<String> {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy().to_lowercase())
        .collect()
}

pub(crate) fn is_path_inside_workflows_dir(file_path: &str, workflows_dir: &str) -> bool {
    let dir = lexical_resolve(workflows_dir);
    let file = lexical_resolve(file_path);
    let dir_parts = normalized_parts(&dir);
    let file_parts = normalized_parts(&file);
    if file_parts.len() <= dir_parts.len() {
        return false;
    }
    dir_parts
        .iter()
        .zip(file_parts.iter())
        .all(|(left, right)| left == right)
}

fn is_forbidden_hostname(hostname: &str) -> bool {
    let host = hostname
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_lowercase();
    if host.is_empty() {
        return true;
    }
    if host == "localhost" || host.ends_with(".local") {
        return true;
    }
    if host.contains(':')
        && (host == "::1"
            || host.starts_with("fe80")
            || host.starts_with("fc")
            || host.starts_with("fd"))
    {
        return true;
    }
    if regex::Regex::new(r"^\d+\.\d+\.\d+\.\d+$")
        .unwrap()
        .is_match(&host)
    {
        let octets: Vec<i32> = host
            .split('.')
            .filter_map(|part| part.parse::<i32>().ok())
            .collect();
        let a = octets.first().copied().unwrap_or(-1);
        let b = octets.get(1).copied().unwrap_or(-1);
        if a == 10 || a == 127 || a == 0 {
            return true;
        }
        if a == 169 && b == 254 {
            return true;
        }
        if a == 192 && b == 168 {
            return true;
        }
        if a == 172 && (16..=31).contains(&b) {
            return true;
        }
    }
    false
}

pub(crate) fn assert_safe_workflow_url(raw: &str) -> Result<url::Url, String> {
    let url = url::Url::parse(raw.trim()).map_err(|_| "Enter a valid workflow URL.".to_string())?;
    if url.scheme() != "https" {
        return Err("Workflow downloads require an HTTPS URL.".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Workflow URLs must not contain embedded credentials.".into());
    }
    if is_forbidden_hostname(url.host_str().unwrap_or_default()) {
        return Err(
            "Local and private network URLs are not allowed for workflow downloads.".into(),
        );
    }
    Ok(url)
}

fn civitai_model_id(url: &url::Url) -> Option<i64> {
    let re = regex::Regex::new(r"/models/(\d+)").unwrap();
    re.captures(url.path())
        .and_then(|caps| caps[1].parse::<i64>().ok())
}

fn workflow_client(timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|error| format!("Could not initialize the workflow HTTP client: {error}"))
}

async fn fetch_civitai_workflow_target(
    url: &url::Url,
    model_id: i64,
    api_key: Option<&str>,
) -> Result<(String, String, String), String> {
    let client = workflow_client(Duration::from_secs(15))?;
    let mut request = client
        .get(format!("{CIVITAI_API_BASE}/models/{model_id}"))
        .header(reqwest::header::ACCEPT, "application/json")
        .header(reqwest::header::USER_AGENT, USER_AGENT);
    if let Some(key) = api_key.filter(|key| !key.is_empty()) {
        request = request.header(reqwest::header::AUTHORIZATION, format!("Bearer {key}"));
    }
    let response = request.send().await.map_err(|error| {
        // Node fetch surfaces error.message (reqwest's Display already includes
        // the kind); the wrapper text is byte-identical.
        format!("Unable to reach Civitai. {error}")
    })?;
    let status = response.status().as_u16();
    if status == 401 || status == 403 {
        return Err(if api_key.is_some() {
            "Civitai rejected the stored API key. Update it in Settings → Civitai Hub.".into()
        } else {
            "Civitai requires an API key for this workflow. Add one in Settings → Civitai Hub."
                .into()
        });
    }
    if status != 200 && !(200..300).contains(&status) {
        return Err(format!("Civitai metadata request failed (HTTP {status})."));
    }
    let payload: Value = response
        .json()
        .await
        .map_err(|_| "Civitai returned an unreadable metadata response.".to_string())?;

    let versions: Vec<Value> = payload
        .get("modelVersions")
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    let requested_version_id = url
        .query_pairs()
        .find(|(key, _)| key == "modelVersionId")
        .map(|(_, value)| value.to_string())
        .unwrap_or_default();
    let requested: f64 = if requested_version_id.trim().is_empty() {
        0.0
    } else {
        requested_version_id
            .trim()
            .parse::<f64>()
            .unwrap_or(f64::NAN)
    };
    let mut version: Option<&Value> = None;
    if requested.is_finite() && requested > 0.0 {
        version = versions
            .iter()
            .find(|entry| entry.get("id").and_then(|value| value.as_f64()) == Some(requested));
    }
    if version.is_none() {
        let with_json: Vec<&Value> = versions
            .iter()
            .filter(|entry| {
                entry
                    .get("files")
                    .and_then(|files| files.as_array())
                    .map(|files| {
                        files.iter().any(|file| {
                            file.get("name")
                                .and_then(|name| name.as_str())
                                .unwrap_or_default()
                                .to_lowercase()
                                .ends_with(".json")
                        })
                    })
                    .unwrap_or(false)
            })
            .collect();
        if with_json.len() == 1 {
            version = with_json.first().copied();
        } else if with_json.is_empty() {
            return Err("This Civitai model has no JSON workflow file.".into());
        } else {
            return Err(
                "This Civitai model has multiple workflow versions. Open the version you want and paste its modelVersionId URL."
                    .into(),
            );
        }
    }
    let version = version
        .filter(|entry| entry.get("id").and_then(|value| value.as_i64()).is_some())
        .ok_or_else(|| "Could not resolve a Civitai workflow version.".to_string())?;
    let version_id = version
        .get("id")
        .and_then(|value| value.as_i64())
        .unwrap_or(0);

    let file = version
        .get("files")
        .and_then(|files| files.as_array())
        .and_then(|files| {
            files.iter().find(|file| {
                file.get("name")
                    .and_then(|name| name.as_str())
                    .unwrap_or_default()
                    .to_lowercase()
                    .ends_with(".json")
            })
        });
    let download_url = file
        .and_then(|file| file.get("downloadUrl"))
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .trim();
    let download_url = if download_url.is_empty() {
        format!("{CIVITAI_DOWNLOAD_BASE}/{version_id}")
    } else {
        download_url.to_string()
    };
    let model_name = {
        let trimmed = payload
            .get("name")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .trim();
        if trimmed.is_empty() {
            format!("Civitai model {model_id}")
        } else {
            trimmed.to_string()
        }
    };
    let version_name = {
        let trimmed = version
            .get("name")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .trim();
        if trimmed.is_empty() {
            format!("Version {version_id}")
        } else {
            trimmed.to_string()
        }
    };
    Ok((model_name, version_name, download_url))
}

async fn fetch_workflow_buffer(
    url: &str,
    api_key: Option<&str>,
    max_bytes: u64,
    accept: &str,
) -> Result<Vec<u8>, String> {
    let parsed = assert_safe_workflow_url(url)?;
    let client = workflow_client(Duration::from_secs(30))?;
    let mut request = client
        .get(parsed.clone())
        .header(reqwest::header::ACCEPT, accept)
        .header(reqwest::header::USER_AGENT, USER_AGENT);
    if parsed
        .host_str()
        .unwrap_or_default()
        .ends_with("civitai.com")
    {
        if let Some(key) = api_key.filter(|key| !key.is_empty()) {
            request = request.header(reqwest::header::AUTHORIZATION, format!("Bearer {key}"));
        }
    }
    let response = request
        .send()
        .await
        .map_err(|error| format!("Unable to download the workflow. {error}"))?;
    let status = response.status().as_u16();
    if status == 401 || status == 403 {
        return Err(if api_key.is_some() {
            "Civitai rejected the request. Check the stored API key in Settings → Civitai Hub."
                .into()
        } else {
            "This workflow is gated. Add a Civitai API key in Settings → Civitai Hub, then retry."
                .into()
        });
    }
    if status == 404 {
        return Err("Civitai could not find that workflow file (HTTP 404).".into());
    }
    if status == 429 {
        return Err("Civitai rate limit reached. Wait a moment before downloading again.".into());
    }
    if !(200..300).contains(&status) {
        return Err(format!("Workflow download failed (HTTP {status})."));
    }
    let content_length = response
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);
    if content_length > max_bytes {
        return Err(format!(
            "The workflow file exceeds the {} MB limit.",
            (max_bytes as f64 / (1024.0 * 1024.0)).round() as i64
        ));
    }
    let buffer = response
        .bytes()
        .await
        .map_err(|error| format!("Unable to download the workflow. {error}"))?;
    if buffer.len() as u64 > max_bytes {
        return Err(format!(
            "The workflow file exceeds the {} MB limit.",
            (max_bytes as f64 / (1024.0 * 1024.0)).round() as i64
        ));
    }
    let head = String::from_utf8_lossy(&buffer[..buffer.len().min(64)])
        .trim_start()
        .to_lowercase();
    if head.starts_with("<!doctype html") || head.starts_with("<html") {
        return Err(
            "That URL returned a web page, not a workflow file. Use a direct download link.".into(),
        );
    }
    Ok(buffer.to_vec())
}

async fn fetch_workflow_text(url: &str, api_key: Option<&str>) -> Result<String, String> {
    let buffer = fetch_workflow_buffer(
        url,
        api_key,
        MAX_WORKFLOW_BYTES,
        "application/json, text/plain;q=0.9, */*;q=0.5",
    )
    .await?;
    Ok(String::from_utf8_lossy(&buffer).into_owned())
}

// ---------------------------------------------------------------------------
// Importer state (preview store + node-availability cache)
// ---------------------------------------------------------------------------

struct StoredPreview {
    text: String,
    report: WorkflowImportReport,
    created_at: Instant,
}

static PREVIEWS: OnceLock<Mutex<Vec<(String, StoredPreview)>>> = OnceLock::new();
type NodeClassCache = Mutex<Option<(Instant, Option<HashSet<String>>, bool)>>;
static AVAILABILITY_CACHE: OnceLock<NodeClassCache> = OnceLock::new();

fn previews() -> &'static Mutex<Vec<(String, StoredPreview)>> {
    PREVIEWS.get_or_init(|| Mutex::new(Vec::new()))
}

fn prune_previews_locked(entries: &mut Vec<(String, StoredPreview)>) {
    entries.retain(|(_id, preview)| preview.created_at.elapsed() < PREVIEW_TTL);
    while entries.len() >= MAX_PREVIEWS {
        if entries.is_empty() {
            break;
        }
        entries.remove(0);
    }
}

pub(crate) fn civitai_api_key(_app: &tauri::AppHandle) -> Option<String> {
    let Ok(user_data_dir) = crate::resolve_legacy_user_data_dir() else {
        return None;
    };
    let credentials = crate::credential_store::CredentialStore::new(user_data_dir);
    match credentials.get(crate::credential_store::CredentialKind::Civitai) {
        Ok(Some(secret)) => {
            let text = secret.expose_secret().trim().to_string();
            (!text.is_empty()).then_some(text)
        }
        _ => None,
    }
}

async fn connected_node_classes(app: &tauri::AppHandle) -> (Option<HashSet<String>>, bool) {
    let cache = AVAILABILITY_CACHE.get_or_init(|| Mutex::new(None));
    {
        let guard = cache.lock().unwrap_or_else(|error| error.into_inner());
        if let Some((at, classes, runtime_checked)) = guard.as_ref() {
            if at.elapsed() < AVAILABILITY_CACHE_TTL {
                return (classes.clone(), *runtime_checked);
            }
        }
    }
    let Ok(settings) = settings_for_app(app) else {
        return (None, false);
    };
    let result = async {
        let client = ComfyApiClient::new(&settings.comfy_host, settings.comfy_port).ok()?;
        client.get_system_stats().await.ok()?;
        client.list_node_classes().await.ok()
    }
    .await;
    let classes = result;
    let runtime_checked = classes.is_some();
    let mut guard = cache.lock().unwrap_or_else(|error| error.into_inner());
    *guard = Some((Instant::now(), classes.clone(), runtime_checked));
    (classes, runtime_checked)
}

pub(crate) fn settings_for_app(app: &tauri::AppHandle) -> Result<AppSettings, String> {
    let (store, defaults, _) = settings_context(app)?;
    store.load(&defaults).map_err(|error| error.to_string())
}

fn models_for_analysis() -> Vec<crate::model_vault::ModelRecord> {
    let Ok(connection) = open_vault_db() else {
        return Vec::new();
    };
    crate::model_vault::list_models_from_db(&connection, None).unwrap_or_default()
}

pub(crate) fn ledger_for(settings: &AppSettings) -> WorkflowImportLedger {
    WorkflowImportLedger::new(
        Path::new(&settings.cache_directory).join("workflow-import-ledger.json"),
    )
}

#[allow(clippy::too_many_arguments)]
async fn analyze_text(
    app: &tauri::AppHandle,
    text: String,
    name: String,
    source_kind: String,
    source_label: String,
    civitai_model_id: Option<i64>,
    civitai_version_id: Option<i64>,
    original_file_name: Option<String>,
    source_url: Option<String>,
    archive_entry: Option<String>,
) -> Result<WorkflowImportReport, String> {
    let (available, runtime_checked) = connected_node_classes(app).await;
    let options = WorkflowAnalysisOptions {
        name,
        source_kind,
        source_label,
        available_node_classes: available,
        runtime_checked,
        civitai_model_id,
        civitai_version_id,
        original_file_name,
        source_url,
        archive_entry,
    };
    let mut report = analyze_workflow_text(&text, &options, &models_for_analysis())?;
    let preview_id = new_uuid();
    report.preview_id = preview_id.clone();
    let mut entries = previews().lock().unwrap_or_else(|error| error.into_inner());
    prune_previews_locked(&mut entries);
    entries.push((
        preview_id.clone(),
        StoredPreview {
            text,
            report: report.clone(),
            created_at: Instant::now(),
        },
    ));
    Ok(report)
}

pub(crate) async fn analyze_url(
    app: &tauri::AppHandle,
    raw_url: &str,
    meta_name: Option<String>,
    meta_civitai_model_id: Option<i64>,
    meta_civitai_version_id: Option<i64>,
    meta_original_file_name: Option<String>,
    meta_source_url: Option<String>,
) -> Result<WorkflowImportReport, String> {
    let url = assert_safe_workflow_url(raw_url)?;
    let api_key = civitai_api_key(app);
    let mut download_url = url.to_string();
    let basename = strip_json_ci(&js_basename(url.path()));
    let mut name = if basename.is_empty() {
        url.host_str().unwrap_or_default().to_string()
    } else {
        basename
    };

    if let Some(model_id) = civitai_model_id(&url) {
        let (model_name, version_name, target) =
            fetch_civitai_workflow_target(&url, model_id, api_key.as_deref()).await?;
        download_url = target;
        name = format!("{model_name} - {version_name}");
    }

    let text = fetch_workflow_text(&download_url, api_key.as_deref()).await?;
    let source_kind = if meta_civitai_model_id.is_some() {
        "civitai".to_string()
    } else {
        "url".to_string()
    };
    let source_url = meta_source_url.or_else(|| Some(url.to_string()));
    analyze_text(
        app,
        text,
        meta_name.unwrap_or(name),
        source_kind,
        url.to_string(),
        meta_civitai_model_id,
        meta_civitai_version_id,
        meta_original_file_name,
        source_url,
        None,
    )
    .await
}

pub(crate) async fn analyze_file(
    app: &tauri::AppHandle,
    file_path: &str,
    meta_name: Option<String>,
    meta_civitai_model_id: Option<i64>,
    meta_civitai_version_id: Option<i64>,
    meta_original_file_name: Option<String>,
    meta_source_url: Option<String>,
) -> Result<WorkflowImportReport, String> {
    if !file_path.to_lowercase().ends_with(".json") {
        return Err("Choose a ComfyUI workflow .json file.".into());
    }
    let metadata = fs::metadata(file_path)
        .map_err(|_| "The selected workflow path is not a file.".to_string())?;
    if !metadata.is_file() {
        return Err("The selected workflow path is not a file.".into());
    }
    if metadata.len() > MAX_WORKFLOW_BYTES {
        return Err("Workflow JSON is larger than the 5 MB import limit.".into());
    }
    let text = fs::read_to_string(file_path).unwrap_or_default();
    let original = js_basename(file_path);
    analyze_text(
        app,
        text,
        meta_name.unwrap_or_else(|| strip_json_ci(&original)),
        "file".into(),
        file_path.to_string(),
        meta_civitai_model_id,
        meta_civitai_version_id,
        meta_original_file_name.or(Some(original)),
        meta_source_url,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn analyze_archive_buffer(
    app: &tauri::AppHandle,
    buffer: Vec<u8>,
    archive_name: String,
    name_prefix: Option<String>,
    source_label: Option<String>,
    civitai_model_id: Option<i64>,
    civitai_version_id: Option<i64>,
    source_url: Option<String>,
) -> Result<Value, String> {
    let inspection = inspect_workflow_archive(&buffer)?;
    let mut warnings = inspection.warnings.clone();
    let prefix = name_prefix.unwrap_or_else(|| {
        archive_name
            .strip_suffix(".zip")
            .or_else(|| {
                if archive_name.to_lowercase().ends_with(".zip") {
                    Some(&archive_name[..archive_name.len() - 4])
                } else {
                    None
                }
            })
            .unwrap_or(&archive_name)
            .to_string()
    });
    let source_label = source_label.unwrap_or_else(|| archive_name.clone());
    let entries: Vec<&WorkflowArchiveEntry> = inspection
        .json_entries
        .iter()
        .take(MAX_ARCHIVE_WORKFLOWS)
        .collect();
    if inspection.json_entries.len() > MAX_ARCHIVE_WORKFLOWS {
        warnings.push(format!(
            "The archive contains {} JSON files; only the first {MAX_ARCHIVE_WORKFLOWS} were analyzed.",
            inspection.json_entries.len()
        ));
    }
    if inspection.json_entries.is_empty() {
        return Err("The archive does not contain a JSON workflow file.".into());
    }

    let mut base_counts: HashMap<String, u32> = HashMap::new();
    for entry in &inspection.json_entries {
        let base = strip_json_ci(&entry.file_name).to_lowercase();
        *base_counts.entry(base).or_insert(0) += 1;
    }

    let mut candidates: Vec<Value> = Vec::new();
    for entry in entries {
        let text = match read_workflow_archive_json(&buffer, entry) {
            Ok(text) => text,
            Err(error) => {
                warnings.push(format!("Skipped '{}': {error}", entry.path));
                continue;
            }
        };
        if text.len() as u64 > MAX_WORKFLOW_BYTES {
            warnings.push(format!(
                "Skipped '{}': workflow JSON is larger than the 5 MB limit.",
                entry.path
            ));
            continue;
        }
        let base = strip_json_ci(&entry.file_name);
        let name = if base_counts.get(&base.to_lowercase()).copied().unwrap_or(0) > 1 {
            format!("{} - {}", prefix, strip_json_ci(&entry.path))
        } else {
            format!("{prefix} - {base}")
        };
        match analyze_text(
            app,
            text,
            name,
            "archive".into(),
            source_label.clone(),
            civitai_model_id,
            civitai_version_id,
            Some(entry.path.clone()),
            source_url.clone(),
            Some(entry.path.clone()),
        )
        .await
        {
            Ok(report) => candidates.push(json!({
                "entryPath": entry.path,
                "fileName": entry.file_name,
                "sizeBytes": entry.uncompressed_size,
                "report": report,
            })),
            Err(error) => warnings.push(format!("Skipped '{}': {error}", entry.path)),
        }
    }

    if candidates.is_empty() {
        return Err(
            "No valid ComfyUI workflow JSON was found in the archive. Nothing was installed."
                .into(),
        );
    }
    candidates.sort_by(|left, right| {
        let left_installable = left
            .get("report")
            .and_then(|report| report.get("installable"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let right_installable = right
            .get("report")
            .and_then(|report| report.get("installable"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        right_installable.cmp(&left_installable).then_with(|| {
            locale_like_compare(
                left["entryPath"].as_str().unwrap_or_default(),
                right["entryPath"].as_str().unwrap_or_default(),
            )
        })
    });
    Ok(json!({
        "archiveName": archive_name,
        "sourceLabel": source_label,
        "candidates": candidates,
        "warnings": warnings,
    }))
}

fn strip_json_ci(name: &str) -> String {
    if name.to_lowercase().ends_with(".json") {
        name[..name.len() - 5].to_string()
    } else {
        name.to_string()
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn analyze_workflow_archive_url(
    app: &tauri::AppHandle,
    raw_url: &str,
    archive_name: Option<String>,
    name_prefix: Option<String>,
    source_label: Option<String>,
    civitai_model_id: Option<i64>,
    civitai_version_id: Option<i64>,
    source_url: Option<String>,
) -> Result<Value, String> {
    let url = assert_safe_workflow_url(raw_url)?;
    let buffer = fetch_workflow_buffer(
        url.as_str(),
        civitai_api_key(app).as_deref(),
        MAX_ARCHIVE_BYTES,
        "application/zip, application/octet-stream;q=0.9, */*;q=0.5",
    )
    .await?;
    let derived_name = {
        let basename = js_basename(url.path());
        if basename.is_empty() {
            "civitai-workflow.zip".to_string()
        } else {
            basename
        }
    };
    let archive_name = archive_name.unwrap_or(derived_name);
    let source_url = source_url.or_else(|| Some(url.to_string()));
    analyze_archive_buffer(
        app,
        buffer,
        archive_name,
        name_prefix,
        Some(source_label.clone().unwrap_or_else(|| url.to_string())),
        civitai_model_id,
        civitai_version_id,
        source_url,
    )
    .await
}

pub(crate) fn install_preview(app: &tauri::AppHandle, preview_id: &str) -> Result<Value, String> {
    let preview = {
        let entries = previews().lock().unwrap_or_else(|error| error.into_inner());
        entries
            .iter()
            .find(|(id, _)| id == preview_id)
            .map(|(_, preview)| (preview.text.clone(), preview.report.clone()))
            .ok_or_else(|| {
                "This workflow analysis expired. Analyze the workflow again.".to_string()
            })?
    };
    if !preview.1.installable {
        return Err(
            "API prompt graphs cannot be installed into ComfyUI's workflow browser. Use a UI-format workflow."
                .into(),
        );
    }
    let settings = settings_for_app(app)?;
    let Some(workflows_dir) = resolve_workflows_dir(&settings) else {
        return Err(
            "Kirea could not locate the ComfyUI installation. Set the ComfyUI path in Settings → Runtime, then retry."
                .into(),
        );
    };
    let dir = PathBuf::from(&workflows_dir);
    fs::create_dir_all(&dir)
        .map_err(|error| format!("Could not create the workflow folder: {error}"))?;
    let base = sanitize_workflow_file_base(&preview.1.name);
    let mut file_name = format!("{base}.json");
    let mut counter = 1i64;
    while dir.join(&file_name).exists() {
        file_name = format!("{base}-{counter}.json");
        counter += 1;
    }
    let file_path = dir.join(&file_name);
    fs::write(&file_path, preview.0.as_bytes())
        .map_err(|error| format!("Could not write the workflow file: {error}"))?;
    record_installation(
        &settings,
        &preview.1,
        &file_name,
        &file_path.to_string_lossy(),
        &workflows_dir,
    );
    if let Ok(mut entries) = previews().lock() {
        entries.retain(|(id, _)| id != preview_id);
    }
    Ok(json!({
        "fileName": file_name,
        "filePath": file_path.to_string_lossy(),
        "folder": workflows_dir,
    }))
}

pub(crate) fn compatibility_for(report: &WorkflowImportReport) -> &'static str {
    let missing_models = report
        .model_references
        .iter()
        .filter(|reference| !reference.installed)
        .count();
    if !report.runtime_checked {
        "unknown"
    } else if report.missing_node_classes.is_empty() && missing_models == 0 {
        "compatible"
    } else {
        "incompatible"
    }
}

fn record_installation(
    settings: &AppSettings,
    report: &WorkflowImportReport,
    file_name: &str,
    file_path: &str,
    folder: &str,
) {
    let missing_model_count = report
        .model_references
        .iter()
        .filter(|reference| !reference.installed)
        .count() as i64;
    let record = WorkflowImportRecord {
        id: new_uuid(),
        workflow_name: report.name.clone(),
        source_kind: report.source_kind.clone(),
        source_label: report.source_label.clone(),
        source_url: report.source_url.clone(),
        civitai_model_id: report.civitai_model_id,
        civitai_version_id: report.civitai_version_id,
        original_file_name: report.original_file_name.clone(),
        file_name: file_name.to_string(),
        file_path: file_path.to_string(),
        folder: folder.to_string(),
        imported_at: chrono_now(),
        format: report.format.clone(),
        compatibility: compatibility_for(report).to_string(),
        missing_node_count: report.missing_node_classes.len() as i64,
        missing_model_count,
        archive_entry: report.archive_entry.clone(),
    };
    ledger_for(settings).upsert(&record);
}

pub(crate) fn iso_millisecond_string(moment: std::time::SystemTime) -> String {
    let stamped = time::OffsetDateTime::from(moment);
    let description = match time::format_description::parse_borrowed::<1>(
        "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z",
    ) {
        Ok(description) => description,
        Err(_) => return "1970-01-01T00:00:00.000Z".into(),
    };
    stamped
        .to_offset(time::UtcOffset::UTC)
        .format(&description[..])
        .unwrap_or_else(|_| "1970-01-01T00:00:00.000Z".into())
}

pub(crate) fn list_installed(app: &tauri::AppHandle) -> Result<Value, String> {
    let settings = settings_for_app(app)?;
    let Some(workflows_dir) = resolve_workflows_dir(&settings) else {
        return Ok(Value::Array(Vec::new()));
    };
    let dir = PathBuf::from(&workflows_dir);
    let Ok(read_dir) = fs::read_dir(&dir) else {
        return Ok(Value::Array(Vec::new()));
    };
    let ledger = ledger_for(&settings);
    let mut files: Vec<Value> = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        let Ok(metadata) = fs::metadata(&path) else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy().to_string();
        if !file_name.to_lowercase().ends_with(".json") {
            continue;
        }
        let modified_at = metadata
            .modified()
            .map(iso_millisecond_string)
            .unwrap_or_else(|_| "1970-01-01T00:00:00.000Z".into());
        let record = ledger.get_by_file_path(&path.to_string_lossy());
        files.push(json!({
            "fileName": file_name,
            "filePath": path.to_string_lossy(),
            "sizeBytes": metadata.len(),
            "modifiedAt": modified_at,
            "importRecord": record,
        }));
    }
    files.sort_by(|left, right| {
        right["modifiedAt"]
            .as_str()
            .unwrap_or_default()
            .cmp(left["modifiedAt"].as_str().unwrap_or_default())
    });
    files.truncate(200);
    Ok(Value::Array(files))
}

pub(crate) fn remove_installed(app: &tauri::AppHandle, file_path: &str) -> Result<bool, String> {
    let settings = settings_for_app(app)?;
    let workflows_dir = resolve_workflows_dir(&settings);
    if !workflows_dir
        .as_deref()
        .is_some_and(|dir| is_path_inside_workflows_dir(file_path, dir))
    {
        return Err("Blocked attempt to remove a file outside ComfyUI's workflow folder.".into());
    }
    let resolved = lexical_resolve(file_path);
    if !resolved.exists() {
        return Err("That workflow file no longer exists on disk.".into());
    }
    if !fs::metadata(&resolved)
        .map(|metadata| metadata.is_file())
        .unwrap_or(false)
    {
        return Err("That workflow path is not a file.".into());
    }
    fs::remove_file(&resolved)
        .map_err(|error| format!("Could not remove the workflow file: {error}"))?;
    ledger_for(&settings).remove_by_file_path(&resolved.to_string_lossy());
    Ok(true)
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub(crate) async fn analyze_workflow_url(
    app: tauri::AppHandle,
    url: String,
) -> Result<WorkflowImportReport, String> {
    if url.trim().chars().count() < 8 || url.trim().chars().count() > 2048 {
        return Err("Invalid workflow input: url must be between 8 and 2048 characters.".into());
    }
    analyze_url(&app, &url, None, None, None, None, None).await
}

#[tauri::command]
pub(crate) async fn analyze_workflow_file(app: tauri::AppHandle) -> Result<Option<Value>, String> {
    use tauri_plugin_dialog::DialogExt;
    let dialog_app = app.clone();
    let selected = tauri::async_runtime::spawn_blocking(move || {
        dialog_app
            .dialog()
            .file()
            .set_title("Import ComfyUI Workflow")
            .add_filter("ComfyUI workflow JSON", &["json"])
            .add_filter("Workflow ZIP archive", &["zip"])
            .blocking_pick_file()
    })
    .await
    .map_err(|error| format!("Workflow picker failed: {error}"))?;
    let Some(selected) = selected else {
        return Ok(None);
    };
    let file_path = selected
        .into_path()
        .map_err(|_| "The selected workflow path is not a file.".to_string())?;
    let file_path = file_path.to_string_lossy().into_owned();
    if file_path.to_lowercase().ends_with(".zip") {
        let preview = analyze_workflow_archive_file_path(&app, &file_path).await;
        return preview.map(|preview| Some(json!({ "kind": "archive", "preview": preview })));
    }
    let report = analyze_file(&app, &file_path, None, None, None, None, None).await?;
    Ok(Some(json!({ "kind": "json", "report": report })))
}

async fn analyze_workflow_archive_file_path(
    app: &tauri::AppHandle,
    file_path: &str,
) -> Result<Value, String> {
    if !file_path.to_lowercase().ends_with(".zip") {
        return Err("Choose a workflow ZIP archive.".into());
    }
    let metadata = fs::metadata(file_path)
        .map_err(|_| "The selected archive path is not a file.".to_string())?;
    if !metadata.is_file() {
        return Err("The selected archive path is not a file.".into());
    }
    if metadata.len() > MAX_ARCHIVE_BYTES {
        return Err(format!(
            "The archive is larger than the {} MB import limit.",
            (MAX_ARCHIVE_BYTES as f64 / (1024.0 * 1024.0)).round() as i64
        ));
    }
    let buffer =
        fs::read(file_path).map_err(|error| format!("Could not read the archive: {error}"))?;
    analyze_archive_buffer(
        app,
        buffer,
        js_basename(file_path),
        None,
        Some(file_path.to_string()),
        None,
        None,
        None,
    )
    .await
}

#[tauri::command]
pub(crate) async fn analyze_workflow_archive_file(
    app: tauri::AppHandle,
) -> Result<Option<Value>, String> {
    use tauri_plugin_dialog::DialogExt;
    let dialog_app = app.clone();
    let selected = tauri::async_runtime::spawn_blocking(move || {
        dialog_app
            .dialog()
            .file()
            .set_title("Import ComfyUI Workflow Archive")
            .add_filter("Workflow ZIP archive", &["zip"])
            .blocking_pick_file()
    })
    .await
    .map_err(|error| format!("Workflow archive picker failed: {error}"))?;
    let Some(selected) = selected else {
        return Ok(None);
    };
    let file_path = selected
        .into_path()
        .map_err(|_| "The selected archive path is not a file.".to_string())?;
    let preview = analyze_workflow_archive_file_path(&app, &file_path.to_string_lossy()).await?;
    Ok(Some(preview))
}

#[tauri::command]
pub(crate) fn install_workflow_import(
    app: tauri::AppHandle,
    preview_id: String,
) -> Result<Value, String> {
    if preview_id.chars().count() < 8 || preview_id.chars().count() > 128 {
        return Err(
            "Invalid workflow input: previewId must be between 8 and 128 characters.".into(),
        );
    }
    install_preview(&app, &preview_id)
}

#[tauri::command]
pub(crate) fn list_installed_workflows(app: tauri::AppHandle) -> Result<Value, String> {
    list_installed(&app)
}

#[tauri::command]
pub(crate) fn reveal_installed_workflow(
    app: tauri::AppHandle,
    file_path: String,
) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    if file_path.is_empty() || file_path.chars().count() > 2048 {
        return Err("Invalid workflow input: filePath is out of range.".into());
    }
    let settings = settings_for_app(&app)?;
    let workflows_dir = resolve_workflows_dir(&settings);
    if !workflows_dir
        .as_deref()
        .is_some_and(|dir| is_path_inside_workflows_dir(&file_path, dir))
    {
        return Err("Blocked attempt to reveal a file outside ComfyUI's workflow folder.".into());
    }
    let resolved = lexical_resolve(&file_path);
    if !resolved.exists() {
        return Err("That workflow file no longer exists on disk.".into());
    }
    app.opener()
        .reveal_item_in_dir(resolved.to_string_lossy().into_owned())
        .map_err(|error| format!("Could not reveal the workflow file: {error}"))
}

#[tauri::command]
pub(crate) fn remove_installed_workflow(
    app: tauri::AppHandle,
    file_path: String,
) -> Result<bool, String> {
    if file_path.is_empty() || file_path.chars().count() > 2048 {
        return Err("Invalid workflow input: filePath is out of range.".into());
    }
    remove_installed(&app, &file_path)
}

#[tauri::command]
pub(crate) async fn revalidate_installed_workflow(
    app: tauri::AppHandle,
    file_path: String,
) -> Result<Value, String> {
    if file_path.is_empty() || file_path.chars().count() > 2048 {
        return Err("Invalid workflow input: filePath is out of range.".into());
    }
    let settings = settings_for_app(&app)?;
    let workflows_dir = resolve_workflows_dir(&settings);
    if !workflows_dir
        .as_deref()
        .is_some_and(|dir| is_path_inside_workflows_dir(&file_path, dir))
    {
        return Err("Blocked attempt to validate a file outside ComfyUI's workflow folder.".into());
    }
    let resolved = lexical_resolve(&file_path);
    if !resolved.exists() {
        return Err("That workflow file no longer exists on disk.".into());
    }
    let ledger = ledger_for(&settings);
    let record = ledger.get_by_file_path(&resolved.to_string_lossy());
    let report = analyze_file(
        &app,
        &resolved.to_string_lossy(),
        None,
        record.as_ref().and_then(|record| record.civitai_model_id),
        record.as_ref().and_then(|record| record.civitai_version_id),
        Some(
            record
                .as_ref()
                .and_then(|record| record.original_file_name.clone())
                .unwrap_or_else(|| js_basename(&resolved.to_string_lossy())),
        ),
        record.as_ref().and_then(|record| record.source_url.clone()),
    )
    .await?;
    let Some(mut record) = record else {
        return Ok(json!({ "report": report, "record": Value::Null }));
    };
    record.compatibility = compatibility_for(&report).to_string();
    record.missing_node_count = report.missing_node_classes.len() as i64;
    record.missing_model_count = report
        .model_references
        .iter()
        .filter(|reference| !reference.installed)
        .count() as i64;
    ledger.upsert(&record);
    Ok(json!({ "report": report, "record": record }))
}

#[tauri::command]
pub(crate) async fn reimport_installed_workflow(
    app: tauri::AppHandle,
    file_path: String,
) -> Result<WorkflowImportReport, String> {
    if file_path.is_empty() || file_path.chars().count() > 2048 {
        return Err("Invalid workflow input: filePath is out of range.".into());
    }
    let settings = settings_for_app(&app)?;
    let workflows_dir = resolve_workflows_dir(&settings);
    if !workflows_dir
        .as_deref()
        .is_some_and(|dir| is_path_inside_workflows_dir(&file_path, dir))
    {
        return Err("Blocked attempt to reimport a file outside ComfyUI's workflow folder.".into());
    }
    let resolved = lexical_resolve(&file_path);
    let record = ledger_for(&settings).get_by_file_path(&resolved.to_string_lossy());
    if record
        .as_ref()
        .and_then(|record| record.source_url.as_ref())
        .is_some_and(|source_url| !source_url.is_empty())
    {
        let record = record.expect("checked above");
        return analyze_url(
            &app,
            record.source_url.as_deref().unwrap_or_default(),
            None,
            record.civitai_model_id,
            record.civitai_version_id,
            record.original_file_name.clone(),
            record.source_url.clone(),
        )
        .await;
    }
    if !resolved.exists() {
        return Err("That workflow file no longer exists on disk.".into());
    }
    analyze_file(
        &app,
        &resolved.to_string_lossy(),
        None,
        record.as_ref().and_then(|record| record.civitai_model_id),
        record.as_ref().and_then(|record| record.civitai_version_id),
        record
            .as_ref()
            .and_then(|record| record.original_file_name.clone())
            .or_else(|| Some(js_basename(&resolved.to_string_lossy()))),
        record.as_ref().and_then(|record| record.source_url.clone()),
    )
    .await
}

#[cfg(test)]
mod differential_dump_tests {
    //! #[ignore] dump harness for scripts/verify-workflow-node.mjs: reads the
    //! shared case corpus (KIREA_WORKFLOW_FIXTURES), runs the Rust mirrors, and
    //! writes JSONL verdicts (KIREA_WORKFLOW_DUMP) for Node to deep-compare
    //! against the transpiled TypeScript source of truth.
    use super::*;
    use crate::workflow_archive::{crc32 as archive_crc32, inspect_workflow_archive};
    use crate::workflow_civitai::{detect_workflow_categories, map_civitai_workflow};
    use base64::Engine;

    fn fixture_bytes(case: &Value) -> Vec<u8> {
        base64::engine::general_purpose::STANDARD
            .decode(case["zipBase64"].as_str().unwrap())
            .unwrap()
    }

    fn workflow_value_pairs(pairs: &[(String, WorkflowValue)]) -> Value {
        Value::Array(
            pairs
                .iter()
                .map(|(key, value)| json!([key, value]))
                .collect(),
        )
    }

    fn parsed_json(parsed: &ParsedWorkflow) -> Value {
        json!({
            "format": parsed.format,
            "subgraphCount": parsed.subgraph_count,
            "nodes": parsed.nodes.iter().map(|node| json!({
                "id": node.id,
                "classType": node.class_type,
                "inputs": workflow_value_pairs(&node.inputs),
                "widgetValues": node.widget_values,
            })).collect::<Vec<_>>(),
        })
    }

    fn archive_entry_json(entry: &crate::workflow_archive::WorkflowArchiveEntry) -> Value {
        json!({
            "path": entry.path,
            "fileName": entry.file_name,
            "kind": entry.kind,
            "method": entry.method,
            "compressedSize": entry.compressed_size,
            "uncompressedSize": entry.uncompressed_size,
            "crc32": entry.crc32,
            "localHeaderOffset": entry.local_header_offset,
        })
    }

    fn archive_inspection_json(
        inspection: &crate::workflow_archive::WorkflowArchiveInspection,
    ) -> Value {
        json!({
            "entries": inspection.entries.iter().map(archive_entry_json).collect::<Vec<_>>(),
            "jsonEntries": inspection.json_entries.iter().map(archive_entry_json).collect::<Vec<_>>(),
            "warnings": inspection.warnings,
        })
    }

    fn opt_str(container: &Value, key: &str) -> Option<String> {
        match container.get(key) {
            Some(Value::String(value)) => Some(value.clone()),
            Some(Value::Null) | None => None,
            Some(other) => Some(other.to_string()),
        }
    }

    #[test]
    #[ignore = "differential dump gate; driven by scripts/verify-workflow-node.mjs"]
    fn dump_differential_cases() {
        let fixtures_path = PathBuf::from(
            std::env::var("KIREA_WORKFLOW_FIXTURES").expect("set KIREA_WORKFLOW_FIXTURES"),
        );
        let dump_path =
            PathBuf::from(std::env::var("KIREA_WORKFLOW_DUMP").expect("set KIREA_WORKFLOW_DUMP"));
        let root: Value =
            serde_json::from_str(&fs::read_to_string(&fixtures_path).unwrap()).unwrap();
        let mut lines: Vec<String> = Vec::new();

        for case in root["cases"].as_array().unwrap() {
            let kind = case["kind"].as_str().unwrap();
            let id = case["id"].as_str().unwrap();
            let out: Value = match kind {
                "parse" => match parse_workflow_json(case["text"].as_str().unwrap()) {
                    Ok(parsed) => json!({ "ok": parsed_json(&parsed) }),
                    Err(error) => json!({ "error": error }),
                },
                "analyze" => {
                    let options_value = &case["options"];
                    let models: Vec<crate::model_vault::ModelRecord> =
                        serde_json::from_value(options_value["models"].clone()).unwrap();
                    let availability = match options_value.get("availableNodeClasses") {
                        Some(Value::Array(items)) => Some(
                            items
                                .iter()
                                .map(|item| item.as_str().unwrap().to_string())
                                .collect::<HashSet<String>>(),
                        ),
                        _ => None,
                    };
                    let options = WorkflowAnalysisOptions {
                        name: options_value["name"].as_str().unwrap().to_string(),
                        source_kind: opt_str(options_value, "sourceKind")
                            .unwrap_or_else(|| "url".into()),
                        source_label: opt_str(options_value, "sourceLabel").unwrap_or_default(),
                        available_node_classes: availability,
                        runtime_checked: options_value["runtimeChecked"].as_bool().unwrap_or(false),
                        civitai_model_id: options_value["civitaiModelId"].as_i64(),
                        civitai_version_id: options_value["civitaiVersionId"].as_i64(),
                        original_file_name: opt_str(options_value, "originalFileName"),
                        source_url: opt_str(options_value, "sourceUrl"),
                        archive_entry: opt_str(options_value, "archiveEntry"),
                    };
                    match analyze_workflow_text(case["text"].as_str().unwrap(), &options, &models) {
                        Ok(report) => {
                            let mut value = serde_json::to_value(&report).unwrap();
                            value.as_object_mut().unwrap().remove("previewId");
                            json!({ "report": value })
                        }
                        Err(error) => json!({ "error": error }),
                    }
                }
                "sanitize" => json!(sanitize_workflow_file_base(case["name"].as_str().unwrap())),
                "urlSafety" => match assert_safe_workflow_url(case["raw"].as_str().unwrap()) {
                    Ok(url) => json!({
                        "ok": true,
                        "protocol": url.scheme(),
                        "hostname": url.host_str(),
                        "pathname": url.path(),
                    }),
                    Err(error) => json!({ "error": error }),
                },
                "basename" => json!(js_basename(case["raw"].as_str().unwrap())),
                "stripJson" => json!(strip_json_ci(case["raw"].as_str().unwrap())),
                "pathInside" => json!(is_path_inside_workflows_dir(
                    case["filePath"].as_str().unwrap(),
                    case["workflowsDir"].as_str().unwrap(),
                )),
                "crc32" => json!(archive_crc32(
                    &base64::engine::general_purpose::STANDARD
                        .decode(case["dataBase64"].as_str().unwrap())
                        .unwrap()
                )),
                "archiveInspect" => {
                    let buffer = fixture_bytes(case);
                    match inspect_workflow_archive(&buffer) {
                        Ok(inspection) => json!({ "ok": archive_inspection_json(&inspection) }),
                        Err(error) => json!({ "error": error }),
                    }
                }
                "archiveRead" => {
                    let buffer = fixture_bytes(case);
                    let inspection = match inspect_workflow_archive(&buffer) {
                        Ok(inspection) => inspection,
                        Err(error) => {
                            lines.push(json!({ "id": id, "out": { "error": error } }).to_string());
                            continue;
                        }
                    };
                    let wanted = case["entryPath"].as_str().unwrap();
                    match inspection.entries.iter().find(|entry| entry.path == wanted) {
                        None => json!({ "missingEntry": wanted }),
                        Some(entry) => match read_workflow_archive_json(&buffer, entry) {
                            Ok(text) => json!({ "text": text }),
                            Err(error) => json!({ "error": error }),
                        },
                    }
                }
                "ledgerParse" => {
                    let temp = std::env::temp_dir().join(format!(
                        "kirea-ledger-dump-{}-{id}.json",
                        std::process::id()
                    ));
                    fs::write(&temp, case["fileContent"].as_str().unwrap()).unwrap();
                    let records = WorkflowImportLedger::new(temp.clone()).list();
                    let _ = fs::remove_file(&temp);
                    json!(records)
                }
                "categories" => {
                    let tags: Vec<String> = case["tags"]
                        .as_array()
                        .map(|items| {
                            items
                                .iter()
                                .map(|item| item.as_str().unwrap().to_string())
                                .collect()
                        })
                        .unwrap_or_default();
                    let file_names: Vec<String> = case["fileNames"]
                        .as_array()
                        .map(|items| {
                            items
                                .iter()
                                .map(|item| item.as_str().unwrap().to_string())
                                .collect()
                        })
                        .unwrap_or_default();
                    json!(detect_workflow_categories(
                        case["name"].as_str().unwrap(),
                        &tags,
                        case["baseModel"].as_str().unwrap_or(""),
                        case["versionName"].as_str(),
                        &file_names,
                    ))
                }
                "mapWorkflow" => json!({
                    "summary": map_civitai_workflow(&case["raw"]).and_then(|summary| {
                        serde_json::to_value(summary).ok()
                    }),
                }),
                other => panic!("unknown differential fixture kind: {other}"),
            };
            lines.push(json!({ "id": id, "out": out }).to_string());
        }

        fs::write(&dump_path, format!("{}\n", lines.join("\n"))).unwrap();
    }
}
