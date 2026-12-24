//! Preserved training, adapter, and read-only legacy dataset persistence
//! extracted when Character Studio was retired. Existing SQLite tables
//! (`characters`, `character_references`, `character_outfits`,
//! `character_adapters`, `character_training_jobs`) remain intact on disk.

use crate::model_vault::open_vault_db;
use crate::path_safety::strip_windows_verbatim_prefix;
use crate::time_util::chrono_now;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_CHAR_ID_SEQ: AtomicU64 = AtomicU64::new(0);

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

fn obj_get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_object().and_then(|o| o.get(key))
}

fn v_string(value: &Value, key: &str) -> Option<String> {
    obj_get(value, key)
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn v_json_string(value: &Value, key: &str) -> String {
    match obj_get(value, key) {
        Some(v) if !v.is_null() => serde_json::to_string(v).unwrap_or_else(|_| "[]".into()),
        _ => "[]".into(),
    }
}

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

fn delete_character_adapter(character_id: String, adapter_id: String) -> Result<bool, String> {
    let connection = open_vault_db()?;
    let changed = connection
        .execute(
            "DELETE FROM character_adapters WHERE id = ?1 AND character_id = ?2",
            params![adapter_id, character_id],
        )
        .map_err(|e| format!("Could not delete adapter: {e}"))?;
    Ok(changed > 0)
}

fn list_character_training_jobs(character_id: String) -> Result<Vec<Value>, String> {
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

/// Read-only list of existing character rows preserved for legacy Story Canvas
/// links and existing LoRA training datasets.
pub(crate) fn list_legacy_characters_readonly() -> Result<Vec<Value>, String> {
    let connection = open_vault_db()?;
    load_all_characters(&connection)
}

#[tauri::command]
pub(crate) fn list_training_datasets() -> Result<Vec<Value>, String> {
    let connection = open_vault_db()?;
    let rows = load_all_characters(&connection)?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let refs = row
                .get("references")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            json!({
                "id": row["id"],
                "name": row["name"],
                "triggerWords": row["triggerWords"],
                "architecture": row["architecture"],
                "checkpointName": row["checkpointName"],
                "referenceCount": refs,
                "references": row["references"],
            })
        })
        .collect())
}

#[tauri::command]
pub(crate) fn list_training_jobs(character_id: Option<String>) -> Result<Vec<Value>, String> {
    match character_id {
        Some(id) if !id.trim().is_empty() => list_character_training_jobs(id),
        _ => list_all_training_jobs(),
    }
}

#[tauri::command]
pub(crate) fn list_training_adapters(character_id: Option<String>) -> Result<Vec<Value>, String> {
    let connection = open_vault_db()?;
    let (sql, bind): (&str, Vec<String>) = match character_id {
        Some(id) if !id.trim().is_empty() => (
            "SELECT * FROM character_adapters WHERE character_id = ?1 ORDER BY created_at DESC",
            vec![id],
        ),
        _ => (
            "SELECT * FROM character_adapters ORDER BY created_at DESC",
            vec![],
        ),
    };
    let mut stmt = connection
        .prepare(sql)
        .map_err(|e| format!("Could not query adapters: {e}"))?;
    let params_refs: Vec<&dyn rusqlite::ToSql> =
        bind.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
    let rows = stmt
        .query_map(params_refs.as_slice(), map_adapter_row)
        .map_err(|e| format!("Could not query adapters: {e}"))?;
    let mut adapters = Vec::new();
    for row in rows {
        adapters.push(row.map_err(|e| format!("Could not map adapter: {e}"))?);
    }
    Ok(adapters)
}

#[tauri::command]
pub(crate) fn delete_training_adapter(
    character_id: String,
    adapter_id: String,
) -> Result<bool, String> {
    delete_character_adapter(character_id, adapter_id)
}
