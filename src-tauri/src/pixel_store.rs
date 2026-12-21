//! Pixel Studio persistence + editing ported from Electron
//! `src/main/db/repos/pixel-repo.ts`, `src/main/pixel/pixel-service.ts` and
//! `src/main/pixel/pixel-engine.ts`.
//!
//! Recipe building (`pixel_recipe.rs`) and the render/export encoders
//! (`pixelbolt.rs`) are already differential-verified against the untouched
//! Electron/vendored sources; this module wires them to the shared legacy
//! SQLite database and the `pixel-assets`/`pixel-exports` folders, mirroring
//! the repository SQL and user-visible error strings verbatim.
//!
//! Parity notes (documented in MIGRATION_PROGRESS):
//! - Zod schema failures are approximated with a stable `Invalid pixel
//!   input:` prefix plus verbatim custom messages (same pattern as the
//!   stories port); Electron surfaces a serialized ZodError instead.
//! - Detail payloads use `PixelJson` so animation-clip key order (first key
//!   is the default clip in the UI) matches the stored recipe order instead
//!   of serde_json's alphabetical maps.
//! - `zip`/`godot`/`unity`/`phaser` exports, package jobs, the SpriteKiln
//!   report and every pixel-AI method stay Proxy-rejecting in the renderer
//!   bridge and are NOT implemented here; the native `export_pixel_asset`
//!   still guards them defensively.
//! - Electron's main-process `logger.log("INFO", "pixel", …)` lines have no
//!   renderer-visible effect and are not reproduced.

use crate::character_store::chrono_now;
use crate::library_store::get_image_by_id_from_db;
use crate::model_vault::open_vault_db;
use crate::pixel_recipe::{
    build_palette, build_pixel_recipe, get_palette_preset, palette_colors, recipe_from_json,
    recipe_to_json, slugify, BuildRecipeInput, OrderedMap, Recipe, RecipeAnimation, RecipeFrame,
    RecipePixel, RecipeSheet,
};
use crate::pixelbolt::{
    animation_gif, build_atlas, decode_png, encode_apng, encode_png, render_project, scale_pixels,
    ApngFrame, RenderedProject,
};
use crate::resolve_legacy_user_data_dir;
use crate::story_store::new_uuid;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Serialize, Serializer};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------
// Ordered JSON payload (animation clip insertion order is user-visible)
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(crate) enum PixelJson {
    Obj(Vec<(String, PixelJson)>),
    Arr(Vec<PixelJson>),
    Val(Value),
}

impl PixelJson {
    fn obj(entries: Vec<(&str, PixelJson)>) -> PixelJson {
        PixelJson::Obj(
            entries
                .into_iter()
                .map(|(key, value)| (key.to_string(), value))
                .collect(),
        )
    }

    fn extend_obj(&mut self, extra: Vec<(String, PixelJson)>) {
        if let PixelJson::Obj(entries) = self {
            for (key, value) in extra {
                if let Some(slot) = entries.iter_mut().find(|(existing, _)| *existing == key) {
                    slot.1 = value;
                } else {
                    entries.push((key, value));
                }
            }
        }
    }
}

impl From<Value> for PixelJson {
    fn from(value: Value) -> Self {
        match value {
            Value::Object(map) => PixelJson::Obj(
                map.into_iter()
                    .map(|(k, v)| (k, PixelJson::from(v)))
                    .collect(),
            ),
            Value::Array(items) => PixelJson::Arr(items.into_iter().map(PixelJson::from).collect()),
            scalar => PixelJson::Val(scalar),
        }
    }
}

impl Serialize for PixelJson {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            PixelJson::Obj(entries) => {
                let mut map = serializer.serialize_map(Some(entries.len()))?;
                for (key, value) in entries {
                    map.serialize_entry(key, value)?;
                }
                map.end()
            }
            PixelJson::Arr(items) => {
                let mut seq = serializer.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(item)?;
                }
                seq.end()
            }
            PixelJson::Val(value) => value.serialize(serializer),
        }
    }
}

// ---------------------------------------------------------------------------
// Storage roots + path helpers (Electron src/main/paths.ts)
// ---------------------------------------------------------------------------

fn pixel_assets_dir() -> Result<PathBuf, String> {
    Ok(resolve_legacy_user_data_dir()?.join("pixel-assets"))
}

fn pixel_exports_dir() -> Result<PathBuf, String> {
    Ok(resolve_legacy_user_data_dir()?.join("pixel-exports"))
}

fn asset_directory(root: &Path, id: &str) -> PathBuf {
    root.join(id)
}

fn version_directory(root: &Path, asset_id: &str, version: i64) -> PathBuf {
    asset_directory(root, asset_id)
        .join("versions")
        .join(version.to_string())
}

fn staging_directory(root: &Path, asset_id: &str) -> PathBuf {
    asset_directory(root, asset_id).join(format!(".staging-{}", new_uuid()))
}

/// path.resolve-based containment guard from removeAssetDirectory: lexical,
/// never canonicalized, and a no-op when the joined id escapes the root.
fn contained_in_root(root: &Path, joined: &Path) -> bool {
    let resolved_root = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
    let resolved = std::path::absolute(joined).unwrap_or_else(|_| joined.to_path_buf());
    match resolved.strip_prefix(&resolved_root) {
        Ok(relative) => {
            let as_str = relative.display().to_string();
            !as_str.is_empty() && !as_str.contains("..")
        }
        Err(_) => false,
    }
}

const GENERATION_SIDECAR: &str = "generation.json";
const MAX_ASSET_SIDE: i64 = 256;

// ---------------------------------------------------------------------------
// Input validation (zod schema mirrors, stories-port prefix convention)
// ---------------------------------------------------------------------------

const VALID_PREFIX: &str = "Invalid pixel input:";

fn is_pixel_id(value: &str) -> bool {
    !value.is_empty() && value.chars().count() <= 64
}

fn checked_pixel_id(value: &str, key: &str) -> Result<(), String> {
    if !is_pixel_id(value) {
        return Err(format!(
            "{VALID_PREFIX} {key} must be a string of 1 to 64 characters."
        ));
    }
    Ok(())
}

fn is_uuid_like(value: &str) -> bool {
    const GROUPS: [usize; 5] = [8, 4, 4, 4, 12];
    let parts: Vec<&str> = value.split('-').collect();
    parts.len() == GROUPS.len()
        && parts
            .iter()
            .zip(GROUPS)
            .all(|(part, len)| part.len() == len && part.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn pixel_kind(value: &str) -> bool {
    [
        "character",
        "creature",
        "weapon",
        "item",
        "object",
        "tileset",
        "environment",
        "effect",
    ]
    .contains(&value)
}

fn palette_preset_id(value: &str) -> bool {
    ["kirea", "ember", "forest", "neon", "mono"].contains(&value)
}

fn direction_value(value: &str) -> bool {
    ["front", "back", "side"].contains(&value)
}

fn hex_color(value: &str) -> bool {
    let Some(rest) = value.strip_prefix('#') else {
        return false;
    };
    (rest.len() == 6 || rest.len() == 8) && rest.bytes().all(|b| b.is_ascii_hexdigit())
}

fn trimmed_bounded(
    obj: &Map<String, Value>,
    key: &str,
    min: usize,
    max: usize,
) -> Result<String, String> {
    let raw = obj
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{VALID_PREFIX} {key} must be a string."))?;
    let trimmed = raw.trim();
    if trimmed.is_empty() && min > 0 {
        return Err(format!(
            "{VALID_PREFIX} {key} must contain at least {min} character(s)."
        ));
    }
    if trimmed.chars().count() > max {
        return Err(format!(
            "{VALID_PREFIX} {key} must contain at most {max} character(s)."
        ));
    }
    Ok(trimmed.to_string())
}

fn checked_int(obj: &Map<String, Value>, key: &str, min: i64, max: i64) -> Result<i64, String> {
    let parsed = obj
        .get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("{VALID_PREFIX} {key} must be a number."))?;
    if parsed.fract() != 0.0 || parsed < min as f64 || parsed > max as f64 {
        return Err(format!(
            "{VALID_PREFIX} {key} must be an integer from {min} to {max}."
        ));
    }
    Ok(parsed as i64)
}

fn optional_int(
    obj: &Map<String, Value>,
    key: &str,
    min: i64,
    max: i64,
) -> Result<Option<i64>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => checked_int(obj, key, min, max).map(Some),
    }
}

fn reject_unknown_keys(obj: &Map<String, Value>, allowed: &[&str]) -> Result<(), String> {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("{VALID_PREFIX} unrecognized key \"{key}\"."));
        }
    }
    Ok(())
}

fn input_object(input: &Value) -> Result<&Map<String, Value>, String> {
    input
        .as_object()
        .ok_or_else(|| format!("{VALID_PREFIX} the request must be an object."))
}

fn optional_text_field(
    obj: &Map<String, Value>,
    key: &str,
    max: usize,
) -> Result<Option<String>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            if text.chars().count() > max {
                return Err(format!(
                    "{VALID_PREFIX} {key} must be a string of up to {max} characters."
                ));
            }
            Ok(Some(text.clone()))
        }
        Some(_) => Err(format!("{VALID_PREFIX} {key} must be a string or null.")),
    }
}

fn optional_enum_field(
    obj: &Map<String, Value>,
    key: &str,
    valid: fn(&str) -> bool,
) -> Result<Option<String>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if valid(text) => Ok(Some(text.clone())),
        Some(Value::String(_)) => Err(format!("{VALID_PREFIX} {key} has an unknown value.")),
        Some(_) => Err(format!("{VALID_PREFIX} {key} must be a string.")),
    }
}

fn normalize_palette(colors: &[Value]) -> Result<Vec<String>, String> {
    if colors.is_empty() {
        return Err("A palette needs at least one colour.".into());
    }
    if colors.len() > 64 {
        return Err("A palette supports at most 64 colours.".into());
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut normalized: Vec<String> = Vec::new();
    for entry in colors {
        let raw = match entry {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        let value = raw.trim().to_lowercase();
        if !hex_color(&value) {
            return Err(format!("Palette colour \"{raw}\" is not a hex colour."));
        }
        if seen.contains(&value) {
            continue;
        }
        seen.insert(value.clone());
        normalized.push(value);
    }
    Ok(normalized)
}

fn clamp_scale(value: &Option<i64>) -> Result<i64, String> {
    match value {
        None => Ok(1),
        Some(scale) => {
            if !(1..=8).contains(scale) {
                return Err("Export scale must be a whole number from 1 to 8.".into());
            }
            Ok(*scale)
        }
    }
}

fn unique_frame_name(raw: &str, used: &mut HashSet<String>) -> String {
    let base = {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            "frame".to_string()
        } else {
            trimmed.to_string()
        }
    };
    let mut candidate = base.clone();
    let mut suffix = 2usize;
    while used.contains(&candidate.to_lowercase()) {
        let marker = format!("_{suffix}");
        let keep = std::cmp::max(1, 60 - marker.chars().count());
        candidate = format!("{}{}", base.chars().take(keep).collect::<String>(), marker);
        suffix += 1;
    }
    used.insert(candidate.to_lowercase());
    candidate
}

fn color_distance(a: [i64; 3], b: [i64; 3]) -> f64 {
    ((a[0] - b[0]).pow(2) + (a[1] - b[1]).pow(2) + (a[2] - b[2]).pow(2)) as f64
}

fn hex_channels(color: &str) -> [i64; 3] {
    let hex = color.trim().trim_start_matches('#');
    let parse = |range: std::ops::Range<usize>| i64::from_str_radix(&hex[range], 16).unwrap_or(255);
    [parse(0..2), parse(2..4), parse(4..6)]
}

fn nearest_palette_color(rgba: [i64; 4], palette: &[String]) -> String {
    let mut best = palette
        .first()
        .cloned()
        .unwrap_or_else(|| "#ffffff".to_string());
    let mut best_distance = f64::INFINITY;
    for color in palette {
        let candidate = hex_channels(color);
        let distance = color_distance([rgba[0], rgba[1], rgba[2]], candidate);
        if distance < best_distance {
            best_distance = distance;
            best = color.clone();
        }
    }
    best
}

fn data_url_to_png(data_url: &str) -> Result<Vec<u8>, String> {
    let Some(payload) = data_url.strip_prefix("data:image/png;base64,") else {
        return Err("Frame data must be a base64 PNG data URL.".into());
    };
    STANDARD
        .decode(payload)
        .map_err(|_| "Frame data must be a base64 PNG data URL.".to_string())
}

fn png_to_data_url(bytes: &[u8]) -> String {
    format!("data:image/png;base64,{}", STANDARD.encode(bytes))
}

fn read_file_data_url(path: &Path) -> Option<String> {
    fs::read(path).ok().map(|bytes| png_to_data_url(&bytes))
}

fn parse_palette_json(raw: Option<String>) -> Vec<String> {
    let text = raw.unwrap_or_else(|| "[]".into());
    serde_json::from_str::<Vec<Value>>(&text)
        .map(|items| {
            items
                .into_iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn assert_size(width: i64, height: i64) -> Result<(), String> {
    if !(8..=MAX_ASSET_SIDE).contains(&width) || !(8..=MAX_ASSET_SIDE).contains(&height) {
        return Err(format!(
            "Pixel assets must be between 8 and {MAX_ASSET_SIDE} pixels per side."
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Row mappers (pixel-repo.ts)
// ---------------------------------------------------------------------------

fn map_project_row(row: &Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": row.get::<_, String>("id")?,
        "name": row.get::<_, String>("name")?,
        "description": row.get::<_, Option<String>>("description")?.unwrap_or_default(),
        "width": row.get::<_, Option<i64>>("width")?.unwrap_or(32),
        "height": row.get::<_, Option<i64>>("height")?.unwrap_or(32),
        "paletteJson": row.get::<_, Option<String>>("palette_json")?.unwrap_or_else(|| "[]".into()),
        "createdAt": row.get::<_, String>("created_at")?,
        "updatedAt": row.get::<_, String>("updated_at")?,
    }))
}

fn map_character_row(row: &Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": row.get::<_, String>("id")?,
        "projectId": row.get::<_, String>("project_id")?,
        "name": row.get::<_, String>("name")?,
        "description": row.get::<_, Option<String>>("description")?.unwrap_or_default(),
        "seed": row.get::<_, Option<i64>>("seed")?.unwrap_or(1),
        "paletteId": row
            .get::<_, Option<String>>("palette_id")?
            .unwrap_or_else(|| "kirea".into()),
        "referenceAssetId": row
            .get::<_, Option<String>>("reference_asset_id")?
            .filter(|value| !value.is_empty()),
        "createdAt": row.get::<_, String>("created_at")?,
        "updatedAt": row.get::<_, String>("updated_at")?,
    }))
}

fn map_palette_row(row: &Row<'_>) -> rusqlite::Result<Value> {
    let colors = parse_palette_json(row.get::<_, Option<String>>("colors_json").ok().flatten());
    Ok(json!({
        "id": row.get::<_, String>("id")?,
        "name": row.get::<_, String>("name")?,
        "colors": colors,
        "createdAt": row.get::<_, String>("created_at")?,
        "updatedAt": row.get::<_, String>("updated_at")?,
    }))
}

fn map_asset_row(row: &Row<'_>) -> rusqlite::Result<Value> {
    let palette = parse_palette_json(row.get::<_, Option<String>>("palette_json").ok().flatten());
    Ok(json!({
        "id": row.get::<_, String>("id")?,
        "projectId": row.get::<_, String>("project_id")?,
        "characterId": row
            .get::<_, Option<String>>("character_id")?
            .filter(|value| !value.is_empty()),
        "name": row.get::<_, String>("name")?,
        "kind": row.get::<_, String>("kind")?,
        "engine": row.get::<_, String>("engine")?,
        "width": row.get::<_, i64>("width")?,
        "height": row.get::<_, i64>("height")?,
        "frameCount": row.get::<_, Option<i64>>("frame_count")?.unwrap_or(1),
        "prompt": row.get::<_, Option<String>>("prompt")?.unwrap_or_default(),
        "seed": row.get::<_, Option<i64>>("seed")?,
        "paletteId": row
            .get::<_, Option<String>>("palette_id")?
            .unwrap_or_else(|| "kirea".into()),
        "palette": palette,
        "previewDataUrl": "",
        "previewPath": row.get::<_, Option<String>>("preview_path")?.unwrap_or_default(),
        "sheetPath": row.get::<_, Option<String>>("sheet_path")?.filter(|v| !v.is_empty()),
        "recipeJson": row.get::<_, Option<String>>("recipe_json")?.unwrap_or_else(|| "{}".into()),
        "parentAssetId": row
            .get::<_, Option<String>>("parent_asset_id")?
            .filter(|value| !value.is_empty()),
        "version": row.get::<_, Option<i64>>("version")?.unwrap_or(1),
        "createdAt": row.get::<_, String>("created_at")?,
        "updatedAt": row.get::<_, String>("updated_at")?,
    }))
}

struct FrameRow {
    id: String,
    index: i64,
    name: String,
    duration_ms: i64,
    file_path: String,
}

// ---------------------------------------------------------------------------
// Repository functions (pixel-repo.ts SQL)
// ---------------------------------------------------------------------------

fn repo_list_projects(connection: &Connection) -> Result<Vec<Value>, String> {
    let mut stmt = connection
        .prepare("SELECT * FROM pixel_projects ORDER BY updated_at DESC")
        .map_err(|error| format!("Could not load pixel projects: {error}"))?;
    let rows = stmt
        .query_map([], map_project_row)
        .map_err(|error| format!("Could not load pixel projects: {error}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Could not load pixel projects: {error}"))
}

fn repo_get_project(connection: &Connection, id: &str) -> Result<Option<Value>, String> {
    let mut stmt = connection
        .prepare("SELECT * FROM pixel_projects WHERE id = ?")
        .map_err(|error| format!("Could not load pixel project: {error}"))?;
    stmt.query_row([id], map_project_row)
        .optional()
        .map_err(|error| format!("Could not load pixel project: {error}"))
}

fn repo_save_project(
    connection: &mut Connection,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let now = chrono_now();
    let id = match input.get("id").and_then(Value::as_str) {
        Some(id) => id.to_string(),
        None => new_uuid(),
    };
    let existing = repo_get_project(connection, &id)?;
    let name = trimmed_bounded(input, "name", 1, 120)?;
    let name = if name.is_empty() {
        "Untitled project".to_string()
    } else {
        name
    };
    let description = optional_text_field(input, "description", 2000)?.unwrap_or_default();
    let width = match optional_int(input, "width", 8, 256)? {
        Some(width) => width,
        None => existing
            .as_ref()
            .and_then(|row| row.get("width").and_then(Value::as_i64))
            .unwrap_or(32),
    };
    let height = match optional_int(input, "height", 8, 256)? {
        Some(height) => height,
        None => existing
            .as_ref()
            .and_then(|row| row.get("height").and_then(Value::as_i64))
            .unwrap_or(32),
    };
    let palette_json = existing
        .as_ref()
        .and_then(|row| row.get("paletteJson").and_then(Value::as_str))
        .unwrap_or("[]")
        .to_string();
    let created_at = existing
        .as_ref()
        .and_then(|row| row.get("createdAt").and_then(Value::as_str))
        .unwrap_or(&now)
        .to_string();
    connection
        .prepare_cached(
            "INSERT INTO pixel_projects (id, name, description, width, height, palette_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               description = excluded.description,
               width = excluded.width,
               height = excluded.height,
               updated_at = excluded.updated_at",
        )
        .map_err(|error| format!("Could not save pixel project: {error}"))?
        .execute(params![id, name, description, width, height, palette_json, created_at, now])
        .map_err(|error| format!("Could not save pixel project: {error}"))?;
    repo_get_project(connection, &id)?
        .ok_or_else(|| "Could not save pixel project: the row is missing.".to_string())
}

fn repo_delete_project(connection: &Connection, id: &str) -> Result<bool, String> {
    connection
        .execute("DELETE FROM pixel_projects WHERE id = ?", [id])
        .map(|changes| changes > 0)
        .map_err(|error| format!("Could not delete pixel project: {error}"))
}

fn repo_list_characters(
    connection: &Connection,
    project_id: Option<&str>,
) -> Result<Vec<Value>, String> {
    let sql = match project_id {
        Some(_) => "SELECT * FROM pixel_characters WHERE project_id = ?1 ORDER BY updated_at DESC",
        None => "SELECT * FROM pixel_characters ORDER BY updated_at DESC",
    };
    let mut stmt = connection
        .prepare(sql)
        .map_err(|error| format!("Could not load characters: {error}"))?;
    let rows = match project_id {
        Some(project_id) => stmt.query_map([project_id], map_character_row),
        None => stmt.query_map([], map_character_row),
    }
    .map_err(|error| format!("Could not load characters: {error}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Could not load characters: {error}"))
}

fn repo_get_character(connection: &Connection, id: &str) -> Result<Option<Value>, String> {
    let mut stmt = connection
        .prepare("SELECT * FROM pixel_characters WHERE id = ?")
        .map_err(|error| format!("Could not load character: {error}"))?;
    stmt.query_row([id], map_character_row)
        .optional()
        .map_err(|error| format!("Could not load character: {error}"))
}

fn repo_save_character(
    connection: &mut Connection,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let now = chrono_now();
    let id = match input.get("id").and_then(Value::as_str) {
        Some(id) => id.to_string(),
        None => new_uuid(),
    };
    let existing = repo_get_character(connection, &id)?;
    let project_id = input
        .get("projectId")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{VALID_PREFIX} projectId must be a string."))?
        .to_string();
    checked_pixel_id(&project_id, "projectId")?;
    let name = trimmed_bounded(input, "name", 1, 120)?;
    let name = if name.is_empty() {
        "Unnamed character".to_string()
    } else {
        name
    };
    let description = match optional_text_field(input, "description", 4000)? {
        Some(description) => description,
        None => existing
            .as_ref()
            .and_then(|row| row.get("description").and_then(Value::as_str))
            .unwrap_or_default()
            .to_string(),
    };
    let seed = match optional_int(input, "seed", -1, 4_294_967_295)? {
        Some(seed) => seed,
        None => existing
            .as_ref()
            .and_then(|row| row.get("seed").and_then(Value::as_i64))
            .unwrap_or(1),
    };
    let palette_id = match optional_enum_field(input, "paletteId", palette_preset_id)? {
        Some(palette_id) => palette_id,
        None => existing
            .as_ref()
            .and_then(|row| row.get("paletteId").and_then(Value::as_str))
            .unwrap_or("kirea")
            .to_string(),
    };
    // JS `input.referenceAssetId ?? existing?.referenceAssetId ?? null` — an
    // explicit null falls through to the stored value (it does NOT clear).
    let reference_asset_id = input
        .get("referenceAssetId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            existing
                .as_ref()
                .and_then(|row| row.get("referenceAssetId").and_then(Value::as_str))
                .map(str::to_string)
        });
    if let Some(reference) = input
        .get("referenceAssetId")
        .and_then(Value::as_str)
        .filter(|reference| reference.chars().count() > 64)
    {
        return Err(format!(
            "{VALID_PREFIX} referenceAssetId must be a string of up to 64 characters. (got {})",
            reference.chars().count()
        ));
    }
    connection
        .prepare_cached(
            "INSERT INTO pixel_characters (
               id, project_id, name, description, seed, palette_id, reference_asset_id, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               description = excluded.description,
               seed = excluded.seed,
               palette_id = excluded.palette_id,
               reference_asset_id = excluded.reference_asset_id,
               updated_at = excluded.updated_at",
        )
        .map_err(|error| format!("Could not save character: {error}"))?
        .execute(params![
            id,
            project_id,
            name,
            description,
            seed,
            palette_id,
            reference_asset_id,
            existing
                .as_ref()
                .and_then(|row| row.get("createdAt").and_then(Value::as_str))
                .unwrap_or(&now)
                .to_string(),
            now
        ])
        .map_err(|error| format!("Could not save character: {error}"))?;
    repo_get_character(connection, &id)?
        .ok_or_else(|| "Could not save character: the row is missing.".to_string())
}

fn repo_delete_character(connection: &Connection, id: &str) -> Result<bool, String> {
    connection
        .execute("DELETE FROM pixel_characters WHERE id = ?", [id])
        .map(|changes| changes > 0)
        .map_err(|error| format!("Could not delete character: {error}"))
}

struct AssetInsert {
    id: String,
    project_id: String,
    character_id: Option<String>,
    name: String,
    kind: String,
    engine: String,
    width: i64,
    height: i64,
    prompt: String,
    seed: Option<i64>,
    palette_id: String,
    palette: Vec<String>,
    recipe_json: String,
    preview_path: String,
    sheet_path: Option<String>,
    parent_asset_id: Option<String>,
}

struct FrameInsert {
    id: String,
    index: i64,
    name: String,
    duration_ms: i64,
    file_path: String,
}

fn insert_frames(
    connection: &Connection,
    asset_id: &str,
    frames: &[FrameInsert],
) -> Result<(), String> {
    let mut stmt = connection
        .prepare_cached(
            "INSERT INTO pixel_frames (asset_id, frame_id, frame_index, name, duration_ms, file_path) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .map_err(|error| format!("Could not store pixel frames: {error}"))?;
    for frame in frames {
        stmt.execute(params![
            asset_id,
            frame.id,
            frame.index,
            frame.name,
            frame.duration_ms,
            frame.file_path
        ])
        .map_err(|error| format!("Could not store pixel frames: {error}"))?;
    }
    Ok(())
}

fn record_version(
    connection: &Connection,
    asset_id: &str,
    version: i64,
    recipe_json: &str,
    preview_path: &str,
    palette: &[String],
) -> Result<(), String> {
    connection
        .prepare_cached(
            "INSERT OR IGNORE INTO pixel_asset_versions (id, asset_id, version, recipe_json, preview_path, palette_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )
        .map_err(|error| format!("Could not record the pixel version: {error}"))?
        .execute(params![
            new_uuid(),
            asset_id,
            version,
            recipe_json,
            preview_path,
            serde_json::to_string(palette).unwrap_or_else(|_| "[]".into()),
            chrono_now()
        ])
        .map_err(|error| format!("Could not record the pixel version: {error}"))?;
    Ok(())
}

fn repo_insert_asset(
    connection: &mut Connection,
    asset: &AssetInsert,
    frames: &[FrameInsert],
) -> Result<(), String> {
    let now = chrono_now();
    let tx = connection
        .transaction()
        .map_err(|error| format!("Could not start the asset transaction: {error}"))?;
    tx.execute(
        "INSERT INTO pixel_assets (
           id, project_id, character_id, name, kind, engine, width, height, frame_count,
           prompt, seed, palette_id, palette_json, recipe_json, preview_path, sheet_path,
           parent_asset_id, version, created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, 1, ?18, ?19)",
        params![
            asset.id,
            asset.project_id,
            asset.character_id,
            asset.name,
            asset.kind,
            asset.engine,
            asset.width,
            asset.height,
            frames.len() as i64,
            asset.prompt,
            asset.seed,
            asset.palette_id,
            serde_json::to_string(&asset.palette).unwrap_or_else(|_| "[]".into()),
            asset.recipe_json,
            asset.preview_path,
            asset.sheet_path,
            asset.parent_asset_id,
            now,
            now
        ],
    )
    .map_err(|error| format!("Could not insert the pixel asset: {error}"))?;
    insert_frames(&tx, &asset.id, frames)?;
    record_version(
        &tx,
        &asset.id,
        1,
        &asset.recipe_json,
        &asset.preview_path,
        &asset.palette,
    )?;
    tx.commit()
        .map_err(|error| format!("Could not commit the asset transaction: {error}"))
}

fn repo_list_assets(connection: &Connection, filters: &Value) -> Result<Vec<Value>, String> {
    let mut clauses: Vec<String> = Vec::new();
    let mut bound: Vec<String> = Vec::new();
    for key in ["projectId", "characterId", "kind"] {
        if let Some(value) = filters.get(key).and_then(Value::as_str) {
            if !value.is_empty() {
                let column = match key {
                    "projectId" => "project_id",
                    "characterId" => "character_id",
                    _ => "kind",
                };
                clauses.push(format!("{column} = ?"));
                bound.push(value.to_string());
            }
        }
    }
    if let Some(search) = filters.get("search").and_then(Value::as_str) {
        if !search.is_empty() {
            clauses.push("name LIKE ?".to_string());
            bound.push(format!("%{search}%"));
        }
    }
    let where_clause = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };
    let sql = format!("SELECT * FROM pixel_assets {where_clause} ORDER BY updated_at DESC");
    let mut stmt = connection
        .prepare(&sql)
        .map_err(|error| format!("Could not load assets: {error}"))?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(bound.iter()), map_asset_row)
        .map_err(|error| format!("Could not load assets: {error}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Could not load assets: {error}"))
}

fn repo_get_asset(connection: &Connection, id: &str) -> Result<Option<Value>, String> {
    let mut stmt = connection
        .prepare("SELECT * FROM pixel_assets WHERE id = ?")
        .map_err(|error| format!("Could not load the pixel asset: {error}"))?;
    stmt.query_row([id], map_asset_row)
        .optional()
        .map_err(|error| format!("Could not load the pixel asset: {error}"))
}

fn repo_get_frames(connection: &Connection, asset_id: &str) -> Result<Vec<FrameRow>, String> {
    let mut stmt = connection
        .prepare("SELECT * FROM pixel_frames WHERE asset_id = ? ORDER BY frame_index ASC")
        .map_err(|error| format!("Could not load pixel frames: {error}"))?;
    let rows = stmt
        .query_map([asset_id], |row| {
            Ok(FrameRow {
                id: row
                    .get::<_, Option<String>>("frame_id")?
                    .unwrap_or_default(),
                index: row.get::<_, i64>("frame_index")?,
                name: row.get::<_, String>("name")?,
                duration_ms: row.get::<_, Option<i64>>("duration_ms")?.unwrap_or(100),
                file_path: row.get::<_, String>("file_path")?,
            })
        })
        .map_err(|error| format!("Could not load pixel frames: {error}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Could not load pixel frames: {error}"))
}

struct ReplaceFramesPatch {
    recipe_json: String,
    preview_path: String,
    sheet_path: Option<String>,
    frame_count: i64,
    version: i64,
    width: i64,
    height: i64,
    palette: Vec<String>,
}

fn repo_replace_frames(
    connection: &mut Connection,
    asset_id: &str,
    frames: &[FrameInsert],
    patch: &ReplaceFramesPatch,
) -> Result<(), String> {
    let now = chrono_now();
    let tx = connection
        .transaction()
        .map_err(|error| format!("Could not start the frame transaction: {error}"))?;
    tx.execute("DELETE FROM pixel_frames WHERE asset_id = ?", [asset_id])
        .map_err(|error| format!("Could not replace pixel frames: {error}"))?;
    insert_frames(&tx, asset_id, frames)?;
    tx.execute(
        "UPDATE pixel_assets SET
           frame_count = ?1, recipe_json = ?2, preview_path = ?3, sheet_path = ?4,
           version = ?5, width = ?6, height = ?7, palette_json = ?8, updated_at = ?9
         WHERE id = ?10",
        params![
            patch.frame_count,
            patch.recipe_json,
            patch.preview_path,
            patch.sheet_path,
            patch.version,
            patch.width,
            patch.height,
            serde_json::to_string(&patch.palette).unwrap_or_else(|_| "[]".into()),
            now,
            asset_id
        ],
    )
    .map_err(|error| format!("Could not replace pixel frames: {error}"))?;
    record_version(
        &tx,
        asset_id,
        patch.version,
        &patch.recipe_json,
        &patch.preview_path,
        &patch.palette,
    )?;
    tx.commit()
        .map_err(|error| format!("Could not commit the frame transaction: {error}"))
}

fn repo_update_palette(
    connection: &mut Connection,
    asset_id: &str,
    palette: &[String],
    version: i64,
) -> Result<(), String> {
    let asset = repo_get_asset(connection, asset_id)?
        .ok_or_else(|| "Pixel asset not found.".to_string())?;
    let now = chrono_now();
    let recipe_json = asset
        .get("recipeJson")
        .and_then(Value::as_str)
        .unwrap_or("{}")
        .to_string();
    let preview_path = asset
        .get("previewPath")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let tx = connection
        .transaction()
        .map_err(|error| format!("Could not start the palette transaction: {error}"))?;
    tx.execute(
        "UPDATE pixel_assets SET palette_json = ?1, version = ?2, updated_at = ?3 WHERE id = ?4",
        params![
            serde_json::to_string(palette).unwrap_or_else(|_| "[]".into()),
            version,
            now,
            asset_id
        ],
    )
    .map_err(|error| format!("Could not update the palette: {error}"))?;
    record_version(&tx, asset_id, version, &recipe_json, &preview_path, palette)?;
    tx.commit()
        .map_err(|error| format!("Could not commit the palette transaction: {error}"))
}

fn repo_update_recipe(
    connection: &mut Connection,
    asset_id: &str,
    recipe_json: &str,
    version: i64,
) -> Result<(), String> {
    let asset = repo_get_asset(connection, asset_id)?
        .ok_or_else(|| "Pixel asset not found.".to_string())?;
    let now = chrono_now();
    let preview_path = asset
        .get("previewPath")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let palette = asset
        .get("palette")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let palette: Vec<String> = palette
        .into_iter()
        .filter_map(|entry| entry.as_str().map(str::to_string))
        .collect();
    let tx = connection
        .transaction()
        .map_err(|error| format!("Could not start the recipe transaction: {error}"))?;
    tx.execute(
        "UPDATE pixel_assets SET recipe_json = ?1, version = ?2, updated_at = ?3 WHERE id = ?4",
        params![recipe_json, version, now, asset_id],
    )
    .map_err(|error| format!("Could not update the recipe: {error}"))?;
    record_version(&tx, asset_id, version, recipe_json, &preview_path, &palette)?;
    tx.commit()
        .map_err(|error| format!("Could not commit the recipe transaction: {error}"))
}

fn repo_list_versions(connection: &Connection, asset_id: &str) -> Result<Vec<Value>, String> {
    let mut stmt = connection
        .prepare(
            "SELECT id, asset_id, version, preview_path, created_at FROM pixel_asset_versions WHERE asset_id = ? ORDER BY version DESC",
        )
        .map_err(|error| format!("Could not load versions: {error}"))?;
    let rows = stmt
        .query_map([asset_id], |row| {
            Ok(json!({
                "id": row.get::<_, String>(0)?,
                "assetId": row.get::<_, String>(1)?,
                "version": row.get::<_, i64>(2)?,
                "previewPath": row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                "createdAt": row.get::<_, String>(4)?,
            }))
        })
        .map_err(|error| format!("Could not load versions: {error}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Could not load versions: {error}"))
}

fn repo_has_version(connection: &Connection, asset_id: &str, version: i64) -> Result<bool, String> {
    let found: Option<i64> = connection
        .query_row(
            "SELECT 1 FROM pixel_asset_versions WHERE asset_id = ?1 AND version = ?2",
            params![asset_id, version],
            |_| Ok(1),
        )
        .optional()
        .map_err(|error| format!("Could not check the version slot: {error}"))?;
    Ok(found.is_some())
}

struct VersionRow {
    version: i64,
    recipe_json: String,
    preview_path: String,
    palette: Vec<String>,
}

fn repo_get_version(
    connection: &Connection,
    asset_id: &str,
    version: i64,
) -> Result<Option<VersionRow>, String> {
    let mut stmt = connection
        .prepare(
            "SELECT version, recipe_json, preview_path, palette_json FROM pixel_asset_versions WHERE asset_id = ?1 AND version = ?2",
        )
        .map_err(|error| format!("Could not load the version: {error}"))?;
    let mapped = stmt.query_row(params![asset_id, version], |row| {
        Ok(VersionRow {
            version: row.get(0)?,
            recipe_json: row
                .get::<_, Option<String>>(1)?
                .unwrap_or_else(|| "{}".into()),
            preview_path: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
            palette: parse_palette_json(row.get::<_, Option<String>>(3).ok().flatten()),
        })
    });
    match mapped.optional() {
        Ok(row) => Ok(row),
        Err(error) => Err(format!("Could not load the version: {error}")),
    }
}

fn repo_list_palettes(connection: &Connection) -> Result<Vec<Value>, String> {
    let mut stmt = connection
        .prepare("SELECT * FROM pixel_palettes ORDER BY updated_at DESC")
        .map_err(|error| format!("Could not load palettes: {error}"))?;
    let rows = stmt
        .query_map([], map_palette_row)
        .map_err(|error| format!("Could not load palettes: {error}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Could not load palettes: {error}"))
}

fn repo_get_palette(connection: &Connection, id: &str) -> Result<Option<Value>, String> {
    let mut stmt = connection
        .prepare("SELECT * FROM pixel_palettes WHERE id = ?")
        .map_err(|error| format!("Could not load the palette: {error}"))?;
    stmt.query_row([id], map_palette_row)
        .optional()
        .map_err(|error| format!("Could not load the palette: {error}"))
}

fn repo_save_palette(
    connection: &mut Connection,
    id: &str,
    name: &str,
    colors: &[String],
) -> Result<Value, String> {
    let now = chrono_now();
    let existing = repo_get_palette(connection, id)?;
    connection
        .prepare_cached(
            "INSERT INTO pixel_palettes (id, name, colors_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               colors_json = excluded.colors_json,
               updated_at = excluded.updated_at",
        )
        .map_err(|error| format!("Could not save the palette: {error}"))?
        .execute(params![
            id,
            name.trim(),
            serde_json::to_string(colors).unwrap_or_else(|_| "[]".into()),
            existing
                .as_ref()
                .and_then(|row| row.get("createdAt").and_then(Value::as_str))
                .unwrap_or(&now)
                .to_string(),
            now
        ])
        .map_err(|error| format!("Could not save the palette: {error}"))?;
    repo_get_palette(connection, id)?
        .ok_or_else(|| "Could not save the palette: the row is missing.".to_string())
}

fn repo_delete_palette(connection: &Connection, id: &str) -> Result<bool, String> {
    connection
        .execute("DELETE FROM pixel_palettes WHERE id = ?", [id])
        .map(|changes| changes > 0)
        .map_err(|error| format!("Could not delete the palette: {error}"))
}

fn repo_rename_asset(connection: &Connection, id: &str, name: &str) -> Result<bool, String> {
    let trimmed = name.trim();
    let stored = if trimmed.is_empty() {
        "Untitled asset"
    } else {
        trimmed
    };
    connection
        .execute(
            "UPDATE pixel_assets SET name = ?1, updated_at = ?2 WHERE id = ?3",
            params![stored, chrono_now(), id],
        )
        .map(|changes| changes > 0)
        .map_err(|error| format!("Could not rename the asset: {error}"))
}

fn repo_delete_asset(connection: &Connection, id: &str) -> Result<bool, String> {
    connection
        .execute("DELETE FROM pixel_assets WHERE id = ?", [id])
        .map(|changes| changes > 0)
        .map_err(|error| format!("Could not delete the asset: {error}"))
}

#[allow(clippy::too_many_arguments)]
fn repo_record_export(
    connection: &Connection,
    asset_id: &str,
    format: &str,
    file_path: &str,
    width: i64,
    height: i64,
    frame_count: i64,
    settings: &Value,
) -> Result<(), String> {
    connection
        .prepare_cached(
            "INSERT INTO pixel_exports (id, asset_id, format, file_path, width, height, frame_count, settings_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )
        .map_err(|error| format!("Could not record the export: {error}"))?
        .execute(params![
            new_uuid(),
            asset_id,
            format,
            file_path,
            width,
            height,
            frame_count,
            serde_json::to_string(settings).unwrap_or_else(|_| "{}".into()),
            chrono_now()
        ])
        .map_err(|error| format!("Could not record the export: {error}"))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// File writing helpers (pixel-engine.ts)
// ---------------------------------------------------------------------------

fn write_png_durable(path: &Path, data: &[u8], width: usize, height: usize) -> Result<(), String> {
    let bytes = encode_png(data, width, height)?;
    fs::write(path, bytes)
        .map_err(|error| format!("Could not write {}: {error}", path.display()))?;
    let decoded = decode_png(
        &fs::read(path)
            .map_err(|error| format!("Could not read back {}: {error}", path.display()))?,
    )?;
    if decoded.width != width || decoded.height != height {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        return Err(format!(
            "Wrote {}×{} to {}; expected {}×{}.",
            decoded.width, decoded.height, name, width, height
        ));
    }
    Ok(())
}

struct WrittenRender {
    frame_paths: Vec<String>,
    preview_path: String,
    sheet_path: String,
}

fn write_render_files(
    render: &RenderedProject,
    directory: &Path,
    slug: &str,
) -> Result<WrittenRender, String> {
    fs::create_dir_all(directory)
        .map_err(|error| format!("Could not create {}: {error}", directory.display()))?;
    let mut frame_paths = Vec::with_capacity(render.frames.len());
    for (index, frame) in render.frames.iter().enumerate() {
        let file_path = directory.join(format!("frame_{:03}.png", index));
        write_png_durable(&file_path, &frame.data, render.width, render.height)?;
        frame_paths.push(file_path.display().to_string());
    }
    let preview_path = directory.join("preview.png");
    write_png_durable(
        &preview_path,
        &render
            .frames
            .first()
            .map(|frame| frame.data.clone())
            .unwrap_or_default(),
        render.width,
        render.height,
    )?;
    let sheet_path = directory.join(format!("{slug}-sheet.png"));
    let atlas = build_atlas(render)?;
    write_png_durable(&sheet_path, &atlas.data, atlas.width, atlas.height)?;
    Ok(WrittenRender {
        frame_paths,
        preview_path: preview_path.display().to_string(),
        sheet_path: sheet_path.display().to_string(),
    })
}

fn rebase_written(written: WrittenRender, from: &Path, to: &Path) -> WrittenRender {
    let rebase = |file_path: &str| -> String {
        let name = Path::new(file_path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let _ = from;
        to.join(name).display().to_string()
    };
    WrittenRender {
        frame_paths: written.frame_paths.iter().map(|p| rebase(p)).collect(),
        preview_path: rebase(&written.preview_path),
        sheet_path: rebase(&written.sheet_path),
    }
}

fn build_pixels_from_image(
    buffer: &[u8],
    expected_width: usize,
    expected_height: usize,
) -> Result<Vec<RecipePixel>, String> {
    let decoded = decode_png(buffer)?;
    if decoded.width != expected_width || decoded.height != expected_height {
        return Err(format!(
            "Frame is {}×{}; expected {}×{}.",
            decoded.width, decoded.height, expected_width, expected_height
        ));
    }
    let mut pixels = Vec::new();
    for y in 0..decoded.height {
        for x in 0..decoded.width {
            let offset = (y * decoded.width + x) * 4;
            let alpha = decoded.data[offset + 3];
            if alpha == 0 {
                continue;
            }
            pixels.push(RecipePixel {
                x: x as i64,
                y: y as i64,
                color: format!(
                    "#{:02x}{:02x}{:02x}{:02x}",
                    decoded.data[offset],
                    decoded.data[offset + 1],
                    decoded.data[offset + 2],
                    alpha
                ),
            });
        }
    }
    Ok(pixels)
}

// ---------------------------------------------------------------------------
// Directory lifecycle (pixel-service.ts private helpers)
// ---------------------------------------------------------------------------

fn remove_asset_directory(root: &Path, id: &str) {
    let directory = asset_directory(root, id);
    if !contained_in_root(root, &directory) {
        return;
    }
    let _ = fs::remove_dir_all(&directory);
}

fn assert_version_slot(
    connection: &Connection,
    root: &Path,
    asset_id: &str,
    version: i64,
) -> Result<(), String> {
    let directory = version_directory(root, asset_id, version);
    if !directory.exists() {
        return Ok(());
    }
    if repo_has_version(connection, asset_id, version)? {
        return Err(format!(
            "Version {version} already exists; reload the asset and try again."
        ));
    }
    fs::remove_dir_all(&directory)
        .map_err(|error| format!("Could not clear version slot {version}: {error}"))
}

fn resolve_frame_id(requested: Option<&str>, used: &mut HashSet<String>) -> String {
    let id = match requested {
        Some(requested) => {
            let requested = requested.trim();
            if !requested.is_empty() && !used.contains(requested) {
                requested.to_string()
            } else {
                new_uuid()
            }
        }
        None => new_uuid(),
    };
    used.insert(id.clone());
    id
}

fn remove_legacy_frame_files(directory: &Path) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let stem = name.strip_suffix(".png").unwrap_or("");
        if !stem.is_empty()
            && stem.strip_prefix("frame_").is_some_and(|digits| {
                !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
            })
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

// ---------------------------------------------------------------------------
// Detail assembly (pixel-service.ts buildDetail / readGeneration)
// ---------------------------------------------------------------------------

fn read_generation(root: &Path, asset_id: &str, version: i64) -> Option<Value> {
    let candidates = [
        version_directory(root, asset_id, version).join(GENERATION_SIDECAR),
        asset_directory(root, asset_id).join(GENERATION_SIDECAR),
    ];
    for file in candidates {
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        if let Ok(parsed) = serde_json::from_str::<Value>(&text) {
            if parsed.get("backend").and_then(Value::as_str) == Some("spritekiln") {
                return Some(parsed);
            }
        }
    }
    None
}

fn read_preview(preview_path: &str) -> String {
    fs::read(preview_path)
        .map(|bytes| png_to_data_url(&bytes))
        .unwrap_or_default()
}

fn animations_pixel_json(
    recipe: &Recipe,
    name_to_index: &HashMap<String, usize>,
    rows: &[FrameRow],
) -> PixelJson {
    let mut clips: Vec<(String, PixelJson)> = Vec::new();
    if let Some(animations) = &recipe.animations {
        for (name, animation) in animations.iter() {
            let indices: Vec<usize> = animation
                .frames
                .iter()
                .filter_map(|frame_name| name_to_index.get(frame_name).copied())
                .collect();
            if indices.is_empty() {
                continue;
            }
            let duration: i64 = indices
                .iter()
                .map(|index| rows.get(*index).map(|row| row.duration_ms).unwrap_or(100))
                .sum();
            clips.push((
                name.clone(),
                PixelJson::obj(vec![
                    (
                        "frames",
                        PixelJson::Arr(
                            indices
                                .into_iter()
                                .map(|i| PixelJson::Val(json!(i)))
                                .collect(),
                        ),
                    ),
                    ("loop", PixelJson::Val(json!(animation.loop_or_default()))),
                    ("duration", PixelJson::Val(json!(duration))),
                ]),
            ));
        }
    }
    PixelJson::Obj(clips)
}

fn detail_from_asset(
    root: &Path,
    asset: &Value,
    frames: &[FrameRow],
    animations: PixelJson,
) -> PixelJson {
    let mut detail = PixelJson::from(asset.clone());
    let frame_entries: Vec<PixelJson> = frames
        .iter()
        .map(|row| {
            PixelJson::obj(vec![
                ("id", PixelJson::Val(json!(row.id.clone()))),
                ("index", PixelJson::Val(json!(row.index))),
                ("name", PixelJson::Val(json!(row.name.clone()))),
                ("durationMs", PixelJson::Val(json!(row.duration_ms))),
                (
                    "dataUrl",
                    PixelJson::Val(json!(
                        read_file_data_url(Path::new(&row.file_path)).unwrap_or_default()
                    )),
                ),
            ])
        })
        .collect();
    detail.extend_obj(vec![
        (
            "previewDataUrl".into(),
            PixelJson::Val(json!(read_preview(
                asset
                    .get("previewPath")
                    .and_then(Value::as_str)
                    .unwrap_or("")
            ))),
        ),
        ("frames".into(), PixelJson::Arr(frame_entries)),
        ("animations".into(), animations),
        (
            "generation".into(),
            PixelJson::Val(
                read_generation(
                    root,
                    asset.get("id").and_then(Value::as_str).unwrap_or_default(),
                    asset.get("version").and_then(Value::as_i64).unwrap_or(1),
                )
                .unwrap_or(Value::Null),
            ),
        ),
    ]);
    detail
}

fn build_detail(connection: &Connection, root: &Path, id: &str) -> Result<PixelJson, String> {
    let asset =
        repo_get_asset(connection, id)?.ok_or_else(|| "Pixel asset not found.".to_string())?;
    let rows = repo_get_frames(connection, id)?;
    let recipe = recipe_from_json(
        asset
            .get("recipeJson")
            .and_then(Value::as_str)
            .unwrap_or("{}"),
    )?;
    let mut name_to_index: HashMap<String, usize> = HashMap::new();
    for row in &rows {
        name_to_index.insert(row.name.clone(), row.index as usize);
    }
    let animations = animations_pixel_json(&recipe, &name_to_index, &rows);
    Ok(detail_from_asset(root, &asset, &rows, animations))
}

// ---------------------------------------------------------------------------
// Persistence of freshly rendered assets (pixel-service.ts persistNewAsset)
// ---------------------------------------------------------------------------

struct NewAsset<'a> {
    project_id: &'a str,
    character_id: Option<&'a str>,
    name: &'a str,
    kind: &'a str,
    engine: &'a str,
    prompt: &'a str,
    seed: i64,
    palette_id: &'a str,
    recipe: &'a Recipe,
    parent_asset_id: Option<&'a str>,
}

fn persist_new_asset(
    connection: &mut Connection,
    root: &Path,
    input: &NewAsset<'_>,
) -> Result<PixelJson, String> {
    let render = render_project(input.recipe)?;
    let id = new_uuid();
    let final_directory = version_directory(root, &id, 1);
    let staging = staging_directory(root, &id);
    let mut committed = false;
    let outcome: Result<(), String> = (|| {
        let staged = write_render_files(&render, &staging, &slugify(input.name))?;
        fs::create_dir_all(final_directory.parent().unwrap_or(Path::new(root)))
            .map_err(|error| format!("Could not create the versions directory: {error}"))?;
        fs::rename(&staging, &final_directory)
            .map_err(|error| format!("Could not move the staged render into place: {error}"))?;
        committed = true;
        let written = rebase_written(staged, &staging, &final_directory);
        let recipe_json = recipe_to_json(input.recipe);
        let preset = get_palette_preset(input.palette_id);
        let asset = AssetInsert {
            id: id.clone(),
            project_id: input.project_id.to_string(),
            character_id: input.character_id.map(str::to_string),
            name: input.name.to_string(),
            kind: input.kind.to_string(),
            engine: input.engine.to_string(),
            width: render.width as i64,
            height: render.height as i64,
            prompt: input.prompt.to_string(),
            seed: Some(input.seed),
            palette_id: input.palette_id.to_string(),
            palette: palette_colors(preset),
            recipe_json,
            preview_path: written.preview_path.clone(),
            sheet_path: Some(written.sheet_path.clone()),
            parent_asset_id: input.parent_asset_id.map(str::to_string),
        };
        let frames: Vec<FrameInsert> = render
            .frames
            .iter()
            .enumerate()
            .map(|(index, frame)| FrameInsert {
                id: new_uuid(),
                index: index as i64,
                name: frame.name.clone(),
                duration_ms: frame.duration,
                file_path: written.frame_paths[index].clone(),
            })
            .collect();
        repo_insert_asset(connection, &asset, &frames)
    })();
    if let Err(error) = outcome {
        if committed {
            remove_asset_directory(root, &id);
        }
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    let _ = fs::remove_dir_all(&staging);
    build_detail(connection, root, &id)
}

fn ensure_default_project(connection: &mut Connection) -> Result<(), String> {
    if !repo_list_projects(connection)?.is_empty() {
        return Ok(());
    }
    let mut input = Map::new();
    input.insert("name".into(), json!("First Pixel Project"));
    input.insert(
        "description".into(),
        json!("A home for your first characters, tiles and effects."),
    );
    input.insert("width".into(), json!(32));
    input.insert("height".into(), json!(32));
    repo_save_project(connection, &input).map(|_| ())
}

// ---------------------------------------------------------------------------
// Commands — projects & characters
// ---------------------------------------------------------------------------

#[tauri::command]
pub(crate) fn list_pixel_projects() -> Result<Vec<Value>, String> {
    let mut connection = open_vault_db()?;
    ensure_default_project(&mut connection)?;
    repo_list_projects(&connection)
}

#[tauri::command]
pub(crate) fn save_pixel_project(input: Value) -> Result<Value, String> {
    let obj = input_object(&input)?;
    reject_unknown_keys(obj, &["id", "name", "description", "width", "height"])?;
    if let Some(id) = obj.get("id") {
        if !id.is_null() {
            let id = id
                .as_str()
                .ok_or_else(|| format!("{VALID_PREFIX} id must be a string."))?;
            if id.is_empty()
                || id.chars().count() > 64
                || !id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return Err(format!("{VALID_PREFIX} Invalid pixel project identifier."));
            }
        }
    }
    let mut connection = open_vault_db()?;
    repo_save_project(&mut connection, obj)
}

#[tauri::command]
pub(crate) fn delete_pixel_project(id: String) -> Result<bool, String> {
    checked_pixel_id(&id, "id")?;
    let connection = open_vault_db()?;
    let root = pixel_assets_dir()?;
    let assets = repo_list_assets(&connection, &json!({"projectId": id}))?;
    for asset in assets {
        if let Some(asset_id) = asset.get("id").and_then(Value::as_str) {
            remove_asset_directory(&root, asset_id);
        }
    }
    repo_delete_project(&connection, &id)
}

#[tauri::command]
pub(crate) fn list_pixel_characters(project_id: Option<Value>) -> Result<Vec<Value>, String> {
    let scoped = match project_id {
        None | Some(Value::Null) => None,
        Some(Value::String(id)) => {
            checked_pixel_id(&id, "projectId")?;
            Some(id)
        }
        Some(_) => return Err(format!("{VALID_PREFIX} projectId must be a string.")),
    };
    let connection = open_vault_db()?;
    repo_list_characters(&connection, scoped.as_deref())
}

#[tauri::command]
pub(crate) fn save_pixel_character(input: Value) -> Result<Value, String> {
    let obj = input_object(&input)?;
    reject_unknown_keys(
        obj,
        &[
            "id",
            "projectId",
            "name",
            "description",
            "seed",
            "paletteId",
            "referenceAssetId",
        ],
    )?;
    if let Some(Value::String(id)) = obj.get("id") {
        if id.is_empty()
            || id.chars().count() > 64
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(format!(
                "{VALID_PREFIX} Invalid pixel character identifier."
            ));
        }
    }
    let connection = open_vault_db()?;
    let project_id = obj
        .get("projectId")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{VALID_PREFIX} projectId must be a string."))?;
    if repo_get_project(&connection, project_id)?.is_none() {
        return Err("Project not found.".into());
    }
    if let Some(reference_id) = obj.get("referenceAssetId").and_then(Value::as_str) {
        let reference = repo_get_asset(&connection, reference_id)?;
        let same_project = reference
            .as_ref()
            .and_then(|asset| asset.get("projectId"))
            .and_then(Value::as_str)
            == Some(project_id);
        if !same_project {
            return Err("The reference asset must belong to the same project.".into());
        }
    }
    drop(connection);
    let mut connection = open_vault_db()?;
    repo_save_character(&mut connection, obj)
}

#[tauri::command]
pub(crate) fn delete_pixel_character(id: String) -> Result<bool, String> {
    checked_pixel_id(&id, "id")?;
    let connection = open_vault_db()?;
    repo_delete_character(&connection, &id)
}

// ---------------------------------------------------------------------------
// Commands — assets
// ---------------------------------------------------------------------------

#[tauri::command]
pub(crate) fn list_pixel_assets(filters: Option<Value>) -> Result<Vec<Value>, String> {
    let empty = Map::new();
    let obj = match &filters {
        Some(Value::Object(map)) => map,
        None | Some(Value::Null) => &empty,
        Some(_) => return Err(format!("{VALID_PREFIX} filters must be an object.")),
    };
    reject_unknown_keys(obj, &["projectId", "characterId", "kind", "search"])?;
    for key in ["projectId", "characterId"] {
        if let Some(value) = obj.get(key).and_then(Value::as_str) {
            checked_pixel_id(value, key)?;
        }
    }
    if let Some(kind) = obj.get("kind").and_then(Value::as_str) {
        if !pixel_kind(kind) {
            return Err(format!("{VALID_PREFIX} kind has an unknown value."));
        }
    }
    if let Some(search) = obj.get("search") {
        match search {
            Value::String(text) => {
                if text.chars().count() > 120 {
                    return Err(format!(
                        "{VALID_PREFIX} search must be a string of up to 120 characters."
                    ));
                }
            }
            Value::Null => {}
            _ => return Err(format!("{VALID_PREFIX} search must be a string.")),
        }
    }
    let connection = open_vault_db()?;
    let assets = repo_list_assets(&connection, &Value::Object(obj.clone()))?;
    Ok(assets
        .into_iter()
        .map(|mut asset| {
            let preview = read_preview(
                asset
                    .get("previewPath")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            );
            if let Some(map) = asset.as_object_mut() {
                map.insert("previewDataUrl".into(), json!(preview));
            }
            asset
        })
        .collect())
}

#[tauri::command]
pub(crate) fn get_pixel_asset(id: String) -> Result<PixelJson, String> {
    checked_pixel_id(&id, "id")?;
    let connection = open_vault_db()?;
    let root = pixel_assets_dir()?;
    build_detail(&connection, &root, &id)
}

#[tauri::command]
pub(crate) fn generate_pixel_asset(input: Value) -> Result<PixelJson, String> {
    let obj = input_object(&input)?.clone();
    reject_unknown_keys(
        &obj,
        &[
            "projectId",
            "characterId",
            "kind",
            "name",
            "width",
            "height",
            "paletteId",
            "seed",
            "direction",
            "prompt",
        ],
    )?;
    let project_id = obj
        .get("projectId")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{VALID_PREFIX} projectId must be a string."))
        .and_then(|value| {
            checked_pixel_id(value, "projectId")?;
            Ok(value.to_string())
        })?;
    let kind = obj
        .get("kind")
        .and_then(Value::as_str)
        .filter(|kind| pixel_kind(kind))
        .ok_or_else(|| format!("{VALID_PREFIX} kind has an unknown value."))?
        .to_string();
    let raw_name = obj
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{VALID_PREFIX} name must be a string."))?;
    if raw_name.trim().is_empty() {
        return Err(format!(
            "{VALID_PREFIX} name must contain at least 1 character(s)."
        ));
    }
    if raw_name.trim().chars().count() > 120 {
        return Err(format!(
            "{VALID_PREFIX} name must contain at most 120 character(s)."
        ));
    }
    let width = checked_int(&obj, "width", 8, 256)?;
    let height = checked_int(&obj, "height", 8, 256)?;
    let palette_id = obj
        .get("paletteId")
        .and_then(Value::as_str)
        .filter(|palette_id| palette_preset_id(palette_id))
        .ok_or_else(|| format!("{VALID_PREFIX} paletteId has an unknown value."))?
        .to_string();
    let seed = checked_int(&obj, "seed", -1, 4_294_967_295)?;
    let direction = optional_enum_field(&obj, "direction", direction_value)?;
    let prompt = optional_text_field(&obj, "prompt", 4000)?;
    let character_id = match obj.get("characterId") {
        None | Some(Value::Null) => None,
        Some(Value::String(id)) if id.chars().count() <= 64 => Some(id.clone()),
        Some(Value::String(_)) => {
            return Err(format!(
                "{VALID_PREFIX} characterId must be a string of up to 64 characters."
            ))
        }
        Some(_) => return Err(format!("{VALID_PREFIX} characterId must be a string.")),
    };
    let mut connection = open_vault_db()?;
    let root = pixel_assets_dir()?;
    if repo_get_project(&connection, &project_id)?.is_none() {
        return Err("Pixel project not found.".into());
    }
    assert_size(width, height)?;
    if let Some(character_id) = &character_id {
        let character = repo_get_character(&connection, character_id)?;
        let same_project = character
            .as_ref()
            .and_then(|row| row.get("projectId"))
            .and_then(Value::as_str)
            == Some(project_id.as_str());
        if !same_project {
            return Err("Character not found in this project.".into());
        }
    }
    let recipe = build_pixel_recipe(&BuildRecipeInput {
        kind: &kind,
        name: raw_name,
        width,
        height,
        palette_id: &palette_id,
        seed,
        direction: direction.as_deref(),
    });
    let display_name = {
        let trimmed = raw_name.trim();
        if trimmed.is_empty() {
            format!("{} {}", crate::pixel_recipe::kind_label(&kind), seed)
        } else {
            trimmed.to_string()
        }
    };
    let prompt = prompt
        .map(|prompt| prompt.trim().to_string())
        .unwrap_or_default();
    persist_new_asset(
        &mut connection,
        &root,
        &NewAsset {
            project_id: &project_id,
            character_id: character_id.as_deref(),
            name: &display_name,
            kind: &kind,
            engine: "pixelbolt",
            prompt: &prompt,
            seed,
            palette_id: &palette_id,
            recipe: &recipe,
            parent_asset_id: None,
        },
    )
}

#[tauri::command]
pub(crate) fn generate_pixel_character_views(
    character_id: String,
    seed: Option<Value>,
    width: Option<Value>,
    height: Option<Value>,
) -> Result<Vec<PixelJson>, String> {
    checked_pixel_id(&character_id, "characterId")?;
    let shared_seed = match seed {
        None | Some(Value::Null) => None,
        Some(value) => {
            let parsed = value.as_f64().filter(|number| {
                number.fract() == 0.0 && (0.0..=4_294_967_295f64).contains(number)
            });
            match parsed {
                Some(number) => Some(number as i64),
                None => {
                    return Err(format!(
                        "{VALID_PREFIX} seed must be an integer from 0 to 4294967295."
                    ))
                }
            }
        }
    };
    let parse_side = |value: &Option<Value>, key: &str| -> Result<i64, String> {
        match value {
            None => Ok(32),
            Some(Value::Null) => Err(format!("{VALID_PREFIX} {key} must be a number.")),
            Some(number) => {
                let parsed = number
                    .as_f64()
                    .filter(|value| value.fract() == 0.0 && (8.0..=256f64).contains(value));
                parsed.map(|value| value as i64).ok_or_else(|| {
                    format!("{VALID_PREFIX} {key} must be an integer from 8 to 256.")
                })
            }
        }
    };
    let width = parse_side(&width, "width")?;
    let height = parse_side(&height, "height")?;

    let mut connection = open_vault_db()?;
    let root = pixel_assets_dir()?;
    let character = repo_get_character(&connection, &character_id)?
        .ok_or_else(|| "Character not found.".to_string())?;
    let character_name = character
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let palette_id = character
        .get("paletteId")
        .and_then(Value::as_str)
        .unwrap_or("kirea")
        .to_string();
    let prompt = character
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let project_id = character
        .get("projectId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let shared_seed = match shared_seed {
        Some(seed) => seed,
        None => character.get("seed").and_then(Value::as_i64).unwrap_or(1),
    };

    let views: [(&str, &str, bool); 4] = [
        ("Front", "front", false),
        ("Back", "back", false),
        ("Right", "side", false),
        ("Left", "side", true),
    ];
    let mut results = Vec::with_capacity(4);
    for (suffix, direction, mirror) in views {
        let name = format!("{character_name} {suffix}");
        let mut recipe = build_pixel_recipe(&BuildRecipeInput {
            kind: "character",
            name: &name,
            width,
            height,
            palette_id: &palette_id,
            seed: shared_seed,
            direction: Some(direction),
        });
        if mirror {
            for frame in &mut recipe.frames {
                frame.flip_x = Some(true);
            }
        }
        results.push(persist_new_asset(
            &mut connection,
            &root,
            &NewAsset {
                project_id: &project_id,
                character_id: Some(&character_id),
                name: &name,
                kind: "character",
                engine: "pixelbolt",
                prompt: &prompt,
                seed: shared_seed,
                palette_id: &palette_id,
                recipe: &recipe,
                parent_asset_id: None,
            },
        )?);
    }
    Ok(results)
}

#[tauri::command]
pub(crate) fn import_pixel_asset(input: Value) -> Result<PixelJson, String> {
    let obj = input_object(&input)?.clone();
    reject_unknown_keys(
        &obj,
        &[
            "projectId",
            "imageId",
            "name",
            "width",
            "height",
            "paletteId",
            "transparent",
        ],
    )?;
    let project_id = obj
        .get("projectId")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{VALID_PREFIX} projectId must be a string."))
        .and_then(|value| {
            checked_pixel_id(value, "projectId")?;
            Ok(value.to_string())
        })?;
    let image_id = obj
        .get("imageId")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty() && value.chars().count() <= 100)
        .ok_or_else(|| format!("{VALID_PREFIX} imageId must be a string of 1 to 100 characters."))?
        .to_string();
    let raw_name = obj
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{VALID_PREFIX} name must be a string."))?;
    if raw_name.trim().is_empty() {
        return Err(format!(
            "{VALID_PREFIX} name must contain at least 1 character(s)."
        ));
    }
    if raw_name.trim().chars().count() > 120 {
        return Err(format!(
            "{VALID_PREFIX} name must contain at most 120 character(s)."
        ));
    }
    let width = checked_int(&obj, "width", 8, 256)?;
    let height = checked_int(&obj, "height", 8, 256)?;
    let palette_id = obj
        .get("paletteId")
        .and_then(Value::as_str)
        .filter(|palette_id| palette_preset_id(palette_id))
        .ok_or_else(|| format!("{VALID_PREFIX} paletteId has an unknown value."))?
        .to_string();
    let transparent = match obj.get("transparent") {
        None | Some(Value::Null) => true,
        Some(Value::Bool(flag)) => *flag,
        Some(_) => return Err(format!("{VALID_PREFIX} transparent must be a boolean.")),
    };
    assert_size(width, height)?;

    let mut connection = open_vault_db()?;
    let root = pixel_assets_dir()?;
    if repo_get_project(&connection, &project_id)?.is_none() {
        return Err("Pixel project not found.".into());
    }
    let image_row = get_image_by_id_from_db(&connection, &image_id)?
        .ok_or_else(|| "Library image not found.".to_string())?;
    let file_path = image_row
        .get("filePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "Library image not found.".to_string())?;

    // sharp: resize(width, height, {kernel:"nearest", fit:"fill"}).ensureAlpha().raw()
    let source = image::open(file_path)
        .map_err(|error| format!("Could not read the library image: {error}"))?
        .to_rgba8();
    let resized = image::imageops::resize(
        &source,
        width as u32,
        height as u32,
        image::imageops::FilterType::Nearest,
    );
    let preset = get_palette_preset(&palette_id);
    let colors = palette_colors(preset);
    let corner: Option<[u8; 4]> = if transparent {
        let pixel = resized.get_pixel(0, 0);
        Some([pixel[0], pixel[1], pixel[2], pixel[3]])
    } else {
        None
    };
    let mut pixels: Vec<RecipePixel> = Vec::new();
    for y in 0..resized.height() {
        for x in 0..resized.width() {
            let pixel = resized.get_pixel(x, y);
            let rgba = [
                pixel[0] as i64,
                pixel[1] as i64,
                pixel[2] as i64,
                pixel[3] as i64,
            ];
            if rgba[3] < 24 {
                continue;
            }
            if let Some(corner) = corner {
                let corner_rgb = [corner[0] as i64, corner[1] as i64, corner[2] as i64];
                if color_distance([rgba[0], rgba[1], rgba[2]], corner_rgb) < 42.0 * 42.0 {
                    continue;
                }
            }
            pixels.push(RecipePixel {
                x: x as i64,
                y: y as i64,
                color: nearest_palette_color(rgba, &colors),
            });
        }
    }
    if pixels.is_empty() {
        return Err("The imported image became fully transparent.".into());
    }
    let mut palette_map = build_palette(preset);
    let _ = palette_map.len();
    let mut symbols: OrderedMap<Vec<String>> = OrderedMap::new();
    let _ = symbols.len();
    let mut animations: OrderedMap<RecipeAnimation> = OrderedMap::new();
    animations.insert(
        "idle",
        RecipeAnimation {
            frames: vec!["imported".to_string()],
            direction: None,
            loop_: None,
        },
    );
    let recipe = Recipe {
        version: 1,
        name: slugify(raw_name),
        width,
        height,
        palette: std::mem::take(&mut palette_map),
        symbols: std::mem::take(&mut symbols),
        frames: vec![RecipeFrame {
            name: "imported".into(),
            duration: 400,
            from: None,
            translate: None,
            flip_x: None,
            flip_y: None,
            wrap: None,
            ops: None,
            pixels: Some(pixels),
        }],
        animations: Some(animations),
        sheet: Some(RecipeSheet {
            columns: 1,
            padding: 0,
            scale: if width <= 32 { 4 } else { 2 },
            trim: None,
        }),
    };
    let display_name = {
        let trimmed = raw_name.trim();
        if trimmed.is_empty() {
            image_row
                .get("fileName")
                .and_then(Value::as_str)
                .unwrap_or("Imported pixel asset")
                .to_string()
        } else {
            trimmed.to_string()
        }
    };
    let prompt = image_row
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let seed = image_row.get("seed").and_then(Value::as_i64).unwrap_or(0);
    persist_new_asset(
        &mut connection,
        &root,
        &NewAsset {
            project_id: &project_id,
            character_id: None,
            name: &display_name,
            kind: "item",
            engine: "imported",
            prompt: &prompt,
            seed,
            palette_id: &palette_id,
            recipe: &recipe,
            parent_asset_id: None,
        },
    )
}

// ---------------------------------------------------------------------------
// Editing commands (pixel-service.ts saveFrames / saveAnimations / palette)
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct FrameInput {
    id: Option<String>,
    index: i64,
    name: String,
    duration_ms: i64,
    data_url: String,
}

#[allow(clippy::too_many_arguments)]
fn save_frames_core(
    connection: &mut Connection,
    root: &Path,
    asset_id: &str,
    frames: Vec<FrameInput>,
    dimensions: Option<(i64, i64)>,
    palette_option: Option<Vec<Value>>,
    animations_option: Option<OrderedMap<RecipeAnimation>>,
) -> Result<PixelJson, String> {
    let asset = repo_get_asset(connection, asset_id)?
        .ok_or_else(|| "Pixel asset not found.".to_string())?;
    if frames.is_empty() {
        return Err("At least one frame is required.".into());
    }
    let asset_width = asset.get("width").and_then(Value::as_i64).unwrap_or(32);
    let asset_height = asset.get("height").and_then(Value::as_i64).unwrap_or(32);
    let width = dimensions.map_or(asset_width, |(width, _)| width);
    let height = dimensions.map_or(asset_height, |(_, height)| height);
    assert_size(width, height)?;
    let palette: Vec<String> = match &palette_option {
        Some(colors) => normalize_palette(colors)?,
        None => {
            let stored: Vec<String> = asset
                .get("palette")
                .and_then(Value::as_array)
                .map(|entries| {
                    entries
                        .iter()
                        .filter_map(|entry| entry.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            if !stored.is_empty() {
                stored
            } else {
                palette_colors(get_palette_preset(
                    asset
                        .get("paletteId")
                        .and_then(Value::as_str)
                        .unwrap_or("kirea"),
                ))
            }
        }
    };
    let existing = repo_get_frames(connection, asset_id)?;
    let recipe_text = asset
        .get("recipeJson")
        .and_then(Value::as_str)
        .unwrap_or("{}");
    let previous = recipe_from_json(recipe_text)?;
    let mut ordered = frames;
    ordered.sort_by_key(|frame| frame.index);
    let existing_by_id: HashMap<String, String> = existing
        .iter()
        .filter(|row| !row.id.is_empty())
        .map(|row| (row.id.clone(), row.name.clone()))
        .collect();
    let mut used_ids: HashSet<String> = HashSet::new();
    let mut used_names: HashSet<String> = HashSet::new();
    let mut next_frames: Vec<RecipeFrame> = Vec::new();
    let mut next_ids: Vec<String> = Vec::new();
    let mut renamed: HashMap<String, String> = HashMap::new();
    for (position, frame) in ordered.iter().enumerate() {
        let buffer = data_url_to_png(&frame.data_url)?;
        let id = resolve_frame_id(frame.id.as_deref(), &mut used_ids);
        let base = frame.name.trim();
        let base = if base.is_empty() {
            format!("frame_{}", position + 1)
        } else {
            base.to_string()
        };
        let name = unique_frame_name(&base, &mut used_names);
        if let Some(original) = existing_by_id.get(&id) {
            renamed
                .entry(original.clone())
                .or_insert_with(|| name.clone());
        }
        next_ids.push(id);
        next_frames.push(RecipeFrame {
            name,
            duration: frame.duration_ms.clamp(1, 60_000),
            from: None,
            translate: None,
            flip_x: None,
            flip_y: None,
            wrap: None,
            ops: None,
            pixels: Some(build_pixels_from_image(
                &buffer,
                width as usize,
                height as usize,
            )?),
        });
    }
    let mut clips: OrderedMap<RecipeAnimation> = OrderedMap::new();
    let mut clip_source: Vec<(String, Vec<String>, Option<bool>)> = Vec::new();
    if let Some(animations) = &animations_option {
        for (name, animation) in animations.iter() {
            clip_source.push((name.clone(), animation.frames.clone(), animation.loop_));
        }
    } else if let Some(animations) = &previous.animations {
        for (name, animation) in animations.iter() {
            clip_source.push((name.clone(), animation.frames.clone(), animation.loop_));
        }
    }
    for (name, animation_frames, loop_) in clip_source {
        let mapped: Vec<String> = animation_frames
            .iter()
            .map(|frame_name| {
                renamed
                    .get(frame_name)
                    .cloned()
                    .unwrap_or_else(|| frame_name.clone())
            })
            .filter(|frame_name| next_frames.iter().any(|frame| &frame.name == frame_name))
            .collect();
        if !mapped.is_empty() {
            clips.insert(
                name,
                RecipeAnimation {
                    frames: mapped,
                    direction: None,
                    loop_,
                },
            );
        }
    }
    if clips.is_empty() {
        let mut idle_names: Vec<String> = Vec::new();
        for frame in &next_frames {
            idle_names.push(frame.name.clone());
        }
        clips.insert(
            "idle",
            RecipeAnimation {
                frames: idle_names,
                direction: None,
                loop_: None,
            },
        );
    }
    let previous_name = previous.name.clone();
    let previous_palette = previous.palette.clone();
    let previous_sheet = previous.sheet.clone();
    let next_frame_count = next_frames.len();
    let recipe = Recipe {
        version: 1,
        name: if previous_name.is_empty() {
            slugify(
                asset
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            )
        } else {
            previous_name
        },
        width,
        height,
        palette: previous_palette,
        symbols: OrderedMap::new(),
        frames: next_frames,
        animations: Some(clips),
        sheet: Some(previous_sheet.unwrap_or(RecipeSheet {
            columns: next_frame_count.min(4) as i64,
            padding: 0,
            scale: 1,
            trim: None,
        })),
    };
    let render = render_project(&recipe)?;
    let version = asset.get("version").and_then(Value::as_i64).unwrap_or(1) + 1;
    let final_directory = version_directory(root, asset_id, version);
    assert_version_slot(connection, root, asset_id, version)?;
    let staging = staging_directory(root, asset_id);
    let mut committed = false;
    let outcome: Result<(), String> = (|| {
        let staged = write_render_files(
            &render,
            &staging,
            &slugify(
                asset
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ),
        )?;
        let sidecar_from = version_directory(
            root,
            asset_id,
            asset.get("version").and_then(Value::as_i64).unwrap_or(1),
        )
        .join(GENERATION_SIDECAR);
        let _ = fs::copy(&sidecar_from, staging.join(GENERATION_SIDECAR));
        fs::create_dir_all(final_directory.parent().unwrap_or(Path::new(root)))
            .map_err(|error| format!("Could not create the versions directory: {error}"))?;
        fs::rename(&staging, &final_directory)
            .map_err(|error| format!("Could not move the staged render into place: {error}"))?;
        committed = true;
        let written = rebase_written(staged, &staging, &final_directory);
        let frame_inserts: Vec<FrameInsert> = render
            .frames
            .iter()
            .enumerate()
            .map(|(index, frame)| FrameInsert {
                id: next_ids[index].clone(),
                index: index as i64,
                name: frame.name.clone(),
                duration_ms: frame.duration,
                file_path: written.frame_paths[index].clone(),
            })
            .collect();
        repo_replace_frames(
            connection,
            asset_id,
            &frame_inserts,
            &ReplaceFramesPatch {
                recipe_json: recipe_to_json(&recipe),
                preview_path: written.preview_path.clone(),
                sheet_path: Some(written.sheet_path.clone()),
                frame_count: render.frames.len() as i64,
                version,
                width,
                height,
                palette: palette.clone(),
            },
        )
    })();
    if let Err(error) = outcome {
        if committed {
            let _ = fs::remove_dir_all(&final_directory);
        }
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    let _ = fs::remove_dir_all(&staging);
    remove_legacy_frame_files(&asset_directory(root, asset_id));
    build_detail(connection, root, asset_id)
}

fn validated_frame_inputs(frames: &Value) -> Result<Vec<FrameInput>, String> {
    let items = frames
        .as_array()
        .ok_or_else(|| format!("{VALID_PREFIX} frames must be an array."))?;
    if items.is_empty() {
        return Err(format!(
            "{VALID_PREFIX} frames must contain at least 1 item(s)."
        ));
    }
    if items.len() > 256 {
        return Err(format!(
            "{VALID_PREFIX} frames must contain at most 256 item(s)."
        ));
    }
    let mut inputs = Vec::with_capacity(items.len());
    for item in items {
        let obj = input_object(item)?.clone();
        reject_unknown_keys(&obj, &["id", "index", "name", "durationMs", "dataUrl"])?;
        let id = match obj.get("id") {
            None | Some(Value::Null) => None,
            Some(Value::String(id)) if is_uuid_like(id) => Some(id.clone()),
            Some(Value::String(_)) => return Err("Invalid pixel frame identifier.".into()),
            Some(_) => return Err(format!("{VALID_PREFIX} id must be a string.")),
        };
        let index = checked_int(&obj, "index", 0, 255)?;
        let name = trimmed_bounded(&obj, "name", 1, 60)?;
        let duration_ms = checked_int(&obj, "durationMs", 1, 60_000)?;
        let data_url = obj
            .get("dataUrl")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{VALID_PREFIX} dataUrl must be a string."))?;
        if data_url.chars().count() > 16_000_000 {
            return Err(format!(
                "{VALID_PREFIX} dataUrl must contain at most 16000000 character(s)."
            ));
        }
        let payload = data_url
            .strip_prefix("data:image/png;base64,")
            .filter(|body| {
                !body.is_empty()
                    && body.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/' || byte == b'='
                    })
            });
        if payload.is_none() {
            return Err("Frame must be a base64 PNG.".into());
        }
        inputs.push(FrameInput {
            id,
            index,
            name,
            duration_ms,
            data_url: data_url.to_string(),
        });
    }
    Ok(inputs)
}

fn validated_palette_option(obj: &Map<String, Value>) -> Result<Option<Vec<Value>>, String> {
    match obj.get("palette") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => {
            if items.is_empty() || items.len() > 64 {
                return Err(format!(
                    "{VALID_PREFIX} palette must contain between 1 and 64 item(s)."
                ));
            }
            for item in items {
                if !item.as_str().is_some_and(hex_color) {
                    return Err(format!(
                        "{VALID_PREFIX} Each palette colour must be a hex colour."
                    ));
                }
            }
            Ok(Some(items.clone()))
        }
        Some(_) => Err(format!("{VALID_PREFIX} palette must be an array.")),
    }
}

#[tauri::command]
pub(crate) fn save_pixel_asset_frames(input: Value) -> Result<PixelJson, String> {
    let obj = input_object(&input)?.clone();
    reject_unknown_keys(&obj, &["assetId", "frames", "width", "height", "palette"])?;
    let asset_id = obj
        .get("assetId")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{VALID_PREFIX} assetId must be a string."))
        .and_then(|value| {
            checked_pixel_id(value, "assetId")?;
            Ok(value.to_string())
        })?;
    let frames = validated_frame_inputs(
        obj.get("frames")
            .ok_or_else(|| format!("{VALID_PREFIX} frames must be an array."))?,
    )?;
    let width = optional_int(&obj, "width", 8, 256)?;
    let height = optional_int(&obj, "height", 8, 256)?;
    let palette = validated_palette_option(&obj)?;
    let dimensions = match (width, height) {
        (Some(width), Some(height)) => Some((width, height)),
        _ => None,
    };
    let mut connection = open_vault_db()?;
    let root = pixel_assets_dir()?;
    save_frames_core(
        &mut connection,
        &root,
        &asset_id,
        frames,
        dimensions,
        palette,
        None,
    )
}

#[tauri::command]
pub(crate) fn save_pixel_asset_animations(input: Value) -> Result<PixelJson, String> {
    let obj = input_object(&input)?.clone();
    reject_unknown_keys(&obj, &["assetId", "animations"])?;
    let asset_id = obj
        .get("assetId")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{VALID_PREFIX} assetId must be a string."))
        .and_then(|value| {
            checked_pixel_id(value, "assetId")?;
            Ok(value.to_string())
        })?;
    let items = obj
        .get("animations")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{VALID_PREFIX} animations must be an array."))?;
    if items.is_empty() || items.len() > 64 {
        return Err(format!(
            "{VALID_PREFIX} animations must contain between 1 and 64 item(s)."
        ));
    }
    struct ClipInput {
        name: String,
        frames: Vec<String>,
        loop_: bool,
    }
    let mut clips: Vec<ClipInput> = Vec::new();
    for item in items {
        let obj = input_object(item)?.clone();
        reject_unknown_keys(&obj, &["name", "frames", "loop"])?;
        let name = trimmed_bounded(&obj, "name", 1, 60)?;
        let frame_items = obj
            .get("frames")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("{VALID_PREFIX} frames must be an array."))?;
        if frame_items.is_empty() || frame_items.len() > 256 {
            return Err(format!(
                "{VALID_PREFIX} frames must contain between 1 and 256 item(s)."
            ));
        }
        let mut frame_names: Vec<String> = Vec::with_capacity(frame_items.len());
        for entry in frame_items {
            let raw = entry
                .as_str()
                .ok_or_else(|| format!("{VALID_PREFIX} frames must be an array of strings."))?;
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(format!(
                    "{VALID_PREFIX} frames entries must contain at least 1 character(s)."
                ));
            }
            if trimmed.chars().count() > 60 {
                return Err(format!(
                    "{VALID_PREFIX} frames entries must contain at most 60 character(s)."
                ));
            }
            frame_names.push(trimmed.to_string());
        }
        let loop_ = match obj.get("loop") {
            Some(Value::Bool(flag)) => *flag,
            _ => return Err(format!("{VALID_PREFIX} loop must be a boolean.")),
        };
        clips.push(ClipInput {
            name,
            frames: frame_names,
            loop_,
        });
    }

    let mut connection = open_vault_db()?;
    let root = pixel_assets_dir()?;
    let asset = repo_get_asset(&connection, &asset_id)?
        .ok_or_else(|| "Pixel asset not found.".to_string())?;
    let rows = repo_get_frames(&connection, &asset_id)?;
    if rows.is_empty() {
        return Err("This asset has no frames to animate.".into());
    }
    let valid_names: HashSet<&str> = rows.iter().map(|row| row.name.as_str()).collect();
    let mut used_names: HashSet<String> = HashSet::new();
    let mut next: OrderedMap<RecipeAnimation> = OrderedMap::new();
    for clip in &clips {
        let name: String = clip.name.chars().take(60).collect();
        if name.is_empty() {
            return Err("Every animation clip needs a name.".into());
        }
        if !used_names.insert(name.to_lowercase()) {
            return Err(format!("Animation clip \"{name}\" is defined twice."));
        }
        let mut seen: HashSet<String> = HashSet::new();
        let mut clip_frames: Vec<String> = Vec::new();
        for frame_name in &clip.frames {
            if !valid_names.contains(frame_name.as_str()) {
                return Err(format!(
                    "Animation clip \"{name}\" references a missing frame \"{frame_name}\"."
                ));
            }
            if seen.insert(frame_name.clone()) {
                clip_frames.push(frame_name.clone());
            }
        }
        if clip_frames.is_empty() {
            return Err(format!("Animation clip \"{name}\" has no frames."));
        }
        next.insert(
            name,
            RecipeAnimation {
                frames: clip_frames,
                direction: None,
                loop_: Some(clip.loop_),
            },
        );
    }
    let mut recipe = recipe_from_json(
        asset
            .get("recipeJson")
            .and_then(Value::as_str)
            .unwrap_or("{}"),
    )?;
    recipe.animations = Some(next);
    repo_update_recipe(
        &mut connection,
        &asset_id,
        &recipe_to_json(&recipe),
        asset.get("version").and_then(Value::as_i64).unwrap_or(1) + 1,
    )?;
    build_detail(&connection, &root, &asset_id)
}

#[tauri::command]
pub(crate) fn save_pixel_asset_palette(input: Value) -> Result<PixelJson, String> {
    let obj = input_object(&input)?.clone();
    reject_unknown_keys(&obj, &["assetId", "palette"])?;
    let asset_id = obj
        .get("assetId")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{VALID_PREFIX} assetId must be a string."))
        .and_then(|value| {
            checked_pixel_id(value, "assetId")?;
            Ok(value.to_string())
        })?;
    let palette = validated_palette_option(&obj)?
        .ok_or_else(|| format!("{VALID_PREFIX} palette must be an array."))?;
    let mut connection = open_vault_db()?;
    let root = pixel_assets_dir()?;
    let asset = repo_get_asset(&connection, &asset_id)?
        .ok_or_else(|| "Pixel asset not found.".to_string())?;
    let colors = normalize_palette(&palette)?;
    repo_update_palette(
        &mut connection,
        &asset_id,
        &colors,
        asset.get("version").and_then(Value::as_i64).unwrap_or(1) + 1,
    )?;
    build_detail(&connection, &root, &asset_id)
}

// ---------------------------------------------------------------------------
// Versions (pixel-service.ts listVersions / getAssetVersion / restoreVersion)
// ---------------------------------------------------------------------------

struct VersionFrame {
    name: String,
    duration_ms: i64,
    data_url: String,
}

struct ResolvedVersion {
    asset: Value,
    version: i64,
    recipe: Recipe,
    frames: Vec<VersionFrame>,
    palette: Vec<String>,
    preview_data_url: String,
    animations: PixelJson,
}

fn palette_array_field(obj: &Map<String, Value>, key: &str) -> Result<Vec<Value>, String> {
    let items = obj
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{VALID_PREFIX} {key} must be an array."))?;
    if items.is_empty() || items.len() > 64 {
        return Err(format!(
            "{VALID_PREFIX} {key} must contain between 1 and 64 item(s)."
        ));
    }
    for item in items {
        if !item.as_str().is_some_and(hex_color) {
            return Err(format!(
                "{VALID_PREFIX} Each palette colour must be a hex colour."
            ));
        }
    }
    Ok(items.clone())
}

fn resolve_asset_version(
    connection: &Connection,
    root: &Path,
    asset_id: &str,
    version: i64,
) -> Result<ResolvedVersion, String> {
    let asset = repo_get_asset(connection, asset_id)?
        .ok_or_else(|| "Pixel asset not found.".to_string())?;
    let row = repo_get_version(connection, asset_id, version)?
        .ok_or_else(|| format!("Version {version} does not exist for this asset."))?;
    let recipe = recipe_from_json(&row.recipe_json)?;
    let mut frames_directory = Path::new(&row.preview_path)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    if !frames_directory.join("frame_000.png").exists() {
        for candidate in (1..=version).rev() {
            let directory = version_directory(root, asset_id, candidate);
            if directory.join("frame_000.png").exists() {
                frames_directory = directory;
                break;
            }
        }
    }
    let mut frames: Vec<VersionFrame> = Vec::with_capacity(recipe.frames.len());
    for (index, frame) in recipe.frames.iter().enumerate() {
        let file_path = frames_directory.join(format!("frame_{index:03}.png"));
        let data_url = read_file_data_url(&file_path).unwrap_or_default();
        if data_url.is_empty() {
            let name = file_path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            return Err(format!("Version {version} is missing frame file {name}."));
        }
        frames.push(VersionFrame {
            name: frame.name.clone(),
            duration_ms: frame.duration,
            data_url,
        });
    }
    let rows: Vec<FrameRow> = frames
        .iter()
        .enumerate()
        .map(|(index, frame)| FrameRow {
            id: String::new(),
            index: index as i64,
            name: frame.name.clone(),
            duration_ms: frame.duration_ms,
            file_path: String::new(),
        })
        .collect();
    let mut name_to_index: HashMap<String, usize> = HashMap::new();
    for row in &rows {
        name_to_index.insert(row.name.clone(), row.index as usize);
    }
    let animations = animations_pixel_json(&recipe, &name_to_index, &rows);
    let stored_palette: Vec<String> = asset
        .get("palette")
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| entry.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let palette = if row.palette.is_empty() {
        stored_palette
    } else {
        row.palette.clone()
    };
    let preview_data_url = read_file_data_url(Path::new(&row.preview_path)).unwrap_or_default();
    Ok(ResolvedVersion {
        asset,
        version: row.version,
        recipe,
        frames,
        palette,
        preview_data_url,
        animations,
    })
}

fn version_detail(root: &Path, resolved: &ResolvedVersion) -> PixelJson {
    let asset_id = resolved
        .asset
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let frame_entries: Vec<PixelJson> = resolved
        .frames
        .iter()
        .enumerate()
        .map(|(index, frame)| {
            PixelJson::obj(vec![
                (
                    "id",
                    PixelJson::Val(json!(format!("{asset_id}:{}:{index}", resolved.version))),
                ),
                ("index", PixelJson::Val(json!(index as i64))),
                ("name", PixelJson::Val(json!(frame.name.clone()))),
                ("durationMs", PixelJson::Val(json!(frame.duration_ms))),
                ("dataUrl", PixelJson::Val(json!(frame.data_url.clone()))),
            ])
        })
        .collect();
    let mut detail = PixelJson::from(resolved.asset.clone());
    detail.extend_obj(vec![
        ("version".into(), PixelJson::Val(json!(resolved.version))),
        ("width".into(), PixelJson::Val(json!(resolved.recipe.width))),
        (
            "height".into(),
            PixelJson::Val(json!(resolved.recipe.height)),
        ),
        (
            "palette".into(),
            PixelJson::Val(json!(resolved.palette.clone())),
        ),
        (
            "previewDataUrl".into(),
            PixelJson::Val(json!(resolved.preview_data_url.clone())),
        ),
        ("frames".into(), PixelJson::Arr(frame_entries)),
        ("animations".into(), resolved.animations.clone()),
        (
            "generation".into(),
            PixelJson::Val(
                read_generation(root, asset_id, resolved.version).unwrap_or(Value::Null),
            ),
        ),
    ]);
    detail
}

#[tauri::command]
pub(crate) fn list_pixel_asset_versions(id: String) -> Result<Vec<Value>, String> {
    checked_pixel_id(&id, "assetId")?;
    let connection = open_vault_db()?;
    if repo_get_asset(&connection, &id)?.is_none() {
        return Err("Pixel asset not found.".into());
    }
    let rows = repo_list_versions(&connection, &id)?;
    Ok(rows
        .into_iter()
        .map(|mut row| {
            let preview_path = row
                .get("previewPath")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            row["previewDataUrl"] =
                json!(read_file_data_url(Path::new(&preview_path)).unwrap_or_default());
            row.as_object_mut().map(|map| map.remove("previewPath"));
            row
        })
        .collect())
}

#[tauri::command]
pub(crate) fn get_pixel_asset_version(input: Value) -> Result<PixelJson, String> {
    let obj = input_object(&input)?.clone();
    reject_unknown_keys(&obj, &["assetId", "version"])?;
    let asset_id = obj
        .get("assetId")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{VALID_PREFIX} assetId must be a string."))
        .and_then(|value| {
            checked_pixel_id(value, "assetId")?;
            Ok(value.to_string())
        })?;
    let version = checked_int(&obj, "version", 1, 100_000)?;
    let connection = open_vault_db()?;
    let root = pixel_assets_dir()?;
    let resolved = resolve_asset_version(&connection, &root, &asset_id, version)?;
    Ok(version_detail(&root, &resolved))
}

#[tauri::command]
pub(crate) fn restore_pixel_asset_version(input: Value) -> Result<PixelJson, String> {
    let obj = input_object(&input)?.clone();
    reject_unknown_keys(&obj, &["assetId", "version"])?;
    let asset_id = obj
        .get("assetId")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{VALID_PREFIX} assetId must be a string."))
        .and_then(|value| {
            checked_pixel_id(value, "assetId")?;
            Ok(value.to_string())
        })?;
    let version = checked_int(&obj, "version", 1, 100_000)?;
    let mut connection = open_vault_db()?;
    let root = pixel_assets_dir()?;
    let resolved = resolve_asset_version(&connection, &root, &asset_id, version)?;
    let current = repo_get_frames(&connection, &asset_id)?;
    let mut ids_by_name: HashMap<String, String> = HashMap::new();
    for row in &current {
        ids_by_name.insert(row.name.clone(), row.id.clone());
    }
    let inputs: Vec<FrameInput> = resolved
        .frames
        .iter()
        .enumerate()
        .map(|(index, frame)| {
            let id = match current.get(index) {
                Some(row) if row.name == frame.name => Some(row.id.clone()),
                _ => ids_by_name.get(&frame.name).cloned(),
            };
            FrameInput {
                id: id.filter(|id| !id.is_empty()),
                index: index as i64,
                name: frame.name.clone(),
                duration_ms: frame.duration_ms,
                data_url: frame.data_url.clone(),
            }
        })
        .collect();
    let palette_values: Vec<Value> = resolved
        .palette
        .iter()
        .map(|color| Value::String(color.clone()))
        .collect();
    save_frames_core(
        &mut connection,
        &root,
        &asset_id,
        inputs,
        Some((resolved.recipe.width, resolved.recipe.height)),
        Some(palette_values),
        resolved.recipe.animations.clone(),
    )
}

// ---------------------------------------------------------------------------
// Palette library + asset management (pixel-service.ts)
// ---------------------------------------------------------------------------

#[tauri::command]
pub(crate) fn list_pixel_palettes() -> Result<Vec<Value>, String> {
    let connection = open_vault_db()?;
    repo_list_palettes(&connection)
}

#[tauri::command]
pub(crate) fn save_pixel_palette(input: Value) -> Result<Value, String> {
    let obj = input_object(&input)?.clone();
    reject_unknown_keys(&obj, &["id", "name", "colors"])?;
    let id = match obj.get("id") {
        None | Some(Value::Null) => None,
        Some(Value::String(id)) => {
            checked_pixel_id(id, "id")?;
            Some(id.clone())
        }
        Some(_) => return Err(format!("{VALID_PREFIX} id must be a string.")),
    };
    let name = trimmed_bounded(&obj, "name", 1, 80)?;
    let name: String = name.chars().take(80).collect();
    if name.is_empty() {
        return Err("A palette needs a name.".into());
    }
    let colors = palette_array_field(&obj, "colors")?;
    let colors = normalize_palette(&colors)?;
    let mut connection = open_vault_db()?;
    let id = id.unwrap_or_else(new_uuid);
    repo_save_palette(&mut connection, &id, &name, &colors)
}

#[tauri::command]
pub(crate) fn delete_pixel_palette(id: String) -> Result<bool, String> {
    checked_pixel_id(&id, "id")?;
    let connection = open_vault_db()?;
    repo_delete_palette(&connection, &id)
}

#[tauri::command]
pub(crate) fn rename_pixel_asset(id: String, name: String) -> Result<Value, String> {
    checked_pixel_id(&id, "id")?;
    if name.trim().is_empty() {
        return Err(format!(
            "{VALID_PREFIX} name must contain at least 1 character(s)."
        ));
    }
    if name.trim().chars().count() > 120 {
        return Err(format!(
            "{VALID_PREFIX} name must contain at most 120 character(s)."
        ));
    }
    let connection = open_vault_db()?;
    if !repo_rename_asset(&connection, &id, &name)? {
        return Err("Pixel asset not found.".into());
    }
    let mut asset =
        repo_get_asset(&connection, &id)?.ok_or_else(|| "Pixel asset not found.".to_string())?;
    let preview_path = asset
        .get("previewPath")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    asset["previewDataUrl"] = json!(read_preview(&preview_path));
    Ok(asset)
}

#[tauri::command]
pub(crate) fn duplicate_pixel_asset(id: String, name: Option<Value>) -> Result<PixelJson, String> {
    checked_pixel_id(&id, "id")?;
    let requested_name = match name {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(format!(
                    "{VALID_PREFIX} name must contain at least 1 character(s)."
                ));
            }
            if trimmed.chars().count() > 120 {
                return Err(format!(
                    "{VALID_PREFIX} name must contain at most 120 character(s)."
                ));
            }
            Some(trimmed.to_string())
        }
        Some(_) => return Err(format!("{VALID_PREFIX} name must be a string.")),
    };
    let mut connection = open_vault_db()?;
    let root = pixel_assets_dir()?;
    let asset =
        repo_get_asset(&connection, &id)?.ok_or_else(|| "Pixel asset not found.".to_string())?;
    let rows = repo_get_frames(&connection, &id)?;
    let new_id = new_uuid();
    let directory = version_directory(&root, &new_id, 1);
    let preview_path = directory.join("preview.png");
    let sheet_path = directory.join("sheet.png");
    let asset_name = asset
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let stored_name = match &requested_name {
        Some(name) if !name.is_empty() => name.clone(),
        _ => format!("{asset_name} copy"),
    };
    let outcome: Result<(), String> = (|| {
        fs::create_dir_all(&directory)
            .map_err(|error| format!("Could not create {}: {error}", directory.display()))?;
        let mut copied: Vec<FrameInsert> = Vec::with_capacity(rows.len());
        for row in &rows {
            let file_name = Path::new(&row.file_path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let target = directory.join(file_name);
            fs::copy(&row.file_path, &target)
                .map_err(|error| format!("Could not copy frame {}: {error}", row.file_path))?;
            copied.push(FrameInsert {
                id: new_uuid(),
                index: row.index,
                name: row.name.clone(),
                duration_ms: row.duration_ms,
                file_path: target.display().to_string(),
            });
        }
        let source_preview = asset
            .get("previewPath")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        fs::copy(&source_preview, &preview_path)
            .map_err(|error| format!("Could not copy the preview image: {error}"))?;
        let sidecar_from = version_directory(
            &root,
            &id,
            asset.get("version").and_then(Value::as_i64).unwrap_or(1),
        )
        .join(GENERATION_SIDECAR);
        let _ = fs::copy(&sidecar_from, directory.join(GENERATION_SIDECAR));
        let mut sheet_copied = false;
        if let Some(sheet_from) = asset.get("sheetPath").and_then(Value::as_str) {
            if fs::copy(sheet_from, &sheet_path).is_ok() {
                sheet_copied = true;
            }
        }
        let palette: Vec<String> = asset
            .get("palette")
            .and_then(Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|entry| entry.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let insert = AssetInsert {
            id: new_id.clone(),
            project_id: asset
                .get("projectId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            character_id: asset
                .get("characterId")
                .and_then(Value::as_str)
                .map(str::to_string),
            name: stored_name.clone(),
            kind: asset
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("item")
                .to_string(),
            engine: asset
                .get("engine")
                .and_then(Value::as_str)
                .unwrap_or("pixelbolt")
                .to_string(),
            width: asset.get("width").and_then(Value::as_i64).unwrap_or(32),
            height: asset.get("height").and_then(Value::as_i64).unwrap_or(32),
            prompt: asset
                .get("prompt")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            seed: asset.get("seed").and_then(Value::as_i64),
            palette_id: asset
                .get("paletteId")
                .and_then(Value::as_str)
                .unwrap_or("kirea")
                .to_string(),
            palette,
            recipe_json: asset
                .get("recipeJson")
                .and_then(Value::as_str)
                .unwrap_or("{}")
                .to_string(),
            preview_path: preview_path.display().to_string(),
            sheet_path: sheet_copied.then(|| sheet_path.display().to_string()),
            parent_asset_id: Some(id.clone()),
        };
        repo_insert_asset(&mut connection, &insert, &copied)
    })();
    if let Err(error) = outcome {
        remove_asset_directory(&root, &new_id);
        return Err(error);
    }
    build_detail(&connection, &root, &new_id)
}

#[tauri::command]
pub(crate) fn delete_pixel_asset(id: String) -> Result<bool, String> {
    checked_pixel_id(&id, "id")?;
    let connection = open_vault_db()?;
    if repo_get_asset(&connection, &id)?.is_none() {
        return Ok(false);
    }
    let root = pixel_assets_dir()?;
    remove_asset_directory(&root, &id);
    repo_delete_asset(&connection, &id)
}

// ---------------------------------------------------------------------------
// Export (pixel-service.ts exportAsset — png/sheet/gif/apng only)
// ---------------------------------------------------------------------------

const DEFERRED_EXPORT_FORMATS: [&str; 4] = ["zip", "godot", "unity", "phaser"];

#[tauri::command]
pub(crate) fn export_pixel_asset(input: Value) -> Result<PixelJson, String> {
    let obj = input_object(&input)?.clone();
    reject_unknown_keys(&obj, &["assetId", "format", "options"])?;
    let asset_id = obj
        .get("assetId")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{VALID_PREFIX} assetId must be a string."))
        .and_then(|value| {
            checked_pixel_id(value, "assetId")?;
            Ok(value.to_string())
        })?;
    let format = obj
        .get("format")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{VALID_PREFIX} format must be a string."))?
        .to_string();
    if DEFERRED_EXPORT_FORMATS.contains(&format.as_str()) {
        return Err(format!(
            "Exporting pixel assets as \"{format}\" is outside the current Tauri Image Studio parity scope."
        ));
    }
    let options = match obj.get("options") {
        None | Some(Value::Null) => Map::new(),
        Some(value) => input_object(value)?.clone(),
    };
    reject_unknown_keys(&options, &["scale", "animation", "frameIndex"])?;
    let scale = optional_int(&options, "scale", 1, 8)?;
    let animation_option = match options.get("animation") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) if name.chars().count() <= 60 => Some(name.clone()),
        Some(Value::String(_)) => {
            return Err(format!(
                "{VALID_PREFIX} animation must contain at most 60 character(s)."
            ))
        }
        Some(_) => return Err(format!("{VALID_PREFIX} animation must be a string.")),
    };
    let frame_index = optional_int(&options, "frameIndex", 0, 255)?;

    let connection = open_vault_db()?;
    let asset = repo_get_asset(&connection, &asset_id)?
        .ok_or_else(|| "Pixel asset not found.".to_string())?;
    let recipe = recipe_from_json(
        asset
            .get("recipeJson")
            .and_then(Value::as_str)
            .unwrap_or("{}"),
    )?;
    let render = render_project(&recipe)?;
    let output_dir = pixel_exports_dir()?.join(&asset_id);
    fs::create_dir_all(&output_dir)
        .map_err(|error| format!("Could not create the export directory: {error}"))?;
    let slug = slugify(
        asset
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default(),
    );
    let scale = clamp_scale(&scale)?;
    let pick_animation = |kind: &str| -> Result<String, String> {
        let names: Vec<String> = render.animations.keys().cloned().collect();
        let chosen: Option<String> = match &animation_option {
            Some(name) if render.animations.contains_key(name) => Some(name.clone()),
            _ => names.first().cloned(),
        };
        chosen.ok_or_else(|| format!("This asset has no animation to export as {kind}."))
    };
    #[allow(clippy::needless_late_init)]
    let parts: PixelExportParts;
    match format.as_str() {
        "png" => {
            let last = render.frames.len().saturating_sub(1) as i64;
            let index = frame_index.unwrap_or(0).clamp(0, last) as usize;
            let frame = &render.frames[index];
            let data = if scale == 1 {
                frame.data.clone()
            } else {
                scale_pixels(
                    &frame.data,
                    render.width as i64,
                    render.height as i64,
                    scale,
                )?
            };
            let file_path = output_dir.join(format!("{slug}.png"));
            let bytes = encode_png(
                &data,
                render.width * scale as usize,
                render.height * scale as usize,
            )?;
            fs::write(&file_path, bytes)
                .map_err(|error| format!("Could not write {}: {error}", file_path.display()))?;
            parts = PixelExportParts {
                file_path: file_path.display().to_string(),
                width: render.width as i64 * scale,
                height: render.height as i64 * scale,
                frame_count: 1,
                note: None,
            };
        }
        "sheet" => {
            let atlas = build_atlas(&render)?;
            let file_path = output_dir.join(format!("{slug}-sheet.png"));
            let bytes = encode_png(&atlas.data, atlas.width, atlas.height)?;
            fs::write(&file_path, bytes)
                .map_err(|error| format!("Could not write {}: {error}", file_path.display()))?;
            parts = PixelExportParts {
                file_path: file_path.display().to_string(),
                width: atlas.width as i64,
                height: atlas.height as i64,
                frame_count: render.frames.len() as i64,
                note: None,
            };
        }
        "gif" => {
            let animation = pick_animation("GIF")?;
            let gif = animation_gif(&render, Some(&animation), scale, None)?;
            let file_path = output_dir.join(format!("{slug}-{animation}.gif"));
            fs::write(&file_path, &gif.data)
                .map_err(|error| format!("Could not write {}: {error}", file_path.display()))?;
            let note = if gif.notes.is_empty() {
                None
            } else {
                Some(gif.notes.join(" "))
            };
            parts = PixelExportParts {
                file_path: file_path.display().to_string(),
                width: gif.width as i64,
                height: gif.height as i64,
                frame_count: gif.frames as i64,
                note,
            };
        }
        "apng" => {
            let animation = pick_animation("APNG")?;
            let sequence = render
                .animations
                .get(&animation)
                .ok_or_else(|| "This asset has no animation to export as APNG.".to_string())?;
            let frames: Vec<Vec<u8>> = sequence
                .frames
                .iter()
                .map(|index| {
                    let frame = &render.frames[*index];
                    if scale == 1 {
                        Ok(frame.data.clone())
                    } else {
                        scale_pixels(
                            &frame.data,
                            render.width as i64,
                            render.height as i64,
                            scale,
                        )
                    }
                })
                .collect::<Result<_, String>>()?;
            let apng_frames: Vec<ApngFrame<'_>> = frames
                .iter()
                .zip(sequence.frames.iter())
                .map(|(data, index)| ApngFrame {
                    data,
                    duration: render.frames[*index].duration,
                })
                .collect();
            let bytes = encode_apng(
                &apng_frames,
                render.width * scale as usize,
                render.height * scale as usize,
                sequence.loop_,
            )?;
            let file_path = output_dir.join(format!("{slug}-{animation}.png"));
            fs::write(&file_path, bytes)
                .map_err(|error| format!("Could not write {}: {error}", file_path.display()))?;
            parts = PixelExportParts {
                file_path: file_path.display().to_string(),
                width: render.width as i64 * scale,
                height: render.height as i64 * scale,
                frame_count: frames.len() as i64,
                note: None,
            };
        }
        _ => return Err(format!("Unsupported export format: {format}")),
    }
    repo_record_export(
        &connection,
        &asset_id,
        &format,
        &parts.file_path,
        parts.width,
        parts.height,
        parts.frame_count,
        &json!({
            "scale": scale,
            "animation": animation_option.clone().map(Value::String).unwrap_or(Value::Null),
            "frameIndex": frame_index.map(Value::from).unwrap_or(Value::Null),
        }),
    )?;
    let mut entries = vec![
        ("format", PixelJson::Val(json!(format.clone()))),
        ("filePath", PixelJson::Val(json!(parts.file_path))),
        ("width", PixelJson::Val(json!(parts.width))),
        ("height", PixelJson::Val(json!(parts.height))),
        ("frameCount", PixelJson::Val(json!(parts.frame_count))),
    ];
    if let Some(note) = parts.note {
        entries.push(("note", PixelJson::Val(json!(note))));
    }
    Ok(PixelJson::Obj(
        entries
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
    ))
}

struct PixelExportParts {
    file_path: String,
    width: i64,
    height: i64,
    frame_count: i64,
    note: Option<String>,
}

// ---------------------------------------------------------------------------
// Dialogs (pixel-handlers.ts openExportFolder / pickImage)
// ---------------------------------------------------------------------------

#[tauri::command]
pub(crate) fn open_pixel_export_folder(
    app: tauri::AppHandle,
    asset_id: Value,
) -> Result<String, String> {
    use tauri_plugin_opener::OpenerExt;
    let asset_id = asset_id
        .as_str()
        .ok_or_else(|| "Invalid export folder.".to_string())?;
    if !is_uuid_like(asset_id) {
        return Err("Invalid export folder.".into());
    }
    let root = pixel_exports_dir()?;
    let target = root.join(asset_id);
    if !contained_in_root(&root, &target) {
        return Err("Invalid export folder.".into());
    }
    match app
        .opener()
        .open_path(target.display().to_string(), None::<&str>)
    {
        Ok(()) => Ok(target.display().to_string()),
        Err(_) => Ok(String::new()),
    }
}

#[tauri::command]
pub(crate) async fn pick_pixel_reference_image(
    app: tauri::AppHandle,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;

    let dialog_app = app.clone();
    let selected = tauri::async_runtime::spawn_blocking(move || {
        dialog_app
            .dialog()
            .file()
            .set_title("Import a reference image")
            .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
            .blocking_pick_file()
    })
    .await
    .map_err(|error| format!("Image picker failed: {error}"))?;

    let Some(selected) = selected else {
        return Ok(None);
    };
    let selected = selected
        .into_path()
        .map_err(|error| format!("Image picker returned an invalid path: {error}"))?;
    Ok(Some(selected.to_string_lossy().into_owned()))
}

// ---------------------------------------------------------------------------
// Unit tests for the pure helpers
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_png() -> String {
        let bytes = encode_png(&[255, 0, 0, 255], 1, 1).unwrap();
        format!("data:image/png;base64,{}", STANDARD.encode(&bytes))
    }

    #[test]
    fn pixel_ids_and_uuids_follow_the_zod_patterns() {
        // PixelIdSchema is min(1).max(64) with no charset rule.
        assert!(is_pixel_id("a1b2c3d4-e5f6-4a5b-8c9d-001122334455"));
        assert!(!is_pixel_id(&"x".repeat(65)));
        assert!(!is_pixel_id(""));
        assert!(is_uuid_like("A1B2C3D4-E5F6-4A5B-8C9D-001122334455"));
        assert!(!is_uuid_like("a1b2c3d4e5f6a5b4c3d2"));
    }

    #[test]
    fn normalize_palette_lowercases_and_dedupes() {
        let colors = vec![
            Value::String("#FFFFFF".into()),
            Value::String("#ffffff".into()),
            Value::String("#123456".into()),
        ];
        assert_eq!(
            normalize_palette(&colors).unwrap(),
            vec!["#ffffff", "#123456"]
        );
        assert_eq!(
            normalize_palette(&[]).unwrap_err(),
            "A palette needs at least one colour."
        );
        assert_eq!(
            normalize_palette(&[Value::String("nope".into())]).unwrap_err(),
            "Palette colour \"nope\" is not a hex colour."
        );
        let too_many = vec![Value::String("#000000".into()); 65];
        assert_eq!(
            normalize_palette(&too_many).unwrap_err(),
            "A palette supports at most 64 colours."
        );
    }

    #[test]
    fn unique_frame_names_get_numeric_suffixes() {
        let mut used = HashSet::new();
        assert_eq!(unique_frame_name("Idle", &mut used), "Idle");
        assert_eq!(unique_frame_name("idle", &mut used), "idle_2");
        assert_eq!(unique_frame_name("", &mut used), "frame");
        let long = "x".repeat(80);
        assert_eq!(unique_frame_name(&long, &mut used), long);
        let second = unique_frame_name(&long, &mut used);
        assert!(second.chars().count() <= 60);
        assert!(second.ends_with("_2"));
    }

    #[test]
    fn frame_ids_reuse_unused_requests() {
        let mut used = HashSet::new();
        assert_eq!(resolve_frame_id(Some(" keep-me "), &mut used), "keep-me");
        assert_eq!(resolve_frame_id(Some("keep-me"), &mut used).len(), 36);
        assert_eq!(resolve_frame_id(Some("  "), &mut used).len(), 36);
    }

    #[test]
    fn export_scale_clamps_like_electron() {
        assert_eq!(clamp_scale(&None).unwrap(), 1);
        assert_eq!(clamp_scale(&Some(4)).unwrap(), 4);
        assert_eq!(
            clamp_scale(&Some(9)).unwrap_err(),
            "Export scale must be a whole number from 1 to 8."
        );
    }

    #[test]
    fn nearest_palette_color_breaks_ties_with_the_first_entry() {
        let palette = vec!["#000000".to_string(), "#010000".to_string()];
        assert_eq!(nearest_palette_color([0, 0, 0, 255], &palette), "#000000");
        assert_eq!(nearest_palette_color([1, 0, 0, 255], &palette), "#010000");
    }

    #[test]
    fn data_urls_roundtrip_through_png_helpers() {
        let data_url = sample_png();
        let bytes = data_url_to_png(&data_url).unwrap();
        assert_eq!(&bytes[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_eq!(png_to_data_url(&bytes), data_url);
        assert_eq!(
            data_url_to_png("data:image/jpeg;base64,AAAA").unwrap_err(),
            "Frame data must be a base64 PNG data URL."
        );
    }

    #[test]
    fn frame_input_validation_mirrors_zod() {
        let valid = json!([{
            "index": 0,
            "name": "Pose",
            "durationMs": 120,
            "dataUrl": sample_png(),
        }]);
        let inputs = validated_frame_inputs(&valid).unwrap();
        assert_eq!(inputs[0].name, "Pose");

        let bad_url = json!([{
            "index": 0,
            "name": "Pose",
            "durationMs": 120,
            "dataUrl": "data:image/png;base64,not base64!",
        }]);
        assert_eq!(
            validated_frame_inputs(&bad_url).unwrap_err(),
            "Frame must be a base64 PNG."
        );

        let bad_index = json!([{
            "index": 256,
            "name": "Pose",
            "durationMs": 120,
            "dataUrl": sample_png(),
        }]);
        assert!(validated_frame_inputs(&bad_index)
            .unwrap_err()
            .starts_with(VALID_PREFIX));

        let bad_id = json!([{
            "id": "not-a-uuid",
            "index": 0,
            "name": "Pose",
            "durationMs": 120,
            "dataUrl": sample_png(),
        }]);
        assert_eq!(
            validated_frame_inputs(&bad_id).unwrap_err(),
            "Invalid pixel frame identifier."
        );
    }

    #[test]
    fn asset_paths_stay_inside_their_roots() {
        let root = PathBuf::from("C:\\userData\\pixel-assets");
        assert!(contained_in_root(&root, &asset_directory(&root, "abc")));
        assert!(!contained_in_root(&root, &PathBuf::from("C:\\other\\abc")));
        assert!(!contained_in_root(&root, &root.clone()));
    }

    #[test]
    fn color_distance_is_the_squared_rgb_distance() {
        assert_eq!(color_distance([0, 0, 0], [3, 4, 0]), 25.0);
    }
}
