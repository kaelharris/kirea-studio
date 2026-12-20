//! Characters workspace ported from Electron `characters-repo.ts`,
//! `character-storage.ts`, `dataset-builder.ts` and the character handlers in
//! `stories-handlers.ts`. DTO shapes mirror `repo-mappers.ts` exactly.

use crate::library_store::get_image_by_id_from_db;
use crate::model_vault::open_vault_db;
use crate::path_safety::strip_windows_verbatim_prefix;
use crate::resolve_legacy_user_data_dir;
use crate::settings_context;
use base64::Engine;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_CHAR_ID_SEQ: AtomicU64 = AtomicU64::new(0);

pub(crate) fn chrono_now() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".into())
}

fn hex_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seq = NEXT_CHAR_ID_SEQ.fetch_add(1, Ordering::Relaxed);
    let mixed = (nanos as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (seq.wrapping_mul(0xbf58_476d_1ce4_e5b9))
        ^ (std::process::id() as u64).wrapping_mul(0x94d0_49bb_1331_11eb);
    format!("{mixed:016x}{:08x}", (nanos >> 32) as u32 ^ (seq as u32))
}

fn parse_json_or(raw: Option<&str>, fallback: Value) -> Value {
    match raw {
        Some(text) => serde_json::from_str(text).unwrap_or(fallback),
        None => fallback,
    }
}

fn row_str(row: &rusqlite::Row<'_>, col: &str) -> rusqlite::Result<String> {
    row.get::<_, Option<String>>(col)
        .map(|v| v.unwrap_or_default())
}

fn row_opt_str(row: &rusqlite::Row<'_>, col: &str) -> rusqlite::Result<Option<String>> {
    row.get::<_, Option<String>>(col)
}

fn normalized_for_compare(path: &Path) -> String {
    strip_windows_verbatim_prefix(path.to_path_buf())
        .display()
        .to_string()
        .replace('/', "\\")
        .to_ascii_lowercase()
}

pub(crate) fn is_inside_any_root(path: &Path, roots: &[PathBuf]) -> bool {
    let candidate = normalized_for_compare(path);
    roots.iter().any(|root| {
        let root_norm = normalized_for_compare(root);
        !root_norm.is_empty() && candidate.starts_with(&root_norm)
    })
}

pub(crate) fn characters_root() -> Result<PathBuf, String> {
    Ok(resolve_legacy_user_data_dir()?.join("characters"))
}

fn validate_character_id(id: &str) -> Result<(), String> {
    let valid = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if valid {
        Ok(())
    } else {
        Err("Invalid character identifier.".into())
    }
}

fn character_dir(character_id: &str) -> Result<PathBuf, String> {
    validate_character_id(character_id)?;
    Ok(characters_root()?.join(character_id))
}

// ---------------------------------------------------------------------------
// Row mappers (mirror repo-mappers.ts)
// ---------------------------------------------------------------------------

fn map_reference_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let suggested_raw: Option<String> = row.get("suggested_tags_json")?;
    let included: Option<i64> = row.get("included_in_training")?;
    Ok(json!({
        "id": row.get::<_, String>("id")?,
        "characterId": row.get::<_, String>("character_id")?,
        "role": row.get::<_, Option<String>>("role")?.unwrap_or_else(|| "secondary".into()),
        "filePath": row.get::<_, String>("file_path")?,
        "sourcePath": row_opt_str(row, "source_path")?,
        "caption": row_str(row, "caption")?,
        "weight": row.get::<_, Option<f64>>("weight")?.unwrap_or(1.0),
        "position": row.get::<_, Option<i64>>("position")?.unwrap_or(0),
        "createdAt": row.get::<_, String>("created_at")?,
        "category": row.get::<_, Option<String>>("category")?.unwrap_or_else(|| "other".into()),
        "approvalStatus": row.get::<_, Option<String>>("approval_status")?.unwrap_or_else(|| "pending".into()),
        "associatedOutfitId": row_opt_str(row, "associated_outfit_id")?,
        "includedInTraining": included.map(|v| v != 0).unwrap_or(true),
        "width": row.get::<_, Option<i64>>("width")?,
        "height": row.get::<_, Option<i64>>("height")?,
        "aspectRatio": row_opt_str(row, "aspect_ratio")?,
        "suggestedTags": parse_json_or(suggested_raw.as_deref(), json!([])),
        "imageHash": row_opt_str(row, "image_hash")?,
    }))
}

fn map_outfit_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": row.get::<_, String>("id")?,
        "characterId": row.get::<_, String>("character_id")?,
        "name": row.get::<_, String>("name")?,
        "description": row_str(row, "description")?,
        "promptTokens": parse_json_or(row.get::<_, Option<String>>("prompt_tokens_json")?.as_deref(), json!([])),
        "isDefault": row.get::<_, Option<i64>>("is_default")?.unwrap_or(0) != 0,
        "previewImagePath": row_opt_str(row, "preview_image_path")?,
        "createdAt": row.get::<_, String>("created_at")?,
        "updatedAt": row.get::<_, String>("updated_at")?,
    }))
}

fn map_adapter_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let status: Option<String> = row.get("status")?;
    Ok(json!({
        "id": row.get::<_, String>("id")?,
        "characterId": row.get::<_, String>("character_id")?,
        "baseModelFamily": row.get::<_, String>("base_model_family")?,
        "checkpointPath": row_opt_str(row, "checkpoint_path")?,
        "checkpointName": row_opt_str(row, "checkpoint_name")?,
        "triggerToken": row.get::<_, String>("trigger_token")?,
        "fileLocation": row.get::<_, String>("file_location")?,
        "trainingConfig": parse_json_or(row.get::<_, Option<String>>("training_config_json")?.as_deref(), Value::Null),
        "datasetVersion": row_opt_str(row, "dataset_version")?,
        "rank": row.get::<_, Option<i64>>("rank")?.unwrap_or(16),
        "alpha": row.get::<_, Option<i64>>("alpha")?.unwrap_or(16),
        "recommendedStrength": row.get::<_, Option<f64>>("recommended_strength")?.unwrap_or(0.85),
        "status": status.unwrap_or_else(|| "trained".into()),
        "validationImages": parse_json_or(row.get::<_, Option<String>>("validation_images_json")?.as_deref(), json!([])),
        "createdAt": row.get::<_, String>("created_at")?,
        "updatedAt": row.get::<_, String>("updated_at")?,
    }))
}

fn map_training_job_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let status: Option<String> = row.get("status")?;
    Ok(json!({
        "id": row.get::<_, String>("id")?,
        "characterId": row.get::<_, String>("character_id")?,
        "adapterId": row_opt_str(row, "adapter_id")?,
        "baseModelFamily": row.get::<_, Option<String>>("base_model_family")?.unwrap_or_else(|| "illustrious".into()),
        "status": status.unwrap_or_else(|| "QUEUED".into()),
        "progressStep": row.get::<_, Option<i64>>("progress_step")?.unwrap_or(0),
        "progressMax": row.get::<_, Option<i64>>("progress_max")?.unwrap_or(0),
        "currentEpoch": row.get::<_, Option<i64>>("current_epoch")?.unwrap_or(0),
        "totalEpochs": row.get::<_, Option<i64>>("total_epochs")?.unwrap_or(0),
        "loss": row.get::<_, Option<f64>>("loss")?,
        "config": parse_json_or(row.get::<_, Option<String>>("config_json")?.as_deref(), json!({})),
        "errorMessage": row_opt_str(row, "error_message")?,
        "logsText": row_str(row, "logs_text")?,
        "outputAdapterPath": row_opt_str(row, "output_adapter_path")?,
        "submittedAt": row.get::<_, String>("submitted_at")?,
        "startedAt": row_opt_str(row, "started_at")?,
        "completedAt": row_opt_str(row, "completed_at")?,
    }))
}

/// Mirror of mapCharacterRow + the profile-row overrides in characters-repo.ts.
fn map_character_row(
    row: &rusqlite::Row<'_>,
    references: Vec<Value>,
    outfits: Vec<Value>,
    adapters: Vec<Value>,
) -> rusqlite::Result<Value> {
    let trigger_words = parse_json_or(
        row.get::<_, Option<String>>("trigger_words_json")?
            .as_deref(),
        json!([]),
    );
    let prompt_prefix = row_str(row, "prompt_prefix")?;
    let name = row.get::<_, String>("name")?;
    let stored_trigger = row_opt_str(row, "trigger_token")?;
    let trigger_token = match &stored_trigger {
        Some(t) if !t.is_empty() => t.clone(),
        _ => {
            let first_word = trigger_words
                .as_array()
                .and_then(|a| a.first())
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if !first_word.is_empty() {
                first_word
            } else {
                let from_prefix = prompt_prefix
                    .split(|c: char| c.is_whitespace() || c == ',')
                    .next()
                    .unwrap_or_default()
                    .to_string();
                if !from_prefix.is_empty() {
                    from_prefix
                } else {
                    format!(
                        "kirea_{}",
                        name.to_ascii_lowercase()
                            .chars()
                            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                            .collect::<String>()
                    )
                }
            }
        }
    };
    let appearance = row_str(row, "appearance")?;
    let negative_prompt = row_str(row, "negative_prompt")?;
    let canonical = row_opt_str(row, "canonical_description")?;
    let stored_neg_constraints = row_opt_str(row, "negative_constraints")?;

    let mut dna = json!({
        "triggerToken": trigger_token,
        "ageCategory": row_opt_str(row, "age_category")?.unwrap_or_else(|| "young_adult".into()),
        "species": row_opt_str(row, "species")?.unwrap_or_else(|| "human".into()),
        "hairColor": row_str(row, "hair_color")?,
        "hairStyle": row_str(row, "hair_style")?,
        "eyeColor": row_str(row, "eye_color")?,
        "skinTone": row_str(row, "skin_tone")?,
        "facialCharacteristics": row_str(row, "facial_characteristics")?,
        "distinctiveFeatures": parse_json_or(row.get::<_, Option<String>>("distinctive_features_json")?.as_deref(), json!([])),
        "bodyCharacteristics": row_str(row, "body_characteristics")?,
        "signatureAccessories": parse_json_or(row.get::<_, Option<String>>("signature_accessories_json")?.as_deref(), json!([])),
        "canonicalDescription": canonical.clone().unwrap_or_else(|| appearance.clone()),
        "fixedTraits": parse_json_or(row.get::<_, Option<String>>("fixed_traits_json")?.as_deref(), json!([])),
        "variableTraits": parse_json_or(row.get::<_, Option<String>>("variable_traits_json")?.as_deref(), json!([])),
        "preferredStyle": row_opt_str(row, "preferred_style")?.unwrap_or_else(|| "anime aesthetic".into()),
        "negativeConstraints": stored_neg_constraints.clone().unwrap_or_else(|| negative_prompt.clone()),
        "dnaLocked": row.get::<_, Option<i64>>("dna_locked")?.unwrap_or(0) != 0,
    });
    if let Some(gender) = row_opt_str(row, "gender")? {
        dna["gender"] = json!(gender);
    }
    if let Some(archetype) = row_opt_str(row, "archetype")? {
        dna["archetype"] = json!(archetype);
    }

    let knowledge = json!({
        "personality": row_str(row, "personality")?,
        "speechStyle": row_str(row, "speech_style")?,
        "background": row_str(row, "background")?,
        "history": row_str(row, "history")?,
        "relationships": parse_json_or(row.get::<_, Option<String>>("relationships_json")?.as_deref(), json!([])),
        "motivations": row_str(row, "motivations")?,
        "likes": parse_json_or(row.get::<_, Option<String>>("likes_json")?.as_deref(), json!([])),
        "dislikes": parse_json_or(row.get::<_, Option<String>>("dislikes_json")?.as_deref(), json!([])),
        "rules": parse_json_or(row.get::<_, Option<String>>("rules_json")?.as_deref(), json!([])),
        "worldbuilding": row_str(row, "worldbuilding")?,
        "dialogueExamples": parse_json_or(row.get::<_, Option<String>>("dialogue_examples_json")?.as_deref(), json!([])),
    });

    Ok(json!({
        "id": row.get::<_, String>("id")?,
        "name": name,
        "description": row_str(row, "description")?,
        "appearance": appearance,
        "clothing": row_str(row, "clothing")?,
        "promptPrefix": prompt_prefix,
        "negativePrompt": negative_prompt,
        "triggerWords": trigger_words,
        "architecture": row_opt_str(row, "architecture")?.unwrap_or_else(|| "unknown".into()),
        "checkpointPath": row_opt_str(row, "checkpoint_path")?,
        "checkpointName": row_opt_str(row, "checkpoint_name")?,
        "loraRecipeId": row_opt_str(row, "lora_recipe_id")?,
        "referenceMode": row_opt_str(row, "reference_mode")?.unwrap_or_else(|| "none".into()),
        "referenceWeight": row.get::<_, Option<f64>>("reference_weight")?.unwrap_or(0.75),
        "referenceStart": row.get::<_, Option<f64>>("reference_start")?.unwrap_or(0.0),
        "referenceEnd": row.get::<_, Option<f64>>("reference_end")?.unwrap_or(1.0),
        "tags": parse_json_or(row.get::<_, Option<String>>("tags_json")?.as_deref(), json!([])),
        "favorite": row.get::<_, Option<i64>>("favorite")?.unwrap_or(0) != 0,
        "usageCount": row.get::<_, Option<i64>>("usage_count")?.unwrap_or(0),
        "lastUsedAt": row_opt_str(row, "last_used_at")?,
        "createdAt": row.get::<_, String>("created_at")?,
        "updatedAt": row.get::<_, String>("updated_at")?,
        "references": references,
        "dna": dna,
        "outfits": outfits,
        "adapters": adapters,
        "knowledge": knowledge,
        "activeAdapterId": row_opt_str(row, "active_adapter_id")?,
        "activeOutfitId": row_opt_str(row, "active_outfit_id")?,
    }))
}

fn load_all_characters(connection: &Connection) -> Result<Vec<Value>, String> {
    let ids: Vec<String> = {
        let mut stmt = connection
            .prepare("SELECT id FROM characters ORDER BY favorite DESC, updated_at DESC")
            .map_err(|e| format!("Could not query characters: {e}"))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>("id"))
            .map_err(|e| format!("Could not query characters: {e}"))?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row.map_err(|e| format!("Could not read character id: {e}"))?);
        }
        ids
    };
    let mut profiles = Vec::new();
    for id in ids {
        if let Some(profile) = get_character_from_db(connection, &id)? {
            profiles.push(profile);
        }
    }
    Ok(profiles)
}

pub(crate) fn get_character_from_db(
    connection: &Connection,
    id: &str,
) -> Result<Option<Value>, String> {
    let mut refs = Vec::new();
    {
        let mut stmt = connection
            .prepare(
                "SELECT * FROM character_references WHERE character_id = ?1 ORDER BY position ASC",
            )
            .map_err(|e| format!("Could not query references: {e}"))?;
        let rows = stmt
            .query_map(params![id], map_reference_row)
            .map_err(|e| format!("Could not query references: {e}"))?;
        for row in rows {
            refs.push(row.map_err(|e| format!("Could not map reference: {e}"))?);
        }
    }
    let mut outfits = Vec::new();
    {
        let mut stmt = connection
            .prepare("SELECT * FROM character_outfits WHERE character_id = ?1 ORDER BY is_default DESC, created_at ASC")
            .map_err(|e| format!("Could not query outfits: {e}"))?;
        let rows = stmt
            .query_map(params![id], map_outfit_row)
            .map_err(|e| format!("Could not query outfits: {e}"))?;
        for row in rows {
            outfits.push(row.map_err(|e| format!("Could not map outfit: {e}"))?);
        }
    }
    let mut adapters = Vec::new();
    {
        let mut stmt = connection
            .prepare(
                "SELECT * FROM character_adapters WHERE character_id = ?1 ORDER BY created_at DESC",
            )
            .map_err(|e| format!("Could not query adapters: {e}"))?;
        let rows = stmt
            .query_map(params![id], map_adapter_row)
            .map_err(|e| format!("Could not query adapters: {e}"))?;
        for row in rows {
            adapters.push(row.map_err(|e| format!("Could not map adapter: {e}"))?);
        }
    }
    connection
        .query_row(
            "SELECT * FROM characters WHERE id = ?1",
            params![id],
            |row| map_character_row(row, refs, outfits, adapters),
        )
        .optional()
        .map_err(|e| format!("Could not read character: {e}"))
}

// ---------------------------------------------------------------------------
// Value extraction helpers for saveCharacter merge
// ---------------------------------------------------------------------------

fn obj_get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_object().and_then(|o| o.get(key))
}

fn v_string(value: &Value, key: &str) -> Option<String> {
    obj_get(value, key)
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn v_bool(value: &Value, key: &str) -> Option<bool> {
    obj_get(value, key).and_then(Value::as_bool)
}

fn v_f64(value: &Value, key: &str) -> Option<f64> {
    obj_get(value, key).and_then(Value::as_f64)
}

fn v_json_string(value: &Value, key: &str) -> String {
    match obj_get(value, key) {
        Some(v) if !v.is_null() => serde_json::to_string(v).unwrap_or_else(|_| "[]".into()),
        _ => "[]".into(),
    }
}

fn overlay_object(base: &Value, patch: Option<&Value>) -> Value {
    let mut merged = base.as_object().cloned().unwrap_or_default();
    if let Some(patch_obj) = patch.and_then(Value::as_object) {
        for (key, val) in patch_obj {
            merged.insert(key.clone(), val.clone());
        }
    }
    Value::Object(merged)
}

fn save_character_inner(connection: &mut Connection, input: &Value) -> Result<Value, String> {
    let input_obj = input
        .as_object()
        .ok_or_else(|| "Character input must be an object.".to_string())?;
    let id = v_string(input, "id").unwrap_or_else(hex_id);
    validate_character_id(&id)?;

    let existing_row: Option<Value> = {
        let mut stmt = connection
            .prepare("SELECT * FROM characters WHERE id = ?1")
            .map_err(|e| e.to_string())?;
        stmt.query_row(params![id], |row| {
            map_character_row(row, vec![], vec![], vec![])
        })
        .optional()
        .map_err(|e| e.to_string())?
    };
    let (usage_count, last_used_at, created_at_existing) = match &existing_row {
        Some(current) => (
            current["usageCount"].as_i64().unwrap_or(0),
            current["lastUsedAt"].as_str().map(str::to_string),
            current["createdAt"].as_str().map(str::to_string),
        ),
        None => (0, None, None),
    };

    let mut merged: Map<String, Value> = existing_row
        .as_ref()
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (key, val) in input_obj {
        merged.insert(key.clone(), val.clone());
    }
    let merged = Value::Object(merged);
    let name = v_string(&merged, "name").unwrap_or_default();
    if name.trim().is_empty() {
        return Err("Character name is required.".into());
    }
    let name = name.trim().to_string();

    let current_dna = existing_row
        .as_ref()
        .and_then(|c| obj_get(c, "dna").cloned())
        .unwrap_or_else(|| json!({}));
    let current_knowledge = existing_row
        .as_ref()
        .and_then(|c| obj_get(c, "knowledge").cloned())
        .unwrap_or_else(|| json!({}));
    let dna = if matches!(obj_get(input, "dna"), Some(Value::Object(_))) {
        overlay_object(&current_dna, obj_get(input, "dna"))
    } else {
        current_dna
    };
    let knowledge = if matches!(obj_get(input, "knowledge"), Some(Value::Object(_))) {
        overlay_object(&current_knowledge, obj_get(input, "knowledge"))
    } else {
        current_knowledge
    };

    let now = chrono_now();
    let trigger_words_first = obj_get(&merged, "triggerWords")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let slug = format!(
        "kirea_{}",
        name.to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect::<String>()
    );
    let trigger_token = v_string(&dna, "triggerToken").unwrap_or_else(|| {
        if !trigger_words_first.is_empty() {
            trigger_words_first.clone()
        } else {
            slug.clone()
        }
    });

    let inapplicable = |key: &str, fallback: &str| -> String {
        v_string(&merged, key).unwrap_or_else(|| fallback.to_string())
    };
    let dna_str =
        |key: &str, fallback: String| -> String { v_string(&dna, key).unwrap_or(fallback) };

    let tx = connection
        .transaction()
        .map_err(|e| format!("Could not begin character transaction: {e}"))?;
    tx.execute(
        "INSERT INTO characters (
           id, name, description, appearance, clothing, prompt_prefix, negative_prompt,
           trigger_words_json, architecture, checkpoint_path, checkpoint_name,
           lora_recipe_id, reference_mode, reference_weight, reference_start,
           reference_end, tags_json, favorite, usage_count, last_used_at,
           created_at, updated_at,
           trigger_token, gender, age_category, species, archetype, hair_color, hair_style,
           eye_color, skin_tone, facial_characteristics, distinctive_features_json,
           body_characteristics, signature_accessories_json, canonical_description,
           fixed_traits_json, variable_traits_json, preferred_style, negative_constraints,
           personality, speech_style, background, history, relationships_json,
           motivations, likes_json, dislikes_json, rules_json, worldbuilding,
           dialogue_examples_json, dna_locked, active_adapter_id, active_outfit_id
         ) VALUES (
           ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22,
           ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36, ?37, ?38, ?39, ?40,
           ?41, ?42, ?43, ?44, ?45, ?46, ?47, ?48, ?49, ?50, ?51, ?52, ?53, ?54
         )
         ON CONFLICT(id) DO UPDATE SET
           name = excluded.name, description = excluded.description,
           appearance = excluded.appearance, clothing = excluded.clothing,
           prompt_prefix = excluded.prompt_prefix, negative_prompt = excluded.negative_prompt,
           trigger_words_json = excluded.trigger_words_json, architecture = excluded.architecture,
           checkpoint_path = excluded.checkpoint_path, checkpoint_name = excluded.checkpoint_name,
           lora_recipe_id = excluded.lora_recipe_id, reference_mode = excluded.reference_mode,
           reference_weight = excluded.reference_weight, reference_start = excluded.reference_start,
           reference_end = excluded.reference_end, tags_json = excluded.tags_json,
           favorite = excluded.favorite, updated_at = excluded.updated_at,
           trigger_token = excluded.trigger_token, gender = excluded.gender,
           age_category = excluded.age_category, species = excluded.species,
           archetype = excluded.archetype, hair_color = excluded.hair_color,
           hair_style = excluded.hair_style, eye_color = excluded.eye_color,
           skin_tone = excluded.skin_tone, facial_characteristics = excluded.facial_characteristics,
           distinctive_features_json = excluded.distinctive_features_json,
           body_characteristics = excluded.body_characteristics,
           signature_accessories_json = excluded.signature_accessories_json,
           canonical_description = excluded.canonical_description,
           fixed_traits_json = excluded.fixed_traits_json, variable_traits_json = excluded.variable_traits_json,
           preferred_style = excluded.preferred_style, negative_constraints = excluded.negative_constraints,
           personality = excluded.personality, speech_style = excluded.speech_style,
           background = excluded.background, history = excluded.history,
           relationships_json = excluded.relationships_json, motivations = excluded.motivations,
           likes_json = excluded.likes_json, dislikes_json = excluded.dislikes_json,
           rules_json = excluded.rules_json, worldbuilding = excluded.worldbuilding,
           dialogue_examples_json = excluded.dialogue_examples_json,
           dna_locked = excluded.dna_locked, active_adapter_id = excluded.active_adapter_id,
           active_outfit_id = excluded.active_outfit_id",
        params![
            id,
            name,
            inapplicable("description", ""),
            inapplicable("appearance", ""),
            inapplicable("clothing", ""),
            inapplicable("promptPrefix", ""),
            inapplicable("negativePrompt", ""),
            v_json_string(&merged, "triggerWords"),
            inapplicable("architecture", "unknown"),
            v_string(&merged, "checkpointPath"),
            v_string(&merged, "checkpointName"),
            v_string(&merged, "loraRecipeId"),
            inapplicable("referenceMode", "none"),
            v_f64(&merged, "referenceWeight").unwrap_or(0.75),
            v_f64(&merged, "referenceStart").unwrap_or(0.0),
            v_f64(&merged, "referenceEnd").unwrap_or(1.0),
            v_json_string(&merged, "tags"),
            if v_bool(&merged, "favorite") == Some(true) { 1 } else { 0 },
            usage_count,
            last_used_at,
            created_at_existing.unwrap_or_else(|| now.clone()),
            now,
            trigger_token,
            v_string(&dna, "gender"),
            dna_str("ageCategory", "young_adult".into()),
            dna_str("species", "human".into()),
            v_string(&dna, "archetype"),
            dna_str("hairColor", String::new()),
            dna_str("hairStyle", String::new()),
            dna_str("eyeColor", String::new()),
            dna_str("skinTone", String::new()),
            dna_str("facialCharacteristics", String::new()),
            v_json_string(&dna, "distinctiveFeatures"),
            dna_str("bodyCharacteristics", String::new()),
            v_json_string(&dna, "signatureAccessories"),
            dna_str("canonicalDescription", inapplicable("appearance", "")),
            v_json_string(&dna, "fixedTraits"),
            v_json_string(&dna, "variableTraits"),
            dna_str("preferredStyle", "anime aesthetic".into()),
            dna_str("negativeConstraints", inapplicable("negativePrompt", "")),
            v_string(&knowledge, "personality").unwrap_or_default(),
            v_string(&knowledge, "speechStyle").unwrap_or_default(),
            v_string(&knowledge, "background").unwrap_or_default(),
            v_string(&knowledge, "history").unwrap_or_default(),
            v_json_string(&knowledge, "relationships"),
            v_string(&knowledge, "motivations").unwrap_or_default(),
            v_json_string(&knowledge, "likes"),
            v_json_string(&knowledge, "dislikes"),
            v_json_string(&knowledge, "rules"),
            v_string(&knowledge, "worldbuilding").unwrap_or_default(),
            v_json_string(&knowledge, "dialogueExamples"),
            if v_bool(&dna, "dnaLocked") == Some(true) { 1 } else { 0 },
            v_string(&merged, "activeAdapterId"),
            v_string(&merged, "activeOutfitId"),
        ],
    )
    .map_err(|e| format!("Could not save character: {e}"))?;

    if let Some(refs) = obj_get(input, "references").and_then(Value::as_array) {
        if !refs.is_empty() {
            let desired_primary = refs.iter().any(|r| r["role"].as_str() == Some("primary"));
            if desired_primary {
                tx.execute(
                    "UPDATE character_references SET role = 'secondary' WHERE character_id = ?1 AND role = 'primary'",
                    params![id],
                )
                .map_err(|e| format!("Could not demote primary reference: {e}"))?;
            }
            let mut primary_assigned = false;
            for reference in refs {
                let ref_id = reference["id"].as_str().unwrap_or_default();
                if ref_id.is_empty() {
                    continue;
                }
                let requested_role = reference["role"].as_str().unwrap_or("secondary");
                let role = if requested_role == "primary" && !primary_assigned {
                    "primary"
                } else if requested_role == "primary" {
                    "secondary"
                } else {
                    requested_role
                };
                if role == "primary" {
                    primary_assigned = true;
                }
                tx.execute(
                    "UPDATE character_references SET role = ?1, caption = ?2, weight = ?3,
                       category = COALESCE(?4, category), approval_status = COALESCE(?5, approval_status),
                       associated_outfit_id = ?6, included_in_training = COALESCE(?7, included_in_training)
                     WHERE id = ?8 AND character_id = ?9",
                    params![
                        role,
                        reference["caption"].as_str().unwrap_or(""),
                        reference["weight"].as_f64().unwrap_or(1.0),
                        reference["category"].as_str(),
                        reference["approvalStatus"].as_str(),
                        reference["associatedOutfitId"].as_str(),
                        reference["includedInTraining"].as_bool().map(|b| if b { 1 } else { 0 }),
                        ref_id,
                        id,
                    ],
                )
                .map_err(|e| format!("Could not update character reference patch: {e}"))?;
            }
        }
    }

    tx.commit()
        .map_err(|e| format!("Could not commit character: {e}"))?;
    get_character_from_db(connection, &id)?
        .ok_or_else(|| format!("Failed to persist character {id}"))
}

fn add_reference_inner(connection: &mut Connection, input: &Value) -> Result<Value, String> {
    let character_id =
        v_string(input, "characterId").ok_or_else(|| "Character ID is required.".to_string())?;
    if get_character_from_db(connection, &character_id)?.is_none() {
        return Err(format!("Unknown character id: {character_id}"));
    }
    let file_path = v_string(input, "filePath")
        .ok_or_else(|| "Reference file path is required.".to_string())?;
    let id = hex_id();
    let now = chrono_now();
    let role = v_string(input, "role").unwrap_or_else(|| "secondary".into());
    let category = v_string(input, "category").unwrap_or_else(|| {
        if role == "primary" {
            "canonical_face".into()
        } else {
            "other".into()
        }
    });
    let approval = v_string(input, "approvalStatus").unwrap_or_else(|| {
        if role == "primary" {
            "approved".into()
        } else {
            "pending".into()
        }
    });
    let next_position: i64 = connection
        .query_row(
            "SELECT COALESCE(MAX(position), -1) + 1 FROM character_references WHERE character_id = ?1",
            params![character_id],
            |row| row.get(0),
        )
        .map_err(|e| format!("Could not compute reference position: {e}"))?;

    let tx = connection
        .transaction()
        .map_err(|e| format!("Could not begin reference transaction: {e}"))?;
    if role == "primary" {
        tx.execute(
            "UPDATE character_references SET role = 'secondary' WHERE character_id = ?1 AND role = 'primary'",
            params![character_id],
        )
        .map_err(|e| format!("Could not demote primary reference: {e}"))?;
    }
    tx.execute(
        "INSERT INTO character_references (
           id, character_id, role, file_path, source_path, caption, weight, position, created_at,
           category, approval_status, associated_outfit_id, included_in_training,
           width, height, aspect_ratio, suggested_tags_json, image_hash
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
        params![
            id,
            character_id,
            role,
            file_path,
            v_string(input, "sourcePath"),
            v_string(input, "caption").unwrap_or_default(),
            input["weight"].as_f64().unwrap_or(1.0),
            next_position,
            now,
            category,
            approval,
            v_string(input, "associatedOutfitId"),
            if input["includedInTraining"].as_bool() == Some(false) { 0 } else { 1 },
            input["width"].as_i64(),
            input["height"].as_i64(),
            v_string(input, "aspectRatio"),
            v_json_string(input, "suggestedTags"),
            v_string(input, "imageHash"),
        ],
    )
    .map_err(|e| format!("Could not insert character reference: {e}"))?;
    tx.execute(
        "UPDATE characters SET updated_at = ?1 WHERE id = ?2",
        params![now, character_id],
    )
    .map_err(|e| format!("Could not touch character: {e}"))?;
    tx.commit()
        .map_err(|e| format!("Could not commit reference: {e}"))?;

    connection
        .query_row(
            "SELECT * FROM character_references WHERE id = ?1",
            params![id],
            map_reference_row,
        )
        .map_err(|e| format!("Could not read inserted reference: {e}"))
}

fn update_reference_inner(
    connection: &mut Connection,
    character_id: &str,
    reference_id: &str,
    patch: &Value,
) -> Result<Option<Value>, String> {
    let existing = connection
        .query_row(
            "SELECT * FROM character_references WHERE id = ?1 AND character_id = ?2",
            params![reference_id, character_id],
            map_reference_row,
        )
        .optional()
        .map_err(|e| format!("Could not read reference: {e}"))?;
    let Some(existing) = existing else {
        return Ok(None);
    };
    let now = chrono_now();
    let tx = connection
        .transaction()
        .map_err(|e| format!("Could not begin reference update: {e}"))?;
    if patch["role"].as_str() == Some("primary") {
        tx.execute(
            "UPDATE character_references SET role = 'secondary' WHERE character_id = ?1 AND role = 'primary' AND id != ?2",
            params![character_id, reference_id],
        )
        .map_err(|e| format!("Could not demote primary reference: {e}"))?;
    }
    let merged = |key: &str, fallback: Value| -> Value {
        if patch.as_object().is_some_and(|o| o.contains_key(key)) {
            patch[key].clone()
        } else {
            fallback
        }
    };
    tx.execute(
        "UPDATE character_references SET role = ?1, caption = ?2, weight = ?3, category = ?4,
           approval_status = ?5, associated_outfit_id = ?6, included_in_training = ?7,
           suggested_tags_json = ?8, image_hash = ?9
         WHERE id = ?10 AND character_id = ?11",
        params![
            merged("role", existing["role"].clone())
                .as_str()
                .unwrap_or("secondary")
                .to_string(),
            merged("caption", existing["caption"].clone())
                .as_str()
                .unwrap_or_default()
                .to_string(),
            merged("weight", existing["weight"].clone())
                .as_f64()
                .unwrap_or(1.0),
            merged("category", existing["category"].clone())
                .as_str()
                .unwrap_or("other")
                .to_string(),
            merged("approvalStatus", existing["approvalStatus"].clone())
                .as_str()
                .unwrap_or("pending")
                .to_string(),
            merged("associatedOutfitId", existing["associatedOutfitId"].clone())
                .as_str()
                .map(str::to_string),
            if patch
                .as_object()
                .is_some_and(|o| o.contains_key("includedInTraining"))
            {
                if patch["includedInTraining"].as_bool() == Some(true) {
                    1
                } else {
                    0
                }
            } else if existing["includedInTraining"].as_bool() == Some(true) {
                1
            } else {
                0
            },
            serde_json::to_string(&merged("suggestedTags", existing["suggestedTags"].clone()))
                .unwrap_or_else(|_| "[]".into()),
            merged("imageHash", existing["imageHash"].clone())
                .as_str()
                .map(str::to_string),
            reference_id,
            character_id,
        ],
    )
    .map_err(|e| format!("Could not update reference: {e}"))?;
    tx.execute(
        "UPDATE characters SET updated_at = ?1 WHERE id = ?2",
        params![now, character_id],
    )
    .map_err(|e| format!("Could not touch character: {e}"))?;
    tx.commit()
        .map_err(|e| format!("Could not commit reference update: {e}"))?;
    Ok(Some(
        connection
            .query_row(
                "SELECT * FROM character_references WHERE id = ?1",
                params![reference_id],
                map_reference_row,
            )
            .map_err(|e| format!("Could not read updated reference: {e}"))?,
    ))
}

fn remove_reference_inner(
    connection: &mut Connection,
    character_id: &str,
    reference_id: &str,
) -> Result<Option<Value>, String> {
    let existing = connection
        .query_row(
            "SELECT * FROM character_references WHERE id = ?1 AND character_id = ?2",
            params![reference_id, character_id],
            map_reference_row,
        )
        .optional()
        .map_err(|e| format!("Could not read reference: {e}"))?;
    let Some(existing) = existing else {
        return Ok(None);
    };
    let now = chrono_now();
    let tx = connection
        .transaction()
        .map_err(|e| format!("Could not begin reference removal: {e}"))?;
    tx.execute(
        "DELETE FROM character_references WHERE id = ?1 AND character_id = ?2",
        params![reference_id, character_id],
    )
    .map_err(|e| format!("Could not delete reference: {e}"))?;
    tx.execute(
        "UPDATE characters SET updated_at = ?1 WHERE id = ?2",
        params![now, character_id],
    )
    .map_err(|e| format!("Could not touch character: {e}"))?;
    tx.commit()
        .map_err(|e| format!("Could not commit reference removal: {e}"))?;
    Ok(Some(existing))
}

// ---------------------------------------------------------------------------
// CharacterStorage port (image crate replaces sharp)
// ---------------------------------------------------------------------------

struct ImportedReference {
    file_path: String,
    width: Option<i64>,
    height: Option<i64>,
    aspect_ratio: Option<String>,
}

fn thumbnail_file_path(file_path: &Path) -> PathBuf {
    let stem = file_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("reference");
    file_path.with_file_name(format!("{stem}.thumb.webp"))
}

fn image_dimensions(path: &Path) -> Option<(u32, u32)> {
    image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

fn write_thumbnail(file_path: &Path) -> Result<(), String> {
    let img = image::ImageReader::open(file_path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| e.to_string())?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return Err("Empty image.".into());
    }
    let scale = (480.0_f64 / w as f64).min(480.0_f64 / h as f64).min(1.0);
    let new_w = ((w as f64 * scale).round() as u32).max(1);
    let new_h = ((h as f64 * scale).round() as u32).max(1);
    let thumb = img.resize_exact(new_w, new_h, image::imageops::FilterType::Triangle);
    let target = thumbnail_file_path(file_path);
    let mut bytes: Vec<u8> = Vec::new();
    thumb
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::WebP)
        .map_err(|e| e.to_string())?;
    fs::write(&target, bytes).map_err(|e| e.to_string())
}

fn import_reference_file(
    character_id: &str,
    source_path: &str,
) -> Result<ImportedReference, String> {
    let source = Path::new(source_path);
    let ext = source
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
        return Err("Character references must be PNG, JPEG, or WebP images.".into());
    }
    let meta = fs::metadata(source)
        .map_err(|_| "Selected reference image was not found on disk.".to_string())?;
    if !meta.is_file() {
        return Err("Selected reference is not a file.".into());
    }
    if meta.len() == 0 || meta.len() > 64 * 1024 * 1024 {
        return Err("Reference image must be larger than 0 bytes and under 64 MB.".into());
    }
    let reference_id = format!("ref_{}", &hex_id()[..12]);
    let dir = character_dir(character_id)?;
    fs::create_dir_all(&dir).map_err(|e| format!("Could not create character folder: {e}"))?;
    let destination = dir.join(format!("{reference_id}.{ext}"));
    fs::copy(source, &destination).map_err(|e| format!("Could not copy reference image: {e}"))?;

    let (width, height, aspect_ratio) = match image_dimensions(&destination) {
        Some((w, h)) => (Some(w as i64), Some(h as i64), Some(format!("{w}:{h}"))),
        None => (None, None, None),
    };
    if width.is_some() {
        let _ = write_thumbnail(&destination);
    }
    Ok(ImportedReference {
        file_path: destination.display().to_string(),
        width,
        height,
        aspect_ratio,
    })
}

fn crop_reference_file(
    character_id: &str,
    source_path: &str,
    crop: &Value,
) -> Result<ImportedReference, String> {
    let source = Path::new(source_path);
    if !source.exists() {
        return Err("Source image for cropping was not found.".into());
    }
    let image = image::ImageReader::open(source)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| e.to_string())?;
    let left = crop["left"].as_f64().unwrap_or(0.0).round().max(0.0) as u32;
    let top = crop["top"].as_f64().unwrap_or(0.0).round().max(0.0) as u32;
    let width = crop["width"].as_f64().unwrap_or(16.0).round().max(16.0) as u32;
    let height = crop["height"].as_f64().unwrap_or(16.0).round().max(16.0) as u32;
    if left >= image.width()
        || top >= image.height()
        || left.saturating_add(width) > image.width()
        || top.saturating_add(height) > image.height()
    {
        return Err("Crop region is outside the source image.".into());
    }
    let cropped = image.crop_imm(left, top, width, height);
    let reference_id = format!("ref_crop_{}", &hex_id()[..10]);
    let dir = character_dir(character_id)?;
    fs::create_dir_all(&dir).map_err(|e| format!("Could not create character folder: {e}"))?;
    let destination = dir.join(format!("{reference_id}.png"));
    cropped
        .save(&destination)
        .map_err(|e| format!("Could not save cropped reference: {e}"))?;
    let _ = write_thumbnail(&destination);
    Ok(ImportedReference {
        file_path: destination.display().to_string(),
        width: Some(width as i64),
        height: Some(height as i64),
        aspect_ratio: Some(format!("{width}:{height}")),
    })
}

fn read_preview_data_url(file_path: &str) -> Result<Option<String>, String> {
    let resolved = Path::new(file_path);
    let root = characters_root()?;
    if !is_inside_any_root(resolved, std::slice::from_ref(&root)) {
        return Ok(None);
    }
    if !resolved.exists() {
        return Ok(None);
    }
    let thumb = thumbnail_file_path(resolved);
    if !thumb.exists() {
        let _ = write_thumbnail(resolved);
    }
    let target = if thumb.exists() {
        thumb
    } else {
        resolved.to_path_buf()
    };
    match fs::read(&target) {
        Ok(bytes) => Ok(Some(format!(
            "data:image/webp;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ))),
        Err(_) => Ok(None),
    }
}

fn remove_reference_file(file_path: &str) -> bool {
    let resolved = Path::new(file_path);
    let root = match characters_root() {
        Ok(r) => r,
        Err(_) => return false,
    };
    if !is_inside_any_root(resolved, std::slice::from_ref(&root)) {
        return false;
    }
    let mut removed = false;
    for target in [resolved.to_path_buf(), thumbnail_file_path(resolved)] {
        if target.exists() && fs::remove_file(&target).is_ok() {
            removed = true;
        }
    }
    removed
}

fn remove_character_files(character_id: &str) -> Result<(), String> {
    let dir = character_dir(character_id)?;
    let root = characters_root()?;
    if !is_inside_any_root(&dir, std::slice::from_ref(&root)) || !dir.exists() {
        return Ok(());
    }
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

fn cover_reference(profile: &Value) -> Option<Value> {
    let refs = profile["references"].as_array()?;
    refs.iter()
        .find(|r| r["role"].as_str() == Some("primary"))
        .or_else(|| refs.iter().find(|r| r["role"].as_str() == Some("outfit")))
        .or_else(|| {
            refs.iter()
                .find(|r| r["category"].as_str() == Some("canonical_face"))
        })
        .or_else(|| refs.first())
        .cloned()
}

// ---------------------------------------------------------------------------
// DatasetBuilder port
// ---------------------------------------------------------------------------

fn generate_caption(
    character: &Value,
    reference: &Value,
    outfit_name: Option<&str>,
) -> (String, Vec<String>, Vec<String>, Vec<String>) {
    let dna = obj_get(character, "dna")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let trigger_words = character["triggerWords"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let trigger_token = v_string(&dna, "triggerToken")
        .filter(|s| !s.is_empty())
        .or_else(|| {
            trigger_words
                .first()
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| {
            format!(
                "kirea_{}",
                character["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_ascii_lowercase()
                    .replace(|c: char| !c.is_ascii_alphanumeric(), "_")
            )
        });

    let mut identity = vec![trigger_token];
    if let Some(v) = v_string(&dna, "hairColor") {
        if !v.is_empty() {
            identity.push(format!("{v} hair"));
        }
    }
    if let Some(v) = v_string(&dna, "hairStyle") {
        if !v.is_empty() {
            identity.push(v);
        }
    }
    if let Some(v) = v_string(&dna, "eyeColor") {
        if !v.is_empty() {
            identity.push(format!("{v} eyes"));
        }
    }
    if let Some(v) = v_string(&dna, "skinTone") {
        if !v.is_empty() {
            identity.push(format!("{v} skin"));
        }
    }
    if let Some(v) = v_string(&dna, "species") {
        if !v.is_empty() && !v.eq_ignore_ascii_case("human") {
            identity.push(v);
        }
    }
    if let Some(features) = dna["distinctiveFeatures"].as_array() {
        for feat in features {
            if let Some(s) = feat.as_str() {
                if !s.trim().is_empty() {
                    identity.push(s.trim().to_string());
                }
            }
        }
    }

    let mut clothing: Vec<String> = Vec::new();
    if let Some(name) = outfit_name {
        clothing.push(name.to_string());
    } else if let Some(c) = v_string(character, "clothing") {
        if !c.is_empty() {
            clothing.push(c);
        }
    }
    if let Some(accs) = dna["signatureAccessories"].as_array() {
        for acc in accs {
            if let Some(s) = acc.as_str() {
                if !s.trim().is_empty() {
                    clothing.push(s.trim().to_string());
                }
            }
        }
    }

    let mut environment: Vec<String> = Vec::new();
    match reference["category"].as_str().unwrap_or("other") {
        "canonical_face" | "front_view" => {
            environment.push("front view".into());
            environment.push("close-up portrait".into());
        }
        "three_quarter" => {
            environment.push("three-quarter view".into());
            environment.push("upper body".into());
        }
        "side_profile" => environment.push("side profile".into()),
        "full_body" => {
            environment.push("full body".into());
            environment.push("standing".into());
        }
        "expression" => environment.push("expressive portrait".into()),
        "pose" => environment.push("dynamic pose".into()),
        "clothing_variant" => environment.push("outfit showcase".into()),
        _ => {}
    }
    if let Some(caption) = reference["caption"].as_str() {
        if !caption.trim().is_empty() {
            environment.push(caption.trim().to_string());
        }
    }
    if let Some(tags) = reference["suggestedTags"].as_array() {
        for tag in tags {
            if tag["approvalStatus"].as_str() != Some("approved") {
                continue;
            }
            let text = tag["tag"].as_str().unwrap_or_default().trim();
            if text.is_empty() {
                continue;
            }
            match tag["category"].as_str().unwrap_or("other") {
                "identity" => identity.push(text.to_string()),
                "clothing" => clothing.push(text.to_string()),
                "pose_expression" | "environment" => environment.push(text.to_string()),
                _ => {}
            }
        }
    }

    let mut seen: HashSet<String> = HashSet::new();
    let mut deduped: Vec<String> = Vec::new();
    for token in identity
        .iter()
        .chain(clothing.iter())
        .chain(environment.iter())
    {
        let normalized = token.trim().to_ascii_lowercase();
        if normalized.is_empty() || !seen.insert(normalized) {
            continue;
        }
        deduped.push(token.trim().to_string());
    }
    (deduped.join(", "), identity, clothing, environment)
}

pub(crate) fn build_dataset_items(character: &Value, filter_approved_only: bool) -> Vec<Value> {
    let outfits: std::collections::HashMap<String, String> = character["outfits"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|o| {
                    Some((
                        o["id"].as_str()?.to_string(),
                        o["name"].as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let empty_refs: Vec<Value> = Vec::new();
    let refs = character["references"].as_array().unwrap_or(&empty_refs);

    let dna_trigger = obj_get(character, "dna")
        .and_then(|d| d.get("triggerToken"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let first_trigger_word = character["triggerWords"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let char_name = character["name"].as_str().unwrap_or_default();

    refs.iter()
        .filter(|reference| {
            if reference["includedInTraining"].as_bool() == Some(false) {
                return false;
            }
            let approval = reference["approvalStatus"].as_str().unwrap_or("pending");
            if approval == "rejected" {
                return false;
            }
            if filter_approved_only && approval != "approved" {
                return false;
            }
            true
        })
        .map(|reference| {
            let outfit_name = reference["associatedOutfitId"]
                .as_str()
                .and_then(|id| outfits.get(id))
                .map(|s| s.as_str());
            let (full_caption, identity, clothing, environment) =
                generate_caption(character, reference, outfit_name);
            let ref_caption = reference["caption"].as_str().unwrap_or_default().trim();
            let caption = if !ref_caption.is_empty() {
                let trigger = if !dna_trigger.is_empty() {
                    dna_trigger.clone()
                } else if !first_trigger_word.is_empty() {
                    first_trigger_word.clone()
                } else {
                    char_name.to_string()
                };
                format!("{trigger}, {ref_caption}")
            } else {
                full_caption
            };
            let approval = reference["approvalStatus"].as_str().unwrap_or("pending");
            json!({
                "referenceId": reference["id"],
                "filePath": reference["filePath"],
                "caption": caption,
                "identityTokens": identity,
                "clothingTokens": clothing,
                "environmentTokens": environment,
                "category": reference["category"].as_str().unwrap_or("other"),
                "width": reference["width"].clone(),
                "height": reference["height"].clone(),
                "aspectRatio": reference["aspectRatio"].clone(),
                "selected": approval == "approved" || approval == "pending",
            })
        })
        .collect()
}

fn validate_dataset(items: &[Value]) -> Value {
    let selected: Vec<&Value> = items
        .iter()
        .filter(|i| i["selected"].as_bool() == Some(true))
        .collect();
    let mut categories: serde_json::Map<String, Value> = serde_json::Map::new();
    let mut aspects: serde_json::Map<String, Value> = serde_json::Map::new();
    let mut captions_count = 0_i64;
    for item in &selected {
        let category = item["category"].as_str().unwrap_or("other");
        let entry = categories.entry(category.to_string()).or_insert(json!(0));
        *entry = json!(entry.as_i64().unwrap_or(0) + 1);
        let ar = item["aspectRatio"]
            .as_str()
            .map(str::to_string)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                let w = item["width"].as_i64().unwrap_or(0);
                let h = item["height"].as_i64().unwrap_or(0);
                if w > 0 && h > 0 {
                    format!("{w}:{h}")
                } else {
                    "unknown".into()
                }
            });
        let entry = aspects.entry(ar).or_insert(json!(0));
        *entry = json!(entry.as_i64().unwrap_or(0) + 1);
        if item["caption"]
            .as_str()
            .map(str::trim)
            .unwrap_or_default()
            .len()
            > 5
        {
            captions_count += 1;
        }
    }
    let selected_images = selected.len() as i64;
    let coverage = if selected_images > 0 {
        (captions_count as f64 / selected_images as f64 * 100.0).round() as i64
    } else {
        0
    };
    let mut duplicates = Vec::new();
    for i in 0..selected.len() {
        for j in (i + 1)..selected.len() {
            let a = selected[i];
            let b = selected[j];
            let fa = a["filePath"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_lowercase();
            let fb = b["filePath"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_lowercase();
            if !fa.is_empty() && fa == fb {
                duplicates.push(json!({
                    "idA": a["referenceId"],
                    "idB": b["referenceId"],
                    "reason": "Identical file path"
                }));
            }
        }
    }
    let mut warnings = Vec::new();
    let mut suggestions = Vec::new();
    if selected_images < 4 {
        warnings.push(format!(
            "Dataset contains only {selected_images} image(s). Recommended minimum is 6-15 curated references."
        ));
    }
    if coverage < 80 {
        warnings.push(format!(
            "Only {coverage}% of images have descriptive captions."
        ));
    }
    let has_face =
        categories.get("canonical_face").is_some() || categories.get("front_view").is_some();
    if !has_face {
        suggestions.push(
            "Adding a clear front-facing portrait will significantly stabilize facial likeness."
                .to_string(),
        );
    }
    if !categories.contains_key("three_quarter") {
        suggestions.push("Adding three-quarter angle references helps the model generalize across camera perspectives.".to_string());
    }
    if !categories.contains_key("full_body") {
        suggestions.push("Adding full-body shots ensures the model understands proportions and signature footwear/clothing.".to_string());
    }
    json!({
        "isValid": selected_images >= 2 && duplicates.is_empty(),
        "totalImages": items.len(),
        "selectedImages": selected_images,
        "categoriesPresent": Value::Object(categories),
        "aspectRatiosPresent": Value::Object(aspects),
        "duplicatesDetected": duplicates,
        "captionCoveragePercent": coverage,
        "warnings": warnings,
        "suggestions": suggestions,
    })
}

pub(crate) fn export_dataset_to_disk(
    destination_dir: &Path,
    items: &[Value],
    character_name: &str,
) -> Result<(usize, Vec<Value>), String> {
    fs::create_dir_all(destination_dir)
        .map_err(|e| format!("Could not create dataset export directory: {e}"))?;
    let slug = character_name
        .to_ascii_lowercase()
        .replace(|c: char| !c.is_ascii_alphanumeric(), "_");
    let mut count = 0_usize;
    let mut manifest = Vec::new();
    for item in items {
        if item["selected"].as_bool() != Some(true) {
            continue;
        }
        let source = item["filePath"].as_str().unwrap_or_default();
        if source.is_empty() || !Path::new(source).exists() {
            continue;
        }
        let ext = Path::new(source)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("png")
            .to_ascii_lowercase();
        let base_name = format!("{slug}_{:03}", count + 1);
        let caption = item["caption"].as_str().unwrap_or_default().trim();
        fs::copy(source, destination_dir.join(format!("{base_name}.{ext}")))
            .map_err(|e| format!("Could not copy dataset image: {e}"))?;
        fs::write(destination_dir.join(format!("{base_name}.txt")), caption)
            .map_err(|e| format!("Could not write dataset caption: {e}"))?;
        manifest.push(json!({
            "index": count + 1,
            "file": format!("{base_name}.{ext}"),
            "caption": caption,
            "category": item["category"]
        }));
        count += 1;
    }
    let manifest_text = serde_json::to_string_pretty(&manifest).unwrap_or_else(|_| "[]".into());
    fs::write(destination_dir.join("dataset_manifest.json"), manifest_text)
        .map_err(|e| format!("Could not write dataset manifest: {e}"))?;
    Ok((count, manifest))
}

fn save_dataset_inner(connection: &Connection, input: &Value) -> Result<Value, String> {
    let id = v_string(input, "id").unwrap_or_else(|| format!("ds_{}", &hex_id()[..10]));
    connection
        .execute(
            "INSERT INTO character_datasets (
               id, character_id, version, name, item_count, manifest_json, export_path, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name, item_count = excluded.item_count,
               manifest_json = excluded.manifest_json, export_path = excluded.export_path",
            params![
                id,
                v_string(input, "characterId").unwrap_or_default(),
                v_string(input, "version").unwrap_or_default(),
                v_string(input, "name").unwrap_or_default(),
                input["itemCount"].as_i64().unwrap_or(0),
                v_json_string(input, "items"),
                v_string(input, "exportPath"),
                chrono_now(),
            ],
        )
        .map_err(|e| format!("Could not save dataset record: {e}"))?;
    connection
        .query_row(
            "SELECT * FROM character_datasets WHERE id = ?1",
            params![id],
            |row| {
                Ok(json!({
                    "id": row.get::<_, String>("id")?,
                    "characterId": row.get::<_, String>("character_id")?,
                    "version": row.get::<_, String>("version")?,
                    "name": row.get::<_, String>("name")?,
                    "itemCount": row.get::<_, Option<i64>>("item_count")?.unwrap_or(0),
                    "items": parse_json_or(row.get::<_, Option<String>>("manifest_json")?.as_deref(), json!([])),
                    "exportPath": row_opt_str(row, "export_path")?,
                    "createdAt": row.get::<_, String>("created_at")?,
                }))
            },
        )
        .map_err(|e| format!("Could not read saved dataset: {e}"))
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub(crate) fn list_characters() -> Result<Vec<Value>, String> {
    let connection = open_vault_db()?;
    load_all_characters(&connection)
}

#[tauri::command]
pub(crate) fn save_character(input: Value) -> Result<Value, String> {
    let mut connection = open_vault_db()?;
    save_character_inner(&mut connection, &input)
}

#[tauri::command]
pub(crate) fn delete_character(id: String) -> Result<bool, String> {
    let connection = open_vault_db()?;
    let changed = connection
        .execute("DELETE FROM characters WHERE id = ?1", params![id])
        .map_err(|e| format!("Could not delete character: {e}"))?;
    if changed > 0 {
        let _ = remove_character_files(&id);
        Ok(true)
    } else {
        Ok(false)
    }
}

fn role_category(role: &str) -> &'static str {
    match role {
        "expression" => "expression",
        "outfit" => "clothing_variant",
        "pose" => "pose",
        _ => "canonical_face",
    }
}

#[tauri::command]
pub(crate) async fn pick_character_reference(
    app: tauri::AppHandle,
    character_id: String,
    role: Option<String>,
) -> Result<Option<Value>, String> {
    let role = role.unwrap_or_else(|| "secondary".into());
    let character_name = {
        let connection = open_vault_db()?;
        let profile = get_character_from_db(&connection, &character_id)?
            .ok_or_else(|| format!("Unknown character id: {character_id}"))?;
        profile["name"].as_str().unwrap_or_default().to_string()
    };
    use tauri_plugin_dialog::DialogExt;
    let dialog_app = app.clone();
    let title = format!("Add reference for {character_name}");
    let picked = tauri::async_runtime::spawn_blocking(move || {
        dialog_app
            .dialog()
            .file()
            .set_title(&title)
            .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
            .blocking_pick_file()
    })
    .await
    .map_err(|e| format!("Reference picker failed: {e}"))?;
    let Some(picked) = picked else {
        return Ok(None);
    };
    let source_path = picked
        .into_path()
        .map_err(|e| format!("Invalid reference path: {e}"))?
        .display()
        .to_string();
    let imported = import_reference_file(&character_id, &source_path)?;
    let mut connection = open_vault_db()?;
    let add_input = json!({
        "characterId": character_id,
        "filePath": imported.file_path,
        "sourcePath": source_path,
        "role": role,
        "category": role_category(&role),
        "caption": "",
        "approvalStatus": "approved",
        "width": imported.width,
        "height": imported.height,
        "aspectRatio": imported.aspect_ratio,
        "includedInTraining": true,
    });
    if let Err(error) = add_reference_inner(&mut connection, &add_input) {
        let _ = remove_reference_file(&imported.file_path);
        return Err(error);
    }
    get_character_from_db(&connection, &character_id)
}

#[tauri::command]
pub(crate) fn add_character_reference_from_image(
    app: tauri::AppHandle,
    character_id: String,
    image_id: String,
    role: Option<String>,
    caption: Option<String>,
) -> Result<Option<Value>, String> {
    let role = role.unwrap_or_else(|| "secondary".into());
    let caption = caption.unwrap_or_default();
    let (store, defaults, _) = settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|e| e.to_string())?;
    let roots = vec![
        PathBuf::from(settings.output_directory),
        PathBuf::from(defaults.output_directory),
    ];
    let mut connection = open_vault_db()?;
    if get_character_from_db(&connection, &character_id)?.is_none() {
        return Err(format!("Unknown character id: {character_id}"));
    }
    let image = get_image_by_id_from_db(&connection, &image_id)?
        .ok_or_else(|| "Source image was not found in the library.".to_string())?;
    let source_path = image["filePath"].as_str().unwrap_or_default().to_string();
    if !is_inside_any_root(Path::new(&source_path), &roots) {
        return Err("Refusing to import an image outside authorized output folders.".into());
    }
    let imported = import_reference_file(&character_id, &source_path)?;
    let add_input = json!({
        "characterId": character_id,
        "filePath": imported.file_path,
        "sourcePath": source_path,
        "role": role,
        "category": role_category(&role),
        "caption": caption,
        "approvalStatus": "approved",
        "width": imported.width,
        "height": imported.height,
        "aspectRatio": imported.aspect_ratio,
        "includedInTraining": true,
    });
    if let Err(error) = add_reference_inner(&mut connection, &add_input) {
        let _ = remove_reference_file(&imported.file_path);
        return Err(error);
    }
    get_character_from_db(&connection, &character_id)
}

#[tauri::command]
pub(crate) fn update_character_reference(
    character_id: String,
    reference_id: String,
    patch: Value,
) -> Result<Option<Value>, String> {
    let mut connection = open_vault_db()?;
    let updated = update_reference_inner(&mut connection, &character_id, &reference_id, &patch)?;
    if updated.is_none() {
        return Ok(None);
    }
    get_character_from_db(&connection, &character_id)
}

#[tauri::command]
pub(crate) fn remove_character_reference(
    character_id: String,
    reference_id: String,
) -> Result<Option<Value>, String> {
    let mut connection = open_vault_db()?;
    let removed = remove_reference_inner(&mut connection, &character_id, &reference_id)?;
    let Some(removed_ref) = removed else {
        return Ok(None);
    };
    if let Some(file_path) = removed_ref["filePath"].as_str() {
        let _ = remove_reference_file(file_path);
    }
    get_character_from_db(&connection, &character_id)
}

#[tauri::command]
pub(crate) fn get_character_preview(id: String) -> Result<Option<String>, String> {
    let connection = open_vault_db()?;
    let Some(profile) = get_character_from_db(&connection, &id)? else {
        return Ok(None);
    };
    let Some(cover) = cover_reference(&profile) else {
        return Ok(None);
    };
    let file_path = cover["filePath"].as_str().unwrap_or_default();
    if file_path.is_empty() {
        return Ok(None);
    }
    read_preview_data_url(file_path)
}

#[tauri::command]
pub(crate) fn crop_character_reference(
    character_id: String,
    reference_id: String,
    crop: Value,
) -> Result<Option<Value>, String> {
    let mut connection = open_vault_db()?;
    let character = get_character_from_db(&connection, &character_id)?
        .ok_or_else(|| format!("Unknown character: {character_id}"))?;
    let source_ref = character["references"]
        .as_array()
        .and_then(|refs| {
            refs.iter()
                .find(|r| r["id"].as_str() == Some(reference_id.as_str()))
        })
        .cloned()
        .ok_or_else(|| format!("Reference {reference_id} not found"))?;
    let source_path = source_ref["filePath"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let cropped = crop_reference_file(&character_id, &source_path, &crop)?;
    let category = crop["category"]
        .as_str()
        .unwrap_or("canonical_face")
        .to_string();
    let caption = crop["caption"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| source_ref["caption"].as_str().unwrap_or_default())
        .to_string();
    let add_input = json!({
        "characterId": character_id,
        "filePath": cropped.file_path,
        "sourcePath": source_ref["sourcePath"].clone(),
        "role": "secondary",
        "category": category,
        "caption": caption,
        "approvalStatus": "approved",
        "width": cropped.width,
        "height": cropped.height,
        "aspectRatio": cropped.aspect_ratio,
        "includedInTraining": true,
    });
    add_reference_inner(&mut connection, &add_input)?;
    get_character_from_db(&connection, &character_id)
}

#[tauri::command]
pub(crate) fn save_character_dna(
    character_id: String,
    dna: Value,
    knowledge: Option<Value>,
) -> Result<Value, String> {
    let connection = open_vault_db()?;
    let character = get_character_from_db(&connection, &character_id)?
        .ok_or_else(|| format!("Unknown character id: {character_id}"))?;
    let merged_dna = overlay_object(character.get("dna").unwrap_or(&Value::Null), Some(&dna));
    let mut input = json!({ "id": character_id, "dna": merged_dna });
    if let Some(knowledge_patch) = &knowledge {
        let merged_knowledge = overlay_object(
            character.get("knowledge").unwrap_or(&Value::Null),
            Some(knowledge_patch),
        );
        input["knowledge"] = merged_knowledge;
    }
    let mut connection = connection;
    save_character_inner(&mut connection, &input)
}

#[tauri::command]
pub(crate) fn list_character_outfits(character_id: String) -> Result<Vec<Value>, String> {
    let connection = open_vault_db()?;
    let mut stmt = connection
        .prepare("SELECT * FROM character_outfits WHERE character_id = ?1 ORDER BY is_default DESC, created_at ASC")
        .map_err(|e| format!("Could not query outfits: {e}"))?;
    let rows = stmt
        .query_map(params![character_id], map_outfit_row)
        .map_err(|e| format!("Could not query outfits: {e}"))?;
    let mut outfits = Vec::new();
    for row in rows {
        outfits.push(row.map_err(|e| format!("Could not map outfit: {e}"))?);
    }
    Ok(outfits)
}

#[tauri::command]
pub(crate) fn save_character_outfit(outfit: Value) -> Result<Value, String> {
    let mut connection = open_vault_db()?;
    let character_id = v_string(&outfit, "characterId")
        .ok_or_else(|| "Outfit character ID is required.".to_string())?;
    let outfit_id = v_string(&outfit, "id")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("outfit_{}", &hex_id()[..10]));
    let name = v_string(&outfit, "name")
        .unwrap_or_default()
        .trim()
        .to_string();
    if name.is_empty() {
        return Err("Outfit name is required.".into());
    }
    let is_default = outfit["isDefault"].as_bool() == Some(true);
    let now = chrono_now();
    let tx = connection
        .transaction()
        .map_err(|e| format!("Could not begin outfit transaction: {e}"))?;
    let owner: Option<String> = tx
        .query_row(
            "SELECT character_id FROM character_outfits WHERE id = ?1",
            params![outfit_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("Could not read outfit owner: {e}"))?;
    if let Some(owner_id) = owner {
        if owner_id != character_id {
            return Err(format!("Outfit {outfit_id} belongs to another character"));
        }
    }
    if is_default {
        tx.execute(
            "UPDATE character_outfits SET is_default = 0 WHERE character_id = ?1",
            params![character_id],
        )
        .map_err(|e| format!("Could not clear default outfit: {e}"))?;
    }
    tx.execute(
        "INSERT INTO character_outfits (
           id, character_id, name, description, prompt_tokens_json, is_default,
           preview_image_path, created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(id) DO UPDATE SET
           name = excluded.name, description = excluded.description,
           prompt_tokens_json = excluded.prompt_tokens_json, is_default = excluded.is_default,
           preview_image_path = excluded.preview_image_path, updated_at = excluded.updated_at
         WHERE character_outfits.character_id = excluded.character_id",
        params![
            outfit_id,
            character_id,
            name,
            v_string(&outfit, "description").unwrap_or_default(),
            v_json_string(&outfit, "promptTokens"),
            if is_default { 1 } else { 0 },
            v_string(&outfit, "previewImagePath"),
            now,
            now,
        ],
    )
    .map_err(|e| format!("Could not save outfit: {e}"))?;
    tx.commit()
        .map_err(|e| format!("Could not commit outfit: {e}"))?;
    connection
        .query_row(
            "SELECT * FROM character_outfits WHERE id = ?1 AND character_id = ?2",
            params![outfit_id, character_id],
            map_outfit_row,
        )
        .map_err(|e| format!("Could not read saved outfit: {e}"))
}

#[tauri::command]
pub(crate) fn delete_character_outfit(
    character_id: String,
    outfit_id: String,
) -> Result<bool, String> {
    let connection = open_vault_db()?;
    let changed = connection
        .execute(
            "DELETE FROM character_outfits WHERE id = ?1 AND character_id = ?2",
            params![outfit_id, character_id],
        )
        .map_err(|e| format!("Could not delete outfit: {e}"))?;
    Ok(changed > 0)
}

#[tauri::command]
pub(crate) fn list_character_adapters(character_id: String) -> Result<Vec<Value>, String> {
    let connection = open_vault_db()?;
    let mut stmt = connection
        .prepare(
            "SELECT * FROM character_adapters WHERE character_id = ?1 ORDER BY created_at DESC",
        )
        .map_err(|e| format!("Could not query adapters: {e}"))?;
    let rows = stmt
        .query_map(params![character_id], map_adapter_row)
        .map_err(|e| format!("Could not query adapters: {e}"))?;
    let mut adapters = Vec::new();
    for row in rows {
        adapters.push(row.map_err(|e| format!("Could not map adapter: {e}"))?);
    }
    Ok(adapters)
}

#[tauri::command]
pub(crate) fn save_character_adapter(adapter: Value) -> Result<Value, String> {
    let mut connection = open_vault_db()?;
    let character_id = v_string(&adapter, "characterId")
        .ok_or_else(|| "Adapter character ID is required.".to_string())?;
    let adapter_id = v_string(&adapter, "id")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("adapter_{}", &hex_id()[..10]));
    let now = chrono_now();
    let tx = connection
        .transaction()
        .map_err(|e| format!("Could not begin adapter transaction: {e}"))?;
    let owner: Option<String> = tx
        .query_row(
            "SELECT character_id FROM character_adapters WHERE id = ?1",
            params![adapter_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("Could not read adapter owner: {e}"))?;
    if let Some(owner_id) = owner {
        if owner_id != character_id {
            return Err(format!("Adapter {adapter_id} belongs to another character"));
        }
    }
    tx.execute(
        "INSERT INTO character_adapters (
           id, character_id, base_model_family, checkpoint_path, checkpoint_name,
           trigger_token, file_location, training_config_json, dataset_version,
           rank, alpha, recommended_strength, status, validation_images_json,
           created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
         ON CONFLICT(id) DO UPDATE SET
           base_model_family = excluded.base_model_family,
           checkpoint_path = excluded.checkpoint_path,
           checkpoint_name = excluded.checkpoint_name,
           trigger_token = excluded.trigger_token,
           file_location = excluded.file_location,
           training_config_json = excluded.training_config_json,
           dataset_version = excluded.dataset_version,
           rank = excluded.rank, alpha = excluded.alpha,
           recommended_strength = excluded.recommended_strength,
           status = excluded.status, validation_images_json = excluded.validation_images_json,
           updated_at = excluded.updated_at
         WHERE character_adapters.character_id = excluded.character_id",
        params![
            adapter_id,
            character_id,
            v_string(&adapter, "baseModelFamily").unwrap_or_default(),
            v_string(&adapter, "checkpointPath"),
            v_string(&adapter, "checkpointName"),
            v_string(&adapter, "triggerToken").unwrap_or_default(),
            v_string(&adapter, "fileLocation").unwrap_or_default(),
            match adapter.get("trainingConfig") {
                Some(v) if !v.is_null() =>
                    Some(serde_json::to_string(v).unwrap_or_else(|_| "{}".into())),
                _ => None,
            },
            v_string(&adapter, "datasetVersion"),
            adapter["rank"].as_i64().unwrap_or(16),
            adapter["alpha"].as_i64().unwrap_or(16),
            adapter["recommendedStrength"].as_f64().unwrap_or(0.85),
            v_string(&adapter, "status").unwrap_or_else(|| "trained".into()),
            v_json_string(&adapter, "validationImages"),
            now,
            now,
        ],
    )
    .map_err(|e| format!("Could not save adapter: {e}"))?;
    tx.commit()
        .map_err(|e| format!("Could not commit adapter: {e}"))?;
    connection
        .query_row(
            "SELECT * FROM character_adapters WHERE id = ?1 AND character_id = ?2",
            params![adapter_id, character_id],
            map_adapter_row,
        )
        .map_err(|e| format!("Could not read saved adapter: {e}"))
}

#[tauri::command]
pub(crate) fn delete_character_adapter(
    character_id: String,
    adapter_id: String,
) -> Result<bool, String> {
    let connection = open_vault_db()?;
    let changed = connection
        .execute(
            "DELETE FROM character_adapters WHERE id = ?1 AND character_id = ?2",
            params![adapter_id, character_id],
        )
        .map_err(|e| format!("Could not delete adapter: {e}"))?;
    Ok(changed > 0)
}

#[tauri::command]
pub(crate) fn validate_character_dataset(character_id: String) -> Result<Value, String> {
    let connection = open_vault_db()?;
    let character = get_character_from_db(&connection, &character_id)?
        .ok_or_else(|| format!("Unknown character: {character_id}"))?;
    let items = build_dataset_items(&character, false);
    Ok(validate_dataset(&items))
}

#[tauri::command]
pub(crate) fn export_character_dataset(
    app: tauri::AppHandle,
    character_id: String,
    export_dir: Option<String>,
) -> Result<Value, String> {
    let connection = open_vault_db()?;
    let character = get_character_from_db(&connection, &character_id)?
        .ok_or_else(|| format!("Unknown character: {character_id}"))?;
    let requested = export_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            characters_root()
                .unwrap_or_default()
                .join(&character_id)
                .join("dataset_export")
        });
    let export_dir = if requested.is_absolute() {
        requested
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(requested)
    };
    let (store, defaults, _) = settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|e| e.to_string())?;
    let roots = vec![
        characters_root()?,
        PathBuf::from(settings.output_directory),
        PathBuf::from(defaults.output_directory),
    ];
    if !is_inside_any_root(&export_dir, &roots) {
        return Err("Dataset export directory is outside authorized studio folders.".into());
    }
    let character_name = character["name"].as_str().unwrap_or_default().to_string();
    let items = build_dataset_items(&character, true);
    let (count, _manifest) = export_dataset_to_disk(&export_dir, &items, &character_name)?;
    let saved = save_dataset_inner(
        &connection,
        &json!({
            "id": format!("ds_{}", &hex_id()[..10]),
            "characterId": character_id,
            "version": "v1.0",
            "name": format!("{character_name} Dataset"),
            "itemCount": count,
            "items": items,
            "exportPath": export_dir.display().to_string(),
        }),
    )?;
    let _ = saved;
    Ok(json!({
        "success": true,
        "exportPath": export_dir.display().to_string(),
        "count": count,
    }))
}

#[tauri::command]
pub(crate) fn list_character_training_jobs(character_id: String) -> Result<Vec<Value>, String> {
    let connection = open_vault_db()?;
    let mut stmt = connection
        .prepare(
            "SELECT * FROM character_training_jobs WHERE character_id = ?1 ORDER BY submitted_at DESC",
        )
        .map_err(|e| format!("Could not query training jobs: {e}"))?;
    let rows = stmt
        .query_map(params![character_id], map_training_job_row)
        .map_err(|e| format!("Could not query training jobs: {e}"))?;
    let mut jobs = Vec::new();
    for row in rows {
        jobs.push(row.map_err(|e| format!("Could not map training job: {e}"))?);
    }
    Ok(jobs)
}

/// Mirror of characters-repo.ts saveTrainingJob (17-column UPSERT; the ON
/// CONFLICT clause deliberately excludes character_id/base_model_family/
/// submitted_at).
pub(crate) fn save_training_job(job: &Value) -> Result<(), String> {
    let connection = open_vault_db()?;
    connection
        .execute(
            "INSERT INTO character_training_jobs (
               id, character_id, adapter_id, base_model_family, status,
               progress_step, progress_max, current_epoch, total_epochs, loss,
               config_json, error_message, logs_text, output_adapter_path,
               submitted_at, started_at, completed_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
             ON CONFLICT(id) DO UPDATE SET
               adapter_id = excluded.adapter_id,
               status = excluded.status,
               progress_step = excluded.progress_step,
               progress_max = excluded.progress_max,
               current_epoch = excluded.current_epoch,
               total_epochs = excluded.total_epochs,
               loss = excluded.loss,
               config_json = excluded.config_json,
               error_message = excluded.error_message,
               logs_text = excluded.logs_text,
               output_adapter_path = excluded.output_adapter_path,
               started_at = excluded.started_at,
               completed_at = excluded.completed_at",
            params![
                job["id"].as_str().unwrap_or_default(),
                job["characterId"].as_str().unwrap_or_default(),
                job["adapterId"].as_str(),
                job["baseModelFamily"].as_str().unwrap_or("illustrious"),
                job["status"].as_str().unwrap_or("QUEUED"),
                job["progressStep"].as_i64().unwrap_or(0),
                job["progressMax"].as_i64().unwrap_or(0),
                job["currentEpoch"].as_i64().unwrap_or(0),
                job["totalEpochs"].as_i64().unwrap_or(0),
                job["loss"].as_f64(),
                match job.get("config") {
                    Some(v) if !v.is_null() =>
                        serde_json::to_string(v).unwrap_or_else(|_| "{}".into()),
                    _ => "{}".into(),
                },
                job["errorMessage"].as_str(),
                job["logsText"].as_str().unwrap_or_default(),
                job["outputAdapterPath"].as_str(),
                job["submittedAt"].as_str().unwrap_or_default(),
                job["startedAt"].as_str(),
                job["completedAt"].as_str(),
            ],
        )
        .map_err(|e| format!("Could not save training job: {e}"))?;
    Ok(())
}

pub(crate) fn get_training_job(
    connection: &Connection,
    job_id: &str,
) -> Result<Option<Value>, String> {
    let mut stmt = connection
        .prepare("SELECT * FROM character_training_jobs WHERE id = ?1")
        .map_err(|e| format!("Could not query training job: {e}"))?;
    let mut rows = stmt
        .query_map(params![job_id], map_training_job_row)
        .map_err(|e| format!("Could not query training job: {e}"))?;
    match rows.next() {
        Some(row) => row
            .map(Some)
            .map_err(|e| format!("Could not map training job: {e}")),
        None => Ok(None),
    }
}

pub(crate) fn list_all_training_jobs() -> Result<Vec<Value>, String> {
    let connection = open_vault_db()?;
    let mut stmt = connection
        .prepare("SELECT * FROM character_training_jobs ORDER BY submitted_at DESC")
        .map_err(|e| format!("Could not query training jobs: {e}"))?;
    let rows = stmt
        .query_map([], map_training_job_row)
        .map_err(|e| format!("Could not query training jobs: {e}"))?;
    let mut jobs = Vec::new();
    for row in rows {
        jobs.push(row.map_err(|e| format!("Could not map training job: {e}"))?);
    }
    Ok(jobs)
}

#[cfg(test)]
mod tests {
    use super::{build_dataset_items, validate_dataset};
    use serde_json::json;

    #[test]
    fn dataset_caption_and_validation_match_electron_rules() {
        let character = json!({
            "name": "Aria Test",
            "clothing": "red scarf",
            "triggerWords": ["aria_test"],
            "dna": {
                "triggerToken": "aria_test",
                "hairColor": "silver",
                "hairStyle": "long hair",
                "eyeColor": "blue",
                "skinTone": "",
                "species": "human",
                "distinctiveFeatures": ["mole under left eye"],
                "signatureAccessories": ["gold earring"]
            },
            "outfits": [],
            "references": [
                {
                    "id": "r1", "filePath": "C:\\refs\\a.png", "category": "canonical_face",
                    "approvalStatus": "approved", "includedInTraining": true, "caption": "",
                    "width": 512, "height": 512, "aspectRatio": "512:512", "suggestedTags": []
                },
                {
                    "id": "r2", "filePath": "C:\\refs\\b.png", "category": "full_body",
                    "approvalStatus": "pending", "includedInTraining": true, "caption": "smiling",
                    "width": 512, "height": 768, "aspectRatio": "512:768", "suggestedTags": []
                }
            ]
        });
        let items = build_dataset_items(&character, false);
        assert_eq!(items.len(), 2);
        let first = items[0]["caption"].as_str().unwrap_or_default();
        assert!(first.starts_with("aria_test, silver hair"), "{first}");
        assert!(first.contains("front view"), "{first}");
        assert!(first.contains("mole under left eye"), "{first}");
        // Explicit reference caption wins with trigger prefix (Electron rule).
        assert_eq!(items[1]["caption"], "aria_test, smiling");

        let report = validate_dataset(&items);
        assert_eq!(report["isValid"], true);
        assert_eq!(report["selectedImages"], 2);
        assert_eq!(report["captionCoveragePercent"], 100);
        // Missing three-quarter suggestion present; face/full-body present so no face/body suggestions.
        let suggestions = report["suggestions"].as_array().unwrap();
        assert_eq!(suggestions.len(), 1);
        assert!(suggestions[0].as_str().unwrap().contains("three-quarter"));
    }
}
