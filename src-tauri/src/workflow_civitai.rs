// Mirror of the workflow side of src/main/civitai/civitai-client.ts (mapping +
// search) plus src/main/workflows/workflow-browser.ts (ledger decoration and
// import preparation). User-visible error strings are reproduced verbatim.
#![allow(dead_code)]

use crate::civitai::{
    build_http_client, is_civitai_image_usable, request_json, strip_civitai_html,
    transform_civitai_image_url, CIVITAI_API_BASE, CIVITAI_DOWNLOAD_BASE,
    CIVITAI_SAMPLE_IMAGE_QUALITY, CIVITAI_SAMPLE_IMAGE_WIDTH,
};
use crate::workflow_import::{
    analyze_url, analyze_workflow_archive_url, civitai_api_key, js_basename, ledger_for,
    settings_for_app, WorkflowImportReport,
};
use crate::workflow_ledger::WorkflowImportRecord;
use serde::Serialize;
use serde_json::{json, Value};
use std::time::Duration;

const WORKFLOW_CATEGORY_IDS: [&str; 7] = [
    "image-generation",
    "image-editing",
    "inpainting",
    "upscaling",
    "animation",
    "video-generation",
    "other",
];

// Rule order only affects detection, not output order (output follows
// CIVITAI_WORKFLOW_CATEGORIES, mirroring the TS filter step).
const WORKFLOW_CATEGORY_RULES: [(&str, &str); 6] = [
    (
        "inpainting",
        r"\b(inpaint|inpainting|outpaint|outpainting)\b",
    ),
    (
        "upscaling",
        r"\b(upscale|upscaler|upscaling|highres|hi-res|hires|supir|seedvr|esrgan|4x)\b",
    ),
    (
        "video-generation",
        r"\b(video|t2v|i2v|img2vid|img2video|image2video|text2video|wan|hunyuan|ltx|ltxv|minimax|mochi|cogvideo|svd|framepack|veo|kling|runway)\b",
    ),
    (
        "animation",
        r"\b(animatediff|animation|animated|sprite|sprites|sprite sheet|gif|flf2v|svi|interpolation|motion)\b",
    ),
    (
        "image-editing",
        r"\b(img2img|i2i|image2image|editing|edit|kontext|redux|ipadapter|controlnet|refiner|detailer|adetailer|faceswap|relight)\b",
    ),
    (
        "image-generation",
        r"\b(text2image|txt2img|t2i|generation|sdxl|pony|illustrious|noobai|flux|zimage|krea|anima|checkpoint|lora)\b",
    ),
];

fn category_rules() -> &'static [regex::Regex; 6] {
    use std::sync::OnceLock;
    static RULES: OnceLock<[regex::Regex; 6]> = OnceLock::new();
    RULES.get_or_init(|| {
        WORKFLOW_CATEGORY_RULES.map(|(_, pattern)| {
            regex::Regex::new(pattern).expect("static workflow category pattern")
        })
    })
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CivitaiWorkflowFileDto {
    id: Option<i64>,
    file_name: String,
    file_type: Option<String>,
    kind: &'static str,
    size_bytes: i64,
    download_url: String,
    sha256: Option<String>,
    primary: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct CivitaiWorkflowVersionStatsDto {
    downloads: Value,
    thumbs_up: Value,
    thumbs_down: Value,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CivitaiWorkflowVersionDto {
    id: i64,
    name: String,
    base_model: String,
    published_at: Value,
    description: Option<String>,
    preview_image_urls: Vec<String>,
    files: Vec<CivitaiWorkflowFileDto>,
    primary_file: Option<CivitaiWorkflowFileDto>,
    categories: Vec<&'static str>,
    stats: CivitaiWorkflowVersionStatsDto,
    installed: bool,
    installed_file_name: Option<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct CivitaiWorkflowSummaryStatsDto {
    downloads: Value,
    thumbs_up: Value,
    rating: Value,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CivitaiWorkflowSummaryDto {
    id: i64,
    name: String,
    creator: Option<String>,
    description: Option<String>,
    tags: Vec<String>,
    base_models: Vec<String>,
    categories: Vec<&'static str>,
    nsfw: bool,
    stats: CivitaiWorkflowSummaryStatsDto,
    primary_preview_url: Option<String>,
    versions: Vec<CivitaiWorkflowVersionDto>,
    installed: bool,
    imported_at: Option<String>,
}

fn as_str_opt(value: Option<&Value>) -> Option<&str> {
    value.and_then(|value| value.as_str())
}

/// JS `(x ?? "").trim()` for string-ish JSON fields.
fn trimmed_string(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.trim().to_string(),
        Some(Value::Null) | None => String::new(),
        // JS would throw on .trim() for other types; mapping to "" keeps the
        // Rust command total (documented divergence).
        Some(_) => String::new(),
    }
}

/// JS `Number(x)` restricted to the JSON shapes Civitai emits, with the
/// `|| 0` fallback and the `Math.max(0, …)` clamp folded in.
fn js_count_number(value: Option<&Value>) -> f64 {
    let coerced: f64 = match value {
        None | Some(Value::Null) | Some(Value::Bool(false)) => 0.0,
        Some(Value::Bool(true)) => 1.0,
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
        Some(Value::String(text)) => {
            let text = text.trim_matches(|c: char| c.is_whitespace());
            if text.is_empty() {
                0.0
            } else if text.len() > 2 && (text.starts_with("0x") || text.starts_with("0X")) {
                i64::from_str_radix(&text[2..], 16)
                    .map(|parsed| parsed as f64)
                    .unwrap_or(f64::NAN)
            } else {
                text.parse::<f64>().unwrap_or(f64::NAN)
            }
        }
        // Objects/arrays are NaN under JS Number(); JSON.stringify turns
        // NaN into null but the `|| 0` fallback fires first.
        Some(_) => f64::NAN,
    };
    if !coerced.is_finite() {
        return if coerced == f64::INFINITY {
            f64::INFINITY
        } else {
            0.0
        };
    }
    coerced.max(0.0)
}

/// JS `Math.max(0, Number(x) || 0)` rendered so integers serialize without a
/// trailing `.0` (matching JSON.stringify of JS numbers).
fn js_count_value(value: Option<&Value>) -> Value {
    let number = js_count_number(value);
    if number.is_finite() && number.fract() == 0.0 && number.abs() < 9.2e18 {
        Value::from(number as i64)
    } else if number.is_finite() {
        Value::from(number)
    } else {
        Value::Null // JSON.stringify(Infinity) === "null"
    }
}

/// JS `Math.round` (half toward +Infinity) for the sizeKB→bytes conversion.
fn js_round(value: f64) -> i64 {
    (value + 0.5)
        .floor()
        .max(i64::MIN as f64)
        .min(i64::MAX as f64) as i64
}

pub(crate) fn workflow_file_kind(file_name: &str) -> &'static str {
    if file_name.to_lowercase().ends_with(".json") {
        "json"
    } else if file_name.to_lowercase().ends_with(".zip") {
        "zip"
    } else {
        "unsupported"
    }
}

fn map_workflow_file(raw: &Value, version_id: i64) -> Option<CivitaiWorkflowFileDto> {
    let file_name = trimmed_string(raw.get("name"));
    if file_name.is_empty() {
        return None;
    }
    let kind = workflow_file_kind(&file_name);
    let raw_download = trimmed_string(raw.get("downloadUrl"));
    let download_url = if kind == "unsupported" {
        raw_download
    } else {
        if raw_download.is_empty() {
            format!("{CIVITAI_DOWNLOAD_BASE}/{version_id}")
        } else {
            raw_download
        }
    };
    let size_kb = match raw.get("sizeKB") {
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
        _ => 0.0,
    };
    let sha256 = raw
        .get("hashes")
        .and_then(|hashes| {
            hashes
                .get("SHA256")
                .filter(|value| !value.is_null())
                .or_else(|| hashes.get("sha256").filter(|value| !value.is_null()))
        })
        .and_then(|value| value.as_str())
        .map(|value| value.to_lowercase());
    Some(CivitaiWorkflowFileDto {
        id: raw
            .get("id")
            .and_then(|value| value.as_f64())
            .filter(|value| value.fract() == 0.0 && value.abs() < 9.2e18)
            .map(|value| value as i64),
        file_name,
        file_type: {
            let file_type = trimmed_string(raw.get("type"));
            (!file_type.is_empty()).then_some(file_type)
        },
        kind,
        size_bytes: if size_kb > 0.0 {
            js_round(size_kb * 1024.0)
        } else {
            0
        },
        download_url,
        sha256,
        primary: raw.get("primary") == Some(&Value::Bool(true)),
    })
}

pub(crate) fn detect_workflow_categories(
    name: &str,
    tags: &[String],
    base_model: &str,
    version_name: Option<&str>,
    file_names: &[String],
) -> Vec<&'static str> {
    let mut parts: Vec<&str> = vec![name, version_name.unwrap_or(""), base_model];
    parts.extend(tags.iter().map(String::as_str));
    parts.extend(file_names.iter().map(String::as_str));
    let haystack = parts.join(" ").to_lowercase();
    let mut matched: Vec<bool> = Vec::with_capacity(WORKFLOW_CATEGORY_RULES.len());
    for rule in category_rules().iter() {
        matched.push(rule.is_match(&haystack));
    }
    let matched_ids: Vec<&str> = WORKFLOW_CATEGORY_RULES
        .iter()
        .zip(matched.iter())
        .filter(|(_, hit)| **hit)
        .map(|rule| rule.0 .0)
        .collect();
    if matched_ids.is_empty() {
        return vec!["other"];
    }
    WORKFLOW_CATEGORY_IDS
        .into_iter()
        .filter(|id| matched_ids.contains(id))
        .collect()
}

pub(crate) fn map_workflow_version(
    raw: &Value,
    model_name: &str,
    model_tags: &[String],
) -> Option<CivitaiWorkflowVersionDto> {
    let id = raw
        .get("id")
        .and_then(|value| value.as_f64())
        .filter(|value| value.fract() == 0.0 && value.abs() < 9.2e18)
        .map(|value| value as i64)?;
    let files: Vec<CivitaiWorkflowFileDto> = raw
        .get("files")
        .and_then(|files| files.as_array())
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|file| map_workflow_file(file, id))
        .collect();
    if files.is_empty() {
        return None;
    }
    let primary_file = files
        .iter()
        .find(|file| file.kind == "json")
        .or_else(|| files.iter().find(|file| file.kind == "zip"))
        .cloned();
    let images = raw
        .get("images")
        .and_then(|images| images.as_array())
        .cloned()
        .unwrap_or_default();
    let preview_image_urls: Vec<String> = images
        .iter()
        .filter(|image| {
            is_civitai_image_usable(as_str_opt(image.get("url")), as_str_opt(image.get("type")))
        })
        .map(|image| trimmed_string(image.get("url")))
        .filter(|url| url.starts_with("http"))
        .take(8)
        .map(|url| {
            transform_civitai_image_url(
                &url,
                CIVITAI_SAMPLE_IMAGE_WIDTH,
                CIVITAI_SAMPLE_IMAGE_QUALITY,
            )
        })
        .collect();
    let base_model = trimmed_string(raw.get("baseModel"));
    let raw_name = match raw.get("name") {
        Some(Value::String(text)) => Some(text.as_str()),
        _ => None,
    };
    let file_names: Vec<String> = files.iter().map(|file| file.file_name.clone()).collect();
    let categories =
        detect_workflow_categories(model_name, model_tags, &base_model, raw_name, &file_names);
    let name = {
        let trimmed = trimmed_string(raw.get("name"));
        if trimmed.is_empty() {
            format!("Version {id}")
        } else {
            trimmed
        }
    };
    let stats = raw.get("stats");
    Some(CivitaiWorkflowVersionDto {
        id,
        name,
        base_model,
        published_at: match raw.get("publishedAt") {
            Some(value) if !value.is_null() => value.clone(),
            _ => Value::Null,
        },
        description: strip_civitai_html(as_str_opt(raw.get("description"))),
        preview_image_urls,
        files,
        primary_file,
        categories,
        stats: CivitaiWorkflowVersionStatsDto {
            downloads: js_count_value(
                stats
                    .and_then(|stats| stats.get("downloadCount"))
                    .filter(|value| !value.is_null()),
            ),
            thumbs_up: js_count_value(
                stats
                    .and_then(|stats| stats.get("thumbsUpCount"))
                    .filter(|value| !value.is_null()),
            ),
            thumbs_down: js_count_value(
                stats
                    .and_then(|stats| stats.get("thumbsDownCount"))
                    .filter(|value| !value.is_null()),
            ),
        },
        installed: false,
        installed_file_name: None,
    })
}

pub(crate) fn map_civitai_workflow(raw: &Value) -> Option<CivitaiWorkflowSummaryDto> {
    let id = raw
        .get("id")
        .and_then(|value| value.as_f64())
        .filter(|value| value.fract() == 0.0 && value.abs() < 9.2e18)
        .map(|value| value as i64)?;
    // JS: `if (raw.type && !/^workflows?$/i.test(raw.type.trim())) return null;`
    if let Some(Value::String(text)) = raw.get("type") {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            static PATTERN: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
            let pattern =
                PATTERN.get_or_init(|| regex::Regex::new(r"(?i)^workflows?$").expect("static"));
            if !pattern.is_match(trimmed) {
                return None;
            }
        }
    }
    let model_name = trimmed_string(raw.get("name"));
    let model_tags: Vec<String> = raw
        .get("tags")
        .and_then(|tags| tags.as_array())
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|tag| tag.as_str().map(String::from))
        .collect();
    let versions: Vec<CivitaiWorkflowVersionDto> = raw
        .get("modelVersions")
        .and_then(|versions| versions.as_array())
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|version| map_workflow_version(version, &model_name, &model_tags))
        .take(20)
        .collect();
    if versions.is_empty() {
        return None;
    }
    let tags: Vec<String> = raw
        .get("tags")
        .and_then(|tags| tags.as_array())
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|tag| tag.as_str().map(String::from))
        .take(20)
        .collect();
    let first = versions.first();
    let categories = detect_workflow_categories(
        &model_name,
        &tags,
        &first
            .map(|version| version.base_model.clone())
            .unwrap_or_default(),
        None,
        &first
            .map(|version| {
                version
                    .files
                    .iter()
                    .map(|file| file.file_name.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
    );
    let primary_preview_url = versions
        .iter()
        .find(|version| !version.preview_image_urls.is_empty())
        .and_then(|version| version.preview_image_urls.first())
        .cloned();
    let name = if model_name.is_empty() {
        format!("Civitai workflow {id}")
    } else {
        model_name.clone()
    };
    let creator = raw
        .get("creator")
        .and_then(|creator| creator.get("username"))
        .and_then(|value| value.as_str())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            raw.get("creator")
                .and_then(|creator| creator.get("name"))
                .and_then(|value| value.as_str())
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        });
    let base_models: Vec<String> = raw
        .get("baseModels")
        .and_then(|models| models.as_array())
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|model| {
            model
                .as_str()
                .filter(|value| !value.trim().is_empty())
                .map(String::from)
        })
        .collect();
    let stats = raw.get("stats");
    Some(CivitaiWorkflowSummaryDto {
        id,
        name,
        creator,
        description: strip_civitai_html(as_str_opt(raw.get("description"))),
        tags,
        base_models,
        categories,
        nsfw: raw.get("nsfw") == Some(&Value::Bool(true)),
        stats: CivitaiWorkflowSummaryStatsDto {
            downloads: js_count_value(
                stats
                    .and_then(|stats| stats.get("downloadCount"))
                    .filter(|value| !value.is_null()),
            ),
            thumbs_up: js_count_value(
                stats
                    .and_then(|stats| stats.get("thumbsUpCount"))
                    .filter(|value| !value.is_null()),
            ),
            rating: js_count_value(
                stats
                    .and_then(|stats| stats.get("rating"))
                    .filter(|value| !value.is_null()),
            ),
        },
        primary_preview_url,
        versions,
        installed: false,
        imported_at: None,
    })
}

pub(crate) fn matching_record<'a>(
    records: &'a [WorkflowImportRecord],
    version: &CivitaiWorkflowVersionDto,
) -> Option<&'a WorkflowImportRecord> {
    if let Some(record) = records
        .iter()
        .find(|record| record.civitai_version_id == Some(version.id))
    {
        return Some(record);
    }
    records.iter().find(|record| {
        let mut names: Vec<String> = Vec::new();
        if let Some(original) = record
            .original_file_name
            .as_ref()
            .filter(|name| !name.is_empty())
        {
            names.push(js_basename(original).to_lowercase());
        }
        names.push(js_basename(&record.file_name).to_lowercase());
        version
            .files
            .iter()
            .any(|file| names.contains(&js_basename(&file.file_name).to_lowercase()))
    })
}

pub(crate) fn decorate(
    mut summary: CivitaiWorkflowSummaryDto,
    records: &[WorkflowImportRecord],
) -> CivitaiWorkflowSummaryDto {
    let mut imported_at: Option<String> = None;
    for version in summary.versions.iter_mut() {
        let record = matching_record(records, version);
        if let Some(record) = record {
            if imported_at
                .as_deref()
                .map(|current| record.imported_at.as_str() > current)
                .unwrap_or(true)
            {
                imported_at = Some(record.imported_at.clone());
            }
            version.installed = true;
            version.installed_file_name = Some(record.file_name.clone());
        } else {
            version.installed = false;
            version.installed_file_name = None;
        }
    }
    summary.installed = summary.versions.iter().any(|version| version.installed);
    summary.imported_at = imported_at;
    summary
}

fn workflow_client() -> Result<reqwest::Client, String> {
    build_http_client(Some(Duration::from_secs(30)))
}

/// Builds the query string the same way `URLSearchParams#toString` does
/// (insertion order, form-urlencoded escaping with `+` for spaces).
fn search_params(
    limit: i64,
    sort: &str,
    nsfw: bool,
    query: Option<&str>,
    cursor: Option<&str>,
) -> String {
    let mut pairs: Vec<(String, String)> = vec![
        ("limit".into(), limit.to_string()),
        ("sort".into(), sort.to_string()),
        ("nsfw".into(), nsfw.to_string()),
        ("types".into(), "Workflows".into()),
    ];
    if let Some(query) = query.filter(|query| !query.is_empty()) {
        pairs.push(("query".into(), query.to_string()));
    }
    if let Some(cursor) = cursor.filter(|cursor| !cursor.is_empty()) {
        pairs.push(("cursor".into(), cursor.to_string()));
    }
    pairs
        .iter()
        .map(|(key, value)| {
            format!(
                "{}={}",
                url::form_urlencoded::byte_serialize(key.as_bytes()).collect::<String>(),
                url::form_urlencoded::byte_serialize(value.as_bytes()).collect::<String>()
            )
        })
        .collect::<Vec<_>>()
        .join("&")
}

/// JS `min(max(limit ?? 24, 1), 50)` — non-integers arrive only via malformed
/// renderer payloads (zod rejects them in Electron; we clamp defensively).
fn clamp_limit(limit: Option<f64>) -> i64 {
    let limit = limit.unwrap_or(24.0);
    if !limit.is_finite() {
        return 24;
    }
    (limit.round() as i64).clamp(1, 50)
}

pub(crate) async fn search_civitai_workflows_impl(
    app: &tauri::AppHandle,
    raw_query: Option<String>,
    category: Option<String>,
    sort: Option<String>,
    nsfw: bool,
    cursor: Option<String>,
    limit: Option<f64>,
) -> Result<Value, String> {
    let client = workflow_client()?;
    let api_key = civitai_api_key(app);
    let limit = clamp_limit(limit);
    let category = category.filter(|category| !category.is_empty());
    let trimmed_query = raw_query
        .map(|query| query.trim().to_string())
        .filter(|query| !query.is_empty());
    let sort = sort.unwrap_or_else(|| "Most Downloaded".into());
    let mut cursor = cursor
        .map(|cursor| cursor.trim().to_string())
        .filter(|cursor| !cursor.is_empty());
    let mut collected: Vec<CivitaiWorkflowSummaryDto> = Vec::new();
    let mut next_cursor: Option<String>;
    let mut pages = 0usize;

    loop {
        let url = format!(
            "{CIVITAI_API_BASE}/models?{}",
            search_params(
                limit,
                &sort,
                nsfw,
                trimmed_query.as_deref(),
                cursor.as_deref()
            )
        );
        let payload =
            request_json(&client, &url, "searching workflows", api_key.as_deref()).await?;
        let batch: Vec<CivitaiWorkflowSummaryDto> = payload
            .get("items")
            .and_then(|items| items.as_array())
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(map_civitai_workflow)
            .filter(|item| match &category {
                Some(category) => item.categories.iter().any(|entry| entry == category),
                None => true,
            })
            .collect();
        collected.extend(batch);
        next_cursor = payload
            .get("metadata")
            .and_then(|metadata| metadata.get("nextCursor"))
            .and_then(|value| value.as_str())
            .map(String::from);
        cursor = next_cursor.clone();
        pages += 1;
        if category.is_none() || collected.len() >= limit as usize || cursor.is_none() || pages >= 4
        {
            break;
        }
    }

    let mut seen: Vec<i64> = Vec::new();
    let mut items: Vec<CivitaiWorkflowSummaryDto> = Vec::new();
    for item in collected {
        if seen.contains(&item.id) {
            continue;
        }
        seen.push(item.id);
        items.push(item);
        if items.len() as i64 >= limit {
            break;
        }
    }

    let settings = settings_for_app(app)?;
    let records = ledger_for(&settings).list();
    let items: Vec<CivitaiWorkflowSummaryDto> = items
        .into_iter()
        .map(|item| decorate(item, &records))
        .collect();
    Ok(json!({
        "items": items,
        "nextCursor": next_cursor,
        "categoryFiltered": category.is_some(),
    }))
}

pub(crate) async fn get_civitai_workflow_details_impl(
    app: &tauri::AppHandle,
    model_id: i64,
) -> Result<Value, String> {
    let client = workflow_client()?;
    let api_key = civitai_api_key(app);
    let url = format!("{CIVITAI_API_BASE}/models/{model_id}");
    let payload = request_json(
        &client,
        &url,
        "loading workflow details",
        api_key.as_deref(),
    )
    .await?;
    let summary = map_civitai_workflow(&payload)
        .ok_or_else(|| format!("Civitai workflow {model_id} has no downloadable versions."))?;
    let settings = settings_for_app(app)?;
    let records = ledger_for(&settings).list();
    let summary = decorate(summary, &records);
    serde_json::to_value(&summary).map_err(|error| error.to_string())
}

pub(crate) async fn prepare_civitai_workflow_import_impl(
    app: &tauri::AppHandle,
    model_id: i64,
    version_id: i64,
) -> Result<Value, String> {
    let client = workflow_client()?;
    let api_key = civitai_api_key(app);
    let url = format!("{CIVITAI_API_BASE}/models/{model_id}");
    let payload = request_json(
        &client,
        &url,
        "loading workflow details",
        api_key.as_deref(),
    )
    .await?;
    // Browser.prepareImport uses the raw (undecorated) client details result.
    let summary = map_civitai_workflow(&payload)
        .ok_or_else(|| format!("Civitai workflow {model_id} has no downloadable versions."))?;
    let version = summary
        .versions
        .iter()
        .find(|version| version.id == version_id)
        .ok_or_else(|| {
            format!("Civitai version {version_id} is not available for workflow {model_id}.")
        })?;
    let file = version.primary_file.as_ref().ok_or_else(|| {
        let names = version
            .files
            .iter()
            .map(|file| file.file_name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let names = if names.is_empty() { "none".into() } else { names };
        format!(
            "This workflow version has no installable .json or .zip file (files: {names}). Kirea will not download model weights from a workflow listing."
        )
    })?;
    if file.kind == "unsupported" {
        return Err(format!(
            "Kirea will not download '{}' because it is not a workflow JSON or ZIP archive.",
            file.file_name
        ));
    }
    if !file.download_url.to_lowercase().starts_with("https://") {
        return Err("Civitai did not return a secure download URL for this workflow file.".into());
    }
    let name = format!("{} - {}", summary.name, version.name);
    if file.kind == "zip" {
        let preview = analyze_workflow_archive_url(
            app,
            &file.download_url,
            Some(file.file_name.clone()),
            Some(name.clone()),
            Some(file.download_url.clone()),
            Some(summary.id),
            Some(version.id),
            Some(file.download_url.clone()),
        )
        .await?;
        let candidates = preview
            .get("candidates")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()));
        let archive_name = preview
            .get("archiveName")
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        let candidate_count = candidates
            .as_array()
            .map(|entries| entries.len())
            .unwrap_or(0);
        let mut notes = vec![format!(
            "Archive '{archive_name}' contains {candidate_count} usable workflow candidate(s)."
        )];
        if let Some(warnings) = preview.get("warnings").and_then(|value| value.as_array()) {
            notes.extend(
                warnings
                    .iter()
                    .filter_map(|warning| warning.as_str().map(String::from)),
            );
        }
        return Ok(json!({
            "modelId": summary.id,
            "modelName": summary.name,
            "versionId": version.id,
            "versionName": version.name,
            "originalFileName": file.file_name,
            "fileKind": "zip",
            "report": Value::Null,
            "candidates": candidates,
            "notes": notes,
        }));
    }
    let report: WorkflowImportReport = analyze_url(
        app,
        &file.download_url,
        Some(name),
        Some(summary.id),
        Some(version.id),
        Some(file.file_name.clone()),
        Some(file.download_url.clone()),
    )
    .await?;
    let note = if report.installable {
        "UI-format workflow. Review the analysis, then install it into ComfyUI."
    } else {
        "This is an API prompt graph. It can be analyzed but not installed into ComfyUI's workflow browser."
    };
    Ok(json!({
        "modelId": summary.id,
        "modelName": summary.name,
        "versionId": version.id,
        "versionName": version.name,
        "originalFileName": file.file_name,
        "fileKind": "json",
        "report": report,
        "candidates": [],
        "notes": [note],
    }))
}

fn invalid_search(message: String) -> String {
    format!("Invalid workflow search input: {message}")
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchRequestWire {
    #[serde(default)]
    query: Option<serde_json::Value>,
    #[serde(default)]
    category: Option<serde_json::Value>,
    #[serde(default)]
    sort: Option<serde_json::Value>,
    #[serde(default)]
    nsfw: Option<serde_json::Value>,
    #[serde(default)]
    cursor: Option<serde_json::Value>,
    #[serde(default)]
    limit: Option<serde_json::Value>,
}

/// Mirrors CivitaiWorkflowSearchSchema + the handler's nsfwFilter gate.
/// Electron surfaces raw ZodError objects here; these texts approximate them.
fn parse_search_request(request: Option<Value>) -> Result<SearchRequestWire, String> {
    let value = match request {
        None | Some(Value::Null) => json!({}),
        Some(value) => value,
    };
    if !value.is_object() {
        return Err(invalid_search("expected an object".into()));
    }
    serde_json::from_value(value).map_err(|_| invalid_search("expected an object".into()))
}

fn opt_string(
    value: &Option<serde_json::Value>,
    field: &str,
    max_len: usize,
) -> Result<Option<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            if text.chars().count() > max_len {
                return Err(invalid_search(format!(
                    "{field} must be at most {max_len} characters."
                )));
            }
            Ok(Some(text.clone()))
        }
        Some(_) => Err(invalid_search(format!("{field} must be a string."))),
    }
}

#[tauri::command]
pub(crate) async fn search_civitai_workflows(
    app: tauri::AppHandle,
    request: Option<Value>,
) -> Result<Value, String> {
    let wire = parse_search_request(request)?;
    let query = opt_string(&wire.query, "query", 200)?;
    let cursor = opt_string(&wire.cursor, "cursor", 2048)?;
    let category = opt_string(&wire.category, "category", 64)?;
    if let Some(category) = category.as_deref() {
        if !WORKFLOW_CATEGORY_IDS.contains(&category) {
            return Err(invalid_search(format!(
                "category must be one of {}.",
                WORKFLOW_CATEGORY_IDS.join(", ")
            )));
        }
    }
    let sort = opt_string(&wire.sort, "sort", 64)?;
    if let Some(sort) = sort.as_deref() {
        if !["Most Downloaded", "Highest Rated", "Newest"].contains(&sort) {
            return Err(invalid_search(
                "sort must be one of Most Downloaded, Highest Rated, Newest.".into(),
            ));
        }
    }
    let nsfw_requested = match &wire.nsfw {
        None | Some(Value::Null) => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return Err(invalid_search("nsfw must be a boolean.".into())),
    };
    let limit = match &wire.limit {
        None | Some(Value::Null) => None,
        Some(Value::Number(number)) => {
            let value = number.as_f64().unwrap_or(0.0);
            if value.fract() != 0.0 || !(1.0..=50.0).contains(&value) {
                return Err(invalid_search(
                    "limit must be an integer between 1 and 50.".into(),
                ));
            }
            Some(value)
        }
        Some(_) => return Err(invalid_search("limit must be a number.".into())),
    };
    let settings = settings_for_app(&app)?;
    let nsfw = !settings.nsfw_filter && nsfw_requested;
    search_civitai_workflows_impl(&app, query, category, sort, nsfw, cursor, limit).await
}

fn parse_positive_id(value: Option<Value>, field: &str) -> Result<i64, String> {
    let number = match value {
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
        _ => {
            return Err(format!(
                "Invalid workflow input: {field} must be a positive integer."
            ))
        }
    };
    if number.fract() != 0.0 || number < 1.0 || number > i64::MAX as f64 {
        return Err(format!(
            "Invalid workflow input: {field} must be a positive integer."
        ));
    }
    Ok(number as i64)
}

#[tauri::command]
pub(crate) async fn get_civitai_workflow_details(
    app: tauri::AppHandle,
    model_id: Option<Value>,
) -> Result<Value, String> {
    let model_id = parse_positive_id(model_id, "modelId")?;
    get_civitai_workflow_details_impl(&app, model_id).await
}

#[tauri::command]
pub(crate) async fn prepare_civitai_workflow_import(
    app: tauri::AppHandle,
    request: Option<Value>,
) -> Result<Value, String> {
    let request = match request {
        Some(Value::Object(map)) => map,
        _ => {
            return Err(
                "Invalid workflow input: expected an object with modelId and versionId.".into(),
            )
        }
    };
    let model_id = parse_positive_id(request.get("modelId").cloned(), "modelId")?;
    let version_id = parse_positive_id(request.get("versionId").cloned(), "versionId")?;
    prepare_civitai_workflow_import_impl(&app, model_id, version_id).await
}
