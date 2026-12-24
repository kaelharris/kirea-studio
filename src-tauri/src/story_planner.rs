//! Deterministic story-scene generation plans, mirroring
//! `src/shared/story-utils.ts` plus the `buildStoryPlan`/`planToRequest` flows
//! from `src/main/ipc/handlers/stories-handlers.ts`.

use crate::civitai_downloads::{architecture_label, evaluate_lora_compatibility};
use crate::library_store::list_lora_recipes;
use crate::model_vault::{
    infer_model_architecture, list_models_from_db, open_vault_db, ModelRecord,
};
use crate::training_store::list_legacy_characters_readonly as list_characters;
use serde_json::{json, Value};

// ---------------------------------------------------------------------------
// Shared helpers (src/shared/character-utils.ts)
// ---------------------------------------------------------------------------

fn normalize_token(value: &str) -> String {
    let collapsed = value.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_matches(|c: char| c == ',' || c == ';' || c.is_whitespace());
    trimmed.to_string()
}

fn split_prompt_segments(prompt: &str) -> Vec<String> {
    prompt
        .split(',')
        .map(normalize_token)
        .filter(|segment| !segment.is_empty())
        .collect()
}

pub(crate) fn merge_prompt_segments(parts: &[Option<&str>]) -> String {
    let mut seen = Vec::<String>::new();
    let mut segments: Vec<String> = Vec::new();
    for part in parts.iter().flatten() {
        for piece in part.split(',') {
            let segment = normalize_token(piece);
            if segment.is_empty() {
                continue;
            }
            let key = segment.to_lowercase();
            if seen.iter().any(|existing| existing == &key) {
                continue;
            }
            seen.push(key);
            segments.push(segment);
        }
    }
    segments.join(", ")
}

fn truthy_str(value: Option<&Value>) -> Option<&str> {
    match value {
        Some(Value::String(text)) if !text.is_empty() => Some(text.as_str()),
        _ => None,
    }
}

fn str_field<'a>(obj: &'a Value, key: &str) -> &'a str {
    obj.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn arr_field<'a>(obj: &'a Value, key: &str) -> Option<&'a Vec<Value>> {
    obj.get(key).and_then(Value::as_array)
}

fn character_reference_denoise(reference_weight: f64) -> f64 {
    let clamped = reference_weight.clamp(0.0, 1.0);
    let denoise = 0.75 - clamped * (0.75 - 0.35);
    // JS `Number(denoise.toFixed(2))`: round half away from zero at 2 decimals.
    (denoise * 100.0).round() / 100.0
}

fn get_primary_character_reference(character: &Value) -> Option<Value> {
    arr_field(character, "references")?
        .iter()
        .find(|reference| reference.get("role").and_then(Value::as_str) == Some("primary"))
        .cloned()
}

pub(crate) fn get_character_identity_tokens(character: &Value) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut add_token = |token: &str| {
        for piece in token.split(',') {
            let clean = normalize_token(piece);
            if clean.is_empty() {
                continue;
            }
            let key = clean.to_lowercase();
            if seen.iter().any(|existing| existing == &key) {
                continue;
            }
            seen.push(key);
            tokens.push(clean);
        }
    };

    let dna = match character.get("dna") {
        Some(value @ Value::Object(_)) => Some(value),
        _ => None,
    };

    let trigger_words: Vec<&Value> = arr_field(character, "triggerWords")
        .map(|items| items.iter().collect())
        .unwrap_or_default();

    let Some(dna) = dna else {
        let raw: Vec<Option<&str>> = vec![
            character.get("promptPrefix").and_then(Value::as_str),
            character.get("appearance").and_then(Value::as_str),
            character.get("clothing").and_then(Value::as_str),
        ];
        for item in raw.into_iter().flatten() {
            if !item.is_empty() {
                add_token(item);
            }
        }
        for tw in trigger_words {
            if let Some(text) = truthy_str(Some(tw)) {
                add_token(text);
            }
        }
        return tokens;
    };

    // 1. Primary trigger token
    if let Some(trigger_token) = truthy_str(dna.get("triggerToken")) {
        add_token(trigger_token);
    } else {
        for tw in &trigger_words {
            if let Some(text) = truthy_str(Some(tw)) {
                add_token(text);
            }
        }
    }

    // 2. Fixed appearance traits
    if let Some(gender) = truthy_str(dna.get("gender")) {
        let g = gender.trim().to_lowercase();
        if g == "female" {
            add_token("1girl");
        } else if g == "male" {
            add_token("1boy");
        } else {
            add_token(gender);
        }
    }
    if let Some(hair_color) = truthy_str(dna.get("hairColor")) {
        if hair_color.to_lowercase().contains("hair") {
            add_token(hair_color);
        } else {
            add_token(&format!("{hair_color} hair"));
        }
    }
    if let Some(hair_style) = truthy_str(dna.get("hairStyle")) {
        add_token(hair_style);
    }
    if let Some(eye_color) = truthy_str(dna.get("eyeColor")) {
        let lower = eye_color.to_lowercase();
        if lower.contains("eyes") || lower.contains("eye") {
            add_token(eye_color);
        } else {
            add_token(&format!("{eye_color} eyes"));
        }
    }
    if let Some(skin_tone) = truthy_str(dna.get("skinTone")) {
        add_token(skin_tone);
    }
    if let Some(species) = truthy_str(dna.get("species")) {
        if species.to_lowercase() != "human" {
            add_token(species);
        }
    }
    if let Some(archetype) = truthy_str(dna.get("archetype")) {
        add_token(archetype);
    }
    for feat in arr_field(dna, "distinctiveFeatures")
        .map(|v| v.as_slice())
        .unwrap_or_default()
    {
        if let Some(text) = truthy_str(Some(feat)) {
            add_token(text);
        }
    }
    for trait_value in arr_field(dna, "fixedTraits")
        .map(|v| v.as_slice())
        .unwrap_or_default()
    {
        if let Some(text) = truthy_str(Some(trait_value)) {
            add_token(text);
        }
    }
    if let Some(facial) = truthy_str(dna.get("facialCharacteristics")) {
        add_token(facial);
    }
    if let Some(body) = truthy_str(dna.get("bodyCharacteristics")) {
        add_token(body);
    }
    for acc in arr_field(dna, "signatureAccessories")
        .map(|v| v.as_slice())
        .unwrap_or_default()
    {
        if let Some(text) = truthy_str(Some(acc)) {
            add_token(text);
        }
    }
    if let Some(style) = truthy_str(dna.get("preferredStyle")) {
        add_token(style);
    }

    // 3. Outfits (the story planner never passes an override outfit)
    let target_outfit_id = truthy_str(character.get("activeOutfitId"));
    if let Some(outfit_id) = target_outfit_id {
        if let Some(outfits) = arr_field(character, "outfits") {
            if let Some(outfit) = outfits
                .iter()
                .find(|candidate| candidate.get("id").and_then(Value::as_str) == Some(outfit_id))
            {
                let prompt_tokens = arr_field(outfit, "promptTokens");
                for token in prompt_tokens.map(|v| v.as_slice()).unwrap_or_default() {
                    if let Some(text) = truthy_str(Some(token)) {
                        add_token(text);
                    }
                }
                let tokens_empty = prompt_tokens.is_none_or(|items| items.is_empty());
                if tokens_empty {
                    if let Some(description) = truthy_str(outfit.get("description")) {
                        add_token(description);
                    }
                }
            }
        }
    }

    // 4. Legacy fields fallback
    if let Some(prefix) = truthy_str(character.get("promptPrefix")) {
        add_token(prefix);
    }
    if target_outfit_id.is_none() {
        if let Some(clothing) = truthy_str(character.get("clothing")) {
            add_token(clothing);
        }
    }

    tokens
}

pub(crate) fn compose_character_prompt(character: &Value, base_prompt: &str) -> String {
    let tokens = get_character_identity_tokens(character);
    if tokens.is_empty() {
        return base_prompt.trim().to_string();
    }
    let segments = split_prompt_segments(base_prompt);
    let composed: Vec<String> = segments
        .iter()
        .map(|segment| segment.to_lowercase())
        .collect();
    let missing: Vec<String> = tokens
        .into_iter()
        .filter(|token| !composed.contains(&token.to_lowercase()))
        .collect();
    let mut all = missing;
    all.extend(segments);
    all.join(", ")
}

pub(crate) fn character_text_workflow_id(architecture: &str) -> &'static str {
    match architecture {
        "illustrious" => "t2i_illustrious_base",
        "moss_image" => "t2i_moss_image",
        "anima" => "t2i_anima_base",
        "krea2" => "t2i_krea2_base",
        "z_image" => "t2i_z_image_turbo",
        "sd15" => "t2i_sd15_base",
        _ => "t2i_sdxl_base",
    }
}

pub(crate) fn character_img2img_workflow_id(architecture: &str) -> Option<&'static str> {
    match architecture {
        "illustrious" => Some("i2i_illustrious_base"),
        "moss_image" => Some("i2i_moss_image_edit"),
        "anima" => Some("i2i_anima_base"),
        "krea2" => Some("i2i_krea2_base"),
        "sd15" => Some("i2i_sd15_base"),
        "sdxl" | "pony" | "unknown" => Some("i2i_sdxl_base"),
        _ => None,
    }
}

struct ReferencePlan {
    active: bool,
    reason: Option<&'static str>,
    reference: Option<Value>,
    denoise: f64,
    workflow_id: Option<&'static str>,
}

fn resolve_character_reference_plan(character: &Value, architecture: &str) -> ReferencePlan {
    let reference = get_primary_character_reference(character);
    let denoise = character_reference_denoise(
        character
            .get("referenceWeight")
            .and_then(Value::as_f64)
            .unwrap_or(0.75),
    );
    let workflow_id = character_img2img_workflow_id(architecture);

    if str_field(character, "referenceMode") != "img2img" {
        return ReferencePlan {
            active: false,
            reason: Some("mode_none"),
            reference,
            denoise,
            workflow_id: None,
        };
    }
    let Some(reference_value) = reference else {
        return ReferencePlan {
            active: false,
            reason: Some("missing_primary"),
            reference: None,
            denoise,
            workflow_id: None,
        };
    };
    let Some(workflow) = workflow_id else {
        return ReferencePlan {
            active: false,
            reason: Some("unsupported_architecture"),
            reference: Some(reference_value),
            denoise,
            workflow_id: None,
        };
    };
    ReferencePlan {
        active: true,
        reason: None,
        reference: Some(reference_value),
        denoise,
        workflow_id: Some(workflow),
    }
}

// ---------------------------------------------------------------------------
// Architecture helpers (src/shared/model-utils.ts)
// ---------------------------------------------------------------------------

pub(crate) fn get_effective_architecture(model: &ModelRecord) -> &str {
    model
        .metadata
        .as_ref()
        .and_then(|metadata| metadata.architecture_override.as_deref())
        .filter(|override_value| !override_value.is_empty())
        .unwrap_or(model.architecture.as_str())
}

fn is_generation_supported_architecture(architecture: &str) -> bool {
    !matches!(architecture, "flux" | "ltx_video" | "wan_video")
}

fn find_checkpoint<'a>(
    models: &'a [ModelRecord],
    reference: Option<&str>,
) -> Option<&'a ModelRecord> {
    let reference = reference.filter(|value| !value.is_empty())?;
    models.iter().find(|model| {
        model.installed
            && (model.category == "checkpoint" || model.category == "diffusion_model")
            && (model.relative_path == reference
                || model.name == reference
                || model.file_path == reference)
    })
}

// ---------------------------------------------------------------------------
// Aspect dimensions (src/shared/aspect-ratios.ts)
// ---------------------------------------------------------------------------

const ASPECT_RATIOS: [(&str, f64, f64); 8] = [
    ("1:1", 1.0, 1.0),
    ("4:3", 4.0, 3.0),
    ("3:4", 3.0, 4.0),
    ("3:2", 3.0, 2.0),
    ("2:3", 2.0, 3.0),
    ("16:9", 16.0, 9.0),
    ("9:16", 9.0, 16.0),
    ("21:9", 21.0, 9.0),
];

const SD15_DIMENSIONS: [(&str, i64, i64); 8] = [
    ("1:1", 512, 512),
    ("4:3", 680, 512),
    ("3:4", 512, 680),
    ("3:2", 768, 512),
    ("2:3", 512, 768),
    ("16:9", 912, 512),
    ("9:16", 512, 912),
    ("21:9", 896, 384),
];

const SDXL_DIMENSIONS: [(&str, i64, i64); 8] = [
    ("1:1", 1024, 1024),
    ("4:3", 1152, 896),
    ("3:4", 896, 1152),
    ("3:2", 1216, 832),
    ("2:3", 832, 1216),
    ("16:9", 1344, 768),
    ("9:16", 768, 1344),
    ("21:9", 1344, 576),
];

const SDXL_MEMORY_SAVER_DIMENSIONS: [(&str, i64, i64); 8] = [
    ("1:1", 896, 896),
    ("4:3", 1024, 768),
    ("3:4", 768, 1024),
    ("3:2", 1088, 704),
    ("2:3", 704, 1088),
    ("16:9", 1152, 640),
    ("9:16", 640, 1152),
    ("21:9", 1152, 496),
];

const SDXL_QUALITY_DIMENSIONS: [(&str, i64, i64); 8] = [
    ("1:1", 1152, 1152),
    ("4:3", 1216, 960),
    ("3:4", 960, 1216),
    ("3:2", 1344, 896),
    ("2:3", 896, 1344),
    ("16:9", 1472, 832),
    ("9:16", 832, 1472),
    ("21:9", 1536, 656),
];

fn get_dimension_table(architecture: &str, profile: &str) -> &'static [(&'static str, i64, i64)] {
    if architecture == "sd15" {
        return &SD15_DIMENSIONS;
    }
    if profile == "memory_saver" {
        return &SDXL_MEMORY_SAVER_DIMENSIONS;
    }
    if profile == "quality" {
        return &SDXL_QUALITY_DIMENSIONS;
    }
    &SDXL_DIMENSIONS
}

fn get_base_square(architecture: &str, profile: &str) -> i64 {
    if architecture == "sd15" {
        return 512;
    }
    if profile == "memory_saver" {
        return 896;
    }
    if profile == "quality" {
        return 1152;
    }
    1024
}

fn js_round(value: f64) -> f64 {
    // JS Math.round: half towards +Infinity.
    (value + 0.5).floor()
}

fn ratio_deviation(width: f64, height: f64, requested_ratio: f64) -> f64 {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return 0.0;
    }
    if requested_ratio <= 0.0 {
        return 0.0;
    }
    ((width / height) - requested_ratio).abs() / requested_ratio
}

fn snap_dimension(value: f64, multiple: f64, min: i64, max: i64) -> i64 {
    let safe_multiple = js_round(multiple).max(1.0) as i64;
    let safe_min = min.min(max);
    let safe_max = min.max(max);
    let clamped = (js_round(value) as i64).clamp(safe_min, safe_max);
    let snapped = (js_round(clamped as f64 / safe_multiple as f64) * safe_multiple as f64) as i64;
    snapped.clamp(safe_min, safe_max)
}

#[derive(Clone, Copy)]
pub(crate) struct DimensionBounds {
    min_dim: f64,
    max_dim: f64,
    dim_step: f64,
}

fn fit_ratio_to_bounds(
    ratio: f64,
    preferred_long_side: i64,
    bounds: DimensionBounds,
) -> Option<(i64, i64)> {
    if !ratio.is_finite() || ratio <= 0.0 {
        return None;
    }
    let step = js_round(bounds.dim_step).max(1.0);
    let step_i = step as i64;
    let min = (bounds.min_dim.min(bounds.max_dim)).round() as i64;
    let max = (bounds.min_dim.max(bounds.max_dim)).round() as i64;
    let start = step_i.max(((min as f64 / step).ceil() as i64) * step_i);

    let mut best: Option<(i64, i64, f64, f64)> = None;
    let mut long = start;
    while long <= max {
        let long_f = long as f64;
        let short_raw = if ratio >= 1.0 {
            long_f / ratio
        } else {
            long_f * ratio
        };
        let short = (js_round(short_raw / step) * step) as i64;
        let width = if ratio >= 1.0 { long } else { short };
        let height = if ratio >= 1.0 { short } else { long };
        if width >= min && height >= min && width <= max && height <= max {
            let error = ratio_deviation(width as f64, height as f64, ratio);
            let distance = (long_f - preferred_long_side as f64).abs();
            let better = match best {
                None => true,
                Some((_, _, best_error, best_distance)) => {
                    error < best_error - 1e-9
                        || ((error - best_error).abs() <= 1e-9 && distance < best_distance)
                }
            };
            if better {
                best = Some((width, height, error, distance));
            }
        }
        long += step as i64;
    }
    best.map(|(width, height, _, _)| (width, height))
}

pub(crate) fn resolve_dimensions_for_aspect(
    aspect_ratio_id: &str,
    architecture: &str,
    profile: &str,
    bounds: Option<DimensionBounds>,
) -> (i64, i64) {
    let preset = ASPECT_RATIOS
        .iter()
        .find(|(id, _, _)| *id == aspect_ratio_id);
    let requested_ratio = preset.map_or(1.0, |(_, w, h)| w / h);

    let table_pair = get_dimension_table(architecture, profile)
        .iter()
        .find(|(id, _, _)| *id == aspect_ratio_id)
        .map(|(_, w, h)| (*w, *h));

    if preset.is_none() {
        let base = get_base_square(architecture, profile);
        let fallback = match bounds {
            Some(bounds) => fit_ratio_to_bounds(1.0, base, bounds).unwrap_or((base, base)),
            None => (base, base),
        };
        return fallback;
    }

    if bounds.is_none() {
        if let Some(pair) = table_pair {
            return pair;
        }
    }

    let preferred = table_pair.unwrap_or_else(|| {
        let base = get_base_square(architecture, profile);
        if requested_ratio >= 1.0 {
            (base, js_round(base as f64 / requested_ratio) as i64)
        } else {
            (js_round(base as f64 * requested_ratio) as i64, base)
        }
    });
    let preferred_long_side = preferred.0.max(preferred.1);

    let Some(bounds) = bounds else {
        return preferred;
    };

    let step = js_round(bounds.dim_step).max(1.0);
    let min = (bounds.min_dim.min(bounds.max_dim)) as i64;
    let max = (bounds.min_dim.max(bounds.max_dim)) as i64;
    let out_of_range =
        preferred.0 < min || preferred.1 < min || preferred.0 > max || preferred.1 > max;

    if !out_of_range {
        let width = snap_dimension(preferred.0 as f64, step, min, max);
        let height = snap_dimension(preferred.1 as f64, step, min, max);
        let snapped = width != preferred.0 || height != preferred.1;
        if snapped && ratio_deviation(width as f64, height as f64, requested_ratio) > 0.02 {
            if let Some(fitted) = fit_ratio_to_bounds(requested_ratio, preferred_long_side, bounds)
            {
                return fitted;
            }
        }
        return (width, height);
    }

    if let Some(fitted) = fit_ratio_to_bounds(requested_ratio, preferred_long_side, bounds) {
        return fitted;
    }

    let width = snap_dimension(preferred.0 as f64, step, min, max);
    let height = snap_dimension(preferred.1 as f64, step, min, max);
    (width, height)
}

// ---------------------------------------------------------------------------
// Workflow template planning defaults (src/shared/workflow-templates.ts)
// ---------------------------------------------------------------------------

struct TemplatePlanningDefaults {
    steps: i64,
    cfg: f64,
    sampler: &'static str,
    scheduler: &'static str,
}

fn template_planning_defaults(workflow_id: &str) -> Option<TemplatePlanningDefaults> {
    let (steps, cfg, sampler, scheduler) = match workflow_id {
        "t2i_illustrious_base" => (28, 7.0, "euler", "normal"),
        "i2i_illustrious_base" => (28, 7.0, "euler", "normal"),
        "t2i_sdxl_base" => (24, 6.5, "dpmpp_2m", "karras"),
        "i2i_sdxl_base" => (24, 6.5, "dpmpp_2m", "karras"),
        "t2i_sd15_base" => (22, 7.0, "euler", "normal"),
        "i2i_sd15_base" => (22, 7.0, "euler", "normal"),
        "t2i_z_image_turbo" => (8, 1.0, "res_multistep", "simple"),
        "t2i_moss_image" => (20, 2.5, "euler", "simple"),
        "i2i_moss_image_edit" => (30, 4.0, "euler", "normal"),
        "t2i_anima_base" => (30, 4.0, "euler", "simple"),
        "i2i_anima_base" => (30, 4.0, "euler", "simple"),
        "t2i_krea2_base" => (8, 1.0, "euler", "simple"),
        "i2i_krea2_base" => (8, 1.0, "euler", "simple"),
        _ => return None,
    };
    Some(TemplatePlanningDefaults {
        steps,
        cfg,
        sampler,
        scheduler,
    })
}

// ---------------------------------------------------------------------------
// Plan construction (src/shared/story-utils.ts::buildStoryScenePlan)
// ---------------------------------------------------------------------------

pub(crate) struct StoryPlanDefaults {
    pub(crate) steps: i64,
    pub(crate) cfg: f64,
    pub(crate) sampler: String,
    pub(crate) scheduler: String,
    pub(crate) output_format: String,
    pub(crate) batch_size: i64,
    pub(crate) performance_profile: String,
}

fn first_present_raw(candidates: [Option<&Value>; 3]) -> Option<&Value> {
    candidates
        .into_iter()
        .flatten()
        .find(|value| !value.is_null())
}

fn first_present_str(candidates: [Option<&Value>; 3]) -> Option<&str> {
    first_present_raw(candidates).and_then(Value::as_str)
}

fn present_number(value: Option<&Value>) -> Option<f64> {
    value
        .filter(|value| !value.is_null())
        .and_then(Value::as_f64)
}

fn chain_number(
    scene_value: Option<&Value>,
    recipe_value: Option<&Value>,
    workflow_value: Option<f64>,
    fallback: f64,
) -> f64 {
    present_number(scene_value)
        .or(present_number(recipe_value))
        .or(workflow_value)
        .unwrap_or(fallback)
}

fn chain_str(
    scene_value: Option<&Value>,
    recipe_value: Option<&Value>,
    workflow_value: Option<&'static str>,
    fallback: &str,
) -> String {
    first_present_str([scene_value, recipe_value, None])
        .map(str::to_string)
        .or_else(|| workflow_value.map(str::to_string))
        .unwrap_or_else(|| fallback.to_string())
}

fn json_number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < 9.0e15 {
        json!(value as i64)
    } else {
        json!(value)
    }
}

pub(crate) fn build_story_scene_plan(
    story: &Value,
    scene: &Value,
    characters: &[Value],
    recipes: &[Value],
    models: &[ModelRecord],
    defaults: &StoryPlanDefaults,
) -> Value {
    let mut issues: Vec<String> = Vec::new();
    let mut blocking_issues: Vec<String> = Vec::new();

    let scene_cast = arr_field(scene, "cast")
        .map(|v| v.as_slice())
        .unwrap_or_default();
    let story_cast = arr_field(story, "cast")
        .map(|v| v.as_slice())
        .unwrap_or_default();
    let cast_ids: Vec<String> = if !scene_cast.is_empty() {
        scene_cast
            .iter()
            .filter_map(|member| member.get("characterId").and_then(Value::as_str))
            .map(str::to_string)
            .collect()
    } else if !story_cast.is_empty() {
        story_cast
            .iter()
            .filter_map(|member| member.get("characterId").and_then(Value::as_str))
            .map(str::to_string)
            .collect()
    } else {
        story
            .get("defaultCharacterId")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .map(|id| vec![id.to_string()])
            .unwrap_or_default()
    };
    let cast: Vec<Value> = cast_ids
        .iter()
        .filter_map(|id| {
            characters
                .iter()
                .find(|character| character.get("id").and_then(Value::as_str) == Some(id.as_str()))
                .cloned()
        })
        .collect();
    let lead = cast.first();

    let recipe_id = first_present_str([
        scene.get("loraRecipeId"),
        story.get("defaultLoraRecipeId"),
        lead.and_then(|lead| lead.get("loraRecipeId")),
    ]);
    let recipe = recipe_id.filter(|id| !id.is_empty()).and_then(|id| {
        recipes
            .iter()
            .find(|candidate| candidate.get("id").and_then(Value::as_str) == Some(id))
    });
    let empty_settings = json!({});
    let recipe_settings = recipe
        .and_then(|recipe| recipe.get("settings"))
        .filter(|settings| settings.is_object())
        .unwrap_or(&empty_settings);

    let checkpoint_opt = first_present_str([
        scene.get("checkpointPath"),
        story.get("defaultCheckpointPath"),
        lead.and_then(|lead| lead.get("checkpointPath")),
    ]);
    let checkpoint_model = find_checkpoint(models, checkpoint_opt);
    let checkpoint = checkpoint_opt.unwrap_or("");
    let architecture = match checkpoint_opt {
        Some(reference) if !reference.is_empty() => match checkpoint_model {
            Some(model) => get_effective_architecture(model),
            None => infer_model_architecture(reference),
        },
        _ => "unknown",
    };

    if checkpoint.is_empty() {
        blocking_issues.push(
            "No checkpoint selected. Set a scene, story, or character checkpoint before generating."
                .into(),
        );
    }
    if !checkpoint.is_empty() && !is_generation_supported_architecture(architecture) {
        blocking_issues.push(format!(
            "{} checkpoints are not supported by the stock workflows yet.",
            architecture_label(architecture)
        ));
    }

    // scene.referenceModeOverride (truthy) replaces the lead's referenceMode.
    let override_mode = truthy_str(scene.get("referenceModeOverride"));
    let effective_lead: Value = match (lead, override_mode) {
        (Some(lead), Some(mode)) => {
            let mut merged = lead.clone();
            if let Some(object) = merged.as_object_mut() {
                object.insert("referenceMode".into(), json!(mode));
            }
            merged
        }
        (Some(lead), None) => lead.clone(),
        (None, _) => Value::Null,
    };
    let has_lead = lead.is_some();
    let reference_plan =
        has_lead.then(|| resolve_character_reference_plan(&effective_lead, architecture));

    let mut mode = "txt2img";
    let mut workflow_id = character_text_workflow_id(architecture);
    let mut input_image_path: Option<String> = None;
    let mut denoise = 1.0_f64;
    let mut reference_active = false;

    if has_lead {
        if let Some(plan) = reference_plan.as_ref() {
            let reference_path = plan
                .reference
                .as_ref()
                .and_then(|reference| reference.get("filePath").and_then(Value::as_str));
            if plan.active && plan.reference.is_some() {
                if let (Some(path), Some(active_workflow)) = (reference_path, plan.workflow_id) {
                    if std::path::Path::new(path).exists() {
                        mode = "img2img";
                        workflow_id = active_workflow;
                        input_image_path = Some(path.to_string());
                        denoise = plan.denoise;
                        reference_active = true;
                    } else {
                        issues.push(format!(
                            "Primary reference for {} is missing on disk; using text-only identity.",
                            str_field(&effective_lead, "name")
                        ));
                    }
                }
            } else if str_field(&effective_lead, "referenceMode") == "img2img"
                && plan.reason == Some("missing_primary")
            {
                issues.push(format!(
                    "{} uses img2img identity but has no primary reference; using text-only identity.",
                    str_field(&effective_lead, "name")
                ));
            } else {
                let lead_mode = str_field(&effective_lead, "referenceMode");
                if lead_mode == "ipadapter" || lead_mode == "controlnet" {
                    issues.push(format!(
                        "{} requests {lead_mode}, which is not installed. Using text-only identity.",
                        str_field(&effective_lead, "name")
                    ));
                }
            }
        }
    }

    let workflow_defaults = template_planning_defaults(workflow_id);
    let aspect_ratio: &str = first_present_str([
        scene.get("aspectRatio"),
        recipe_settings.get("aspectRatio"),
        None,
    ])
    .unwrap_or("1:1");

    let scene_width = scene.get("width").and_then(Value::as_f64);
    let scene_height = scene.get("height").and_then(Value::as_f64);
    let recipe_width = recipe_settings.get("width").and_then(Value::as_f64);
    let recipe_height = recipe_settings.get("height").and_then(Value::as_f64);
    let mut width = scene_width.or(recipe_width);
    let mut height = scene_height.or(recipe_height);
    if width.is_none_or(|w| w == 0.0) || height.is_none_or(|h| h == 0.0) {
        let bounds =
            crate::workflow_graph::get_workflow_spec(workflow_id).map(|spec| DimensionBounds {
                min_dim: f64::from(spec.min_dim),
                max_dim: f64::from(spec.max_dim),
                dim_step: f64::from(spec.dim_step),
            });
        let computed = resolve_dimensions_for_aspect(
            aspect_ratio,
            if architecture == "unknown" {
                "sdxl"
            } else {
                architecture
            },
            &defaults.performance_profile,
            bounds,
        );
        width = Some(width.unwrap_or(computed.0 as f64));
        height = Some(height.unwrap_or(computed.1 as f64));
    }

    let mut prompt = merge_prompt_segments(&[
        Some(str_field(story, "stylePrompt")),
        recipe
            .and_then(|recipe| recipe.get("basePrompt"))
            .and_then(Value::as_str),
        Some(str_field(scene, "prompt")),
    ]);
    for character in &cast {
        prompt = compose_character_prompt(character, &prompt);
    }

    let character_negatives: Vec<Option<&str>> = cast
        .iter()
        .map(|character| character.get("negativePrompt").and_then(Value::as_str))
        .collect();
    let mut negative_parts: Vec<Option<&str>> = vec![
        Some(str_field(story, "negativePrompt")),
        recipe
            .and_then(|recipe| recipe.get("negativePrompt"))
            .and_then(Value::as_str),
        Some(str_field(scene, "negativePrompt")),
    ];
    negative_parts.extend(character_negatives);
    let negative_prompt = merge_prompt_segments(&negative_parts);

    let recipe_items: Vec<Value> = recipe
        .and_then(|recipe| recipe.get("items"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| item.get("enabled").and_then(Value::as_bool) == Some(true))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let compatible_items: Vec<Value> = recipe_items
        .iter()
        .filter(|item| {
            let lora_path = item
                .get("loraPath")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let model = models.iter().find(|candidate| {
                candidate.category == "lora"
                    && (candidate.relative_path == lora_path || candidate.name == lora_path)
            });
            let lora_arch = match model {
                Some(model) => get_effective_architecture(model),
                None => item
                    .get("architecture")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown"),
            };
            evaluate_lora_compatibility(lora_arch, architecture).0
        })
        .cloned()
        .collect();
    if compatible_items.len() < recipe_items.len() {
        issues.push(format!(
            "{} LoRA(s) from recipe '{}' were skipped because they are not compatible with {}.",
            recipe_items.len() - compatible_items.len(),
            recipe
                .and_then(|recipe| recipe.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("Unknown"),
            architecture_label(architecture)
        ));
    }

    let loras: Vec<Value> = compatible_items
        .iter()
        .take(4)
        .map(|item| {
            json!({
                "name": item.get("loraPath").cloned().unwrap_or(Value::Null),
                "strengthModel": item.get("strengthModel").cloned().unwrap_or(Value::Null),
                "strengthClip": item.get("strengthClip").cloned().unwrap_or(Value::Null),
            })
        })
        .collect();

    let scene_seed = scene.get("seed").and_then(Value::as_f64).unwrap_or(-1.0);
    let random_seed = !scene_seed.is_finite() || scene_seed < 0.0;
    let seed = if random_seed { 0.0 } else { scene_seed.floor() };
    let scene_denoise = scene
        .get("denoise")
        .filter(|value| !value.is_null())
        .and_then(Value::as_f64)
        .map(|value| value.clamp(0.05, 1.0));

    if str_field(scene, "prompt").trim().is_empty()
        && str_field(story, "stylePrompt").trim().is_empty()
        && prompt.is_empty()
    {
        issues.push("This scene has no prompt or story style yet.".into());
    }

    let scene_batch = present_number(scene.get("batchCount")).unwrap_or(1.0);
    let batch_raw = if scene_batch > 1.0 {
        scene_batch
    } else {
        present_number(recipe_settings.get("batchCount")).unwrap_or(scene_batch)
    };
    let batch_count = batch_raw.floor().clamp(1.0, 8.0) as i64;

    json!({
        "storyId": story.get("id").cloned().unwrap_or(Value::Null),
        "sceneId": scene.get("id").cloned().unwrap_or(Value::Null),
        "workflowId": workflow_id,
        "mode": mode,
        "prompt": prompt,
        "negativePrompt": negative_prompt,
        "checkpoint": checkpoint,
        "loras": loras,
        "aspectRatio": aspect_ratio,
        "width": json_number(width.unwrap_or(0.0)),
        "height": json_number(height.unwrap_or(0.0)),
        "steps": json_number(chain_number(
            scene.get("steps"),
            recipe_settings.get("steps"),
            workflow_defaults.as_ref().map(|d| d.steps as f64),
            defaults.steps as f64,
        )),
        "cfg": json_number(chain_number(
            scene.get("cfg"),
            recipe_settings.get("cfg"),
            workflow_defaults.as_ref().map(|d| d.cfg),
            defaults.cfg,
        )),
        "sampler": chain_str(
            scene.get("sampler"),
            recipe_settings.get("sampler"),
            workflow_defaults.as_ref().map(|d| d.sampler),
            &defaults.sampler,
        ),
        "scheduler": chain_str(
            scene.get("scheduler"),
            recipe_settings.get("scheduler"),
            workflow_defaults.as_ref().map(|d| d.scheduler),
            &defaults.scheduler,
        ),
        "seed": json_number(seed),
        "randomSeed": random_seed,
        "batchCount": batch_count,
        "denoise": if mode == "img2img" {
            json_number(scene_denoise.unwrap_or(denoise))
        } else {
            json_number(1.0)
        },
        "inputImagePath": input_image_path.map_or(Value::Null, Value::from),
        "characterId": lead
            .and_then(|lead| lead.get("id"))
            .cloned()
            .unwrap_or(Value::Null),
        "loraRecipeId": recipe
            .and_then(|recipe| recipe.get("id"))
            .cloned()
            .unwrap_or(Value::Null),
        "architecture": architecture,
        "referenceActive": reference_active,
        "issues": issues,
        "blockingIssues": blocking_issues,
    })
}

// ---------------------------------------------------------------------------
// Request mapping and commands (stories-handlers.ts)
// ---------------------------------------------------------------------------

fn plan_to_request(plan: &Value, defaults: &StoryPlanDefaults) -> Value {
    json!({
        "workflowId": plan["workflowId"].clone(),
        "mode": plan["mode"].clone(),
        "prompt": plan["prompt"].clone(),
        "negativePrompt": plan["negativePrompt"].clone(),
        "checkpoint": plan["checkpoint"].clone(),
        "vae": Value::Null,
        "loras": plan["loras"].clone(),
        "aspectRatio": plan["aspectRatio"].clone(),
        "width": plan["width"].clone(),
        "height": plan["height"].clone(),
        "steps": plan["steps"].clone(),
        "cfg": plan["cfg"].clone(),
        "sampler": plan["sampler"].clone(),
        "scheduler": plan["scheduler"].clone(),
        "seed": plan["seed"].clone(),
        "randomSeed": plan["randomSeed"].clone(),
        "batchCount": plan["batchCount"].clone(),
        "batchSize": defaults.batch_size,
        "outputFormat": defaults.output_format,
        "inputImagePath": plan["inputImagePath"].clone(),
        "denoise": plan["denoise"].clone(),
        "characterId": plan["characterId"].clone(),
        "loraRecipeId": plan["loraRecipeId"].clone(),
        "storyId": plan["storyId"].clone(),
        "storySceneId": plan["sceneId"].clone(),
    })
}

fn validate_id(value: &str, prefix: &str, key: &str) -> Result<(), String> {
    if value.is_empty() || value.chars().count() > 64 {
        return Err(format!(
            "{prefix} {key} must be a string of 1 to 64 characters."
        ));
    }
    Ok(())
}

fn load_plan_defaults(app: &tauri::AppHandle) -> Result<StoryPlanDefaults, String> {
    let (store, defaults, _credentials) = crate::settings_context(app)?;
    let settings = store
        .load(&defaults)
        .map_err(|error| format!("Could not load settings: {error}"))?;
    Ok(StoryPlanDefaults {
        steps: i64::from(settings.default_steps),
        cfg: settings.default_cfg,
        sampler: settings.default_sampler,
        scheduler: settings.default_scheduler,
        output_format: settings.default_output_format,
        batch_size: i64::from(settings.default_batch_size),
        performance_profile: settings.performance_profile,
    })
}

struct PlanContext {
    story: Value,
    characters: Vec<Value>,
    recipes: Vec<Value>,
    models: Vec<ModelRecord>,
    defaults: StoryPlanDefaults,
}

fn load_plan_context(app: &tauri::AppHandle, story_id: &str) -> Result<PlanContext, String> {
    let connection = open_vault_db()?;
    let story = crate::story_store::get_story_by_id(&connection, story_id)?
        .ok_or_else(|| format!("Unknown story id: {story_id}"))?;
    Ok(PlanContext {
        story,
        characters: list_characters()?,
        recipes: list_lora_recipes()?,
        models: list_models_from_db(&connection, None)?,
        defaults: load_plan_defaults(app)?,
    })
}

fn plan_for_scene(context: &PlanContext, scene_id: &str) -> Result<Value, String> {
    let scene = context
        .story
        .get("scenes")
        .and_then(Value::as_array)
        .and_then(|scenes| {
            scenes
                .iter()
                .find(|scene| scene.get("id").and_then(Value::as_str) == Some(scene_id))
        })
        .ok_or_else(|| format!("Scene {scene_id} is not part of this story."))?
        .clone();
    Ok(build_story_scene_plan(
        &context.story,
        &scene,
        &context.characters,
        &context.recipes,
        &context.models,
        &context.defaults,
    ))
}

fn blocking_message(plan: &Value) -> Option<String> {
    let blocking = plan.get("blockingIssues").and_then(Value::as_array)?;
    if blocking.is_empty() {
        return None;
    }
    Some(
        blocking
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" "),
    )
}

#[tauri::command]
pub(crate) fn plan_story_scene(
    app: tauri::AppHandle,
    story_id: String,
    scene_id: String,
) -> Result<Value, String> {
    validate_id(&story_id, "Invalid story id:", "storyId")?;
    validate_id(&scene_id, "Invalid scene id:", "sceneId")?;
    let context = load_plan_context(&app, &story_id)?;
    plan_for_scene(&context, &scene_id)
}

#[tauri::command]
pub(crate) fn generate_story_scene(
    app: tauri::AppHandle,
    orchestrator: tauri::State<'_, crate::native_generation::GenerationOrchestrator>,
    process: tauri::State<'_, crate::native_runtime::RuntimeProcess>,
    story_id: String,
    scene_id: String,
) -> Result<Vec<Value>, String> {
    validate_id(&story_id, "Invalid story id:", "storyId")?;
    validate_id(&scene_id, "Invalid scene id:", "sceneId")?;
    let context = load_plan_context(&app, &story_id)?;
    let plan = plan_for_scene(&context, &scene_id)?;
    if let Some(message) = blocking_message(&plan) {
        return Err(message);
    }
    let connection = open_vault_db()?;
    crate::story_store::mark_story_in_progress(&connection, &story_id)?;
    drop(connection);
    let request = plan_to_request(&plan, &context.defaults);
    crate::native_generation::submit_job_impl(&app, &orchestrator, process.inner(), request)
}

#[tauri::command]
pub(crate) fn generate_story(
    app: tauri::AppHandle,
    orchestrator: tauri::State<'_, crate::native_generation::GenerationOrchestrator>,
    process: tauri::State<'_, crate::native_runtime::RuntimeProcess>,
    story_id: String,
) -> Result<Vec<Value>, String> {
    validate_id(&story_id, "Invalid story id:", "storyId")?;
    let context = load_plan_context(&app, &story_id)?;
    let scenes = context
        .story
        .get("scenes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if scenes.is_empty() {
        return Err("This story has no scenes to generate yet.".into());
    }

    let mut requests = Vec::with_capacity(scenes.len());
    for scene in &scenes {
        let plan = build_story_scene_plan(
            &context.story,
            scene,
            &context.characters,
            &context.recipes,
            &context.models,
            &context.defaults,
        );
        if let Some(message) = blocking_message(&plan) {
            return Err(format!(
                "Scene \"{}\": {message}",
                str_field(scene, "title")
            ));
        }
        requests.push(plan_to_request(&plan, &context.defaults));
    }

    let connection = open_vault_db()?;
    crate::story_store::mark_story_in_progress(&connection, &story_id)?;
    drop(connection);

    let mut jobs = Vec::new();
    for request in requests {
        jobs.extend(crate::native_generation::submit_job_impl(
            &app,
            &orchestrator,
            process.inner(),
            request,
        )?);
    }
    Ok(jobs)
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn model(
        category: &str,
        architecture: &str,
        relative_path: &str,
        installed: bool,
    ) -> crate::model_vault::ModelRecord {
        serde_json::from_value(json!({
            "id": relative_path,
            "name": relative_path,
            "relativePath": relative_path,
            "filePath": relative_path,
            "category": category,
            "architecture": architecture,
            "sizeBytes": 0,
            "sourceRoot": "",
            "isDuplicate": false,
            "isIncomplete": false,
            "compatibleWorkflows": [],
            "installed": installed,
            "lastSeenAt": "",
            "metadata": null,
            "discovery": null
        }))
        .expect("model fixture")
    }

    fn defaults() -> StoryPlanDefaults {
        StoryPlanDefaults {
            steps: 22,
            cfg: 7.0,
            sampler: "euler_a".into(),
            scheduler: "normal".into(),
            output_format: "png".into(),
            batch_size: 1,
            performance_profile: "balanced".into(),
        }
    }

    fn contains_issue(issues: &Value, needle: &str) -> bool {
        issues
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|issue| issue.contains(needle))
            })
            .unwrap_or(false)
    }

    #[test]
    fn merge_prompt_segments_dedupes_case_insensitively() {
        assert_eq!(
            merge_prompt_segments(&[Some("a, b"), None, Some("B,  , c")]),
            "a, b, c"
        );
        assert_eq!(merge_prompt_segments(&[Some(" x ,, y ")]), "x, y");
        assert_eq!(merge_prompt_segments(&[]), "");
    }

    #[test]
    fn truthy_str_treats_empty_and_null_as_falsy() {
        assert_eq!(truthy_str(Some(&json!("a"))), Some("a"));
        assert!(truthy_str(Some(&json!(""))).is_none());
        assert!(truthy_str(Some(&Value::Null)).is_none());
        assert!(truthy_str(Some(&json!(5))).is_none());
        assert!(truthy_str(None).is_none());
    }

    #[test]
    fn identity_tokens_use_dna_when_present() {
        let character = json!({
            "dna": {
                "triggerToken": "aura",
                "gender": "female",
                "hairColor": "silver",
                "eyeColor": "blue eyes",
                "species": "human",
                "archetype": "mage",
                "distinctiveFeatures": ["scar"]
            },
            "activeOutfitId": "o1",
            "outfits": [
                {"id": "o1", "promptTokens": ["robe"], "description": "blue robe"},
                {"id": "o2", "promptTokens": [], "description": "armor"}
            ],
            "triggerWords": ["ignored"],
            "promptPrefix": "prefix-x",
            "clothing": "skipped-clothing"
        });
        assert_eq!(
            get_character_identity_tokens(&character),
            vec![
                "aura",
                "1girl",
                "silver hair",
                "blue eyes",
                "mage",
                "scar",
                "robe",
                "prefix-x"
            ]
        );
    }

    #[test]
    fn identity_tokens_fall_back_to_legacy_fields_without_dna() {
        let character = json!({
            "promptPrefix": "legacy prefix",
            "appearance": "tall",
            "clothing": "coat",
            "triggerWords": ["tw", " tw2 "]
        });
        assert_eq!(
            get_character_identity_tokens(&character),
            vec!["legacy prefix", "tall", "coat", "tw", "tw2"]
        );
    }

    #[test]
    fn compose_character_prompt_prepends_missing_tokens_only() {
        let character = json!({"dna": {"triggerToken": "a", "gender": "other"}, "promptPrefix": "", "clothing": ""});
        // gender "other" is added verbatim, so tokens are ["a", "other"].
        assert_eq!(
            compose_character_prompt(&character, "B, c, d"),
            "a, other, B, c, d"
        );
        assert_eq!(
            compose_character_prompt(&json!({"dna": null}), "  spaced  "),
            "spaced"
        );
    }

    #[test]
    fn workflow_id_maps_match_shared_utils() {
        assert_eq!(
            character_text_workflow_id("illustrious"),
            "t2i_illustrious_base"
        );
        assert_eq!(character_text_workflow_id("z_image"), "t2i_z_image_turbo");
        assert_eq!(character_text_workflow_id("flux"), "t2i_sdxl_base");
        assert_eq!(
            character_img2img_workflow_id("unknown"),
            Some("i2i_sdxl_base")
        );
        assert_eq!(
            character_img2img_workflow_id("moss_image"),
            Some("i2i_moss_image_edit")
        );
        assert!(character_img2img_workflow_id("flux").is_none());
        assert!(character_img2img_workflow_id("z_image").is_none());
    }

    #[test]
    fn character_reference_denoise_math() {
        assert_eq!(character_reference_denoise(0.75), 0.45);
        assert_eq!(character_reference_denoise(1.0), 0.35);
        assert_eq!(character_reference_denoise(0.0), 0.75);
        assert_eq!(character_reference_denoise(-2.0), 0.75);
        assert_eq!(character_reference_denoise(0.5), 0.55);
    }

    #[test]
    fn reference_plan_reasons_follow_mode_and_assets() {
        let none_mode = json!({"referenceMode": "none", "references": []});
        let plan = resolve_character_reference_plan(&none_mode, "sdxl");
        assert!(!plan.active);
        assert_eq!(plan.reason, Some("mode_none"));

        let missing = json!({"referenceMode": "img2img", "references": []});
        let plan = resolve_character_reference_plan(&missing, "sdxl");
        assert!(!plan.active);
        assert_eq!(plan.reason, Some("missing_primary"));

        let with_ref = json!({
            "referenceMode": "img2img",
            "referenceWeight": 0.5,
            "references": [{"role": "secondary", "filePath": "x.png"}, {"role": "primary", "filePath": "p.png"}]
        });
        let plan = resolve_character_reference_plan(&with_ref, "flux");
        assert!(!plan.active);
        assert_eq!(plan.reason, Some("unsupported_architecture"));

        let plan = resolve_character_reference_plan(&with_ref, "sdxl");
        assert!(plan.active);
        assert_eq!(plan.workflow_id, Some("i2i_sdxl_base"));
        assert_eq!(plan.denoise, 0.55);
        assert_eq!(plan.reference.unwrap()["filePath"], "p.png");
    }

    #[test]
    fn dimension_presets_and_profiles_select_tables() {
        assert_eq!(
            resolve_dimensions_for_aspect("16:9", "sdxl", "balanced", None),
            (1344, 768)
        );
        assert_eq!(
            resolve_dimensions_for_aspect("16:9", "sdxl", "memory_saver", None),
            (1152, 640)
        );
        assert_eq!(
            resolve_dimensions_for_aspect("16:9", "sdxl", "quality", None),
            (1472, 832)
        );
        assert_eq!(
            resolve_dimensions_for_aspect("9:16", "sd15", "quality", None),
            (512, 912)
        );
        // Unknown aspect ids collapse to the base square.
        assert_eq!(
            resolve_dimensions_for_aspect("5:4", "sdxl", "balanced", None),
            (1024, 1024)
        );
        assert_eq!(
            resolve_dimensions_for_aspect("5:4", "sd15", "balanced", None),
            (512, 512)
        );
    }

    #[test]
    fn dimension_bounds_snapping_and_refitting() {
        assert_eq!(snap_dimension(1013.0, 8.0, 64, 4096), 1016);
        assert_eq!(snap_dimension(10.0, 8.0, 64, 4096), 64);
        assert_eq!(snap_dimension(9000.0, 8.0, 64, 4096), 4096);
        // In-range presets snap without refitting.
        let roomy = DimensionBounds {
            min_dim: 256.0,
            max_dim: 2048.0,
            dim_step: 8.0,
        };
        assert_eq!(
            resolve_dimensions_for_aspect("1:1", "sdxl", "balanced", Some(roomy)),
            (1024, 1024)
        );
        // Out-of-range presets are refit to the bounds at the exact ratio.
        let tight = DimensionBounds {
            min_dim: 256.0,
            max_dim: 1024.0,
            dim_step: 8.0,
        };
        assert_eq!(
            resolve_dimensions_for_aspect("16:9", "sdxl", "balanced", Some(tight)),
            (1024, 576)
        );
    }

    #[test]
    fn template_planning_defaults_table() {
        let sdxl = template_planning_defaults("t2i_sdxl_base").expect("sdxl t2i");
        assert_eq!(
            (sdxl.steps, sdxl.cfg, sdxl.sampler, sdxl.scheduler),
            (24, 6.5, "dpmpp_2m", "karras")
        );
        let sd15 = template_planning_defaults("i2i_sd15_base").expect("sd15 i2i");
        assert_eq!(
            (sd15.steps, sd15.cfg, sd15.sampler, sd15.scheduler),
            (22, 7.0, "euler", "normal")
        );
        let z = template_planning_defaults("t2i_z_image_turbo").expect("z image");
        assert_eq!(
            (z.steps, z.cfg, z.sampler, z.scheduler),
            (8, 1.0, "res_multistep", "simple")
        );
        assert!(template_planning_defaults("custom_workflow").is_none());
    }

    #[test]
    fn plan_without_checkpoint_blocks_with_electron_message() {
        let story = json!({"id": "st1", "title": "T", "stylePrompt": "", "negativePrompt": ""});
        let scene = json!({"id": "sc1", "storyId": "st1", "prompt": "a robot waving"});
        let plan = build_story_scene_plan(&story, &scene, &[], &[], &[], &defaults());
        assert_eq!(plan["workflowId"], "t2i_sdxl_base");
        assert_eq!(plan["mode"], "txt2img");
        assert_eq!(plan["architecture"], "unknown");
        assert_eq!(plan["checkpoint"], "");
        assert_eq!(plan["prompt"], "a robot waving");
        assert_eq!(
            plan["blockingIssues"].as_array().unwrap()[0],
            "No checkpoint selected. Set a scene, story, or character checkpoint before generating."
        );
        assert_eq!(plan["steps"].as_f64(), Some(24.0));
        assert_eq!(plan["cfg"].as_f64(), Some(6.5));
        assert_eq!(plan["sampler"], "dpmpp_2m");
        assert_eq!(plan["scheduler"], "karras");
        assert_eq!(plan["width"].as_f64(), Some(1024.0));
        assert_eq!(plan["height"].as_f64(), Some(1024.0));
        assert_eq!(plan["seed"].as_f64(), Some(0.0));
        assert_eq!(plan["randomSeed"], true);
        assert_eq!(plan["batchCount"].as_f64(), Some(1.0));
        assert_eq!(plan["denoise"].as_f64(), Some(1.0));
        assert_eq!(plan["referenceActive"], false);
        assert!(plan["characterId"].is_null());
        assert!(plan["inputImagePath"].is_null());
    }

    #[test]
    fn plan_preserves_explicit_zero_width_and_chains_scene_values() {
        let story = json!({"id": "st1", "defaultCheckpointPath": "xl.safetensors"});
        let scene = json!({
            "id": "sc1",
            "prompt": "p",
            "steps": null,
            "width": 0,
            "height": 512,
            "seed": 12.7,
            "batchCount": 12
        });
        let models = vec![model("checkpoint", "sdxl", "xl.safetensors", true)];
        let plan = build_story_scene_plan(&story, &scene, &[], &[], &models, &defaults());
        assert_eq!(plan["width"].as_f64(), Some(0.0));
        assert_eq!(plan["height"].as_f64(), Some(512.0));
        assert_eq!(plan["seed"].as_f64(), Some(12.0));
        assert_eq!(plan["randomSeed"], false);
        assert_eq!(plan["batchCount"].as_f64(), Some(8.0));
        // steps null on scene falls through to the workflow default (24),
        // not the app default (22).
        assert_eq!(plan["steps"].as_f64(), Some(24.0));
        assert!(plan["blockingIssues"].as_array().unwrap().is_empty());
        assert_eq!(plan["architecture"], "sdxl");
        assert_eq!(plan["checkpoint"], "xl.safetensors");
    }

    #[test]
    fn plan_chains_story_character_recipe_and_reports_compat_issues() {
        let story = json!({
            "id": "st1",
            "stylePrompt": "cinematic, night",
            "negativePrompt": "blurry",
            "defaultCheckpointPath": "xl.safetensors",
            "defaultLoraRecipeId": "r1",
            "defaultCharacterId": "c1"
        });
        let scene = json!({"id": "sc1", "prompt": "running home", "aspectRatio": "16:9"});
        let character = json!({
            "id": "c1",
            "name": "Aria",
            "referenceMode": "img2img",
            "referenceWeight": 0.5,
            "references": [{"role": "primary", "filePath": "C:/kirea-definitely-missing-ref.png"}]
        });
        let recipe = json!({
            "id": "r1",
            "name": "Look",
            "basePrompt": "recipe base",
            "settings": {"steps": 30, "batchCount": 3},
            "items": [{"loraPath": "sd15lora.safetensors", "enabled": true}]
        });
        let models = vec![
            model("checkpoint", "sdxl", "xl.safetensors", true),
            model("lora", "sd15", "sd15lora.safetensors", true),
        ];
        let plan = build_story_scene_plan(
            &story,
            &scene,
            std::slice::from_ref(&character),
            &[recipe],
            &models,
            &defaults(),
        );
        assert_eq!(
            plan["prompt"],
            "cinematic, night, recipe base, running home"
        );
        assert_eq!(plan["negativePrompt"], "blurry");
        assert_eq!(plan["characterId"], "c1");
        assert_eq!(plan["loraRecipeId"], "r1");
        assert_eq!(plan["aspectRatio"], "16:9");
        assert_eq!(plan["width"].as_f64(), Some(1344.0));
        assert_eq!(plan["height"].as_f64(), Some(768.0));
        assert_eq!(plan["steps"].as_f64(), Some(30.0));
        assert_eq!(plan["batchCount"].as_f64(), Some(3.0));
        // Reference missing on disk keeps txt2img but warns.
        assert_eq!(plan["mode"], "txt2img");
        assert_eq!(plan["workflowId"], "t2i_sdxl_base");
        assert_eq!(plan["referenceActive"], false);
        assert!(contains_issue(
            &plan["issues"],
            "Primary reference for Aria is missing on disk"
        ));
        assert!(contains_issue(
            &plan["issues"],
            &format!(
                "1 LoRA(s) from recipe 'Look' were skipped because they are not compatible with {}.",
                crate::civitai_downloads::architecture_label("sdxl")
            )
        ));
        assert!(plan["loras"].as_array().unwrap().is_empty());
    }

    #[test]
    fn plan_activates_img2img_when_primary_reference_exists() {
        let temp = std::env::temp_dir().join("kirea_story_planner_primary_ref.png");
        std::fs::write(&temp, b"fake png bytes").expect("temp fixture");
        let story = json!({"id": "st1", "defaultCheckpointPath": "xl.safetensors", "defaultCharacterId": "c1"});
        let scene = json!({"id": "sc1", "prompt": "pose"});
        let character = json!({
            "id": "c1",
            "name": "Aria",
            "referenceMode": "img2img",
            "referenceWeight": 0.5,
            "references": [{"role": "primary", "filePath": temp.to_string_lossy()}]
        });
        let models = vec![model("checkpoint", "sdxl", "xl.safetensors", true)];
        let plan = build_story_scene_plan(&story, &scene, &[character], &[], &models, &defaults());
        let _ = std::fs::remove_file(&temp);
        assert_eq!(plan["mode"], "img2img");
        assert_eq!(plan["workflowId"], "i2i_sdxl_base");
        assert_eq!(plan["referenceActive"], true);
        assert_eq!(plan["denoise"].as_f64(), Some(0.55));
        assert_eq!(
            plan["inputImagePath"].as_str(),
            Some(temp.to_string_lossy().as_ref())
        );
        // i2i_sdxl_base shares the 24/6.5/dpmpp_2m/karras defaults.
        assert_eq!(plan["steps"].as_f64(), Some(24.0));
        assert!(plan["blockingIssues"].as_array().unwrap().is_empty());
    }

    #[test]
    fn plan_scene_reference_mode_override_wins_over_character() {
        let story = json!({"id": "st1", "defaultCheckpointPath": "xl.safetensors", "defaultCharacterId": "c1"});
        let scene = json!({"id": "sc1", "prompt": "p", "referenceModeOverride": "ipadapter"});
        let character = json!({
            "id": "c1",
            "name": "Aria",
            "referenceMode": "img2img",
            "references": [{"role": "primary", "filePath": "C:/kirea-definitely-missing-ref.png"}]
        });
        let models = vec![model("checkpoint", "sdxl", "xl.safetensors", true)];
        let plan = build_story_scene_plan(&story, &scene, &[character], &[], &models, &defaults());
        assert_eq!(plan["mode"], "txt2img");
        assert!(contains_issue(
            &plan["issues"],
            "Aria requests ipadapter, which is not installed. Using text-only identity."
        ));
    }

    #[test]
    fn plan_unsupported_checkpoint_architecture_is_blocking() {
        let story = json!({"id": "st1", "defaultCheckpointPath": "flux.safetensors"});
        let scene = json!({"id": "sc1", "prompt": "p"});
        let models = vec![model("checkpoint", "flux", "flux.safetensors", true)];
        let plan = build_story_scene_plan(&story, &scene, &[], &[], &models, &defaults());
        let blocking = plan["blockingIssues"].as_array().unwrap().clone();
        assert_eq!(blocking.len(), 1);
        assert_eq!(
            blocking[0].as_str().unwrap(),
            &format!(
                "{} checkpoints are not supported by the stock workflows yet.",
                crate::civitai_downloads::architecture_label("flux")
            )
        );
    }

    #[test]
    fn plan_flags_scene_without_any_prompt_source() {
        let story =
            json!({"id": "st1", "stylePrompt": "  ", "defaultCheckpointPath": "xl.safetensors"});
        let scene = json!({"id": "sc1", "prompt": "   "});
        let models = vec![model("checkpoint", "sdxl", "xl.safetensors", true)];
        let plan = build_story_scene_plan(&story, &scene, &[], &[], &models, &defaults());
        assert!(contains_issue(
            &plan["issues"],
            "This scene has no prompt or story style yet."
        ));
    }

    #[test]
    fn plan_to_request_maps_defaults_and_scene_binding() {
        let plan = json!({
            "storyId": "st1",
            "sceneId": "sc1",
            "workflowId": "t2i_sdxl_base",
            "mode": "txt2img",
            "prompt": "p",
            "negativePrompt": "n",
            "checkpoint": "xl.safetensors",
            "loras": [],
            "aspectRatio": "1:1",
            "width": 1024,
            "height": 1024,
            "steps": 24,
            "cfg": 6.5,
            "sampler": "dpmpp_2m",
            "scheduler": "karras",
            "seed": 0,
            "randomSeed": true,
            "batchCount": 2,
            "denoise": 1,
            "inputImagePath": null,
            "characterId": null,
            "loraRecipeId": null,
            "architecture": "sdxl",
            "referenceActive": false,
            "issues": [],
            "blockingIssues": []
        });
        let mut app_defaults = defaults();
        app_defaults.batch_size = 3;
        app_defaults.output_format = "webp".into();
        let request = plan_to_request(&plan, &app_defaults);
        assert!(request["vae"].is_null());
        assert_eq!(request["batchSize"].as_f64(), Some(3.0));
        assert_eq!(request["outputFormat"], "webp");
        assert_eq!(request["storySceneId"], "sc1");
        assert_eq!(request["storyId"], "st1");
        assert_eq!(request["workflowId"], "t2i_sdxl_base");
        assert_eq!(request["batchCount"].as_f64(), Some(2.0));
        assert!(request.get("issues").is_none());
        assert!(request.get("blockingIssues").is_none());
    }

    #[test]
    fn blocking_message_joins_with_spaces() {
        assert_eq!(blocking_message(&json!({"blockingIssues": []})), None);
        assert_eq!(
            blocking_message(&json!({"blockingIssues": ["one", "two"]})),
            Some("one two".to_string())
        );
        assert_eq!(blocking_message(&json!({})), None);
    }

    #[test]
    fn validate_id_message_matches_command_convention() {
        assert!(validate_id("ok", "Invalid story id:", "storyId").is_ok());
        assert_eq!(
            validate_id("", "Invalid story id:", "storyId").unwrap_err(),
            "Invalid story id: storyId must be a string of 1 to 64 characters."
        );
    }

    #[test]
    fn find_checkpoint_requires_installed_checkpoint_rows() {
        let models = vec![
            model("lora", "sdxl", "xl.safetensors", true),
            model("checkpoint", "sdxl", "real.safetensors", false),
            model("diffusion_model", "sdxl", "good.safetensors", true),
        ];
        assert!(find_checkpoint(&models, Some("xl.safetensors")).is_none());
        assert!(find_checkpoint(&models, Some("real.safetensors")).is_none());
        assert!(find_checkpoint(&models, Some("good.safetensors")).is_some());
        assert!(find_checkpoint(&models, Some("")).is_none());
        assert!(find_checkpoint(&models, None).is_none());
    }
}
