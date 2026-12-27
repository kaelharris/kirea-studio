use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_SAFETENSORS_HEADER_BYTES: u64 = 16 * 1024 * 1024;
const COPY_BUF_BYTES: usize = 256 * 1024;

// Verified Anima depth-expansion insertion positions (proven via torch.equal across real
// Anima 2B / 2.9B / 3.8B weights).
const INSERTED_28_40: &[usize] = &[2, 5, 8, 11, 14, 17, 21, 24, 27, 30, 33, 36];
const INSERTED_40_52: &[usize] = &[3, 7, 11, 15, 19, 23, 27, 31, 35, 39, 43, 47];

const DIT_BLOCK_PREFIXES: &[(&str, char)] = &[
    ("lora_unet_blocks_", '_'),
    ("lora_transformer_blocks_", '_'),
    ("model.diffusion_model.blocks.", '.'),
    ("diffusion_model.blocks.", '.'),
    ("transformer.blocks.", '.'),
    ("blocks.", '.'),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RemappedLoraResult {
    pub(crate) file_name: String,
    pub(crate) source_blocks: usize,
    pub(crate) target_blocks: usize,
    pub(crate) remapped_keys: usize,
    pub(crate) from_cache: bool,
}

fn build_expansion_map(old_count: usize, inserted: &[usize]) -> HashMap<usize, usize> {
    let new_count = old_count + inserted.len();
    let mut map = HashMap::with_capacity(old_count);
    let mut src = 0_usize;
    for dst in 0..new_count {
        if !inserted.contains(&dst) {
            map.insert(src, dst);
            src += 1;
        }
    }
    debug_assert_eq!(src, old_count);
    map
}

fn forward_mapping(source_blocks: usize, target_blocks: usize) -> Option<HashMap<usize, usize>> {
    match (source_blocks, target_blocks) {
        (28, 40) => Some(build_expansion_map(28, INSERTED_28_40)),
        (40, 52) => Some(build_expansion_map(40, INSERTED_40_52)),
        (28, 52) => {
            let m28_40 = build_expansion_map(28, INSERTED_28_40);
            let m40_52 = build_expansion_map(40, INSERTED_40_52);
            Some(
                m28_40
                    .into_iter()
                    .filter_map(|(src, mid)| m40_52.get(&mid).copied().map(|dst| (src, dst)))
                    .collect(),
            )
        }
        _ => None,
    }
}

pub(crate) fn block_mapping(
    source_blocks: usize,
    target_blocks: usize,
) -> Option<HashMap<usize, usize>> {
    if source_blocks == target_blocks {
        return None;
    }
    if source_blocks < target_blocks {
        forward_mapping(source_blocks, target_blocks)
    } else {
        forward_mapping(target_blocks, source_blocks).map(|fwd| {
            fwd.into_iter()
                .map(|(small, large)| (large, small))
                .collect()
        })
    }
}

/// Returns `(digit_start, digit_end, block_index)` for main DiT transformer blocks ONLY.
/// `llm_adapter` blocks are identical across 28/40/52-block Anima models and MUST NEVER be remapped.
pub(crate) fn extract_dit_block_index(key: &str) -> Option<(usize, usize, usize)> {
    if key.contains("llm_adapter") {
        return None;
    }
    for (prefix, sep) in DIT_BLOCK_PREFIXES {
        if let Some(rest) = key.strip_prefix(prefix) {
            let digits_len = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
            if digits_len == 0 {
                continue;
            }
            let after_digits = &rest[digits_len..];
            if !after_digits.starts_with(*sep) {
                continue;
            }
            let idx = rest[..digits_len].parse::<usize>().ok()?;
            let start = prefix.len();
            return Some((start, start + digits_len, idx));
        }
    }
    None
}

fn bucket_block_count(count: usize) -> Option<usize> {
    match count {
        1..=28 => Some(28),
        29..=40 => Some(40),
        41..=52 => Some(52),
        _ => None,
    }
}

fn read_safetensors_header_json(path: &Path) -> Result<(u64, Map<String, Value>), String> {
    let mut file =
        File::open(path).map_err(|e| format!("Could not open '{}': {e}", path.display()))?;
    let mut len_buf = [0_u8; 8];
    file.read_exact(&mut len_buf)
        .map_err(|e| format!("Could not read safetensors header length: {e}"))?;
    let header_len = u64::from_le_bytes(len_buf);
    if header_len == 0 || header_len > MAX_SAFETENSORS_HEADER_BYTES {
        return Err(format!(
            "Unsupported safetensors header size: {header_len} bytes."
        ));
    }
    let mut buf = vec![0_u8; header_len as usize];
    file.read_exact(&mut buf)
        .map_err(|e| format!("Could not read safetensors header JSON: {e}"))?;
    let value: Value = serde_json::from_slice(&buf)
        .map_err(|e| format!("Invalid safetensors header JSON: {e}"))?;
    let map = value
        .as_object()
        .cloned()
        .ok_or_else(|| "Safetensors header root is not a JSON object.".to_string())?;
    Ok((header_len, map))
}

fn is_safetensors(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("safetensors"))
        .unwrap_or(false)
}

pub(crate) fn detect_dit_block_count_from_safetensors(path: &Path) -> Option<usize> {
    if !is_safetensors(path) {
        return None;
    }
    let (_, header) = read_safetensors_header_json(path).ok()?;
    let max_idx = header
        .keys()
        .filter(|k| k.as_str() != "__metadata__")
        .filter_map(|k| extract_dit_block_index(k).map(|(_, _, idx)| idx))
        .max()?;
    bucket_block_count(max_idx + 1)
}

pub(crate) fn infer_anima_checkpoint_blocks(
    checkpoint_path: Option<&Path>,
    checkpoint_name: &str,
) -> Option<usize> {
    if let Some(path) = checkpoint_path {
        if path.is_file() {
            if let Some(blocks) = detect_dit_block_count_from_safetensors(path) {
                return Some(blocks);
            }
        }
    }
    let lower = checkpoint_name.to_ascii_lowercase();
    if lower.contains("3.8b") || lower.contains("38b") || lower.contains("deltamix") {
        Some(52)
    } else if lower.contains("2.9")
        || lower.contains("29b")
        || lower.contains("kaleido")
        || lower.contains("novacartoonam")
        || lower.contains("iroka")
    {
        Some(40)
    } else {
        Some(28)
    }
}

pub(crate) fn remapped_loras_dir(user_data_dir: &Path) -> PathBuf {
    user_data_dir.join("cache").join("remapped-loras")
}

pub(crate) fn ensure_remapped_loras_yaml(user_data_dir: &Path) -> Result<PathBuf, String> {
    let cache_root = user_data_dir.join("cache");
    let loras_dir = remapped_loras_dir(user_data_dir);
    fs::create_dir_all(&loras_dir).map_err(|e| {
        format!(
            "Could not create remapped-loras dir '{}': {e}",
            loras_dir.display()
        )
    })?;
    let yaml_path = cache_root.join("kirea-remapped-loras.yaml");
    let base_path = cache_root.to_string_lossy().replace('\\', "/");
    let yaml =
        format!("kirea_remapped_loras:\n    base_path: {base_path}\n    loras: remapped-loras\n");
    fs::write(&yaml_path, yaml).map_err(|e| {
        format!(
            "Could not write remapped-loras YAML '{}': {e}",
            yaml_path.display()
        )
    })?;
    Ok(yaml_path)
}

fn sanitize_stem(path: &Path) -> String {
    let raw = path.file_stem().and_then(|s| s.to_str()).unwrap_or("lora");
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() {
        "lora".to_string()
    } else {
        trimmed.to_string()
    }
}

fn fingerprint_lora(
    path: &Path,
    source_blocks: usize,
    target_blocks: usize,
) -> Result<String, String> {
    let meta =
        fs::metadata(path).map_err(|e| format!("Could not stat '{}': {e}", path.display()))?;
    let mtime_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut hasher = Sha256::new();
    hasher.update(canonical.to_string_lossy().as_bytes());
    hasher.update(b"|");
    hasher.update(meta.len().to_le_bytes());
    hasher.update(mtime_secs.to_le_bytes());
    hasher.update((source_blocks as u64).to_le_bytes());
    hasher.update((target_blocks as u64).to_le_bytes());
    let digest = hasher.finalize();
    Ok(digest[..6].iter().map(|b| format!("{b:02x}")).collect())
}

fn parse_data_offsets(entry: &Value) -> Option<(u64, u64)> {
    let arr = entry.get("data_offsets")?.as_array()?;
    if arr.len() != 2 {
        return None;
    }
    let start = arr[0].as_u64()?;
    let end = arr[1].as_u64()?;
    if end < start {
        return None;
    }
    Some((start, end))
}

fn rewrite_safetensors_header(
    out: &mut File,
    header_map: &Map<String, Value>,
) -> Result<(), String> {
    let bytes = serde_json::to_vec(header_map)
        .map_err(|e| format!("Could not serialize remapped safetensors header: {e}"))?;
    let len_bytes = (bytes.len() as u64).to_le_bytes();
    out.write_all(&len_bytes)
        .map_err(|e| format!("Could not write safetensors header length: {e}"))?;
    out.write_all(&bytes)
        .map_err(|e| format!("Could not write safetensors header: {e}"))?;
    Ok(())
}

fn remap_key_name(key: &str, mapping: &HashMap<usize, usize>) -> Option<(String, bool)> {
    let Some((start, end, idx)) = extract_dit_block_index(key) else {
        return Some((key.to_string(), false));
    };
    let dst = mapping.get(&idx).copied()?;
    if dst == idx {
        return Some((key.to_string(), false));
    }
    let mut out = String::with_capacity(key.len() + 2);
    out.push_str(&key[..start]);
    out.push_str(&dst.to_string());
    out.push_str(&key[end..]);
    Some((out, true))
}

fn write_remapped_safetensors(
    src_path: &Path,
    tmp_path: &Path,
    source_blocks: usize,
    target_blocks: usize,
    mapping: &HashMap<usize, usize>,
) -> Result<usize, String> {
    let (old_header_len, old_header) = read_safetensors_header_json(src_path)?;
    let data_base = 8_u64 + old_header_len;
    let is_expand = source_blocks < target_blocks;

    let mut meta_obj = old_header
        .get("__metadata__")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    meta_obj.insert(
        "kirea_block_remap".into(),
        Value::String(format!("{source_blocks}->{target_blocks}")),
    );

    let mut src_file = File::open(src_path)
        .map_err(|e| format!("Could not open '{}': {e}", src_path.display()))?;
    let mut out_file = File::create(tmp_path)
        .map_err(|e| format!("Could not create '{}': {e}", tmp_path.display()))?;

    let mut remapped_keys = 0_usize;

    if is_expand {
        let mut new_header = Map::with_capacity(old_header.len());
        new_header.insert("__metadata__".into(), Value::Object(meta_obj));
        for (key, value) in old_header {
            if key == "__metadata__" {
                continue;
            }
            if let Some((new_key, changed)) = remap_key_name(&key, mapping) {
                if changed {
                    remapped_keys += 1;
                }
                new_header.insert(new_key, value);
            }
        }
        rewrite_safetensors_header(&mut out_file, &new_header)?;
        src_file
            .seek(SeekFrom::Start(data_base))
            .map_err(|e| format!("Could not seek safetensors payload: {e}"))?;
        io::copy(&mut src_file, &mut out_file)
            .map_err(|e| format!("Could not copy safetensors payload: {e}"))?;
    } else {
        let mut kept: Vec<(u64, u64, String, Value)> = Vec::with_capacity(old_header.len());
        for (key, value) in old_header {
            if key == "__metadata__" {
                continue;
            }
            let Some((new_key, changed)) = remap_key_name(&key, mapping) else {
                continue;
            };
            let Some((start, end)) = parse_data_offsets(&value) else {
                return Err(format!("Invalid data_offsets for tensor '{key}'."));
            };
            if changed {
                remapped_keys += 1;
            }
            kept.push((start, end, new_key, value));
        }
        kept.sort_by_key(|(start, _, _, _)| *start);

        let mut new_header = Map::with_capacity(kept.len() + 1);
        new_header.insert("__metadata__".into(), Value::Object(meta_obj));
        let mut cursor = 0_u64;
        for (old_start, old_end, new_key, mut value) in kept.clone() {
            let len = old_end - old_start;
            if let Some(obj) = value.as_object_mut() {
                obj.insert(
                    "data_offsets".into(),
                    Value::from(vec![cursor, cursor + len]),
                );
            }
            cursor += len;
            new_header.insert(new_key, value);
        }
        rewrite_safetensors_header(&mut out_file, &new_header)?;

        let mut buf = vec![0_u8; COPY_BUF_BYTES];
        for (old_start, old_end, _, _) in kept {
            src_file
                .seek(SeekFrom::Start(data_base + old_start))
                .map_err(|e| format!("Could not seek tensor slice: {e}"))?;
            let mut remaining = old_end - old_start;
            while remaining > 0 {
                let to_read = (remaining as usize).min(buf.len());
                src_file
                    .read_exact(&mut buf[..to_read])
                    .map_err(|e| format!("Could not read tensor slice: {e}"))?;
                out_file
                    .write_all(&buf[..to_read])
                    .map_err(|e| format!("Could not write tensor slice: {e}"))?;
                remaining -= to_read as u64;
            }
        }
    }

    out_file
        .flush()
        .map_err(|e| format!("Could not flush remapped LoRA: {e}"))?;
    Ok(remapped_keys)
}

pub(crate) fn ensure_remapped_anima_lora(
    lora_path: &Path,
    target_blocks: usize,
    cache_dir: &Path,
) -> Result<Option<RemappedLoraResult>, String> {
    if !is_safetensors(lora_path) || !lora_path.is_file() {
        return Ok(None);
    }
    let Some(source_blocks) = detect_dit_block_count_from_safetensors(lora_path) else {
        return Ok(None);
    };
    let Some(mapping) = block_mapping(source_blocks, target_blocks) else {
        return Ok(None);
    };

    fs::create_dir_all(cache_dir)
        .map_err(|e| format!("Could not create cache dir '{}': {e}", cache_dir.display()))?;
    let hash12 = fingerprint_lora(lora_path, source_blocks, target_blocks)?;
    let stem = sanitize_stem(lora_path);
    let file_name =
        format!("kirea_remap_{source_blocks}to{target_blocks}_{hash12}_{stem}.safetensors");
    let dest_path = cache_dir.join(&file_name);

    if dest_path
        .metadata()
        .map(|m| m.is_file() && m.len() > 8)
        .unwrap_or(false)
    {
        return Ok(Some(RemappedLoraResult {
            file_name,
            source_blocks,
            target_blocks,
            remapped_keys: 0,
            from_cache: true,
        }));
    }

    let tmp_path = cache_dir.join(format!("{file_name}.tmp"));
    let write_res =
        write_remapped_safetensors(lora_path, &tmp_path, source_blocks, target_blocks, &mapping);
    let remapped_keys = match write_res {
        Ok(count) => count,
        Err(err) => {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }
    };
    if let Err(err) = fs::rename(&tmp_path, &dest_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "Could not finalize remapped LoRA '{}': {err}",
            dest_path.display()
        ));
    }

    Ok(Some(RemappedLoraResult {
        file_name,
        source_blocks,
        target_blocks,
        remapped_keys,
        from_cache: false,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashSet;

    fn write_synthetic_safetensors(path: &Path, tensors: &[(&str, &[u8])]) {
        let mut header = Map::new();
        let mut payload = Vec::new();
        let mut meta = Map::new();
        meta.insert("test".into(), Value::String("1".into()));
        header.insert("__metadata__".into(), Value::Object(meta));
        for (name, bytes) in tensors {
            let start = payload.len() as u64;
            payload.extend_from_slice(bytes);
            let end = payload.len() as u64;
            header.insert(
                (*name).to_string(),
                json!({
                    "dtype": "U8",
                    "shape": [bytes.len()],
                    "data_offsets": [start, end]
                }),
            );
        }
        let header_bytes = serde_json::to_vec(&header).expect("serialize header");
        let mut f = File::create(path).expect("create file");
        f.write_all(&(header_bytes.len() as u64).to_le_bytes())
            .unwrap();
        f.write_all(&header_bytes).unwrap();
        f.write_all(&payload).unwrap();
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kirea-anima-remap-test-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn verifies_exact_28_40_52_mappings() {
        let m28_40 = block_mapping(28, 40).expect("28->40");
        let expected_28_40 = [
            0, 1, 3, 4, 6, 7, 9, 10, 12, 13, 15, 16, 18, 19, 20, 22, 23, 25, 26, 28, 29, 31, 32,
            34, 35, 37, 38, 39,
        ];
        for (src, dst) in expected_28_40.iter().enumerate() {
            assert_eq!(m28_40.get(&src).copied(), Some(*dst));
        }

        let m40_52 = block_mapping(40, 52).expect("40->52");
        assert_eq!(m40_52.len(), 40);
        let dsts_40_52: HashSet<usize> = m40_52.values().copied().collect();
        for ins in INSERTED_40_52 {
            assert!(!dsts_40_52.contains(ins));
        }

        let m28_52 = block_mapping(28, 52).expect("28->52");
        assert_eq!(m28_52.len(), 28);
        let dsts_28_52: HashSet<usize> = m28_52.values().copied().collect();
        assert_eq!(dsts_28_52.len(), 28);
        assert!(dsts_28_52.iter().all(|v| *v < 52));
    }

    #[test]
    fn never_remaps_llm_adapter_blocks() {
        assert_eq!(
            extract_dit_block_index("lora_unet_llm_adapter_blocks_0_cross_attn_q.lora_down.weight"),
            None
        );
        assert_eq!(
            extract_dit_block_index("diffusion_model.llm_adapter.blocks.2.mlp.0.weight"),
            None
        );
        assert_eq!(
            extract_dit_block_index("lora_unet_blocks_27_mlp_layer1.lora_up.weight").map(|v| v.2),
            Some(27)
        );
        assert_eq!(
            extract_dit_block_index("diffusion_model.blocks.5.self_attn.q_proj.weight")
                .map(|v| v.2),
            Some(5)
        );
    }

    #[test]
    fn expands_28_to_40_losslessly_and_uses_cache() {
        let dir = temp_dir("expand");
        let src = dir.join("test_lora.safetensors");
        let cache = dir.join("cache");
        let tensors: Vec<(&str, &[u8])> = vec![
            ("lora_unet_blocks_0_self_attn_q.lora_down.weight", b"abcd"),
            ("lora_unet_blocks_2_mlp_layer1.lora_down.weight", b"efgh"),
            ("lora_unet_blocks_27_mlp_layer2.lora_up.weight", b"ijkl"),
            (
                "lora_unet_llm_adapter_blocks_0_cross_attn_q.lora_down.weight",
                b"mnop",
            ),
        ];
        write_synthetic_safetensors(&src, &tensors);

        let first = ensure_remapped_anima_lora(&src, 40, &cache)
            .expect("remap ok")
            .expect("remapped result");
        assert!(!first.from_cache);
        assert_eq!(first.source_blocks, 28);
        assert_eq!(first.target_blocks, 40);
        assert_eq!(first.remapped_keys, 2); // block 0 stays 0; blocks 2->3 and 27->39 change

        let out_path = cache.join(&first.file_name);
        let (hdr_len, hdr) = read_safetensors_header_json(&out_path).unwrap();
        assert_eq!(hdr["__metadata__"]["kirea_block_remap"], "28->40");
        assert!(hdr.contains_key("lora_unet_blocks_0_self_attn_q.lora_down.weight"));
        assert!(hdr.contains_key("lora_unet_blocks_3_mlp_layer1.lora_down.weight"));
        assert!(hdr.contains_key("lora_unet_blocks_39_mlp_layer2.lora_up.weight"));
        assert!(hdr.contains_key("lora_unet_llm_adapter_blocks_0_cross_attn_q.lora_down.weight"));
        assert!(!hdr.contains_key("lora_unet_blocks_2_mlp_layer1.lora_down.weight"));

        let mut f = File::open(&out_path).unwrap();
        f.seek(SeekFrom::Start(8 + hdr_len)).unwrap();
        let mut payload = Vec::new();
        f.read_to_end(&mut payload).unwrap();
        assert_eq!(payload, b"abcdefghijklmnop");

        let second = ensure_remapped_anima_lora(&src, 40, &cache)
            .expect("cache ok")
            .expect("cached result");
        assert!(second.from_cache);
        assert_eq!(second.file_name, first.file_name);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reduces_40_to_28_with_contiguous_offsets() {
        let dir = temp_dir("reduce");
        let src = dir.join("lora40.safetensors");
        let cache = dir.join("cache");
        let tensors: Vec<(&str, &[u8])> = vec![
            ("lora_unet_blocks_0_self_attn_q.lora_down.weight", b"0000"),
            // block 2 is an inserted 2.9B block -> must be dropped
            ("lora_unet_blocks_2_mlp_layer1.lora_down.weight", b"DROP"),
            // block 3 maps back to 2; block 39 maps back to 27
            ("lora_unet_blocks_3_mlp_layer1.lora_down.weight", b"111111"),
            ("lora_unet_blocks_39_mlp_layer2.lora_up.weight", b"22"),
        ];
        write_synthetic_safetensors(&src, &tensors);

        let res = ensure_remapped_anima_lora(&src, 28, &cache)
            .expect("reduce ok")
            .expect("reduced result");
        assert_eq!(res.source_blocks, 40);
        assert_eq!(res.target_blocks, 28);

        let out_path = cache.join(&res.file_name);
        let (hdr_len, hdr) = read_safetensors_header_json(&out_path).unwrap();
        assert_eq!(hdr["__metadata__"]["kirea_block_remap"], "40->28");
        assert_eq!(
            hdr["lora_unet_blocks_0_self_attn_q.lora_down.weight"]["data_offsets"],
            json!([0, 4])
        );
        assert_eq!(
            hdr["lora_unet_blocks_2_mlp_layer1.lora_down.weight"]["data_offsets"],
            json!([4, 10])
        );
        assert_eq!(
            hdr["lora_unet_blocks_27_mlp_layer2.lora_up.weight"]["data_offsets"],
            json!([10, 12])
        );

        let mut f = File::open(&out_path).unwrap();
        f.seek(SeekFrom::Start(8 + hdr_len)).unwrap();
        let mut payload = Vec::new();
        f.read_to_end(&mut payload).unwrap();
        assert_eq!(payload, b"000011111122");
        let _ = fs::remove_dir_all(&dir);
    }
}
