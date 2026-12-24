//! Story + storyboard-canvas persistence ported from Electron
//! `src/main/db/repos/stories-repo.ts`, the story/canvas mappers in
//! `src/main/db/repo-mappers.ts`, and the canvas-layout helpers.
//! DTO shapes mirror the Electron mappers exactly. Validation mirrors the
//! story/canvas zod schemas: custom zod messages verbatim, generic constraint
//! messages approximated with a stable prefix (same pattern as the training
//! config validation).

use crate::library_store::get_image_by_id_from_db;
use crate::model_vault::open_vault_db;
use crate::time_util::chrono_now;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;
use unicode_normalization::UnicodeNormalization;

pub(crate) fn new_uuid() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let pid = std::process::id() as u128;
    let tail = (pid << 48) | (nanos >> 64);
    let mixed = nanos.wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ ((seq as u128).wrapping_mul(0xbf58_476d_1ce4_e5b9) << 32)
        ^ tail;
    let mut bytes = mixed.to_le_bytes();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

// ---------------------------------------------------------------------------
// Input validation (zod schema mirrors)
// ---------------------------------------------------------------------------

fn is_opaque_id(value: &str) -> bool {
    !value.is_empty()
        && value.chars().count() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn reject_unknown_keys(
    obj: &Map<String, Value>,
    allowed: &[&str],
    prefix: &str,
) -> Result<(), String> {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("{prefix} unrecognized key \"{key}\"."));
        }
    }
    Ok(())
}

/// Nullable optional string. None = key absent; Some(None) = explicit null.
fn optional_text(
    obj: &Map<String, Value>,
    key: &str,
    max: usize,
    prefix: &str,
) -> Result<Option<Option<String>>, String> {
    match obj.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(text)) => {
            if text.chars().count() > max {
                return Err(format!(
                    "{prefix} {key} must be a string of up to {max} characters."
                ));
            }
            Ok(Some(Some(text.clone())))
        }
        Some(_) => Err(format!("{prefix} {key} must be a string or null.")),
    }
}

/// Plain optional string (undefined folds into defaults downstream).
fn optional_plain_text(
    obj: &Map<String, Value>,
    key: &str,
    max: usize,
    prefix: &str,
) -> Result<Option<String>, String> {
    match obj.get(key) {
        None => Ok(None),
        Some(Value::String(text)) => {
            if text.chars().count() > max {
                return Err(format!(
                    "{prefix} {key} must be a string of up to {max} characters."
                ));
            }
            Ok(Some(text.clone()))
        }
        Some(_) => Err(format!("{prefix} {key} must be a string.")),
    }
}

fn optional_enum(
    obj: &Map<String, Value>,
    key: &str,
    options: &[&str],
    prefix: &str,
) -> Result<Option<String>, String> {
    match obj.get(key) {
        None => Ok(None),
        Some(Value::String(text)) if options.contains(&text.as_str()) => Ok(Some(text.clone())),
        Some(Value::String(_)) => Err(format!(
            "{prefix} {key} must be one of {}.",
            options
                .iter()
                .map(|option| format!("\"{option}\""))
                .collect::<Vec<_>>()
                .join(", ")
        )),
        Some(_) => Err(format!("{prefix} {key} must be a string.")),
    }
}

fn optional_bool(
    obj: &Map<String, Value>,
    key: &str,
    prefix: &str,
) -> Result<Option<bool>, String> {
    match obj.get(key) {
        None => Ok(None),
        Some(Value::Bool(flag)) => Ok(Some(*flag)),
        Some(_) => Err(format!("{prefix} {key} must be a boolean.")),
    }
}

fn optional_id_field(
    obj: &Map<String, Value>,
    key: &str,
    message: &str,
) -> Result<Option<String>, String> {
    match obj.get(key) {
        None => Ok(None),
        Some(Value::String(text)) if is_opaque_id(text) => Ok(Some(text.clone())),
        Some(_) => Err(message.to_string()),
    }
}

fn checked_int(
    n: &serde_json::Number,
    min: i64,
    max: i64,
    prefix: &str,
    key: &str,
) -> Result<i64, String> {
    let value = n
        .as_i64()
        .or_else(|| n.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
        .ok_or_else(|| format!("{prefix} {key} must be an integer."))?;
    if !(min..=max).contains(&value) {
        return Err(format!(
            "{prefix} {key} must be an integer between {min} and {max}."
        ));
    }
    Ok(value)
}

fn required_id_string(obj: &Map<String, Value>, key: &str, prefix: &str) -> Result<String, String> {
    obj.get(key)
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty() && t.chars().count() <= 64)
        .map(str::to_string)
        .ok_or_else(|| format!("{prefix} {key} must be a string of 1 to 64 characters."))
}

/// (value, present_as_number) — Some((_, false)) marks an explicit JSON null.
fn optional_nullable_int(
    obj: &Map<String, Value>,
    key: &str,
    min: i64,
    max: i64,
    prefix: &str,
) -> Result<Option<(i64, bool)>, String> {
    match obj.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some((0, false))),
        Some(Value::Number(n)) => Ok(Some((checked_int(n, min, max, prefix, key)?, true))),
        Some(_) => Err(format!("{prefix} {key} must be a number or null.")),
    }
}

fn optional_nullable_number(
    obj: &Map<String, Value>,
    key: &str,
    min: f64,
    max: f64,
    prefix: &str,
) -> Result<Option<(f64, bool)>, String> {
    match obj.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some((0.0, false))),
        Some(Value::Number(n)) => {
            let value = n
                .as_f64()
                .ok_or_else(|| format!("{prefix} {key} must be a number."))?;
            if !(min..=max).contains(&value) {
                return Err(format!("{prefix} {key} must be between {min} and {max}."));
            }
            Ok(Some((value, true)))
        }
        Some(_) => Err(format!("{prefix} {key} must be a number or null.")),
    }
}

fn story_object_input<'a>(
    input: &'a Value,
    prefix: &str,
) -> Result<&'a Map<String, Value>, String> {
    input
        .as_object()
        .ok_or_else(|| format!("{prefix} expected an object."))
}

/// Collects a statement's rows with an optional single trailing id parameter,
/// keeping the `params!` borrow inside the call (rusqlite iterators borrow the
/// statement).
fn query_map_collect<T, F>(
    stmt: &mut rusqlite::Statement<'_>,
    id: Option<&str>,
    mut mapper: F,
) -> rusqlite::Result<Vec<T>>
where
    F: FnMut(&Row<'_>) -> rusqlite::Result<T>,
{
    let mut out = Vec::new();
    if let Some(id) = id {
        let rows = stmt.query_map(params![id], &mut mapper)?;
        for row in rows {
            out.push(row?);
        }
    } else {
        let rows = stmt.query_map([], &mut mapper)?;
        for row in rows {
            out.push(row?);
        }
    }
    Ok(out)
}

fn put_number(map: &mut Map<String, Value>, key: &str, parsed: Option<(f64, bool)>) {
    match parsed {
        None => {}
        Some((_, false)) => {
            map.insert(key.into(), Value::Null);
        }
        Some((value, true)) => {
            if let Some(n) = serde_json::Number::from_f64(value) {
                map.insert(key.into(), Value::Number(n));
            } else {
                map.insert(key.into(), Value::Null);
            }
        }
    }
}

fn put_int(map: &mut Map<String, Value>, key: &str, parsed: Option<(i64, bool)>) {
    match parsed {
        None => {}
        Some((_, false)) => {
            map.insert(key.into(), Value::Null);
        }
        Some((value, true)) => {
            map.insert(key.into(), json!(value));
        }
    }
}

fn put_text(map: &mut Map<String, Value>, key: &str, parsed: Option<Option<String>>) {
    if let Some(inner) = parsed {
        map.insert(key.into(), inner.map_or(Value::Null, Value::String));
    }
}

fn put_present_str(map: &mut Map<String, Value>, key: &str, parsed: Option<String>) {
    if let Some(value) = parsed {
        map.insert(key.into(), Value::String(value));
    }
}

fn parse_story_tags(obj: &Map<String, Value>, prefix: &str) -> Result<Option<Vec<String>>, String> {
    match obj.get("tags") {
        None => Ok(None),
        Some(Value::Array(items)) => {
            if items.len() > 32 {
                return Err(format!("{prefix} tags must contain at most 32 items."));
            }
            let mut parsed = Vec::with_capacity(items.len());
            for item in items {
                let text = item
                    .as_str()
                    .ok_or_else(|| format!("{prefix} tags must be an array of strings."))?;
                if text.chars().count() > 64 {
                    return Err(format!(
                        "{prefix} each tag must be a string of up to 64 characters."
                    ));
                }
                parsed.push(text.to_string());
            }
            Ok(Some(parsed))
        }
        Some(_) => Err(format!("{prefix} tags must be an array of strings.")),
    }
}

fn parse_story_cast(obj: &Map<String, Value>, prefix: &str) -> Result<Option<Vec<Value>>, String> {
    match obj.get("cast") {
        None => Ok(None),
        Some(Value::Array(items)) => {
            if items.len() > 64 {
                return Err(format!("{prefix} cast must contain at most 64 items."));
            }
            let mut parsed = Vec::with_capacity(items.len());
            for item in items {
                let member = item
                    .as_object()
                    .ok_or_else(|| format!("{prefix} cast members must be objects."))?;
                reject_unknown_keys(member, &["characterId", "storyRole"], prefix)?;
                let character_id = member
                    .get("characterId")
                    .and_then(Value::as_str)
                    .filter(|t| !t.is_empty() && t.chars().count() <= 64)
                    .ok_or_else(|| {
                        format!("{prefix} cast characterId must be a string of 1 to 64 characters.")
                    })?
                    .to_string();
                let story_role = optional_enum(
                    member,
                    "storyRole",
                    &["lead", "supporting", "cameo"],
                    prefix,
                )?;
                parsed.push(json!({ "characterId": character_id, "storyRole": story_role }));
            }
            Ok(Some(parsed))
        }
        Some(_) => Err(format!("{prefix} cast must be an array.")),
    }
}

fn parse_scene_cast(obj: &Map<String, Value>, prefix: &str) -> Result<Option<Vec<Value>>, String> {
    match obj.get("cast") {
        None => Ok(None),
        Some(Value::Array(items)) => {
            if items.len() > 64 {
                return Err(format!("{prefix} cast must contain at most 64 items."));
            }
            let mut parsed = Vec::with_capacity(items.len());
            for item in items {
                let member = item
                    .as_object()
                    .ok_or_else(|| format!("{prefix} cast members must be objects."))?;
                reject_unknown_keys(member, &["characterId", "roleHint"], prefix)?;
                let character_id = member
                    .get("characterId")
                    .and_then(Value::as_str)
                    .filter(|t| !t.is_empty() && t.chars().count() <= 64)
                    .ok_or_else(|| {
                        format!("{prefix} cast characterId must be a string of 1 to 64 characters.")
                    })?
                    .to_string();
                let role_hint = optional_plain_text(member, "roleHint", 200, prefix)?;
                parsed.push(json!({ "characterId": character_id, "roleHint": role_hint }));
            }
            Ok(Some(parsed))
        }
        Some(_) => Err(format!("{prefix} cast must be an array.")),
    }
}

fn parse_story_input(input: &Value) -> Result<Value, String> {
    let prefix = "Invalid story input:";
    let obj = story_object_input(input, prefix)?;
    reject_unknown_keys(
        obj,
        &[
            "id",
            "title",
            "logline",
            "stylePrompt",
            "negativePrompt",
            "defaultCharacterId",
            "defaultCheckpointPath",
            "defaultLoraRecipeId",
            "coverSceneId",
            "status",
            "tags",
            "favorite",
            "cast",
        ],
        prefix,
    )?;

    let title = obj
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty() && t.chars().count() <= 200)
        .ok_or_else(|| {
            format!("{prefix} title must be a string of 1 to 200 characters after trimming.")
        })?
        .to_string();

    let mut out = Map::new();
    out.insert("title".into(), Value::String(title));
    put_present_str(
        &mut out,
        "id",
        optional_id_field(obj, "id", "Invalid story identifier.")?,
    );
    put_present_str(
        &mut out,
        "logline",
        optional_plain_text(obj, "logline", 5000, prefix)?,
    );
    put_present_str(
        &mut out,
        "stylePrompt",
        optional_plain_text(obj, "stylePrompt", 10000, prefix)?,
    );
    put_present_str(
        &mut out,
        "negativePrompt",
        optional_plain_text(obj, "negativePrompt", 10000, prefix)?,
    );
    put_text(
        &mut out,
        "defaultCharacterId",
        optional_text(obj, "defaultCharacterId", 64, prefix)?,
    );
    put_text(
        &mut out,
        "defaultCheckpointPath",
        optional_text(obj, "defaultCheckpointPath", 1024, prefix)?,
    );
    put_text(
        &mut out,
        "defaultLoraRecipeId",
        optional_text(obj, "defaultLoraRecipeId", 64, prefix)?,
    );
    put_text(
        &mut out,
        "coverSceneId",
        optional_text(obj, "coverSceneId", 64, prefix)?,
    );
    put_present_str(
        &mut out,
        "status",
        optional_enum(obj, "status", &["draft", "in_progress", "complete"], prefix)?,
    );
    if let Some(tags) = parse_story_tags(obj, prefix)? {
        out.insert("tags".into(), json!(tags));
    }
    if let Some(favorite) = optional_bool(obj, "favorite", prefix)? {
        out.insert("favorite".into(), json!(favorite));
    }
    if let Some(cast) = parse_story_cast(obj, prefix)? {
        out.insert("cast".into(), json!(cast));
    }
    Ok(Value::Object(out))
}

fn optional_reference_mode(
    obj: &Map<String, Value>,
    prefix: &str,
) -> Result<Option<Option<String>>, String> {
    match obj.get("referenceModeOverride") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(text))
            if ["none", "img2img", "ipadapter", "controlnet"].contains(&text.as_str()) =>
        {
            Ok(Some(Some(text.clone())))
        }
        Some(_) => Err(format!(
            "{prefix} referenceModeOverride must be one of \"none\", \"img2img\", \"ipadapter\", \"controlnet\" or null."
        )),
    }
}

fn parse_story_scene_input(input: &Value) -> Result<Value, String> {
    let prefix = "Invalid story scene input:";
    let obj = story_object_input(input, prefix)?;
    reject_unknown_keys(
        obj,
        &[
            "id",
            "storyId",
            "title",
            "synopsis",
            "prompt",
            "negativePrompt",
            "checkpointPath",
            "loraRecipeId",
            "aspectRatio",
            "width",
            "height",
            "steps",
            "cfg",
            "sampler",
            "scheduler",
            "seed",
            "denoise",
            "referenceModeOverride",
            "batchCount",
            "cast",
        ],
        prefix,
    )?;

    let story_id = required_id_string(obj, "storyId", prefix)?;

    let seed = match obj.get("seed") {
        None => None,
        Some(Value::Number(n)) => {
            let value = n
                .as_i64()
                .or_else(|| n.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
                .ok_or_else(|| format!("{prefix} seed must be an integer."))?;
            if !(-1..=4_294_967_295i64).contains(&value) {
                return Err(format!("{prefix} seed must be between -1 and 4294967295."));
            }
            Some(value)
        }
        Some(Value::Null) => None,
        Some(_) => return Err(format!("{prefix} seed must be an integer.")),
    };

    let mut out = Map::new();
    out.insert("storyId".into(), Value::String(story_id));
    put_present_str(
        &mut out,
        "id",
        optional_id_field(obj, "id", "Invalid scene identifier.")?,
    );
    put_present_str(
        &mut out,
        "title",
        optional_plain_text(obj, "title", 200, prefix)?,
    );
    put_present_str(
        &mut out,
        "synopsis",
        optional_plain_text(obj, "synopsis", 5000, prefix)?,
    );
    put_present_str(
        &mut out,
        "prompt",
        optional_plain_text(obj, "prompt", 10000, prefix)?,
    );
    put_present_str(
        &mut out,
        "negativePrompt",
        optional_plain_text(obj, "negativePrompt", 10000, prefix)?,
    );
    put_text(
        &mut out,
        "checkpointPath",
        optional_text(obj, "checkpointPath", 1024, prefix)?,
    );
    put_text(
        &mut out,
        "loraRecipeId",
        optional_text(obj, "loraRecipeId", 64, prefix)?,
    );
    put_text(
        &mut out,
        "aspectRatio",
        optional_text(obj, "aspectRatio", 32, prefix)?,
    );
    put_int(
        &mut out,
        "width",
        optional_nullable_int(obj, "width", 64, 4096, prefix)?,
    );
    put_int(
        &mut out,
        "height",
        optional_nullable_int(obj, "height", 64, 4096, prefix)?,
    );
    put_int(
        &mut out,
        "steps",
        optional_nullable_int(obj, "steps", 1, 150, prefix)?,
    );
    put_number(
        &mut out,
        "cfg",
        optional_nullable_number(obj, "cfg", 0.5, 30.0, prefix)?,
    );
    put_text(
        &mut out,
        "sampler",
        optional_text(obj, "sampler", 100, prefix)?,
    );
    put_text(
        &mut out,
        "scheduler",
        optional_text(obj, "scheduler", 100, prefix)?,
    );
    if let Some(seed) = seed {
        out.insert("seed".into(), json!(seed));
    }
    put_number(
        &mut out,
        "denoise",
        optional_nullable_number(obj, "denoise", 0.05, 1.0, prefix)?,
    );
    put_text(
        &mut out,
        "referenceModeOverride",
        optional_reference_mode(obj, prefix)?,
    );
    put_int(
        &mut out,
        "batchCount",
        optional_nullable_int(obj, "batchCount", 1, 8, prefix)?,
    );
    if let Some(cast) = parse_scene_cast(obj, prefix)? {
        out.insert("cast".into(), json!(cast));
    }
    Ok(Value::Object(out))
}

fn parse_story_canvas_input(input: &Value) -> Result<Value, String> {
    let prefix = "Invalid canvas input:";
    let obj = story_object_input(input, prefix)?;
    reject_unknown_keys(
        obj,
        &[
            "id",
            "storyId",
            "name",
            "template",
            "pageSize",
            "pageWidth",
            "pageHeight",
            "margin",
            "gutter",
            "background",
            "captionMode",
            "settings",
        ],
        prefix,
    )?;

    let story_id = required_id_string(obj, "storyId", prefix)?;
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty() && t.chars().count() <= 200)
        .ok_or_else(|| {
            format!("{prefix} name must be a string of 1 to 200 characters after trimming.")
        })?
        .to_string();

    let background = match obj.get("background") {
        None => None,
        Some(Value::String(text)) => {
            let hex = text.strip_prefix('#').unwrap_or(text.as_str());
            let valid =
                !hex.is_empty() && hex.len() <= 6 && hex.chars().all(|c| c.is_ascii_hexdigit());
            if !valid {
                return Err("Background must be a hex color.".into());
            }
            Some(text.clone())
        }
        Some(_) => return Err(format!("{prefix} background must be a string.")),
    };

    let mut out = Map::new();
    out.insert("storyId".into(), Value::String(story_id));
    out.insert("name".into(), Value::String(name));
    put_present_str(
        &mut out,
        "id",
        optional_id_field(obj, "id", "Invalid canvas identifier.")?,
    );
    put_present_str(
        &mut out,
        "template",
        optional_enum(
            obj,
            "template",
            &["grid_2x3", "grid_3x3", "filmstrip", "freeform"],
            prefix,
        )?,
    );
    put_present_str(
        &mut out,
        "pageSize",
        optional_enum(
            obj,
            "pageSize",
            &["a4_portrait", "a4_landscape", "letter", "square", "custom"],
            prefix,
        )?,
    );
    if let Some(width) = match obj.get("pageWidth") {
        None => None,
        Some(Value::Number(n)) => Some(checked_int(n, 320, 4096, prefix, "pageWidth")?),
        Some(_) => return Err(format!("{prefix} pageWidth must be a number.")),
    } {
        out.insert("pageWidth".into(), json!(width));
    }
    if let Some(height) = match obj.get("pageHeight") {
        None => None,
        Some(Value::Number(n)) => Some(checked_int(n, 320, 4096, prefix, "pageHeight")?),
        Some(_) => return Err(format!("{prefix} pageHeight must be a number.")),
    } {
        out.insert("pageHeight".into(), json!(height));
    }
    if let Some(margin) = match obj.get("margin") {
        None => None,
        Some(Value::Number(n)) => Some(checked_int(n, 0, 240, prefix, "margin")?),
        Some(_) => return Err(format!("{prefix} margin must be a number.")),
    } {
        out.insert("margin".into(), json!(margin));
    }
    if let Some(gutter) = match obj.get("gutter") {
        None => None,
        Some(Value::Number(n)) => Some(checked_int(n, 0, 120, prefix, "gutter")?),
        Some(_) => return Err(format!("{prefix} gutter must be a number.")),
    } {
        out.insert("gutter".into(), json!(gutter));
    }
    put_present_str(&mut out, "background", background);
    put_present_str(
        &mut out,
        "captionMode",
        optional_enum(
            obj,
            "captionMode",
            &["none", "scene_title", "synopsis", "prompt"],
            prefix,
        )?,
    );
    match obj.get("settings") {
        None => {}
        Some(value @ Value::Object(_)) => {
            out.insert("settings".into(), value.clone());
        }
        Some(_) => return Err(format!("{prefix} settings must be an object.")),
    }
    Ok(Value::Object(out))
}

fn optional_normalized_number(
    obj: &Map<String, Value>,
    key: &str,
    min: f64,
    prefix: &str,
) -> Result<Option<Option<f64>>, String> {
    match obj.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::Number(n)) => {
            let value = n
                .as_f64()
                .ok_or_else(|| format!("{prefix} {key} must be a finite number."))?;
            if !value.is_finite() {
                return Err(format!("{prefix} {key} must be a finite number."));
            }
            if value < min || value > 1.0 {
                return Err(format!("{prefix} {key} must be between {min} and 1."));
            }
            Ok(Some(Some(value)))
        }
        Some(_) => Err(format!("{prefix} {key} must be a number or null.")),
    }
}

fn parse_story_canvas_item_input(input: &Value) -> Result<Value, String> {
    let prefix = "Invalid canvas panel input:";
    let obj = story_object_input(input, prefix)?;
    reject_unknown_keys(
        obj,
        &[
            "id",
            "canvasId",
            "sceneId",
            "imageId",
            "position",
            "x",
            "y",
            "width",
            "height",
            "fit",
            "captionOverride",
            "overlays",
        ],
        prefix,
    )?;

    let canvas_id = required_id_string(obj, "canvasId", prefix)?;

    let overlays = match obj.get("overlays") {
        None => None,
        Some(Value::Array(items)) => {
            if items.len() > 24 {
                return Err(format!("{prefix} overlays must contain at most 24 items."));
            }
            for item in items {
                let overlay = item
                    .as_object()
                    .ok_or_else(|| format!("{prefix} overlays must be objects."))?;
                reject_unknown_keys(
                    overlay,
                    &["id", "kind", "speaker", "text", "x", "y"],
                    prefix,
                )?;
                overlay
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|t| !t.is_empty() && t.chars().count() <= 64)
                    .ok_or_else(|| {
                        format!("{prefix} overlay id must be a string of 1 to 64 characters.")
                    })?;
                overlay
                    .get("kind")
                    .and_then(Value::as_str)
                    .filter(|kind| ["speech", "thought", "narration", "text"].contains(kind))
                    .ok_or_else(|| {
                        format!("{prefix} overlay kind must be one of \"speech\", \"thought\", \"narration\", \"text\".")
                    })?;
                overlay
                    .get("text")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|t| !t.is_empty() && t.chars().count() <= 2000)
                    .ok_or_else(|| {
                        format!("{prefix} overlay text must be a string of 1 to 2000 characters.")
                    })?;
                if let Some(speaker) = overlay.get("speaker") {
                    if !matches!(speaker, Value::Null | Value::String(_)) {
                        return Err(format!("{prefix} overlay speaker must be a string."));
                    }
                }
                for axis in ["x", "y"] {
                    let Some(Value::Number(n)) = overlay.get(axis) else {
                        return Err(format!("{prefix} overlay {axis} must be a number."));
                    };
                    let value = n
                        .as_f64()
                        .ok_or_else(|| format!("{prefix} overlay {axis} must be a number."))?;
                    if !(0.0..=1.0).contains(&value) {
                        return Err(format!("{prefix} overlay {axis} must be between 0 and 1."));
                    }
                }
            }
            Some(Value::Array(items.clone()))
        }
        Some(_) => return Err(format!("{prefix} overlays must be an array.")),
    };

    let mut out = Map::new();
    out.insert("canvasId".into(), Value::String(canvas_id));
    put_present_str(
        &mut out,
        "id",
        optional_id_field(obj, "id", "Invalid panel identifier.")?,
    );
    put_text(
        &mut out,
        "sceneId",
        optional_text(obj, "sceneId", 64, prefix)?,
    );
    put_text(
        &mut out,
        "imageId",
        optional_text(obj, "imageId", 100, prefix)?,
    );
    if let Some(position) = match obj.get("position") {
        None => None,
        Some(Value::Number(n)) => Some(checked_int(n, 0, 1000, prefix, "position")?),
        Some(_) => return Err(format!("{prefix} position must be an integer.")),
    } {
        out.insert("position".into(), json!(position));
    }
    put_number_opt(
        &mut out,
        "x",
        optional_normalized_number(obj, "x", 0.0, prefix)?,
    );
    put_number_opt(
        &mut out,
        "y",
        optional_normalized_number(obj, "y", 0.0, prefix)?,
    );
    put_number_opt(
        &mut out,
        "width",
        optional_normalized_number(obj, "width", 0.02, prefix)?,
    );
    put_number_opt(
        &mut out,
        "height",
        optional_normalized_number(obj, "height", 0.02, prefix)?,
    );
    put_present_str(
        &mut out,
        "fit",
        optional_enum(obj, "fit", &["cover", "contain"], prefix)?,
    );
    put_present_str(
        &mut out,
        "captionOverride",
        optional_plain_text(obj, "captionOverride", 500, prefix)?,
    );
    if let Some(overlays) = overlays {
        out.insert("overlays".into(), overlays);
    }
    Ok(Value::Object(out))
}

fn put_number_opt(map: &mut Map<String, Value>, key: &str, parsed: Option<Option<f64>>) {
    if let Some(inner) = parsed {
        match inner
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number)
        {
            Some(value) => map.insert(key.into(), value),
            None => map.insert(key.into(), Value::Null),
        };
    }
}

// ---------------------------------------------------------------------------
// Pure canvas-layout helpers
// ---------------------------------------------------------------------------

fn clamp_f64(value: f64, min: f64, max: f64) -> f64 {
    value.min(max).max(min)
}

/// Mirror of normalizeCanvasOverlays from shared/canvas-layout.ts.
pub(crate) fn normalize_canvas_overlays(raw: &Value) -> Vec<Value> {
    let mut overlays: Vec<Value> = Vec::new();
    let Some(items) = raw.as_array() else {
        return overlays;
    };
    for value in items {
        let Some(record) = value.as_object() else {
            continue;
        };
        let text = record
            .get("text")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_string();
        if text.is_empty() {
            continue;
        }
        let kind = record
            .get("kind")
            .and_then(Value::as_str)
            .filter(|k| ["speech", "thought", "narration", "text"].contains(k))
            .unwrap_or("text");
        let speaker = record
            .get("speaker")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_string();
        let id = match record.get("id").and_then(Value::as_str) {
            Some(existing) if !existing.trim().is_empty() => {
                existing.trim().chars().take(64).collect::<String>()
            }
            _ => format!("overlay_{}", overlays.len() + 1),
        };
        let coordinate = |key: &str| -> f64 {
            match record.get(key) {
                Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
                Some(Value::String(text)) => text.trim().parse::<f64>().unwrap_or(f64::NAN),
                Some(Value::Null) => 0.0,
                Some(Value::Bool(true)) => 1.0,
                Some(Value::Bool(false)) => 0.0,
                _ => f64::NAN,
            }
        };
        let x = coordinate("x");
        let y = coordinate("y");
        let mut overlay = Map::new();
        overlay.insert("id".into(), json!(id));
        overlay.insert("kind".into(), json!(kind));
        if !speaker.is_empty() {
            overlay.insert("speaker".into(), json!(speaker));
        }
        overlay.insert("text".into(), json!(text));
        overlay.insert(
            "x".into(),
            json!(if x.is_finite() {
                clamp_f64(x, 0.0, 1.0)
            } else {
                0.5
            }),
        );
        overlay.insert(
            "y".into(),
            json!(if y.is_finite() {
                clamp_f64(y, 0.0, 1.0)
            } else {
                0.5
            }),
        );
        overlays.push(Value::Object(overlay));
    }
    overlays
}

/// Mirror of resolveCanvasPageDimensions from shared/canvas-layout.ts.
fn resolve_canvas_page_dimensions(
    page_size: &str,
    custom_width: Option<f64>,
    custom_height: Option<f64>,
) -> (i64, i64) {
    if page_size == "custom" {
        let width = match custom_width {
            Some(w) if w.is_finite() => clamp_f64(w, 320.0, 4096.0).round() as i64,
            _ => 1123,
        };
        let height = match custom_height {
            Some(h) if h.is_finite() => clamp_f64(h, 320.0, 4096.0).round() as i64,
            _ => 794,
        };
        return (width, height);
    }
    match page_size {
        "a4_portrait" => (794, 1123),
        "a4_landscape" => (1123, 794),
        "letter" => (816, 1056),
        "square" => (1080, 1080),
        _ => (1123, 794),
    }
}

/// Mirror of storySlug from shared/canvas-html.ts (export folder naming).
pub(crate) fn story_slug(title: &str) -> String {
    let lowered: String = title
        .nfkd()
        .filter(|c| !('\u{0300}'..='\u{036f}').contains(c))
        .collect::<String>()
        .to_lowercase();
    let mut slug = String::new();
    for c in lowered.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    let slug: String = slug.chars().take(60).collect();
    if slug.is_empty() {
        "story".to_string()
    } else {
        slug
    }
}

// ---------------------------------------------------------------------------
// Row mapping + loaders (repo-mappers.ts story/canvas shapes)
// ---------------------------------------------------------------------------

fn parse_json_or(raw: Option<&str>, fallback: Value) -> Value {
    match raw {
        Some(text) => serde_json::from_str(text).unwrap_or(fallback),
        None => fallback,
    }
}

const STORY_COLUMNS: &str = "id, title, logline, style_prompt, negative_prompt, \
     default_character_id, default_checkpoint_path, default_lora_recipe_id, \
     cover_scene_id, status, tags_json, favorite, created_at, updated_at";

const SCENE_COLUMNS: &str = "id, story_id, position, title, synopsis, prompt, \
     negative_prompt, checkpoint_path, lora_recipe_id, aspect_ratio, width, height, \
     steps, cfg, sampler, scheduler, seed, denoise, reference_mode_override, \
     batch_count, status, last_job_id, selected_image_id, created_at, updated_at";

/// Positional mapper over SCENE_COLUMNS; `cast` was grouped by the caller.
fn map_story_scene_row(row: &Row<'_>, cast: Vec<Value>) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": row.get::<_, String>(0)?,
        "storyId": row.get::<_, String>(1)?,
        "position": row.get::<_, Option<i64>>(2)?.unwrap_or(0),
        "title": row.get::<_, Option<String>>(3)?.unwrap_or_default(),
        "synopsis": row.get::<_, Option<String>>(4)?.unwrap_or_default(),
        "prompt": row.get::<_, Option<String>>(5)?.unwrap_or_default(),
        "negativePrompt": row.get::<_, Option<String>>(6)?.unwrap_or_default(),
        "checkpointPath": row.get::<_, Option<String>>(7)?,
        "loraRecipeId": row.get::<_, Option<String>>(8)?,
        "aspectRatio": row.get::<_, Option<String>>(9)?,
        "width": row.get::<_, Option<f64>>(10)?,
        "height": row.get::<_, Option<f64>>(11)?,
        "steps": row.get::<_, Option<f64>>(12)?,
        "cfg": row.get::<_, Option<f64>>(13)?,
        "sampler": row.get::<_, Option<String>>(14)?,
        "scheduler": row.get::<_, Option<String>>(15)?,
        "seed": row.get::<_, Option<i64>>(16)?.unwrap_or(-1),
        "denoise": row.get::<_, Option<f64>>(17)?,
        "referenceModeOverride": row.get::<_, Option<String>>(18)?,
        "batchCount": row.get::<_, Option<i64>>(19)?.unwrap_or(1),
        "status": row.get::<_, Option<String>>(20)?.unwrap_or_else(|| "draft".into()),
        "lastJobId": row.get::<_, Option<String>>(21)?,
        "selectedImageId": row.get::<_, Option<String>>(22)?,
        "createdAt": row.get::<_, String>(23)?,
        "updatedAt": row.get::<_, String>(24)?,
        "cast": cast,
    }))
}

fn map_canvas_item_row(row: &Row<'_>) -> rusqlite::Result<Value> {
    // Columns: id, canvas_id, scene_id, image_id, position, x, y, width, height,
    //          fit, caption_override, overlays_json
    let fit: Option<String> = row.get(9)?;
    let overlays_raw: Option<String> = row.get(11)?;
    let overlays_value = parse_json_or(overlays_raw.as_deref(), json!([]));
    Ok(json!({
        "id": row.get::<_, String>(0)?,
        "canvasId": row.get::<_, String>(1)?,
        "sceneId": row.get::<_, Option<String>>(2)?,
        "imageId": row.get::<_, Option<String>>(3)?,
        "position": row.get::<_, Option<i64>>(4)?.unwrap_or(0),
        "x": row.get::<_, Option<f64>>(5)?,
        "y": row.get::<_, Option<f64>>(6)?,
        "width": row.get::<_, Option<f64>>(7)?,
        "height": row.get::<_, Option<f64>>(8)?,
        "fit": if fit.as_deref() == Some("contain") { "contain" } else { "cover" },
        "captionOverride": row.get::<_, Option<String>>(10)?.unwrap_or_default(),
        "overlays": normalize_canvas_overlays(&overlays_value),
    }))
}

/// Columns: id, story_id, name, template, page_size, page_width, page_height,
///          margin, gutter, background, caption_mode, settings_json,
///          created_at, updated_at
fn map_canvas_base_row(row: &Row<'_>) -> rusqlite::Result<Value> {
    let settings_raw: Option<String> = row.get(11)?;
    Ok(json!({
        "id": row.get::<_, String>(0)?,
        "storyId": row.get::<_, String>(1)?,
        "name": row.get::<_, String>(2)?,
        "template": row.get::<_, Option<String>>(3)?.unwrap_or_else(|| "grid_2x3".into()),
        "pageSize": row.get::<_, Option<String>>(4)?.unwrap_or_else(|| "a4_landscape".into()),
        "pageWidth": row.get::<_, Option<f64>>(5)?.unwrap_or(1123.0),
        "pageHeight": row.get::<_, Option<f64>>(6)?.unwrap_or(794.0),
        "margin": row.get::<_, Option<f64>>(7)?.unwrap_or(32.0),
        "gutter": row.get::<_, Option<f64>>(8)?.unwrap_or(16.0),
        "background": row.get::<_, Option<String>>(9)?.unwrap_or_else(|| "#0B0B0F".into()),
        "captionMode": row.get::<_, Option<String>>(10)?.unwrap_or_else(|| "scene_title".into()),
        "settings": parse_json_or(settings_raw.as_deref(), json!({})),
        "createdAt": row.get::<_, String>(12)?,
        "updatedAt": row.get::<_, String>(13)?,
    }))
}

const CANVAS_COLUMNS: &str = "id, story_id, name, template, page_size, page_width, page_height, \
     margin, gutter, background, caption_mode, settings_json, created_at, updated_at";
const CANVAS_ITEM_COLUMNS: &str = "id, canvas_id, scene_id, image_id, position, x, y, width, \
     height, fit, caption_override, overlays_json";

fn load_scenes_for(
    connection: &Connection,
    story_ids: &HashSet<String>,
) -> Result<HashMap<String, Vec<Value>>, String> {
    let mut scene_casts: HashMap<String, Vec<Value>> = HashMap::new();
    {
        // Columns: scene_id, character_id, position, role_hint
        let mut cast_stmt = connection
            .prepare(
                "SELECT scene_id, character_id, position, role_hint FROM story_scene_characters \
                 ORDER BY scene_id, position ASC",
            )
            .map_err(|error| format!("Could not load scene cast: {error}"))?;
        let rows = cast_stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    json!({
                        "characterId": row.get::<_, String>(1)?,
                        "position": row.get::<_, Option<i64>>(2)?.unwrap_or(0),
                        "roleHint": row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    }),
                ))
            })
            .map_err(|error| format!("Could not load scene cast: {error}"))?;
        for row in rows.flatten() {
            scene_casts.entry(row.0).or_default().push(row.1);
        }
    }

    let mut scenes_by_story: HashMap<String, Vec<Value>> = HashMap::new();
    let mut stmt = connection
        .prepare(&format!(
            "SELECT {SCENE_COLUMNS} FROM story_scenes ORDER BY story_id, position ASC"
        ))
        .map_err(|error| format!("Could not load scenes: {error}"))?;
    let rows = stmt
        .query_map([], |row| {
            let scene_id = row.get::<_, String>(0)?;
            let cast = scene_casts.get(&scene_id).cloned().unwrap_or_default();
            Ok((row.get::<_, String>(1)?, map_story_scene_row(row, cast)?))
        })
        .map_err(|error| format!("Could not load scenes: {error}"))?;
    for row in rows.flatten() {
        if story_ids.contains(&row.0) {
            scenes_by_story.entry(row.0).or_default().push(row.1);
        }
    }
    Ok(scenes_by_story)
}

fn load_stories(connection: &Connection, only_id: Option<&str>) -> Result<Vec<Value>, String> {
    // Story-level cast: story_id, character_id, position, story_role
    let mut casts_by_story: HashMap<String, Vec<Value>> = HashMap::new();
    {
        let mut cast_stmt = connection
            .prepare(
                "SELECT story_id, character_id, position, story_role FROM story_characters \
                 ORDER BY story_id, position ASC",
            )
            .map_err(|error| format!("Could not load story cast: {error}"))?;
        let rows = query_map_collect(&mut cast_stmt, None, |row| {
            Ok((
                row.get::<_, String>(0)?,
                json!({
                    "characterId": row.get::<_, String>(1)?,
                    "position": row.get::<_, Option<i64>>(2)?.unwrap_or(0),
                    "storyRole": row
                        .get::<_, Option<String>>(3)?
                        .unwrap_or_else(|| "supporting".into()),
                }),
            ))
        })
        .map_err(|error| format!("Could not load story cast: {error}"))?;
        for row in rows {
            casts_by_story.entry(row.0).or_default().push(row.1);
        }
    }

    let sql = match only_id {
        Some(_) => format!(
            "SELECT {STORY_COLUMNS} FROM stories WHERE id = ? \
             ORDER BY favorite DESC, updated_at DESC"
        ),
        None => {
            format!("SELECT {STORY_COLUMNS} FROM stories ORDER BY favorite DESC, updated_at DESC")
        }
    };
    let mut story_rows: Vec<(String, Value)> = Vec::new();
    {
        let mut stmt = connection
            .prepare(&sql)
            .map_err(|error| format!("Could not load stories: {error}"))?;
        let rows = query_map_collect(&mut stmt, only_id, |row| {
            let id = row.get::<_, String>(0)?;
            let tags_raw = row.get::<_, Option<String>>(10)?;
            Ok((
                id.clone(),
                json!({
                    "id": id,
                    "title": row.get::<_, String>(1)?,
                    "logline": row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    "stylePrompt": row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    "negativePrompt": row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    "defaultCharacterId": row.get::<_, Option<String>>(5)?,
                    "defaultCheckpointPath": row.get::<_, Option<String>>(6)?,
                    "defaultLoraRecipeId": row.get::<_, Option<String>>(7)?,
                    "coverSceneId": row.get::<_, Option<String>>(8)?,
                    "status": row
                        .get::<_, Option<String>>(9)?
                        .unwrap_or_else(|| "draft".into()),
                    "tags": parse_json_or(tags_raw.as_deref(), json!([])),
                    "favorite": row.get::<_, Option<i64>>(11)?.unwrap_or(0) != 0,
                    "createdAt": row.get::<_, String>(12)?,
                    "updatedAt": row.get::<_, String>(13)?,
                }),
            ))
        })
        .map_err(|error| format!("Could not load stories: {error}"))?;
        for row in rows {
            story_rows.push(row);
        }
    }

    let story_ids: HashSet<String> = story_rows.iter().map(|row| row.0.clone()).collect();
    let scenes_by_story = load_scenes_for(connection, &story_ids)?;

    Ok(story_rows
        .into_iter()
        .map(|(id, mut story)| {
            if let Some(object) = story.as_object_mut() {
                object.insert(
                    "cast".into(),
                    json!(casts_by_story.get(&id).cloned().unwrap_or_default()),
                );
                object.insert(
                    "scenes".into(),
                    json!(scenes_by_story.get(&id).cloned().unwrap_or_default()),
                );
            }
            story
        })
        .collect())
}

pub(crate) fn get_story_by_id(connection: &Connection, id: &str) -> Result<Option<Value>, String> {
    Ok(load_stories(connection, Some(id))?.pop())
}

fn load_canvas_items(
    connection: &Connection,
    canvas_id: Option<&str>,
) -> Result<Vec<Value>, String> {
    let sql = match canvas_id {
        Some(_) => format!(
            "SELECT {CANVAS_ITEM_COLUMNS} FROM story_canvas_items WHERE canvas_id = ? \
             ORDER BY position ASC"
        ),
        None => format!(
            "SELECT {CANVAS_ITEM_COLUMNS} FROM story_canvas_items ORDER BY canvas_id, position ASC"
        ),
    };
    let mut stmt = connection
        .prepare(&sql)
        .map_err(|error| format!("Could not load canvas panels: {error}"))?;
    let rows = query_map_collect(&mut stmt, canvas_id, map_canvas_item_row)
        .map_err(|error| format!("Could not load canvas panels: {error}"))?;
    Ok(rows)
}

pub(crate) fn get_canvas_by_id(connection: &Connection, id: &str) -> Result<Option<Value>, String> {
    let base = connection
        .query_row(
            &format!("SELECT {CANVAS_COLUMNS} FROM story_canvases WHERE id = ?"),
            params![id],
            map_canvas_base_row,
        )
        .optional()
        .map_err(|error| format!("Could not load canvas: {error}"))?;
    let Some(mut canvas) = base else {
        return Ok(None);
    };
    let items = load_canvas_items(connection, Some(id))?;
    if let Some(object) = canvas.as_object_mut() {
        object.insert("items".into(), json!(items));
    }
    Ok(Some(canvas))
}

// ---------------------------------------------------------------------------
// Shared mutation helpers
// ---------------------------------------------------------------------------

fn bump_story_updated(connection: &Connection, story_id: &str, now: &str) -> Result<(), String> {
    connection
        .execute(
            "UPDATE stories SET updated_at = ? WHERE id = ?",
            params![now, story_id],
        )
        .map_err(|error| format!("Could not update story timestamp: {error}"))?;
    Ok(())
}

fn replace_scene_cast(
    connection: &Connection,
    scene_id: &str,
    cast: &[Value],
) -> Result<(), String> {
    connection
        .execute(
            "DELETE FROM story_scene_characters WHERE scene_id = ?",
            params![scene_id],
        )
        .map_err(|error| format!("Could not clear scene cast: {error}"))?;
    let mut seen = HashSet::new();
    let mut position = 0i64;
    for member in cast {
        let character_id = member
            .get("characterId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !seen.insert(character_id.to_string()) {
            continue;
        }
        let role_hint = member.get("roleHint").and_then(Value::as_str).unwrap_or("");
        connection
            .execute(
                "INSERT INTO story_scene_characters (scene_id, character_id, position, role_hint) \
                 VALUES (?, ?, ?, ?)",
                params![scene_id, character_id, position, role_hint],
            )
            .map_err(|error| format!("Could not insert scene cast: {error}"))?;
        position += 1;
    }
    Ok(())
}

fn resequence_positions(
    connection: &Connection,
    table: &str,
    foreign_column: &str,
    foreign_value: &str,
) -> Result<(), String> {
    connection
        .execute(
            &format!("UPDATE {table} SET position = position + 10000 WHERE {foreign_column} = ?"),
            params![foreign_value],
        )
        .map_err(|error| format!("Could not reorder rows: {error}"))?;
    let ids = select_ids(connection, table, foreign_column, foreign_value)?;
    for (index, id) in ids.iter().enumerate() {
        connection
            .execute(
                &format!("UPDATE {table} SET position = ? WHERE id = ?"),
                params![index as i64, id],
            )
            .map_err(|error| format!("Could not reorder rows: {error}"))?;
    }
    Ok(())
}

fn select_ids(
    connection: &Connection,
    table: &str,
    foreign_column: &str,
    foreign_value: &str,
) -> Result<Vec<String>, String> {
    let mut stmt = connection
        .prepare(&format!(
            "SELECT id FROM {table} WHERE {foreign_column} = ? ORDER BY position ASC"
        ))
        .map_err(|error| format!("Could not load rows: {error}"))?;
    let ids = stmt
        .query_map(params![foreign_value], |row| row.get::<_, String>(0))
        .map_err(|error| format!("Could not load rows: {error}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Could not load rows: {error}"))?;
    Ok(ids)
}

fn ordered_ids_for_reorder(
    connection: &Connection,
    table: &str,
    foreign_column: &str,
    foreign_value: &str,
    requested: &[String],
) -> Result<Vec<String>, String> {
    let existing_ids = select_ids(connection, table, foreign_column, foreign_value)?;
    let known: HashSet<&String> = existing_ids.iter().collect();
    let mut ordered: Vec<String> = requested
        .iter()
        .filter(|id| known.contains(id))
        .cloned()
        .collect();
    for id in &existing_ids {
        if !ordered.contains(id) {
            ordered.push(id.clone());
        }
    }
    Ok(ordered)
}

pub(crate) fn validate_scoped_id(value: &str, prefix: &str, key: &str) -> Result<(), String> {
    if value.is_empty() || value.chars().count() > 64 {
        return Err(format!(
            "{prefix} {key} must be a string of 1 to 64 characters."
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub(crate) fn list_stories() -> Result<Vec<Value>, String> {
    let connection = open_vault_db()?;
    load_stories(&connection, None)
}

#[tauri::command]
pub(crate) fn get_story(id: String) -> Result<Option<Value>, String> {
    validate_scoped_id(&id, "Invalid story id:", "id")?;
    let connection = open_vault_db()?;
    get_story_by_id(&connection, &id)
}

#[tauri::command]
pub(crate) fn save_story(input: Value) -> Result<Value, String> {
    let parsed = parse_story_input(&input)?;
    let mut connection = open_vault_db()?;

    let id = parsed
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(new_uuid);

    #[allow(clippy::type_complexity)]
    let existing: Option<(
        String,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
        String,
        i64,
    )> = connection
        .query_row(
            "SELECT created_at, logline, style_prompt, negative_prompt, default_character_id, \
                    default_checkpoint_path, default_lora_recipe_id, cover_scene_id, status, \
                    tags_json, favorite \
             FROM stories WHERE id = ?",
            params![id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get::<_, Option<String>>(8)?
                        .unwrap_or_else(|| "draft".into()),
                    row.get::<_, Option<String>>(9)?
                        .unwrap_or_else(|| "[]".into()),
                    row.get::<_, Option<i64>>(10)?.unwrap_or(0),
                ))
            },
        )
        .optional()
        .map_err(|error| format!("Could not load the existing story: {error}"))?;

    if let Some(cover_scene_id) = parsed.get("coverSceneId").and_then(Value::as_str) {
        let own: Option<i64> = connection
            .query_row(
                "SELECT 1 FROM story_scenes WHERE id = ? AND story_id = ?",
                params![cover_scene_id, id],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(|error| format!("Could not verify the cover scene: {error}"))?;
        if own.is_none() {
            return Err("Cover scene must belong to this story.".into());
        }
    }

    let now = chrono_now();
    let pick_nullable = |key: &str, existing_value: Option<String>| -> Option<String> {
        match parsed.get(key) {
            None => existing_value,
            Some(Value::Null) => None,
            Some(value) => value.as_str().map(str::to_string),
        }
    };
    let fold_text = |key: &str, existing_value: String| -> String {
        match parsed.get(key).and_then(Value::as_str) {
            Some(value) => value.to_string(),
            None => existing_value,
        }
    };

    let title = parsed["title"].as_str().unwrap_or_default().to_string();
    let logline = fold_text(
        "logline",
        existing
            .as_ref()
            .map(|row| row.1.clone())
            .unwrap_or_default(),
    );
    let style_prompt = fold_text(
        "stylePrompt",
        existing
            .as_ref()
            .map(|row| row.2.clone())
            .unwrap_or_default(),
    );
    let negative_prompt = fold_text(
        "negativePrompt",
        existing
            .as_ref()
            .map(|row| row.3.clone())
            .unwrap_or_default(),
    );
    let default_character_id = pick_nullable(
        "defaultCharacterId",
        existing.as_ref().and_then(|row| row.4.clone()),
    );
    let default_checkpoint_path = pick_nullable(
        "defaultCheckpointPath",
        existing.as_ref().and_then(|row| row.5.clone()),
    );
    let default_lora_recipe_id = pick_nullable(
        "defaultLoraRecipeId",
        existing.as_ref().and_then(|row| row.6.clone()),
    );
    let cover_scene_id = pick_nullable(
        "coverSceneId",
        existing.as_ref().and_then(|row| row.7.clone()),
    );
    let status = fold_text(
        "status",
        existing
            .as_ref()
            .map(|row| row.8.clone())
            .unwrap_or_else(|| "draft".into()),
    );
    let tags_json = match parsed.get("tags") {
        Some(tags @ Value::Array(_)) => tags.to_string(),
        _ => {
            let raw = existing
                .as_ref()
                .map(|row| row.9.clone())
                .unwrap_or_else(|| "[]".into());
            parse_json_or(Some(&raw), json!([])).to_string()
        }
    };
    let favorite = match parsed.get("favorite") {
        Some(Value::Bool(flag)) => i64::from(*flag),
        _ => existing.as_ref().map(|row| row.10).unwrap_or(0),
    };
    let created_at = existing
        .as_ref()
        .map(|row| row.0.clone())
        .unwrap_or_else(|| now.clone());
    let cast = parsed.get("cast").and_then(Value::as_array).cloned();

    let transaction = connection
        .transaction()
        .map_err(|error| format!("Could not start story transaction: {error}"))?;

    transaction
        .execute(
            "INSERT INTO stories (
             id, title, logline, style_prompt, negative_prompt, default_character_id,
             default_checkpoint_path, default_lora_recipe_id, cover_scene_id, status,
             tags_json, favorite, created_at, updated_at
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET
             title = excluded.title,
             logline = excluded.logline,
             style_prompt = excluded.style_prompt,
             negative_prompt = excluded.negative_prompt,
             default_character_id = excluded.default_character_id,
             default_checkpoint_path = excluded.default_checkpoint_path,
             default_lora_recipe_id = excluded.default_lora_recipe_id,
             cover_scene_id = excluded.cover_scene_id,
             status = excluded.status,
             tags_json = excluded.tags_json,
             favorite = excluded.favorite,
             updated_at = excluded.updated_at",
            params![
                id,
                title,
                logline,
                style_prompt,
                negative_prompt,
                default_character_id,
                default_checkpoint_path,
                default_lora_recipe_id,
                cover_scene_id,
                status,
                tags_json,
                favorite,
                created_at,
                now
            ],
        )
        .map_err(|error| format!("Could not save story: {error}"))?;

    if let Some(members) = &cast {
        transaction
            .execute(
                "DELETE FROM story_characters WHERE story_id = ?",
                params![id],
            )
            .map_err(|error| format!("Could not clear story cast: {error}"))?;
        let mut seen = HashSet::new();
        let mut position = 0i64;
        for member in members {
            let character_id = member
                .get("characterId")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !seen.insert(character_id.to_string()) {
                continue;
            }
            let story_role = member
                .get("storyRole")
                .and_then(Value::as_str)
                .unwrap_or("supporting");
            transaction
                .execute(
                    "INSERT INTO story_characters (story_id, character_id, position, story_role) \
                 VALUES (?, ?, ?, ?)",
                    params![id, character_id, position, story_role],
                )
                .map_err(|error| format!("Could not insert story cast: {error}"))?;
            position += 1;
        }
    }

    transaction
        .commit()
        .map_err(|error| format!("Could not commit story save: {error}"))?;

    let connection = open_vault_db()?;
    let reloaded = get_story_by_id(&connection, &id)?;
    reloaded.ok_or_else(|| format!("Failed to persist story {id}"))
}

#[tauri::command]
pub(crate) fn delete_story(id: String) -> Result<bool, String> {
    validate_scoped_id(&id, "Invalid story id:", "id")?;
    let connection = open_vault_db()?;
    let changes = connection
        .execute("DELETE FROM stories WHERE id = ?", params![id])
        .map_err(|error| format!("Could not delete story: {error}"))?;
    Ok(changes > 0)
}

#[tauri::command]
pub(crate) fn save_story_scene(input: Value) -> Result<Value, String> {
    let parsed = parse_story_scene_input(&input)?;
    let story_id = parsed["storyId"].as_str().unwrap_or_default().to_string();
    let mut connection = open_vault_db()?;

    if get_story_by_id(&connection, &story_id)?.is_none() {
        return Err(format!("Unknown story id: {story_id}"));
    }

    if let Some(existing_scene_id) = parsed.get("id").and_then(Value::as_str) {
        let owner: Option<String> = connection
            .query_row(
                "SELECT story_id FROM story_scenes WHERE id = ?",
                params![existing_scene_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| format!("Could not verify scene ownership: {error}"))?;
        if let Some(owner) = owner {
            if owner != story_id {
                return Err("Scene does not belong to this story.".into());
            }
        }
    }

    let id = match parsed.get("id").and_then(Value::as_str) {
        Some(existing) => existing.to_string(),
        None => new_uuid(),
    };
    let now = chrono_now();
    let existing: Option<(i64, String)> = connection
        .query_row(
            "SELECT position, created_at FROM story_scenes WHERE id = ? AND story_id = ?",
            params![id, story_id],
            |row| Ok((row.get::<_, Option<i64>>(0)?.unwrap_or(0), row.get(1)?)),
        )
        .optional()
        .map_err(|error| format!("Could not load the existing scene: {error}"))?;
    let next_position = select_next_position(&connection, "story_scenes", "story_id", &story_id)?;
    let position = existing.as_ref().map(|row| row.0).unwrap_or(next_position);
    let created_at = existing
        .as_ref()
        .map(|row| row.1.clone())
        .unwrap_or_else(|| now.clone());

    // Electron folds every omitted scene field to a default on each write
    // (`input.X ?? null`), so absence clears the column rather than merging.
    let text_or_empty = |key: &str| -> String {
        parsed
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let number_or_null = |key: &str| -> Option<f64> { parsed.get(key).and_then(Value::as_f64) };
    let int_or_default = |key: &str, fallback: i64| -> i64 {
        parsed.get(key).and_then(Value::as_i64).unwrap_or(fallback)
    };

    connection
        .execute(
            "INSERT INTO story_scenes (
                 id, story_id, position, title, synopsis, prompt, negative_prompt,
                 checkpoint_path, lora_recipe_id, aspect_ratio, width, height, steps,
                 cfg, sampler, scheduler, seed, denoise, reference_mode_override,
                 batch_count, created_at, updated_at
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                 title = excluded.title,
                 synopsis = excluded.synopsis,
                 prompt = excluded.prompt,
                 negative_prompt = excluded.negative_prompt,
                 checkpoint_path = excluded.checkpoint_path,
                 lora_recipe_id = excluded.lora_recipe_id,
                 aspect_ratio = excluded.aspect_ratio,
                 width = excluded.width,
                 height = excluded.height,
                 steps = excluded.steps,
                 cfg = excluded.cfg,
                 sampler = excluded.sampler,
                 scheduler = excluded.scheduler,
                 seed = excluded.seed,
                 denoise = excluded.denoise,
                 reference_mode_override = excluded.reference_mode_override,
                 batch_count = excluded.batch_count,
                 updated_at = excluded.updated_at",
            params![
                id,
                story_id,
                position,
                text_or_empty("title"),
                text_or_empty("synopsis"),
                text_or_empty("prompt"),
                text_or_empty("negativePrompt"),
                parsed.get("checkpointPath").and_then(Value::as_str),
                parsed.get("loraRecipeId").and_then(Value::as_str),
                parsed.get("aspectRatio").and_then(Value::as_str),
                number_or_null("width"),
                number_or_null("height"),
                number_or_null("steps"),
                number_or_null("cfg"),
                parsed.get("sampler").and_then(Value::as_str),
                parsed.get("scheduler").and_then(Value::as_str),
                int_or_default("seed", -1),
                number_or_null("denoise"),
                parsed.get("referenceModeOverride").and_then(Value::as_str),
                int_or_default("batchCount", 1),
                created_at,
                now
            ],
        )
        .map_err(|error| format!("Could not save scene: {error}"))?;

    if let Some(cast) = parsed.get("cast").and_then(Value::as_array) {
        let transaction = connection
            .transaction()
            .map_err(|error| format!("Could not start scene transaction: {error}"))?;
        replace_scene_cast(&transaction, &id, cast)?;
        bump_story_updated(&transaction, &story_id, &now)?;
        transaction
            .commit()
            .map_err(|error| format!("Could not commit scene save: {error}"))?;
    } else {
        bump_story_updated(&connection, &story_id, &now)?;
    }

    let connection = open_vault_db()?;
    let reloaded = get_story_by_id(&connection, &story_id)?;
    reloaded.ok_or_else(|| format!("Failed to reload story {story_id}"))
}

fn select_next_position(
    connection: &Connection,
    table: &str,
    foreign_column: &str,
    foreign_value: &str,
) -> Result<i64, String> {
    connection
        .query_row(
            &format!(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM {table} WHERE {foreign_column} = ?"
            ),
            params![foreign_value],
            |row| row.get::<_, i64>(0),
        )
        .map_err(|error| format!("Could not compute next position: {error}"))
}

#[tauri::command]
pub(crate) fn delete_story_scene(
    story_id: String,
    scene_id: String,
) -> Result<Option<Value>, String> {
    validate_scoped_id(&story_id, "Invalid story id:", "storyId")?;
    validate_scoped_id(&scene_id, "Invalid scene id:", "sceneId")?;
    let mut connection = open_vault_db()?;
    let scene: Option<String> = connection
        .query_row(
            "SELECT id FROM story_scenes WHERE id = ? AND story_id = ?",
            params![scene_id, story_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| format!("Could not load scene: {error}"))?;
    if scene.is_none() {
        return Ok(None);
    }
    let now = chrono_now();
    let transaction = connection
        .transaction()
        .map_err(|error| format!("Could not start scene transaction: {error}"))?;
    transaction
        .execute(
            "DELETE FROM story_scenes WHERE id = ? AND story_id = ?",
            params![scene_id, story_id],
        )
        .map_err(|error| format!("Could not delete scene: {error}"))?;
    resequence_positions(&transaction, "story_scenes", "story_id", &story_id)?;
    transaction
        .execute(
            "UPDATE stories SET cover_scene_id = NULL WHERE id = ? AND cover_scene_id = ?",
            params![story_id, scene_id],
        )
        .map_err(|error| format!("Could not clear cover scene: {error}"))?;
    bump_story_updated(&transaction, &story_id, &now)?;
    transaction
        .commit()
        .map_err(|error| format!("Could not commit scene delete: {error}"))?;
    let connection = open_vault_db()?;
    get_story_by_id(&connection, &story_id)
}

#[tauri::command]
pub(crate) fn reorder_story_scenes(
    story_id: String,
    scene_ids: Vec<String>,
) -> Result<Option<Value>, String> {
    validate_scoped_id(&story_id, "Invalid story id:", "storyId")?;
    if scene_ids.len() > 500 {
        return Err("Invalid scene id list: at most 500 items.".into());
    }
    for id in &scene_ids {
        validate_scoped_id(id, "Invalid scene id list:", "sceneIds")?;
    }
    let mut connection = open_vault_db()?;
    if get_story_by_id(&connection, &story_id)?.is_none() {
        return Ok(None);
    }
    let ordered = ordered_ids_for_reorder(
        &connection,
        "story_scenes",
        "story_id",
        &story_id,
        &scene_ids,
    )?;
    let now = chrono_now();
    let transaction = connection
        .transaction()
        .map_err(|error| format!("Could not start reorder transaction: {error}"))?;
    transaction
        .execute(
            "UPDATE story_scenes SET position = position + 10000 WHERE story_id = ?",
            params![story_id],
        )
        .map_err(|error| format!("Could not reorder scenes: {error}"))?;
    for (index, id) in ordered.iter().enumerate() {
        transaction
            .execute(
                "UPDATE story_scenes SET position = ? WHERE id = ? AND story_id = ?",
                params![index as i64, id, story_id],
            )
            .map_err(|error| format!("Could not reorder scenes: {error}"))?;
    }
    bump_story_updated(&transaction, &story_id, &now)?;
    transaction
        .commit()
        .map_err(|error| format!("Could not commit scene reorder: {error}"))?;
    let connection = open_vault_db()?;
    get_story_by_id(&connection, &story_id)
}

#[tauri::command]
pub(crate) fn set_story_scene_cast(
    story_id: String,
    scene_id: String,
    cast: Vec<Value>,
) -> Result<Option<Value>, String> {
    validate_scoped_id(&story_id, "Invalid story id:", "storyId")?;
    validate_scoped_id(&scene_id, "Invalid scene id:", "sceneId")?;
    if cast.len() > 64 {
        return Err("Invalid cast: at most 64 items.".into());
    }
    let mut parsed = Vec::with_capacity(cast.len());
    for member in &cast {
        let character_id = member
            .get("characterId")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty() && t.chars().count() <= 64)
            .ok_or_else(|| {
                "Invalid cast: characterId must be a string of 1 to 64 characters.".to_string()
            })?;
        let role_hint = match member.get("roleHint") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) if text.chars().count() <= 200 => Some(text.clone()),
            Some(_) => {
                return Err(
                    "Invalid cast: roleHint must be a string of up to 200 characters.".into(),
                )
            }
        };
        parsed.push(json!({ "characterId": character_id, "roleHint": role_hint }));
    }

    let mut connection = open_vault_db()?;
    let scene: Option<String> = connection
        .query_row(
            "SELECT id FROM story_scenes WHERE id = ? AND story_id = ?",
            params![scene_id, story_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| format!("Could not load scene: {error}"))?;
    if scene.is_none() {
        return Ok(None);
    }
    let now = chrono_now();
    let transaction = connection
        .transaction()
        .map_err(|error| format!("Could not start cast transaction: {error}"))?;
    replace_scene_cast(&transaction, &scene_id, &parsed)?;
    transaction
        .execute(
            "UPDATE story_scenes SET updated_at = ? WHERE id = ?",
            params![now, scene_id],
        )
        .map_err(|error| format!("Could not update scene timestamp: {error}"))?;
    bump_story_updated(&transaction, &story_id, &now)?;
    transaction
        .commit()
        .map_err(|error| format!("Could not commit cast update: {error}"))?;
    let connection = open_vault_db()?;
    get_story_by_id(&connection, &story_id)
}

#[tauri::command]
pub(crate) fn select_story_scene_image(
    story_id: String,
    scene_id: String,
    image_id: Option<String>,
) -> Result<Option<Value>, String> {
    validate_scoped_id(&story_id, "Invalid story id:", "storyId")?;
    validate_scoped_id(&scene_id, "Invalid scene id:", "sceneId")?;
    if let Some(image_id) = &image_id {
        if image_id.is_empty() || image_id.chars().count() > 100 {
            return Err("Invalid image id: expected a string of 1 to 100 characters.".into());
        }
    }
    let mut connection = open_vault_db()?;
    let scene: Option<String> = connection
        .query_row(
            "SELECT id FROM story_scenes WHERE id = ? AND story_id = ?",
            params![scene_id, story_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| format!("Could not load scene: {error}"))?;
    if scene.is_none() {
        return Ok(None);
    }
    if let Some(image_id) = &image_id {
        if get_image_by_id_from_db(&connection, image_id)?.is_none() {
            return Err(format!("Unknown image id: {image_id}"));
        }
    }
    let now = chrono_now();
    let transaction = connection
        .transaction()
        .map_err(|error| format!("Could not start selection transaction: {error}"))?;
    transaction
        .execute(
            "UPDATE story_scenes SET selected_image_id = ?, status = ?, updated_at = ? \
             WHERE id = ? AND story_id = ?",
            params![
                image_id,
                if image_id.is_some() {
                    "completed"
                } else {
                    "draft"
                },
                now,
                scene_id,
                story_id
            ],
        )
        .map_err(|error| format!("Could not select scene image: {error}"))?;
    bump_story_updated(&transaction, &story_id, &now)?;
    transaction
        .commit()
        .map_err(|error| format!("Could not commit image selection: {error}"))?;
    let connection = open_vault_db()?;
    get_story_by_id(&connection, &story_id)
}

pub(crate) fn mark_story_in_progress(
    connection: &Connection,
    story_id: &str,
) -> Result<(), String> {
    let now = chrono_now();
    connection
        .execute(
            "UPDATE stories
             SET status = CASE WHEN status = 'draft' THEN 'in_progress' ELSE status END,
                 updated_at = ?
             WHERE id = ?",
            params![now, story_id],
        )
        .map_err(|error| format!("Could not update story status: {error}"))?;
    Ok(())
}

#[tauri::command]
pub(crate) fn list_canvases(story_id: Option<String>) -> Result<Vec<Value>, String> {
    if let Some(story_id) = &story_id {
        validate_scoped_id(story_id, "Invalid story id:", "storyId")?;
    }
    let connection = open_vault_db()?;
    let sql = match &story_id {
        Some(_) => format!(
            "SELECT {CANVAS_COLUMNS} FROM story_canvases WHERE story_id = ? \
             ORDER BY updated_at DESC"
        ),
        None => format!("SELECT {CANVAS_COLUMNS} FROM story_canvases ORDER BY updated_at DESC"),
    };
    let canvas_rows = {
        let mut stmt = connection
            .prepare(&sql)
            .map_err(|error| format!("Could not load canvases: {error}"))?;
        query_map_collect(&mut stmt, story_id.as_deref(), |row| {
            Ok((row.get::<_, String>(0)?, map_canvas_base_row(row)?))
        })
        .map_err(|error| format!("Could not load canvases: {error}"))?
    };
    if canvas_rows.is_empty() {
        return Ok(Vec::new());
    }

    // Electron groups ALL canvas items (not just this story's) then attaches;
    // same net effect per canvas.
    let mut items_by_canvas: HashMap<String, Vec<Value>> = HashMap::new();
    {
        let mut item_stmt = connection
            .prepare(&format!(
                "SELECT {CANVAS_ITEM_COLUMNS} FROM story_canvas_items \
                 ORDER BY canvas_id, position ASC"
            ))
            .map_err(|error| format!("Could not load canvas panels: {error}"))?;
        let item_rows = item_stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(1)?, map_canvas_item_row(row)?))
            })
            .map_err(|error| format!("Could not load canvas panels: {error}"))?;
        for row in item_rows.flatten() {
            items_by_canvas.entry(row.0).or_default().push(row.1);
        }
    }

    Ok(canvas_rows
        .into_iter()
        .map(|(id, mut canvas)| {
            if let Some(object) = canvas.as_object_mut() {
                object.insert(
                    "items".into(),
                    json!(items_by_canvas.remove(&id).unwrap_or_default()),
                );
            }
            canvas
        })
        .collect())
}

#[tauri::command]
pub(crate) fn save_canvas(input: Value) -> Result<Value, String> {
    let parsed = parse_story_canvas_input(&input)?;
    let story_id = parsed["storyId"].as_str().unwrap_or_default().to_string();
    let connection = open_vault_db()?;

    let story_exists: Option<String> = connection
        .query_row(
            "SELECT id FROM stories WHERE id = ?",
            params![story_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| format!("Could not verify story: {error}"))?;
    if story_exists.is_none() {
        return Err(format!("Unknown story id: {story_id}"));
    }

    let id = match parsed.get("id").and_then(Value::as_str) {
        Some(existing) => existing.to_string(),
        None => new_uuid(),
    };

    #[allow(clippy::type_complexity)]
    let existing: Option<(
        String,
        Option<String>,
        Option<String>,
        Option<f64>,
        Option<f64>,
        Option<f64>,
        Option<f64>,
        Option<String>,
        Option<String>,
        String,
        String,
    )> = connection
        .query_row(
            "SELECT story_id, template, page_size, page_width, page_height, margin, gutter, \
                    background, caption_mode, settings_json, created_at \
             FROM story_canvases WHERE id = ?",
            params![id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                    row.get::<_, Option<String>>(9)?
                        .unwrap_or_else(|| "{}".into()),
                    row.get(10)?,
                ))
            },
        )
        .optional()
        .map_err(|error| format!("Could not load the existing canvas: {error}"))?;
    if let Some(existing) = &existing {
        if existing.0 != story_id {
            return Err("Canvas does not belong to this story.".into());
        }
    }

    let name = parsed["name"].as_str().unwrap_or_default().to_string();
    if name.is_empty() {
        return Err("Canvas name is required.".into());
    }
    let duplicate: Option<String> = connection
        .query_row(
            "SELECT id FROM story_canvases WHERE story_id = ? AND name = ? AND id <> ?",
            params![story_id, name, id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| format!("Could not check canvas names: {error}"))?;
    if duplicate.is_some() {
        return Err("A canvas with that name already exists for this story.".into());
    }

    let template = match parsed.get("template").and_then(Value::as_str) {
        Some(value) => value.to_string(),
        None => existing
            .as_ref()
            .and_then(|row| row.1.clone())
            .unwrap_or_else(|| "grid_2x3".into()),
    };
    let page_size = match parsed.get("pageSize").and_then(Value::as_str) {
        Some(value) => value.to_string(),
        None => existing
            .as_ref()
            .and_then(|row| row.2.clone())
            .unwrap_or_else(|| "a4_landscape".into()),
    };
    let (page_width, page_height) = resolve_canvas_page_dimensions(
        &page_size,
        match (
            parsed.get("pageWidth").and_then(Value::as_f64),
            existing.as_ref().and_then(|row| row.3),
        ) {
            (Some(value), _) => Some(value),
            (None, Some(value)) => Some(value),
            (None, None) => None,
        },
        match (
            parsed.get("pageHeight").and_then(Value::as_f64),
            existing.as_ref().and_then(|row| row.4),
        ) {
            (Some(value), _) => Some(value),
            (None, Some(value)) => Some(value),
            (None, None) => None,
        },
    );
    let margin = clamp_f64(
        match parsed.get("margin").and_then(Value::as_f64) {
            Some(value) => value,
            None => existing.as_ref().and_then(|row| row.5).unwrap_or(32.0),
        },
        0.0,
        240.0,
    )
    .round() as i64;
    let gutter = clamp_f64(
        match parsed.get("gutter").and_then(Value::as_f64) {
            Some(value) => value,
            None => existing.as_ref().and_then(|row| row.6).unwrap_or(16.0),
        },
        0.0,
        120.0,
    )
    .round() as i64;
    let background = match parsed.get("background").and_then(Value::as_str) {
        Some(value) => value.to_string(),
        None => existing
            .as_ref()
            .and_then(|row| row.7.clone())
            .unwrap_or_else(|| "#0B0B0F".into()),
    };
    let caption_mode = match parsed.get("captionMode").and_then(Value::as_str) {
        Some(value) => value.to_string(),
        None => existing
            .as_ref()
            .and_then(|row| row.8.clone())
            .unwrap_or_else(|| "scene_title".into()),
    };
    let settings_json = match parsed.get("settings") {
        Some(value @ Value::Object(_)) => value.to_string(),
        _ => {
            let raw = existing
                .as_ref()
                .map(|row| row.9.clone())
                .unwrap_or_else(|| "{}".into());
            parse_json_or(Some(&raw), json!({})).to_string()
        }
    };
    let now = chrono_now();
    let created_at = existing
        .as_ref()
        .map(|row| row.10.clone())
        .unwrap_or_else(|| now.clone());

    connection
        .execute(
            "INSERT INTO story_canvases (
                 id, story_id, name, template, page_size, page_width, page_height,
                 margin, gutter, background, caption_mode, settings_json,
                 created_at, updated_at
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                 name = excluded.name,
                 template = excluded.template,
                 page_size = excluded.page_size,
                 page_width = excluded.page_width,
                 page_height = excluded.page_height,
                 margin = excluded.margin,
                 gutter = excluded.gutter,
                 background = excluded.background,
                 caption_mode = excluded.caption_mode,
                 settings_json = excluded.settings_json,
                 updated_at = excluded.updated_at",
            params![
                id,
                story_id,
                name,
                template,
                page_size,
                page_width,
                page_height,
                margin,
                gutter,
                background,
                caption_mode,
                settings_json,
                created_at,
                now
            ],
        )
        .map_err(|error| format!("Could not save canvas: {error}"))?;

    let reloaded = get_canvas_by_id(&connection, &id)?;
    reloaded.ok_or_else(|| format!("Failed to persist canvas {id}"))
}

#[tauri::command]
pub(crate) fn delete_canvas(id: String) -> Result<bool, String> {
    validate_scoped_id(&id, "Invalid canvas id:", "id")?;
    let connection = open_vault_db()?;
    let changes = connection
        .execute("DELETE FROM story_canvases WHERE id = ?", params![id])
        .map_err(|error| format!("Could not delete canvas: {error}"))?;
    Ok(changes > 0)
}

#[tauri::command]
pub(crate) fn save_canvas_item(input: Value) -> Result<Value, String> {
    let parsed = parse_story_canvas_item_input(&input)?;
    let canvas_id = parsed["canvasId"].as_str().unwrap_or_default().to_string();
    let mut connection = open_vault_db()?;

    let canvas = match get_canvas_by_id(&connection, &canvas_id)? {
        Some(canvas) => canvas,
        None => return Err(format!("Unknown canvas id: {canvas_id}")),
    };
    let story_id = canvas["storyId"].as_str().unwrap_or_default().to_string();

    let requested_id = parsed.get("id").and_then(Value::as_str).map(str::to_string);
    #[allow(clippy::type_complexity)]
    let existing: Option<(
        i64,
        Option<String>,
        Option<String>,
        Option<f64>,
        Option<f64>,
        Option<f64>,
        Option<f64>,
        Option<String>,
        Option<String>,
        String,
    )> = match &requested_id {
        Some(id) => connection
            .query_row(
                "SELECT position, scene_id, image_id, x, y, width, height, fit, \
                        caption_override, overlays_json \
                 FROM story_canvas_items WHERE id = ? AND canvas_id = ?",
                params![id, canvas_id],
                |row| {
                    Ok((
                        row.get::<_, Option<i64>>(0)?.unwrap_or(0),
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                        row.get(8)?,
                        row.get::<_, Option<String>>(9)?
                            .unwrap_or_else(|| "[]".into()),
                    ))
                },
            )
            .optional()
            .map_err(|error| format!("Could not load the existing panel: {error}"))?,
        None => None,
    };
    if requested_id.is_some() && existing.is_none() {
        return Err("Canvas panel not found.".into());
    }

    let scene_id: Option<String> = match parsed.get("sceneId") {
        None => existing.as_ref().and_then(|row| row.1.clone()),
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        _ => None,
    };
    if let Some(scene_id) = &scene_id {
        let own: Option<i64> = connection
            .query_row(
                "SELECT 1 FROM story_scenes WHERE id = ? AND story_id = ?",
                params![scene_id, story_id],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(|error| format!("Could not verify panel scene: {error}"))?;
        if own.is_none() {
            return Err("Panel scene must belong to this story.".into());
        }
    }

    let image_id: Option<String> = match parsed.get("imageId") {
        None => existing.as_ref().and_then(|row| row.2.clone()),
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        _ => None,
    };
    if let Some(image_id) = &image_id {
        if get_image_by_id_from_db(&connection, image_id)?.is_none() {
            return Err(format!("Unknown image id: {image_id}"));
        }
    }

    let id = requested_id.unwrap_or_else(new_uuid);
    // Electron ignores input.position: existing rows keep their position and
    // new rows append at MAX+1 (position is not in the ON CONFLICT list).
    let position = match &existing {
        Some(row) => row.0,
        None => select_next_position(&connection, "story_canvas_items", "canvas_id", &canvas_id)?,
    };

    let normalize_normalized = |key: &str, fallback: Option<f64>, min: f64| -> Option<f64> {
        match parsed.get(key) {
            None => fallback,
            Some(Value::Null) => None,
            Some(value) => match value.as_f64().filter(|f| f.is_finite()) {
                Some(effective) => Some(effective.min(1.0).max(min)),
                None => fallback,
            },
        }
    };

    let x = normalize_normalized("x", existing.as_ref().and_then(|row| row.3), 0.0);
    let y = normalize_normalized("y", existing.as_ref().and_then(|row| row.4), 0.0);
    let width = normalize_normalized("width", existing.as_ref().and_then(|row| row.5), 0.02);
    let height = normalize_normalized("height", existing.as_ref().and_then(|row| row.6), 0.02);

    let overlays = match parsed.get("overlays") {
        Some(value) => normalize_canvas_overlays(value),
        None => {
            let raw = existing
                .as_ref()
                .map(|row| row.9.clone())
                .unwrap_or_else(|| "[]".into());
            normalize_canvas_overlays(&parse_json_or(Some(&raw), json!([])))
        }
    };

    let fit = match parsed.get("fit").and_then(Value::as_str) {
        Some(value) => value.to_string(),
        None => existing
            .as_ref()
            .and_then(|row| row.7.clone())
            .unwrap_or_else(|| "contain".into()),
    };
    let caption_override = match parsed.get("captionOverride").and_then(Value::as_str) {
        Some(value) => value.to_string(),
        None => existing
            .as_ref()
            .and_then(|row| row.8.clone())
            .unwrap_or_default(),
    };

    let now = chrono_now();
    let transaction = connection
        .transaction()
        .map_err(|error| format!("Could not start panel transaction: {error}"))?;
    transaction
        .execute(
            "INSERT INTO story_canvas_items (
             id, canvas_id, scene_id, image_id, position, x, y, width, height,
             fit, caption_override, overlays_json
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET
             scene_id = excluded.scene_id,
             image_id = excluded.image_id,
             x = excluded.x,
             y = excluded.y,
             width = excluded.width,
             height = excluded.height,
             fit = excluded.fit,
             caption_override = excluded.caption_override,
             overlays_json = excluded.overlays_json",
            params![
                id,
                canvas_id,
                scene_id,
                image_id,
                position,
                x,
                y,
                width,
                height,
                fit,
                caption_override,
                json!(overlays).to_string()
            ],
        )
        .map_err(|error| format!("Could not save panel: {error}"))?;
    transaction
        .execute(
            "UPDATE story_canvases SET updated_at = ? WHERE id = ?",
            params![now, canvas_id],
        )
        .map_err(|error| format!("Could not update canvas timestamp: {error}"))?;
    transaction
        .commit()
        .map_err(|error| format!("Could not commit panel save: {error}"))?;

    let connection = open_vault_db()?;
    let reloaded = get_canvas_by_id(&connection, &canvas_id)?;
    reloaded.ok_or_else(|| format!("Failed to reload canvas {canvas_id}"))
}

#[tauri::command]
pub(crate) fn delete_canvas_item(
    canvas_id: String,
    item_id: String,
) -> Result<Option<Value>, String> {
    validate_scoped_id(&canvas_id, "Invalid canvas id:", "canvasId")?;
    validate_scoped_id(&item_id, "Invalid panel id:", "itemId")?;
    let mut connection = open_vault_db()?;
    let existing: Option<String> = connection
        .query_row(
            "SELECT id FROM story_canvas_items WHERE id = ? AND canvas_id = ?",
            params![item_id, canvas_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| format!("Could not load panel: {error}"))?;
    if existing.is_none() {
        return Ok(None);
    }
    let now = chrono_now();
    let transaction = connection
        .transaction()
        .map_err(|error| format!("Could not start panel transaction: {error}"))?;
    transaction
        .execute(
            "DELETE FROM story_canvas_items WHERE id = ? AND canvas_id = ?",
            params![item_id, canvas_id],
        )
        .map_err(|error| format!("Could not delete panel: {error}"))?;
    resequence_positions(&transaction, "story_canvas_items", "canvas_id", &canvas_id)?;
    transaction
        .execute(
            "UPDATE story_canvases SET updated_at = ? WHERE id = ?",
            params![now, canvas_id],
        )
        .map_err(|error| format!("Could not update canvas timestamp: {error}"))?;
    transaction
        .commit()
        .map_err(|error| format!("Could not commit panel delete: {error}"))?;
    let connection = open_vault_db()?;
    get_canvas_by_id(&connection, &canvas_id)
}

#[tauri::command]
pub(crate) fn reorder_canvas_items(
    canvas_id: String,
    item_ids: Vec<String>,
) -> Result<Option<Value>, String> {
    validate_scoped_id(&canvas_id, "Invalid canvas id:", "canvasId")?;
    if item_ids.len() > 500 {
        return Err("Invalid panel id list: at most 500 items.".into());
    }
    for id in &item_ids {
        validate_scoped_id(id, "Invalid panel id list:", "itemIds")?;
    }
    let mut connection = open_vault_db()?;
    if get_canvas_by_id(&connection, &canvas_id)?.is_none() {
        return Ok(None);
    }
    let ordered = ordered_ids_for_reorder(
        &connection,
        "story_canvas_items",
        "canvas_id",
        &canvas_id,
        &item_ids,
    )?;
    let now = chrono_now();
    let transaction = connection
        .transaction()
        .map_err(|error| format!("Could not start reorder transaction: {error}"))?;
    transaction
        .execute(
            "UPDATE story_canvas_items SET position = position + 10000 WHERE canvas_id = ?",
            params![canvas_id],
        )
        .map_err(|error| format!("Could not reorder panels: {error}"))?;
    for (index, id) in ordered.iter().enumerate() {
        transaction
            .execute(
                "UPDATE story_canvas_items SET position = ? WHERE id = ? AND canvas_id = ?",
                params![index as i64, id, canvas_id],
            )
            .map_err(|error| format!("Could not reorder panels: {error}"))?;
    }
    transaction
        .execute(
            "UPDATE story_canvases SET updated_at = ? WHERE id = ?",
            params![now, canvas_id],
        )
        .map_err(|error| format!("Could not update canvas timestamp: {error}"))?;
    transaction
        .commit()
        .map_err(|error| format!("Could not commit panel reorder: {error}"))?;
    let connection = open_vault_db()?;
    get_canvas_by_id(&connection, &canvas_id)
}

#[tauri::command]
pub(crate) fn sync_canvas(canvas_id: String) -> Result<Option<Value>, String> {
    validate_scoped_id(&canvas_id, "Invalid canvas id:", "canvasId")?;
    let mut connection = open_vault_db()?;
    let canvas = match get_canvas_by_id(&connection, &canvas_id)? {
        Some(canvas) => canvas,
        None => return Ok(None),
    };
    let story_id = canvas["storyId"].as_str().unwrap_or_default().to_string();
    let story = match get_story_by_id(&connection, &story_id)? {
        Some(story) => story,
        None => return Ok(None),
    };

    // buildCanvasSyncPanels(story, listImages()): Electron's listImages is
    // created_at DESC LIMIT 500, so the first row seen per scene is newest.
    let mut latest_by_scene: HashMap<String, String> = HashMap::new();
    {
        let mut image_stmt = connection
            .prepare(
                "SELECT id, story_scene_id FROM generated_images \
                 WHERE story_scene_id IS NOT NULL ORDER BY created_at DESC LIMIT 500",
            )
            .map_err(|error| format!("Could not load scene images: {error}"))?;
        let rows = image_stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|error| format!("Could not load scene images: {error}"))?;
        for row in rows.flatten() {
            latest_by_scene.entry(row.1).or_insert(row.0);
        }
    }
    let scenes = story
        .get("scenes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let plan: Vec<(String, Option<String>)> = scenes
        .iter()
        .map(|scene| {
            let scene_id = scene
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let image_id = scene
                .get("selectedImageId")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| latest_by_scene.get(&scene_id).cloned());
            (scene_id, image_id)
        })
        .collect();

    let existing_rows: Vec<(String, Option<String>)> = {
        let mut stmt = connection
            .prepare(
                "SELECT id, scene_id FROM story_canvas_items WHERE canvas_id = ? \
                 ORDER BY position ASC",
            )
            .map_err(|error| format!("Could not load canvas panels: {error}"))?;
        query_map_collect(&mut stmt, Some(&canvas_id), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .map_err(|error| format!("Could not load canvas panels: {error}"))?
    };
    let mut existing_by_scene: HashMap<String, String> = HashMap::new();
    for (item_id, scene_id) in &existing_rows {
        if let Some(scene_id) = scene_id {
            existing_by_scene
                .entry(scene_id.clone())
                .or_insert_with(|| item_id.clone());
        }
    }
    let planned_scene_ids: HashSet<&String> = plan.iter().map(|panel| &panel.0).collect();

    let now = chrono_now();
    let transaction = connection
        .transaction()
        .map_err(|error| format!("Could not start canvas sync transaction: {error}"))?;
    transaction
        .execute(
            "UPDATE story_canvas_items SET position = position + 10000 WHERE canvas_id = ?",
            params![canvas_id],
        )
        .map_err(|error| format!("Could not sync canvas: {error}"))?;
    for (index, (scene_id, image_id)) in plan.iter().enumerate() {
        match existing_by_scene.get(scene_id) {
            Some(item_id) => {
                transaction
                    .execute(
                        "UPDATE story_canvas_items SET position = ?, image_id = ? \
                         WHERE id = ? AND canvas_id = ?",
                        params![index as i64, image_id, item_id, canvas_id],
                    )
                    .map_err(|error| format!("Could not sync canvas: {error}"))?;
            }
            None => {
                transaction
                    .execute(
                        "INSERT INTO story_canvas_items (
                             id, canvas_id, scene_id, image_id, position, fit, caption_override,
                             overlays_json
                         ) VALUES (?, ?, ?, ?, ?, 'contain', '', '[]')",
                        params![new_uuid(), canvas_id, scene_id, image_id, index as i64],
                    )
                    .map_err(|error| format!("Could not sync canvas: {error}"))?;
            }
        }
    }
    for (item_id, scene_id) in &existing_rows {
        let unplanned = match scene_id {
            None => true,
            Some(scene_id) => !planned_scene_ids.contains(scene_id),
        };
        if unplanned {
            transaction
                .execute(
                    "DELETE FROM story_canvas_items WHERE id = ?",
                    params![item_id],
                )
                .map_err(|error| format!("Could not sync canvas: {error}"))?;
        }
    }
    transaction
        .execute(
            "UPDATE story_canvases SET updated_at = ? WHERE id = ?",
            params![now, canvas_id],
        )
        .map_err(|error| format!("Could not update canvas timestamp: {error}"))?;
    transaction
        .commit()
        .map_err(|error| format!("Could not commit canvas sync: {error}"))?;
    let connection = open_vault_db()?;
    get_canvas_by_id(&connection, &canvas_id)
}

#[tauri::command]
pub(crate) fn list_story_exports(story_id: Option<String>) -> Result<Vec<Value>, String> {
    if let Some(story_id) = &story_id {
        validate_scoped_id(story_id, "Invalid story id:", "storyId")?;
    }
    let connection = open_vault_db()?;
    let sql = match &story_id {
        Some(_) => {
            "SELECT id, story_id, canvas_id, kind, file_path, width, height, \
                    page_count, size_bytes, settings_json, created_at \
             FROM story_exports WHERE story_id = ? ORDER BY created_at DESC LIMIT 100"
        }
        None => {
            "SELECT id, story_id, canvas_id, kind, file_path, width, height, \
                    page_count, size_bytes, settings_json, created_at \
             FROM story_exports ORDER BY created_at DESC LIMIT 100"
        }
    };
    let mut stmt = connection
        .prepare(sql)
        .map_err(|error| format!("Could not load exports: {error}"))?;
    let rows = query_map_collect(&mut stmt, story_id.as_deref(), |row| {
        let settings_raw: Option<String> = row.get(9)?;
        Ok(json!({
            "id": row.get::<_, String>(0)?,
            "storyId": row.get::<_, Option<String>>(1)?,
            "canvasId": row.get::<_, Option<String>>(2)?,
            "kind": row
                .get::<_, Option<String>>(3)?
                .unwrap_or_else(|| "png".into()),
            "filePath": row.get::<_, String>(4)?,
            "width": row.get::<_, Option<f64>>(5)?.unwrap_or(0.0),
            "height": row.get::<_, Option<f64>>(6)?.unwrap_or(0.0),
            "pageCount": row.get::<_, Option<f64>>(7)?.unwrap_or(1.0),
            "sizeBytes": row.get::<_, Option<f64>>(8)?.unwrap_or(0.0),
            "settings": parse_json_or(settings_raw.as_deref(), json!({})),
            "createdAt": row.get::<_, String>(10)?,
        }))
    })
    .map_err(|error| format!("Could not load exports: {error}"))?;
    Ok(rows)
}

#[tauri::command]
pub(crate) fn open_canvas_export_folder(
    app: AppHandle,
    story_id: String,
) -> Result<String, String> {
    validate_scoped_id(&story_id, "Invalid story id:", "storyId")?;
    let connection = open_vault_db()?;
    let story = match get_story_by_id(&connection, &story_id)? {
        Some(story) => story,
        None => return Err(format!("Unknown story id: {story_id}")),
    };
    let title = story
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let pictures = app
        .path()
        .picture_dir()
        .map_err(|error| format!("Could not resolve the Pictures directory: {error}"))?;
    let target: PathBuf = pictures
        .join("Kirea Studio")
        .join("Stories")
        .join(story_slug(title));
    fs::create_dir_all(&target)
        .map_err(|error| format!("Could not create the export folder: {error}"))?;
    app.opener()
        .open_path(target.display().to_string(), None::<&str>)
        .map_err(|error| format!("{error}"))?;
    Ok(target.display().to_string())
}

// ---------------------------------------------------------------------------
// Job → scene status sync (called from native_generation job persistence)
// ---------------------------------------------------------------------------

pub(crate) fn sync_story_scene_from_job(connection: &Connection, job: &Value) {
    let scene_id = job.get("storySceneId").and_then(Value::as_str).or_else(|| {
        job.get("settings")
            .and_then(|settings| settings.get("storySceneId"))
            .and_then(Value::as_str)
    });
    let Some(scene_id) = scene_id else {
        return;
    };
    let story_id = job.get("storyId").and_then(Value::as_str).or_else(|| {
        job.get("settings")
            .and_then(|settings| settings.get("storyId"))
            .and_then(Value::as_str)
    });
    let status = match job.get("status").and_then(Value::as_str) {
        Some("IDLE") | Some("VALIDATING") | Some("SUBMITTING") | Some("QUEUED") => "queued",
        Some("RUNNING") | Some("PROCESSING_OUTPUT") => "generating",
        Some("COMPLETED") => "completed",
        Some("FAILED") | Some("CANCELLED") => "failed",
        _ => return,
    };
    let job_id = job.get("id").and_then(Value::as_str).unwrap_or_default();
    let now = chrono_now();
    let result = connection.execute(
        "UPDATE story_scenes SET status = ?, last_job_id = ?, updated_at = ? WHERE id = ?",
        params![status, job_id, now, scene_id],
    );
    if result.is_err() {
        return;
    }
    if status == "completed" {
        if let Some(story_id) = story_id {
            let _ = connection.execute(
                "UPDATE stories
                 SET status = CASE WHEN status = 'draft' THEN 'in_progress' ELSE status END,
                     updated_at = ?
                 WHERE id = ?",
                params![now, story_id],
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_uuid_matches_v4_layout_and_stays_unique() {
        let mut seen = HashSet::new();
        for _ in 0..512 {
            let id = new_uuid();
            let chars: Vec<char> = id.chars().collect();
            assert_eq!(chars.len(), 36);
            assert_eq!(chars[8], '-');
            assert_eq!(chars[13], '-');
            assert_eq!(chars[18], '-');
            assert_eq!(chars[23], '-');
            assert_eq!(chars[14], '4');
            assert!(matches!(chars[19], '8' | '9' | 'a' | 'b'));
            assert!(id.chars().all(|c| c.is_ascii_hexdigit() || c == '-'));
            assert!(seen.insert(id));
        }
    }

    #[test]
    fn is_opaque_id_enforces_charset_and_length() {
        assert!(is_opaque_id("a1-B_9"));
        assert!(is_opaque_id(&"x".repeat(64)));
        assert!(!is_opaque_id(""));
        assert!(!is_opaque_id(&"x".repeat(65)));
        assert!(!is_opaque_id("bad id"));
        assert!(!is_opaque_id("bad!id"));
    }

    #[test]
    fn reject_unknown_keys_names_the_offender() {
        let obj = json!({"id": "x", "nope": 1}).as_object().cloned().unwrap();
        let err = reject_unknown_keys(&obj, &["id"], "Invalid story input:").unwrap_err();
        assert!(err.starts_with("Invalid story input: unrecognized key "));
        assert!(err.contains("nope"));
        let ok = json!({"id": "x"}).as_object().cloned().unwrap();
        assert!(reject_unknown_keys(&ok, &["id"], "p").is_ok());
    }

    #[test]
    fn optional_text_distinguishes_absent_from_null() {
        let obj = json!({"a": null, "b": "hi", "c": 5})
            .as_object()
            .cloned()
            .unwrap();
        assert_eq!(optional_text(&obj, "missing", 10, "p").unwrap(), None);
        assert_eq!(optional_text(&obj, "a", 10, "p").unwrap(), Some(None));
        assert_eq!(
            optional_text(&obj, "b", 10, "p").unwrap(),
            Some(Some("hi".to_string()))
        );
        assert!(optional_text(&obj, "c", 10, "p")
            .unwrap_err()
            .ends_with("c must be a string or null."));
        assert!(optional_text(&obj, "b", 1, "p")
            .unwrap_err()
            .contains("up to 1 characters"));
    }

    #[test]
    fn checked_int_accepts_integral_floats_and_bounds() {
        let seven = json!(7);
        assert_eq!(
            checked_int(seven.as_number().unwrap(), 1, 8, "p", "steps").unwrap(),
            7
        );
        let float = json!(7.0);
        assert_eq!(
            checked_int(float.as_number().unwrap(), 1, 8, "p", "steps").unwrap(),
            7
        );
        let frac = json!(7.5);
        assert_eq!(
            checked_int(frac.as_number().unwrap(), 1, 8, "p", "steps").unwrap_err(),
            "p steps must be an integer."
        );
        let big = json!(9);
        assert_eq!(
            checked_int(big.as_number().unwrap(), 1, 8, "p", "steps").unwrap_err(),
            "p steps must be an integer between 1 and 8."
        );
    }

    #[test]
    fn validate_scoped_id_uses_electron_message_shape() {
        assert!(validate_scoped_id("story_1", "Invalid story id:", "id").is_ok());
        assert_eq!(
            validate_scoped_id("", "Invalid story id:", "id").unwrap_err(),
            "Invalid story id: id must be a string of 1 to 64 characters."
        );
        assert!(validate_scoped_id(&"x".repeat(65), "Invalid story id:", "id").is_err());
    }

    #[test]
    fn story_slug_transliterates_and_collapses_runs() {
        assert_eq!(story_slug("Café Nights!!"), "cafe-nights");
        assert_eq!(story_slug("The  Dark  Knight"), "the-dark-knight");
        assert_eq!(story_slug("!!!"), "story");
        assert_eq!(story_slug(""), "story");
        assert_eq!(story_slug(&"a".repeat(80)), "a".repeat(60));
    }

    #[test]
    fn resolve_canvas_page_dimensions_clamps_custom_sizes() {
        assert_eq!(
            resolve_canvas_page_dimensions("a4_portrait", None, None),
            (794, 1123)
        );
        assert_eq!(
            resolve_canvas_page_dimensions("unknown", None, None),
            (1123, 794)
        );
        assert_eq!(
            resolve_canvas_page_dimensions("custom", Some(100.0), Some(5000.0)),
            (320, 4096)
        );
        assert_eq!(
            resolve_canvas_page_dimensions("custom", Some(1024.4), Some(768.6)),
            (1024, 769)
        );
        assert_eq!(
            resolve_canvas_page_dimensions("custom", None, None),
            (1123, 794)
        );
    }

    #[test]
    fn normalize_canvas_overlays_applies_coercion_rules() {
        let raw = json!([
            {"text": "  hi  ", "kind": "bogus", "x": "0.25", "y": null},
            {"text": "   "},
            "nope",
            {"text": "second", "id": "  myid  ", "speaker": " Ana ", "x": true, "y": 2.0}
        ]);
        let overlays = normalize_canvas_overlays(&raw);
        assert_eq!(overlays.len(), 2);
        assert_eq!(overlays[0]["id"], "overlay_1");
        assert_eq!(overlays[0]["kind"], "text");
        assert_eq!(overlays[0]["text"], "hi");
        assert_eq!(overlays[0]["x"].as_f64(), Some(0.25));
        assert_eq!(overlays[0]["y"].as_f64(), Some(0.0));
        assert!(overlays[0].get("speaker").is_none());
        assert_eq!(overlays[1]["id"], "myid");
        assert_eq!(overlays[1]["speaker"], "Ana");
        assert_eq!(overlays[1]["x"].as_f64(), Some(1.0));
        assert_eq!(overlays[1]["y"].as_f64(), Some(1.0));
        assert!(normalize_canvas_overlays(&json!({"nope": 1})).is_empty());
    }

    #[test]
    fn parse_story_input_validates_title_and_keys() {
        let good = parse_story_input(&json!({"title": "  Hello  "})).expect("valid story input");
        assert_eq!(good["title"], "Hello");
        assert!(good.get("id").is_none());
        let bad_key = parse_story_input(&json!({"title": "x", "nope": 1})).unwrap_err();
        assert!(bad_key.contains("unrecognized key"));
        let bad_title = parse_story_input(&json!({"title": "   "})).unwrap_err();
        assert_eq!(
            bad_title,
            "Invalid story input: title must be a string of 1 to 200 characters after trimming."
        );
        let bad_enum = parse_story_input(&json!({"title": "x", "status": "archived"})).unwrap_err();
        assert_eq!(
            bad_enum,
            r#"Invalid story input: status must be one of "draft", "in_progress", "complete"."#
        );
        let cast_err = parse_story_input(&json!({
            "title": "x",
            "cast": [{"characterId": "c1", "roleHint": "nope"}]
        }))
        .unwrap_err();
        assert!(cast_err.contains("unrecognized key"));
        assert!(parse_story_input(&json!(5))
            .unwrap_err()
            .ends_with("expected an object."));
    }

    #[test]
    fn parse_story_scene_input_presence_semantics() {
        let minimal = parse_story_scene_input(&json!({"storyId": "s1"})).expect("valid");
        assert_eq!(minimal["storyId"], "s1");
        assert!(minimal.get("seed").is_none());
        assert!(minimal.get("width").is_none());
        assert!(minimal.get("referenceModeOverride").is_none());

        let nulled = parse_story_scene_input(&json!({
            "storyId": "s1",
            "width": null,
            "referenceModeOverride": null
        }))
        .expect("valid nulled");
        assert!(nulled["width"].is_null());
        assert!(nulled["referenceModeOverride"].is_null());

        let no_story = parse_story_scene_input(&json!({"title": "x"})).unwrap_err();
        assert_eq!(
            no_story,
            "Invalid story scene input: storyId must be a string of 1 to 64 characters."
        );
        let bad_override =
            parse_story_scene_input(&json!({"storyId": "s1", "referenceModeOverride": "magic"}))
                .unwrap_err();
        assert!(bad_override.contains("referenceModeOverride must be one of"));
        let bad_seed =
            parse_story_scene_input(&json!({"storyId": "s1", "seed": 1e10})).unwrap_err();
        assert_eq!(
            bad_seed,
            "Invalid story scene input: seed must be between -1 and 4294967295."
        );
        let bad_scene_id =
            parse_story_scene_input(&json!({"storyId": "s1", "id": "bad id"})).unwrap_err();
        assert_eq!(bad_scene_id, "Invalid scene identifier.");
    }

    #[test]
    fn parse_story_canvas_input_validates_background_and_name() {
        let err = parse_story_canvas_input(&json!({
            "storyId": "s1",
            "name": "Board",
            "background": "not-a-color"
        }))
        .unwrap_err();
        assert_eq!(err, "Background must be a hex color.");
        let bad_name =
            parse_story_canvas_input(&json!({"storyId": "s1", "name": "  "})).unwrap_err();
        assert_eq!(
            bad_name,
            "Invalid canvas input: name must be a string of 1 to 200 characters after trimming."
        );
        let good = parse_story_canvas_input(&json!({
            "storyId": "s1",
            "name": "Board",
            "background": "#ABC123"
        }))
        .expect("valid canvas input");
        assert_eq!(good["background"], "#ABC123");
        let no_bg = parse_story_canvas_input(&json!({"storyId": "s1", "name": "Board"}))
            .expect("valid canvas input");
        assert!(no_bg.get("background").is_none());
    }

    #[test]
    fn parse_story_canvas_item_input_validates_overlays() {
        let missing_canvas = parse_story_canvas_item_input(&json!({})).unwrap_err();
        assert_eq!(
            missing_canvas,
            "Invalid canvas panel input: canvasId must be a string of 1 to 64 characters."
        );
        let bad_kind = parse_story_canvas_item_input(&json!({
            "canvasId": "c1",
            "overlays": [{"id": "o1", "kind": "shout", "text": "Hi", "x": 0.5, "y": 0.5}]
        }))
        .unwrap_err();
        assert_eq!(
            bad_kind,
            r#"Invalid canvas panel input: overlay kind must be one of "speech", "thought", "narration", "text"."#
        );
        let bad_axis = parse_story_canvas_item_input(&json!({
            "canvasId": "c1",
            "overlays": [{"id": "o1", "kind": "text", "text": "Hi", "x": 1.5, "y": 0.5}]
        }))
        .unwrap_err();
        assert_eq!(
            bad_axis,
            "Invalid canvas panel input: overlay x must be between 0 and 1."
        );
    }
}
