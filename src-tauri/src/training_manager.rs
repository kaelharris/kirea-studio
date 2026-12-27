// Rust port of the Electron TrainingManager (src/main/training/training-manager.ts).
// Owns at most one sd-scripts LoRA training child process, persists jobs into the
// shared character_training_jobs table, and forwards progress/log/completed/
// telemetry events to the renderer. User-visible error strings mirror the
// Electron implementation verbatim.

use crate::hardware_stats::{detect_hardware_stats, drive_root_key, get_disk_free_gb_map};
use crate::huggingface::js_to_fixed;
use crate::model_vault::open_vault_db;
use crate::resolve_legacy_user_data_dir;
use crate::time_util::chrono_now;
use crate::training_store::{
    build_dataset_items, export_dataset_to_disk, get_character_from_db, get_training_job,
    is_inside_any_root, list_all_training_jobs, save_character_adapter, save_training_job,
};
use regex::Regex;
use serde_json::{json, Value};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::{AsyncBufReadExt, AsyncReadExt};
use tokio::process::{Child, Command};
use tokio::time::{sleep, timeout, Duration};

const SUPPORTED_BASE_MODEL_FAMILIES: [&str; 4] = ["sdxl", "illustrious", "pony", "anima"];
const FORCE_KILL_DELAY_MS: u64 = 4000;
const PROCESS_TERMINATION_TIMEOUT_MS: u64 = 8000;
const MAX_SAFETENSORS_HEADER_BYTES: u64 = 50_000_000;
const CLOSE_POLL_INTERVAL_MS: u64 = 200;

static NEXT_TRAINING_SEQ: AtomicU64 = AtomicU64::new(0);

fn now_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

/// JS `Date.now()` + `Math.random().toString(36).slice(2, n)` shaped opaque id.
fn random_id(prefix: &str, suffix_len: usize) -> String {
    let seq = NEXT_TRAINING_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = now_millis();
    let mixed = (nanos as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (seq.wrapping_mul(0xbf58_476d_1ce4_e5b9))
        ^ (std::process::id() as u64).wrapping_mul(0x94d0_49bb_1331_11eb);
    let hex = format!("{mixed:016x}{:08x}", (nanos >> 32) as u64 ^ seq);
    let suffix: String = hex
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(suffix_len)
        .collect();
    format!("{prefix}_{nanos}_{suffix}")
}

/// JS Number → String rendering for the values this module produces
/// (integers without a decimal point, small numbers via serde's shortest form).
fn format_js_number(value: f64) -> String {
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        serde_json::to_string(&value).unwrap_or_else(|_| format!("{value}"))
    }
}

/// JSON number that renders like JS (12.0 → 12).
fn json_num(value: f64) -> Value {
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 9e15 {
        json!(value as i64)
    } else {
        json!(value)
    }
}

/// String(x || "") for JSON scalars, mirroring JS template coercion.
fn js_field_string(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// Number(x ?? fallback) coercion: numbers pass through, numeric strings parse.
fn js_number_field(value: &Value, key: &str, fallback: f64) -> f64 {
    match value.get(key) {
        None | Some(Value::Null) => fallback,
        Some(Value::Number(n)) => n.as_f64().unwrap_or(fallback),
        Some(Value::String(s)) => s.trim().parse::<f64>().unwrap_or(fallback),
        Some(Value::Bool(true)) => 1.0,
        Some(Value::Bool(false)) => 0.0,
        Some(_) => f64::NAN,
    }
}

/// Mirror of sanitizeOutputName() in training-manager.ts. Unicode NFKC
/// normalization is not applied (accepted divergence for exotic names; the JS
/// regex collapses them to `_` the same way for the vast majority of inputs).
pub(crate) fn sanitize_output_name(value: &str) -> String {
    let lower = value.to_lowercase();
    let mut collapsed = String::new();
    let mut in_run = false;
    for ch in lower.chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-' {
            collapsed.push(ch);
            in_run = false;
        } else if !in_run {
            collapsed.push('_');
            in_run = true;
        }
    }
    let trimmed = collapsed
        .trim_matches('_')
        .chars()
        .take(128)
        .collect::<String>();
    let final_name = trimmed.trim_matches('_').to_string();
    if final_name.is_empty() {
        "character_lora".to_string()
    } else {
        final_name
    }
}

/// Non-empty raw string (JS `||` truthiness for config strings).
fn raw_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

/// config.outputDirectory?.trim() style accessor.
fn trimmed_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Node path.resolve() for absolute-or-cwd-relative inputs (lexical only).
fn resolve_lexical(base: &Path, target: &str) -> PathBuf {
    let t = Path::new(target);
    let candidate = if t.is_absolute() {
        t.to_path_buf()
    } else {
        base.join(t)
    };
    normalize_lexical(&candidate)
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    let mut stack: Vec<OsString> = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(std::path::MAIN_SEPARATOR_STR),
            Component::CurDir => {}
            Component::ParentDir => {
                // Node keeps the resolved root when `..` would escape it.
                if !stack.is_empty() {
                    stack.pop();
                }
            }
            Component::Normal(name) => stack.push(name.to_os_string()),
        }
    }
    for name in stack {
        out.push(name);
    }
    out
}

fn cwd() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn read_safetensors_header(file_path: &Path) -> Result<(Value, u64), String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(file_path)
        .map_err(|_| "Safetensors output is empty or is not a regular file.".to_string())?;
    let stat = file
        .metadata()
        .map_err(|_| "Safetensors output is empty or is not a regular file.".to_string())?;
    if !stat.is_file() || stat.len() <= 8 {
        return Err("Safetensors output is empty or is not a regular file.".into());
    }
    let mut length_buffer = [0_u8; 8];
    file.read_exact(&mut length_buffer)
        .map_err(|_| "Safetensors output has a truncated header length.".to_string())?;
    let header_length = u64::from_le_bytes(length_buffer);
    if header_length <= 2
        || header_length > MAX_SAFETENSORS_HEADER_BYTES
        || header_length > stat.len() - 8
    {
        return Err("Safetensors output has an invalid header length.".into());
    }
    let mut header_buffer = vec![0_u8; header_length as usize];
    file.seek(SeekFrom::Start(8))
        .map_err(|_| "Safetensors output has a truncated JSON header.".to_string())?;
    file.read_exact(&mut header_buffer)
        .map_err(|_| "Safetensors output has a truncated JSON header.".to_string())?;
    let parsed: Value = serde_json::from_slice(&header_buffer)
        .map_err(|_| "Safetensors output does not contain a valid JSON header.".to_string())?;
    if !parsed.is_object() {
        return Err("Safetensors output header must be a JSON object.".into());
    }
    Ok((parsed, stat.len() - 8 - header_length))
}

fn validate_safetensors_file(file_path: &Path) -> Result<(), String> {
    let (header, data_bytes) = read_safetensors_header(file_path)?;
    let object = header.as_object().cloned().unwrap_or_default();
    let tensors: Vec<(String, Value)> = object
        .into_iter()
        .filter(|(name, _)| name != "__metadata__")
        .collect();
    if tensors.is_empty() {
        return Err("Safetensors output header contains no tensor entries.".into());
    }
    let mut has_nonempty_tensor = false;
    for (name, descriptor) in tensors {
        if name.is_empty() || !descriptor.is_object() {
            return Err("Safetensors output contains an invalid tensor descriptor.".into());
        }
        let dtype = descriptor
            .get("dtype")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let shape_ok = descriptor
            .get("shape")
            .and_then(Value::as_array)
            .map(|shape| {
                shape.iter().all(|dimension| {
                    dimension
                        .as_f64()
                        .map(|value| value.fract() == 0.0 && value >= 0.0 && value.is_finite())
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false);
        let offsets = descriptor.get("data_offsets").and_then(Value::as_array);
        let valid_offsets = offsets
            .as_ref()
            .map(|values| values.len() == 2)
            .unwrap_or(false);
        if dtype.is_empty() || !shape_ok || !valid_offsets {
            return Err(format!(
                "Safetensors tensor {name} has an invalid descriptor."
            ));
        }
        let values = offsets.unwrap_or_else(|| unreachable!());
        let start = values[0].as_f64().unwrap_or(f64::NAN);
        let end = values[1].as_f64().unwrap_or(f64::NAN);
        if !start.is_finite()
            || !end.is_finite()
            || start.fract() != 0.0
            || end.fract() != 0.0
            || start < 0.0
            || end < start
            || end > data_bytes as f64
        {
            return Err(format!(
                "Safetensors tensor {name} has invalid data offsets."
            ));
        }
        if end > start {
            has_nonempty_tensor = true;
        }
    }
    if !has_nonempty_tensor {
        return Err("Safetensors output contains no nonempty tensor data.".into());
    }
    Ok(())
}

/// JS `line.startsWith("{") && line.endsWith("}")` on the raw line.
fn is_json_object_candidate(line: &str) -> bool {
    line.starts_with('{') && line.ends_with('}')
}

// ---------------------------------------------------------------------------
// Runtime path resolution
// ---------------------------------------------------------------------------

fn venv_python(venv: &Path) -> PathBuf {
    if cfg!(windows) {
        venv.join("Scripts").join("python.exe")
    } else {
        venv.join("bin").join("python")
    }
}

/// Candidate roots in Electron order: packaged resourcesPath first, then cwd
/// (`external/…`), then exe ancestors (dev/release layouts under src-tauri).
fn training_resource_roots(app: &AppHandle) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(dir) = app.path().resource_dir() {
        roots.push(dir);
    }
    roots.push(cwd().join("external"));
    if let Ok(exe) = std::env::current_exe() {
        let mut dir = exe.parent().map(Path::to_path_buf);
        while let Some(current) = dir {
            roots.push(current.join("external"));
            dir = current.parent().map(Path::to_path_buf);
        }
    }
    roots
}

/// Mirror of TrainingManager.resolvePythonPath(), with Anima routing to the
/// preserved isolated anima-venv (PyTorch cu128 + transformers 5.x + Qwen3).
fn resolve_python_path_for_family(app: &AppHandle, family: Option<&str>) -> String {
    if family == Some("anima") {
        if let Some(python) = std::env::var_os("KIREA_ANIMA_TRAINING_PYTHON") {
            let text = python.to_string_lossy().into_owned();
            if !text.trim().is_empty() {
                return text;
            }
        }
        if let Ok(user_data) = resolve_legacy_user_data_dir() {
            let candidate = venv_python(&user_data.join("training").join("anima-venv"));
            if candidate.exists() {
                return candidate.to_string_lossy().into_owned();
            }
        }
    }
    resolve_python_path(app)
}

/// Mirror of TrainingManager.resolvePythonPath().
fn resolve_python_path(app: &AppHandle) -> String {
    if let Some(python) = std::env::var_os("KIREA_TRAINING_PYTHON") {
        return python.to_string_lossy().into_owned();
    }
    if let Some(venv) = std::env::var_os("VIRTUAL_ENV") {
        let candidate = venv_python(Path::new(&venv));
        if candidate.exists() {
            return candidate.to_string_lossy().into_owned();
        }
    }
    for root in training_resource_roots(app) {
        let candidate = venv_python(&root.join("sd-scripts-venv"));
        if candidate.exists() {
            return candidate.to_string_lossy().into_owned();
        }
    }
    "python".to_string()
}

/// Mirror of TrainingManager.resolveAdapterPath().
fn resolve_adapter_path(app: &AppHandle) -> Option<PathBuf> {
    for root in training_resource_roots(app) {
        let direct = root.join("training").join("sd_scripts_adapter.py");
        if direct.is_file() {
            return Some(direct);
        }
        let nested = root
            .join("external")
            .join("training")
            .join("sd_scripts_adapter.py");
        if nested.is_file() {
            return Some(nested);
        }
    }
    None
}

/// Family-aware sd-scripts entry point lookup.
/// Anima uses `anima_train_network.py` in `<userData>/training/anima-sd-scripts`.
fn resolve_sd_scripts_path_for_family(
    app: &AppHandle,
    adapter_path: Option<&Path>,
    family: Option<&str>,
) -> Option<PathBuf> {
    let is_anima = family == Some("anima");
    let script_name = if is_anima {
        "anima_train_network.py"
    } else {
        "sdxl_train_network.py"
    };
    if is_anima {
        if let Some(dir) = std::env::var_os("KIREA_ANIMA_SD_SCRIPTS_DIR") {
            let candidate = PathBuf::from(dir).join(script_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        if let Ok(user_data) = resolve_legacy_user_data_dir() {
            let candidate = user_data
                .join("training")
                .join("anima-sd-scripts")
                .join(script_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Some(adapter) = adapter_path {
        let sibling = adapter
            .parent()?
            .parent()?
            .join("sd-scripts")
            .join(script_name);
        if sibling.is_file() {
            return Some(sibling);
        }
    }
    for root in training_resource_roots(app) {
        let direct = root.join("sd-scripts").join(script_name);
        if direct.is_file() {
            return Some(direct);
        }
        let nested = root.join("external").join("sd-scripts").join(script_name);
        if nested.is_file() {
            return Some(nested);
        }
    }
    None
}

fn recommend_anima_blocks_to_swap(vram_total_mb: u64) -> i64 {
    if vram_total_mb >= 14500 {
        0
    } else if vram_total_mb >= 11500 {
        8
    } else {
        16
    }
}

fn find_model_file_matching(
    dir: &Path,
    exact: &str,
    needle_a: &str,
    needle_b: &str,
) -> Option<PathBuf> {
    let direct = dir.join(exact);
    if direct.is_file() {
        return Some(crate::path_safety::strip_windows_verbatim_prefix(direct));
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return None;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if name.ends_with(".safetensors") && name.contains(needle_a) && name.contains(needle_b) {
            return Some(crate::path_safety::strip_windows_verbatim_prefix(path));
        }
    }
    None
}

fn resolve_anima_companion_paths(
    app: &AppHandle,
    config: &Value,
) -> (Option<PathBuf>, Option<PathBuf>) {
    let mut qwen3 = trimmed_str(config, "qwen3Path").map(PathBuf::from);
    let mut vae = trimmed_str(config, "vaePath").map(PathBuf::from);
    if qwen3.is_some() && vae.is_some() {
        return (qwen3, vae);
    }
    let Ok(approved_root) = managed_models_dir() else {
        return (qwen3, vae);
    };
    let models_root = crate::native_runtime::settings_for_app(app)
        .map(|settings| {
            crate::download_manager::resolve_civitai_models_root(&settings, &approved_root)
        })
        .unwrap_or(approved_root);
    if qwen3.is_none() {
        qwen3 = find_model_file_matching(
            &models_root.join("text_encoders"),
            "qwen_3_06b_base.safetensors",
            "qwen",
            "06b",
        )
        .or_else(|| {
            find_model_file_matching(
                &models_root.join("clip"),
                "qwen_3_06b_base.safetensors",
                "qwen",
                "06b",
            )
        });
    }
    if vae.is_none() {
        vae = find_model_file_matching(
            &models_root.join("vae"),
            "qwen_image_vae.safetensors",
            "qwen",
            "vae",
        );
    }
    (qwen3, vae)
}

fn training_install_subdir(base_model_family: Option<&str>) -> &'static str {
    if base_model_family
        .map(|f| f.trim().eq_ignore_ascii_case("anima"))
        .unwrap_or(false)
    {
        "anima"
    } else {
        "kirea_trained"
    }
}

fn count_anima_dit_blocks(header: &str) -> usize {
    let Ok(re) = Regex::new(r"(?:diffusion_model\.|net\.|transformer\.)?blocks\.(\d+)\.") else {
        return 0;
    };
    let mut max_idx: Option<usize> = None;
    for caps in re.captures_iter(header) {
        if let Some(m) = caps.get(1) {
            // Skip llm_adapter.blocks.N.
            let start = caps.get(0).map(|g| g.start()).unwrap_or(0);
            let prefix_slice = &header[start.saturating_sub(16)..start];
            if prefix_slice.contains("llm_adapter") {
                continue;
            }
            if let Ok(idx) = m.as_str().parse::<usize>() {
                max_idx = Some(max_idx.map_or(idx, |prev| prev.max(idx)));
            }
        }
    }
    max_idx.map(|i| i + 1).unwrap_or(0)
}

fn managed_models_dir() -> Result<PathBuf, String> {
    Ok(resolve_legacy_user_data_dir()?.join("models"))
}

/// Electron paths.tempDir (<userData>/temp) with os.tmpdir() fallback.
fn training_temp_root() -> PathBuf {
    resolve_legacy_user_data_dir()
        .map(|dir| dir.join("temp"))
        .unwrap_or_else(|_| std::env::temp_dir())
}

fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."))
}

// ---------------------------------------------------------------------------
// Manager state
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ActiveSlot {
    job_id: Option<String>,
    job: Option<Value>,
    child: Option<Child>,
    temp_dir: Option<PathBuf>,
    loss_history: Vec<Value>,
    smoothed_loss: f64,
    step_durations: Vec<f64>,
    last_saved_checkpoint: Option<String>,
    lease: Option<crate::resource_engine::WorkloadLease>,
}

pub(crate) struct TrainingManager {
    slot: Mutex<ActiveSlot>,
    disposed: AtomicBool,
}

impl TrainingManager {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            slot: Mutex::new(ActiveSlot::default()),
            disposed: AtomicBool::new(false),
        })
    }

    fn is_disposed(&self) -> bool {
        self.disposed.load(Ordering::SeqCst)
    }

    fn with_slot<T>(&self, action: impl FnOnce(&mut ActiveSlot) -> T) -> T {
        let mut guard = self.slot.lock().expect("training slot lock poisoned");
        action(&mut guard)
    }

    fn active_job_id(&self) -> Option<String> {
        self.with_slot(|slot| slot.job_id.clone())
    }

    fn child_pid(&self, job_id: &str) -> Option<u32> {
        self.with_slot(|slot| {
            if slot.job_id.as_deref() == Some(job_id) {
                slot.child.as_ref().and_then(Child::id)
            } else {
                None
            }
        })
    }

    fn snapshot_temp_dir(&self, job_id: &str) -> Option<PathBuf> {
        self.with_slot(|slot| {
            if slot.job_id.as_deref() == Some(job_id) {
                slot.temp_dir.clone()
            } else {
                None
            }
        })
    }

    /// JS force-kill fallback: if the process is still alive, kill it.
    fn force_kill_still_running(&self, job_id: &str) {
        self.with_slot(|slot| {
            if slot.job_id.as_deref() != Some(job_id) {
                return;
            }
            if let Some(child) = slot.child.as_mut() {
                if matches!(child.try_wait(), Ok(None)) {
                    let _ = child.start_kill();
                }
            }
        });
    }

    /// Returns Some(exit code) once the child has exited (None code = killed by
    /// signal, matching JS `close` with a null exit code), None while pending,
    /// and Some(-9999) sentinel when the slot no longer belongs to this job.
    fn poll_child_exit(&self, job_id: &str) -> Option<Option<i32>> {
        self.with_slot(|slot| {
            if slot.job_id.as_deref() != Some(job_id) {
                return Some(None);
            }
            let child = slot.child.as_mut()?;
            match child.try_wait() {
                Ok(Some(status)) => {
                    let code = status.code();
                    slot.child = None;
                    Some(code)
                }
                Ok(None) => None,
                Err(_) => {
                    slot.child = None;
                    Some(Some(-1))
                }
            }
        })
    }

    fn release_reservation(&self, job_id: &str) {
        self.with_slot(|slot| {
            if slot.job_id.as_deref() != Some(job_id) {
                return;
            }
            slot.job_id = None;
            slot.job = None;
            slot.child = None;
            slot.temp_dir = None;
            slot.loss_history.clear();
            slot.smoothed_loss = 0.0;
            slot.step_durations.clear();
            slot.last_saved_checkpoint = None;
            slot.lease = None;
        });
    }

    fn cleanup_dir(dir: Option<PathBuf>) {
        let Some(dir) = dir else { return };
        tauri::async_runtime::spawn(async move {
            let _ = tokio::fs::remove_dir_all(&dir).await;
        });
    }

    fn fail_job(&self, job_id: &str, error: &str) {
        let job = self.with_slot(|slot| {
            if slot.job_id.as_deref() != Some(job_id) {
                return None;
            }
            let mut job = slot.job.clone()?;
            let status = job["status"].as_str().unwrap_or("");
            if status != "RUNNING" && status != "QUEUED" {
                return None;
            }
            job["status"] = json!("FAILED");
            job["completedAt"] = json!(chrono_now());
            job["errorMessage"] = json!(error);
            slot.job = Some(job.clone());
            Some(job)
        });
        // JS failJob also emits the internal-only `characters:trainingFailed`
        // channel, which has no preload/renderer consumer; skipped by design.
        if let Some(job) = job {
            let _ = save_training_job(&job);
        }
    }

    fn mark_paused(&self, job_id: &str) -> Option<Value> {
        let job = self.with_slot(|slot| {
            if slot.job_id.as_deref() != Some(job_id) {
                return None;
            }
            let mut job = slot
                .job
                .clone()
                .or_else(|| get_training_job_by_id(job_id))?;
            let status = job["status"].as_str().unwrap_or("");
            if status != "RUNNING" && status != "QUEUED" {
                return None;
            }
            job["status"] = json!("PAUSED");
            job["errorMessage"] = Value::Null;
            if let Some(checkpoint) = slot.last_saved_checkpoint.clone() {
                job["outputAdapterPath"] = json!(checkpoint);
            }
            slot.job = Some(job.clone());
            Some(job)
        })?;
        let _ = save_training_job(&job);
        Some(job)
    }

    fn mark_cancelled(&self, job_id: &str) -> bool {
        let job = self.with_slot(|slot| {
            if slot.job_id.as_deref() != Some(job_id) {
                return None;
            }
            let mut job = slot
                .job
                .clone()
                .or_else(|| get_training_job_by_id(job_id))?;
            let status = job["status"].as_str().unwrap_or("");
            if status != "RUNNING" && status != "QUEUED" {
                return None;
            }
            job["status"] = json!("CANCELLED");
            job["completedAt"] = json!(chrono_now());
            job["errorMessage"] = json!("Training cancelled by user.");
            if let Some(checkpoint) = slot.last_saved_checkpoint.clone() {
                job["outputAdapterPath"] = json!(checkpoint);
            }
            slot.job = Some(job.clone());
            Some(job)
        });
        // JS markCancelled emits the internal-only `characters:trainingCancelled`
        // channel; no renderer consumer, skipped by design.
        match job {
            Some(job) => save_training_job(&job).is_ok(),
            None => false,
        }
    }

    fn set_running_child(&self, job_id: &str, child: Child) {
        self.with_slot(|slot| {
            if slot.job_id.as_deref() == Some(job_id) {
                slot.child = Some(child);
            }
        });
    }
}

fn get_training_job_by_id(job_id: &str) -> Option<Value> {
    let connection = open_vault_db().ok()?;
    get_training_job(&connection, job_id).ok().flatten()
}

/// Mirror of terminateProcess(): arm the 4s force-kill fallback first, then
/// taskkill the process tree (bounded 8s), killing the owned child if taskkill
/// itself fails.
fn terminate_process(manager: Arc<TrainingManager>, job_id: String, pid: Option<u32>) {
    tauri::async_runtime::spawn(async move {
        let timer_manager = Arc::clone(&manager);
        let timer_job = job_id.clone();
        tauri::async_runtime::spawn(async move {
            sleep(Duration::from_millis(FORCE_KILL_DELAY_MS)).await;
            timer_manager.force_kill_still_running(&timer_job);
        });
        let Some(pid) = pid else {
            manager.force_kill_still_running(&job_id);
            return;
        };
        #[cfg(windows)]
        {
            let mut command = Command::new("taskkill");
            command
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(0x0800_0000);
            let killed = match timeout(
                Duration::from_millis(PROCESS_TERMINATION_TIMEOUT_MS),
                command.output(),
            )
            .await
            {
                Ok(Ok(status)) => status.status.success(),
                _ => false,
            };
            if !killed {
                manager.force_kill_still_running(&job_id);
            }
        }
        #[cfg(not(windows))]
        {
            manager.force_kill_still_running(&job_id);
        }
    });
}

// ---------------------------------------------------------------------------
// Job context shared by the reader tasks
// ---------------------------------------------------------------------------

struct JobContext {
    app: AppHandle,
    manager: Arc<TrainingManager>,
    job_id: String,
    character_id: String,
    output_dir: PathBuf,
    expected_output_path: PathBuf,
    config: Value,
}

impl JobContext {
    fn emit(&self, event: &str, payload: Value) {
        let _ = self.app.emit(event, payload);
    }

    fn is_still_active(&self) -> bool {
        !self.manager.is_disposed()
            && self.manager.active_job_id().as_deref() == Some(self.job_id.as_str())
    }

    fn append_log_and_emit(&self, line: &str) {
        self.manager.with_slot(|slot| {
            if slot.job_id.as_deref() != Some(self.job_id.as_str()) || self.manager.is_disposed() {
                return;
            }
            if let Some(job) = slot.job.as_mut() {
                let text = job["logsText"].as_str().unwrap_or_default().to_string();
                job["logsText"] = json!(format!("{text}{line}\n"));
            }
            self.emit("training-log", json!({"jobId": self.job_id, "line": line}));
        });
    }

    fn is_inside_output_dir(&self, candidate: &Path) -> bool {
        is_inside_any_root(candidate, std::slice::from_ref(&self.output_dir))
    }
}

// ---------------------------------------------------------------------------
// Preflight
// ---------------------------------------------------------------------------

struct TorchRuntime {
    version: Option<String>,
    error: Option<String>,
}

async fn check_torch_runtime(python_path: &str) -> TorchRuntime {
    let mut command = Command::new(python_path);
    command
        .args(["-c", "import torch; print(torch.__version__)"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        command.creation_flags(0x0800_0000);
    }
    match timeout(Duration::from_secs(10), command.output()).await {
        Err(_) => TorchRuntime {
            version: None,
            error: Some("Python runtime or PyTorch import failed.".into()),
        },
        Ok(Err(error)) => TorchRuntime {
            version: None,
            error: Some(format!("{error}")),
        },
        Ok(Ok(output)) => {
            if !output.status.success() {
                let detail = String::from_utf8_lossy(&output.stderr)
                    .trim()
                    .chars()
                    .take(4096)
                    .collect::<String>();
                TorchRuntime {
                    version: None,
                    error: Some(if detail.is_empty() {
                        "Python runtime or PyTorch import failed.".into()
                    } else {
                        detail
                    }),
                }
            } else {
                let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
                let Ok(re) = Regex::new(r"^\d+\.\d+(?:\.\d+)?(?:[+].*)?$") else {
                    return TorchRuntime {
                        version: None,
                        error: None,
                    };
                };
                TorchRuntime {
                    version: if re.is_match(&version) {
                        Some(version)
                    } else {
                        None
                    },
                    error: None,
                }
            }
        }
    }
}

fn inspect_base_checkpoint(
    checkpoint_path: &Path,
    family: Option<&str>,
) -> Result<(Vec<String>, Option<String>), ()> {
    use std::io::Read;
    let mut advisories = Vec::new();
    let lowered_path = checkpoint_path.to_string_lossy().to_ascii_lowercase();
    if !lowered_path.ends_with(".safetensors") {
        return Ok((advisories, None));
    }
    // JS openSync failures propagate to the caller's catch and are only
    // logged (no blocker/advisory), matching that behavior here.
    let mut file = std::fs::File::open(checkpoint_path).map_err(|_| ())?;
    let mut length_buffer = [0_u8; 8];
    if file.read_exact(&mut length_buffer).is_err() {
        return Ok((
            advisories,
            Some("Selected checkpoint has a truncated safetensors header.".into()),
        ));
    }
    let header_length = u64::from_le_bytes(length_buffer);
    let Ok(stat) = file.metadata() else {
        return Ok((
            advisories,
            Some("Selected checkpoint has a truncated safetensors header.".into()),
        ));
    };
    let file_size = stat.len();
    if header_length <= 2
        || header_length > MAX_SAFETENSORS_HEADER_BYTES
        || header_length > file_size.saturating_sub(8)
    {
        return Ok((
            advisories,
            Some("Selected checkpoint has an invalid safetensors header.".into()),
        ));
    }
    let mut header_buffer = vec![0_u8; header_length as usize];
    if file.read_exact(&mut header_buffer).is_err() {
        return Ok((
            advisories,
            Some("Selected checkpoint has a truncated safetensors header.".into()),
        ));
    }
    let header = String::from_utf8_lossy(&header_buffer).into_owned();
    if family == Some("anima") {
        let has_dit = header.contains("blocks.0.")
            || header.contains("diffusion_model.blocks.0.")
            || header.contains("net.blocks.0.");
        if !has_dit {
            return Ok((
                advisories,
                Some("Selected checkpoint does not contain Anima DiT block tensors.".into()),
            ));
        }
        let block_count = count_anima_dit_blocks(&header);
        if block_count > 28 {
            advisories.push(format!(
                "Selected Anima checkpoint has {block_count} DiT blocks. Training on a 28-block base (e.g. anima-aesthetic-v1.1.safetensors) is recommended so the LoRA auto-remaps cleanly across 28-, 40-, and 52-block checkpoints."
            ));
        }
        if !header.contains("llm_adapter.") {
            advisories.push(
                "Checkpoint header does not contain llm_adapter tensors; adapter LR tuning will be skipped if absent.".into(),
            );
        }
        return Ok((advisories, None));
    }
    if !header.contains("model.diffusion_model.") {
        return Ok((
            advisories,
            Some("Selected checkpoint does not contain SDXL UNet architecture tensors.".into()),
        ));
    }
    if !header.contains("first_stage_model.") {
        advisories
            .push("Checkpoint is missing embedded VAE; external SDXL VAE will be required.".into());
    }
    if !header.contains("conditioner.embedders.0.") || !header.contains("conditioner.embedders.1.")
    {
        advisories.push("Checkpoint is missing one or both embedded CLIP text encoders.".into());
    }
    Ok((advisories, None))
}

fn resolve_output_dir(
    character_name: &str,
    config: &Value,
    approved_root: &Path,
) -> Result<PathBuf, String> {
    let requested = trimmed_str(config, "outputDirectory")
        .unwrap_or_default()
        .to_string();
    let output_dir = if requested.is_empty() {
        approved_root
            .join("loras")
            .join("characters")
            .join(sanitize_output_name(character_name))
    } else {
        resolve_lexical(&cwd(), &requested)
    };
    let output_dir = normalize_lexical(&output_dir);
    let roots = [approved_root.to_path_buf()];
    if !is_inside_any_root(&output_dir, &roots) {
        return Err("Training outputDirectory must be inside the managed models directory.".into());
    }
    Ok(output_dir)
}

fn trigger_token_fallback(name: &str) -> String {
    let lowered = name.to_lowercase();
    let mut out = String::from("kirea_");
    for ch in lowered.chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    out
}

async fn preflight_impl(
    app: &AppHandle,
    character_id: &str,
    config_partial: Option<&Value>,
) -> Result<Value, String> {
    let empty = json!({});
    let config_value = config_partial.unwrap_or(&empty);
    let connection = open_vault_db()?;
    let character = get_character_from_db(&connection, character_id)?
        .ok_or_else(|| format!("Character {character_id} not found."))?;
    drop(connection);

    let mut blockers: Vec<String> = Vec::new();
    let mut advisories: Vec<String> = Vec::new();
    let approved_root = managed_models_dir()?;
    let models_text = approved_root.to_string_lossy().into_owned();
    let hw = detect_hardware_stats(std::slice::from_ref(&models_text)).await;
    let family = config_partial.and_then(|c| raw_str(c, "baseModelFamily"));
    let is_anima = family == Some("anima");
    let python_path = resolve_python_path_for_family(app, family);
    let disk_map = get_disk_free_gb_map(&[
        models_text.clone(),
        home_dir().to_string_lossy().into_owned(),
    ]);
    // JS takes Object.values(diskMap)[0] ?? 25 with insertion order
    // [models drive, home drive].
    let models_key = drive_root_key(&approved_root).0;
    let home_key = drive_root_key(&home_dir()).0;
    let disk_free_gb = disk_map
        .get(&models_key)
        .or_else(|| disk_map.get(&home_key))
        .copied()
        .unwrap_or(25.0);
    let adapter_path = resolve_adapter_path(app);
    let sd_scripts_path = resolve_sd_scripts_path_for_family(app, adapter_path.as_deref(), family);

    if adapter_path.is_none() {
        blockers.push("The sd-scripts training adapter was not found.".into());
    }
    if sd_scripts_path.is_none() {
        if is_anima {
            blockers.push(
                "The Anima anima_train_network.py entry point was not found in training/anima-sd-scripts.".into(),
            );
        } else {
            blockers.push("The sd-scripts sdxl_train_network.py entry point was not found.".into());
        }
    }
    if let Some(family) = family {
        if !SUPPORTED_BASE_MODEL_FAMILIES.contains(&family) {
            blockers.push(format!("Unsupported base model family: {family}"));
        }
    }
    let (anima_qwen3_path, anima_vae_path) = if is_anima {
        resolve_anima_companion_paths(app, config_value)
    } else {
        (None, None)
    };
    if is_anima {
        match &anima_qwen3_path {
            Some(p) if p.is_file() => {}
            Some(p) => blockers.push(format!(
                "Anima Qwen3 text encoder not found: {}",
                p.display()
            )),
            None => blockers.push(
                "Anima Qwen3 text encoder (qwen_3_06b_base.safetensors) not found in models/text_encoders.".into(),
            ),
        }
        match &anima_vae_path {
            Some(p) if p.is_file() => {}
            Some(p) => blockers.push(format!("Anima VAE not found: {}", p.display())),
            None => blockers
                .push("Anima VAE (qwen_image_vae.safetensors) not found in models/vae.".into()),
        }
    }
    if config_partial
        .and_then(|c| raw_str(c, "outputDirectory"))
        .is_some()
    {
        if let Err(error) = resolve_output_dir(
            character["name"].as_str().unwrap_or_default(),
            config_value,
            &approved_root,
        ) {
            blockers.push(error);
        }
    }

    let dataset_items = build_dataset_items(&character, true);
    let selected_count = dataset_items
        .iter()
        .filter(|item| item["selected"].as_bool() == Some(true))
        .count();
    let existing_file_count = dataset_items
        .iter()
        .filter(|item| item["selected"].as_bool() == Some(true))
        .filter(|item| {
            item["filePath"]
                .as_str()
                .map(|p| Path::new(p).is_file())
                .unwrap_or(false)
        })
        .count();
    let candidate_checkpoint = config_partial
        .and_then(|c| raw_str(c, "baseCheckpointPath"))
        .or_else(|| raw_str(&character, "checkpointPath"))
        .map(str::to_string);
    let model_available = candidate_checkpoint
        .as_deref()
        .map(|path| Path::new(path).exists())
        .unwrap_or(false);

    if candidate_checkpoint.is_none() {
        blockers.push(
            "A base model checkpoint must be configured on the character or training config."
                .into(),
        );
    } else if !model_available {
        blockers.push(format!(
            "Base model checkpoint not found: {}",
            candidate_checkpoint.clone().unwrap_or_default()
        ));
    } else if let Some(path) = &candidate_checkpoint {
        match inspect_base_checkpoint(Path::new(path), family) {
            Ok((checkpoint_advisories, blocker)) => {
                if let Some(blocker) = blocker {
                    blockers.push(blocker);
                }
                advisories.extend(checkpoint_advisories);
            }
            Err(()) => {
                // Electron only logs "Could not inspect checkpoint header".
            }
        }
    }

    let recommended_blocks_to_swap = recommend_anima_blocks_to_swap(hw.vram_total_mb);
    if !hw.available {
        blockers.push(
            "No CUDA-compatible GPU detected. Character LoRA training requires an NVIDIA GPU."
                .into(),
        );
    } else if is_anima && recommended_blocks_to_swap > 0 {
        advisories.push(format!(
            "VRAM is {} GB. Recommending blocksToSwap = {recommended_blocks_to_swap} with bf16 + AdamW8bit for safe Anima training.",
            (hw.vram_total_mb as f64 / 1024.0).round() as i64
        ));
    } else if hw.vram_total_mb < 12000 {
        advisories.push(format!(
            "VRAM is {} GB. Training with batch size 1 and fp16 precision is recommended.",
            (hw.vram_total_mb as f64 / 1024.0).round() as i64
        ));
    }
    if disk_free_gb < 8.0 {
        blockers.push(format!(
            "Output drive has only {} GB free. At least 8 GB is required for dataset preparation and model weights.",
            format_js_number(disk_free_gb)
        ));
    }
    if selected_count < 2 {
        blockers.push(format!(
            "Character has only {selected_count} approved reference image(s). At least 2 approved references are required."
        ));
    } else if existing_file_count < 2 {
        blockers.push(format!(
            "Only {existing_file_count} approved dataset image file(s) exist on disk. Verify missing dataset paths."
        ));
    } else if is_anima && selected_count < 12 {
        advisories.push(format!(
            "Dataset has {selected_count} images. 12 to 50 diverse images give stronger Anima likeness and outfit independence."
        ));
    } else if !is_anima && selected_count < 6 {
        advisories.push(format!(
            "Character has {selected_count} references. 6 to 15 diverse images provide the best likeness without overfitting."
        ));
    }

    let torch_runtime = check_torch_runtime(&python_path).await;
    let backend_available = torch_runtime.version.is_some();
    if !backend_available {
        blockers.push(format!(
            "Python training runtime or PyTorch import check failed: {}",
            torch_runtime.error.as_deref().unwrap_or("unknown error")
        ));
    }

    let trigger_token = raw_str(config_value, "triggerToken")
        .or_else(|| {
            character
                .get("dna")
                .and_then(|dna| raw_str(dna, "triggerToken"))
        })
        .map(str::to_string)
        .or_else(|| {
            character["triggerWords"]
                .get(0)
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| trigger_token_fallback(character["name"].as_str().unwrap_or_default()));

    // Automatic dataset caption & trigger coverage validation
    let mut empty_captions = 0_usize;
    let mut missing_trigger = 0_usize;
    let trigger_lower = trigger_token.trim().to_ascii_lowercase();
    for item in dataset_items
        .iter()
        .filter(|i| i["selected"].as_bool() == Some(true))
    {
        let caption = item["caption"].as_str().unwrap_or("").trim();
        if caption.is_empty() {
            empty_captions += 1;
            if !trigger_lower.is_empty() {
                missing_trigger += 1;
            }
        } else if !trigger_lower.is_empty()
            && !caption.to_ascii_lowercase().contains(&trigger_lower)
        {
            missing_trigger += 1;
        }
    }
    if empty_captions > 0 {
        advisories.push(format!(
            "{empty_captions} approved image(s) have empty captions. Rich tag captions improve outfit and background independence."
        ));
    }
    if !trigger_lower.is_empty() && missing_trigger > 0 {
        advisories.push(format!(
            "{missing_trigger} caption(s) do not contain trigger token \"{trigger_token}\". Place it first for keep_tokens = 1."
        ));
    }

    let recommended_preset = if is_anima {
        json!({
            "baseModelFamily": "anima",
            "baseCheckpointPath": candidate_checkpoint.clone().unwrap_or_default(),
            "triggerToken": trigger_token,
            "rank": 32,
            "alpha": 16,
            "learningRate": 0.0001,
            "llmAdapterLr": 0.00005,
            "trainLlmAdapter": true,
            "epochs": 24,
            "repeats": 2,
            "batchSize": 1,
            "resolution": 1024,
            "gradientAccumulationSteps": 2,
            "gradientCheckpointing": true,
            "precision": "bf16",
            "optimizerType": "AdamW8bit",
            "lrScheduler": "cosine",
            "lrWarmupSteps": 40,
            "timestepSampling": "sigmoid",
            "discreteFlowShift": 1.0,
            "saveEveryNEpochs": 4,
            "blocksToSwap": recommended_blocks_to_swap,
            "qwen3Path": anima_qwen3_path.as_ref().map(|p| p.to_string_lossy().into_owned()),
            "vaePath": anima_vae_path.as_ref().map(|p| p.to_string_lossy().into_owned()),
        })
    } else {
        json!({
            "baseModelFamily": family.unwrap_or("illustrious"),
            "baseCheckpointPath": candidate_checkpoint.clone().unwrap_or_default(),
            "triggerToken": trigger_token,
            "rank": 16,
            "alpha": 16,
            "learningRate": 0.0001,
            "epochs": 10,
            "batchSize": 1,
            "resolution": 1024,
            "gradientAccumulationSteps": 1,
            "gradientCheckpointing": true,
            "precision": "fp16",
        })
    };

    Ok(json!({
        "ready": blockers.is_empty(),
        "canTrain": blockers.is_empty(),
        "gpuName": hw.name,
        "vramTotalMB": hw.vram_total_mb,
        "vramFreeMB": hw.vram_free_mb,
        "systemRamMB": hw.system_ram_total_mb,
        "diskFreeGB": disk_free_gb,
        "modelAvailable": model_available,
        "modelPath": candidate_checkpoint,
        "datasetValid": selected_count >= 2,
        "datasetImageCount": selected_count,
        "backendAvailable": backend_available,
        "pythonPath": python_path,
        "torchVersion": torch_runtime.version,
        "cudaAvailable": hw.available,
        "blockers": blockers,
        "advisories": advisories,
        "recommendedPreset": recommended_preset,
    }))
}

#[tauri::command]
pub(crate) async fn preflight_character_training(
    app: AppHandle,
    character_id: String,
    config: Option<Value>,
) -> Result<Value, String> {
    validate_bridged_id(&character_id)?;
    if let Some(config) = &config {
        validate_config_shape(config, true)?;
    }
    preflight_impl(&app, &character_id, config.as_ref()).await
}

fn validate_bridged_id(id: &str) -> Result<(), String> {
    // Mirrors z.string().min(1).max(64) on characterId/jobId; zod rejects with
    // a structured issue list, so the message text is the shared parity hint.
    if id.is_empty() || id.chars().count() > 64 {
        return Err("Invalid input for this Tauri Image Studio parity command.".into());
    }
    Ok(())
}

/// Mirrors CharacterTrainingConfigSchema (zod) bounds in schemas.ts; `partial`
/// relaxes requiredness like `.partial()`. The schema is `.strict()`, so
/// unrecognized keys are rejected. Unseen in Electron user strings (zod issue
/// JSON), these messages keep the shared "Invalid training config:" prefix.
fn validate_config_shape(config: &Value, partial: bool) -> Result<(), String> {
    let object = config
        .as_object()
        .ok_or_else(|| "Invalid training config: expected an object.".to_string())?;
    const ALLOWED: [&str; 29] = [
        "baseModelFamily",
        "baseCheckpointPath",
        "triggerToken",
        "datasetId",
        "datasetVersion",
        "rank",
        "alpha",
        "learningRate",
        "epochs",
        "batchSize",
        "resolution",
        "gradientAccumulationSteps",
        "gradientCheckpointing",
        "precision",
        "outputDirectory",
        "saveEveryNEpochs",
        "repeats",
        "resumeFromCheckpoint",
        "trainLlmAdapter",
        "llmAdapterLr",
        "timestepSampling",
        "discreteFlowShift",
        "optimizerType",
        "lrScheduler",
        "lrWarmupSteps",
        "blocksToSwap",
        "qwen3Path",
        "vaePath",
        "samplePrompt",
    ];
    for key in object.keys() {
        if !ALLOWED.contains(&key.as_str()) {
            return Err(format!(
                "Invalid training config: unrecognized key \"{key}\"."
            ));
        }
    }
    let has = |key: &str| object.contains_key(key);
    let fail = |message: String| Err::<(), String>(message);

    match object.get("baseModelFamily") {
        Some(Value::String(value)) if SUPPORTED_BASE_MODEL_FAMILIES.contains(&value.as_str()) => {}
        Some(_) if partial => {
            return fail("Invalid training config: baseModelFamily must be one of \"sdxl\", \"illustrious\", \"pony\", \"anima\".".into())
        }
        None if partial => {}
        _ => {
            return fail("Invalid training config: baseModelFamily must be one of \"sdxl\", \"illustrious\", \"pony\", \"anima\".".into())
        }
    }
    let string_field = |key: &str, min: usize, max: usize| -> Result<(), String> {
        let ok = matches!(object.get(key), Some(Value::String(v)) if v.chars().count() >= min && v.chars().count() <= max);
        if ok || (partial && !has(key)) {
            Ok(())
        } else {
            fail(format!(
                "Invalid training config: {key} must be a string of {min} to {max} characters."
            ))
        }
    };
    string_field("baseCheckpointPath", 1, 1024)?;
    string_field("triggerToken", 1, 200)?;
    for key in ["datasetId", "datasetVersion"] {
        if let Some(value) = object.get(key) {
            if !value.is_string() {
                return fail(format!("Invalid training config: {key} must be a string."));
            }
        }
    }
    if let Some(dir) = object.get("outputDirectory") {
        let ok = matches!(dir, Value::String(v) if !v.is_empty() && v.chars().count() <= 1024);
        if !ok {
            return fail(
                "Invalid training config: outputDirectory must be a string of 1 to 1024 characters."
                    .into(),
            );
        }
    }
    let int_field = |key: &str, min: i64, max: i64, optional_in_full: bool| -> Result<(), String> {
        let ok = matches!(object.get(key), Some(v) if v.as_i64().map(|i| (min..=max).contains(&i)).unwrap_or(false));
        if ok || (!has(key) && (partial || optional_in_full)) {
            Ok(())
        } else {
            fail(format!(
                "Invalid training config: {key} must be an integer between {min} and {max}."
            ))
        }
    };
    int_field("rank", 1, 256, false)?;
    let alpha_ok = matches!(object.get("alpha"), Some(v) if v.as_f64().map(|n| (1.0..=256.0).contains(&n)).unwrap_or(false));
    if !(alpha_ok || (partial && !has("alpha"))) {
        return fail("Invalid training config: alpha must be a number between 1 and 256.".into());
    }
    let lr_ok = matches!(object.get("learningRate"), Some(v) if v.as_f64().map(|n| n > 0.0 && n.is_finite()).unwrap_or(false));
    if !(lr_ok || (partial && !has("learningRate"))) {
        return fail("Invalid training config: learningRate must be a positive number.".into());
    }
    int_field("epochs", 1, 1000, false)?;
    int_field("batchSize", 1, 32, false)?;
    int_field("resolution", 256, 2048, false)?;
    int_field("gradientAccumulationSteps", 1, 64, true)?;
    if let Some(value) = object.get("gradientCheckpointing") {
        if !value.is_boolean() {
            return fail(
                "Invalid training config: gradientCheckpointing must be a boolean.".into(),
            );
        }
    }
    if let Some(value) = object.get("precision") {
        if !matches!(value.as_str(), Some("fp16" | "bf16" | "fp32")) {
            return fail(
                "Invalid training config: precision must be one of \"fp16\", \"bf16\", \"fp32\"."
                    .into(),
            );
        }
    }
    int_field("saveEveryNEpochs", 0, 1000, true)?;
    int_field("repeats", 1, 50, true)?;
    if let Some(resume) = object.get("resumeFromCheckpoint") {
        let ok =
            matches!(resume, Value::String(v) if !v.trim().is_empty() && v.chars().count() <= 1024);
        if !ok {
            return fail(
                "Invalid training config: resumeFromCheckpoint must be a non-empty path up to 1024 characters."
                    .into(),
            );
        }
    }
    if let Some(v) = object.get("trainLlmAdapter") {
        if !v.is_boolean() {
            return fail("Invalid training config: trainLlmAdapter must be a boolean.".into());
        }
    }
    if let Some(v) = object.get("llmAdapterLr") {
        let ok = v
            .as_f64()
            .map(|n| n > 0.0 && n.is_finite())
            .unwrap_or(false);
        if !ok {
            return fail("Invalid training config: llmAdapterLr must be a positive number.".into());
        }
    }
    if let Some(v) = object.get("timestepSampling") {
        if !matches!(v.as_str(), Some("sigmoid" | "uniform" | "shift")) {
            return fail(
                "Invalid training config: timestepSampling must be \"sigmoid\", \"uniform\", or \"shift\"."
                    .into(),
            );
        }
    }
    if let Some(v) = object.get("discreteFlowShift") {
        let ok = v
            .as_f64()
            .map(|n| n.is_finite() && (0.1..=10.0).contains(&n))
            .unwrap_or(false);
        if !ok {
            return fail(
                "Invalid training config: discreteFlowShift must be a number between 0.1 and 10.0."
                    .into(),
            );
        }
    }
    if let Some(v) = object.get("optimizerType") {
        if !matches!(v.as_str(), Some("AdamW8bit" | "AdamW" | "Adafactor")) {
            return fail(
                "Invalid training config: optimizerType must be \"AdamW8bit\", \"AdamW\", or \"Adafactor\"."
                    .into(),
            );
        }
    }
    if let Some(v) = object.get("lrScheduler") {
        if !matches!(
            v.as_str(),
            Some("cosine" | "constant" | "constant_with_warmup")
        ) {
            return fail(
                "Invalid training config: lrScheduler must be \"cosine\", \"constant\", or \"constant_with_warmup\"."
                    .into(),
            );
        }
    }
    int_field("lrWarmupSteps", 0, 5000, true)?;
    int_field("blocksToSwap", 0, 28, true)?;
    for path_key in ["qwen3Path", "vaePath"] {
        if let Some(val) = object.get(path_key) {
            if !val.is_null() {
                let ok = matches!(val, Value::String(v) if v.chars().count() <= 1024);
                if !ok {
                    return fail(format!(
                        "Invalid training config: {path_key} must be a string up to 1024 characters."
                    ));
                }
            }
        }
    }
    if let Some(val) = object.get("samplePrompt") {
        if !val.is_null() {
            let ok = matches!(val, Value::String(v) if v.chars().count() <= 1000);
            if !ok {
                return fail(
                    "Invalid training config: samplePrompt must be a string up to 1000 characters."
                        .into(),
                );
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Adapter (stdout JSON line) message handling
// ---------------------------------------------------------------------------

fn handle_adapter_message(ctx: &JobContext, parsed: &Value) -> Result<(), String> {
    let manager = ctx.manager.as_ref();
    if !ctx.is_still_active() {
        return Ok(());
    }
    let status = manager.with_slot(|slot| {
        slot.job
            .as_ref()
            .and_then(|job| job.get("status"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    });
    if status != "RUNNING" && status != "QUEUED" {
        return Ok(());
    }

    let type_field = js_field_string(parsed, "type");
    let status_field = js_field_string(parsed, "status");
    let event_type = if !type_field.is_empty() {
        type_field
    } else {
        status_field.clone()
    };

    if event_type == "step" || status_field == "training" {
        let step = js_number_field(parsed, "step", 0.0);
        let job_snapshot = manager
            .with_slot(|slot| slot.job.clone())
            .unwrap_or(json!({}));
        let max_fallback = num_or(&job_snapshot["progressMax"], 0.0);
        let max = match (parsed.get("total_steps"), parsed.get("max_steps")) {
            (Some(v), _) if !v.is_null() => js_number_value(v, max_fallback),
            (_, Some(v)) if !v.is_null() => js_number_value(v, max_fallback),
            _ => max_fallback,
        };
        let raw_loss = match parsed.get("loss").and_then(Value::as_f64) {
            Some(loss) if !loss.is_nan() => loss,
            _ => num_or(&job_snapshot["loss"], 0.25),
        };
        let loss: f64 = js_to_fixed(raw_loss, 6).parse().unwrap_or(raw_loss);
        let epoch = js_number_field(parsed, "epoch", 1.0);
        let config_epochs = ctx
            .config
            .get("epochs")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let epochs_fallback = match job_snapshot.get("totalEpochs") {
            Some(v) if v.is_number() => num_or(v, config_epochs),
            _ => config_epochs,
        };
        let total_epochs = match parsed.get("total_epochs") {
            Some(v) if !v.is_null() => js_number_value(v, epochs_fallback),
            _ => epochs_fallback,
        };
        let lr_fallback = ctx
            .config
            .get("learningRate")
            .and_then(Value::as_f64)
            .unwrap_or(0.0001);
        let learning_rate = match parsed.get("learning_rate") {
            Some(v) if !v.is_null() => js_number_value(v, lr_fallback),
            _ => lr_fallback,
        };
        let elapsed_ms = js_number_field(parsed, "elapsed_ms", 50.0);

        // Stored integer fields are truncated to i64; DB columns are integers
        // and adapter step values are integers in practice.
        let step_state = manager.with_slot(|slot| {
            if slot.job_id.as_deref() != Some(ctx.job_id.as_str()) || manager.is_disposed() {
                return None;
            }
            let mut job = slot.job.clone()?;
            job["progressStep"] = json!(step as i64);
            job["progressMax"] = json!(max as i64);
            job["currentEpoch"] = json!(epoch as i64);
            job["totalEpochs"] = json!(total_epochs as i64);
            job["loss"] = json!(loss);
            slot.job = Some(job.clone());
            slot.loss_history
                .push(json!({"step": json_num(step), "loss": json_num(loss)}));
            if slot.loss_history.len() > 1000 {
                slot.loss_history.remove(0);
            }
            slot.step_durations.push(elapsed_ms);
            if slot.step_durations.len() > 50 {
                slot.step_durations.remove(0);
            }
            if slot.smoothed_loss == 0.0 {
                slot.smoothed_loss = loss;
            } else {
                slot.smoothed_loss = 0.1 * loss + 0.9 * slot.smoothed_loss;
            }
            let state = (
                slot.smoothed_loss,
                slot.loss_history.clone(),
                slot.step_durations.clone(),
            );
            let _ = save_training_job(&job);
            Some(state)
        });
        let Some((smoothed_loss, loss_history, step_durations)) = step_state else {
            return Ok(());
        };

        let avg_duration_ms = if step_durations.is_empty() {
            0.0
        } else {
            step_durations.iter().sum::<f64>() / step_durations.len() as f64
        };
        let remaining_steps = (max - step).max(0.0);
        let estimated_remaining_ms = (avg_duration_ms * remaining_steps).round() as i64;
        let smoothed_fixed: f64 = js_to_fixed(smoothed_loss, 6)
            .parse()
            .unwrap_or(smoothed_loss);

        ctx.emit(
            "training-telemetry",
            json!({
                "trainingId": ctx.job_id,
                "step": json_num(step),
                "totalSteps": json_num(max),
                "epoch": json_num(epoch),
                "totalEpochs": json_num(total_epochs),
                "loss": json_num(loss),
                "smoothedLoss": json_num(smoothed_fixed),
                "learningRate": json_num(learning_rate),
                "elapsedMs": json_num(elapsed_ms),
                "estimatedRemainingMs": json!(estimated_remaining_ms),
                "lossHistory": loss_history,
            }),
        );
        ctx.emit(
            "training-progress",
            json!({
                "jobId": ctx.job_id,
                "step": json_num(step),
                "maxSteps": json_num(max),
                "epoch": json_num(epoch),
                "loss": json_num(loss),
            }),
        );
        return Ok(());
    }

    if event_type == "checkpoint_saved" {
        let checkpoint_path = js_field_string(parsed, "path");
        if checkpoint_path.is_empty() {
            return Ok(());
        }
        let resolved_checkpoint = resolve_lexical(&cwd(), &checkpoint_path);
        if !ctx.is_inside_output_dir(&resolved_checkpoint) {
            return Err("Training checkpoint is outside the approved output directory.".into());
        }
        let extension = resolved_checkpoint
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if extension != "safetensors" {
            return Err("Training checkpoint is not a safetensors file.".into());
        }
        let resolved_text = resolved_checkpoint.to_string_lossy().into_owned();
        let job = manager.with_slot(|slot| {
            if slot.job_id.as_deref() != Some(ctx.job_id.as_str()) {
                return None;
            }
            slot.last_saved_checkpoint = Some(resolved_text.clone());
            let mut job = slot.job.clone()?;
            job["outputAdapterPath"] = json!(resolved_text.clone());
            slot.job = Some(job.clone());
            Some(job)
        });
        if let Some(job) = job {
            let _ = save_training_job(&job);
        }
        ctx.emit(
            "training-checkpoint",
            json!({
                "jobId": ctx.job_id,
                "path": resolved_text,
            }),
        );
        return Ok(());
    }

    if event_type == "completed" {
        let reported = js_field_string(parsed, "output_path");
        let reported_path = if reported.is_empty() {
            ctx.expected_output_path.clone()
        } else {
            resolve_lexical(&cwd(), &reported)
        };
        let output_path =
            validate_completed_output(&reported_path, &ctx.output_dir, &ctx.expected_output_path)?;
        register_completed_adapter(ctx, &output_path);
        return Ok(());
    }

    if event_type == "cancelled" {
        manager.mark_cancelled(&ctx.job_id);
        return Ok(());
    }

    if event_type == "failed" {
        let message = js_field_string(parsed, "error");
        let message = if message.is_empty() {
            "Training failed".to_string()
        } else {
            message
        };
        manager.fail_job(&ctx.job_id, &message);
    }
    Ok(())
}

fn num_or(value: &Value, fallback: f64) -> f64 {
    value.as_f64().unwrap_or(fallback)
}

fn js_number_value(value: &Value, fallback: f64) -> f64 {
    match value {
        Value::Number(n) => n.as_f64().unwrap_or(fallback),
        Value::String(s) => s.trim().parse::<f64>().unwrap_or(fallback),
        Value::Bool(true) => 1.0,
        Value::Bool(false) => 0.0,
        _ => fallback,
    }
}

fn validate_completed_output(
    reported_path: &Path,
    output_dir: &Path,
    expected_output_path: &Path,
) -> Result<PathBuf, String> {
    let resolved = normalize_lexical(reported_path);
    let dir_binding = output_dir.to_path_buf();
    let dir_slice = std::slice::from_ref(&dir_binding);
    if !is_inside_any_root(&resolved, dir_slice) {
        return Err("Training output is outside the approved output directory.".into());
    }
    if resolved != expected_output_path {
        return Err("Training output does not match the approved output name.".into());
    }
    let extension = resolved
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if extension != "safetensors" {
        return Err("Training output is not a safetensors file.".into());
    }
    let stat = std::fs::metadata(&resolved)
        .map_err(|_| "Training output is missing, empty, or not a regular file.".to_string())?;
    if !stat.is_file() || stat.len() == 0 {
        return Err("Training output is missing, empty, or not a regular file.".into());
    }
    let real_output_dir =
        std::fs::canonicalize(output_dir).unwrap_or_else(|_| output_dir.to_path_buf());
    let real_output_path = std::fs::canonicalize(&resolved).unwrap_or_else(|_| resolved.clone());
    let real_dir_slice = std::slice::from_ref(&real_output_dir);
    if !is_inside_any_root(&real_output_path, real_dir_slice) {
        return Err("Training output resolves outside the approved output directory.".into());
    }
    validate_safetensors_file(&real_output_path)?;
    Ok(resolved)
}

fn register_completed_adapter(ctx: &JobContext, output_path: &Path) {
    let manager = ctx.manager.as_ref();
    let output_text = output_path.to_string_lossy().into_owned();
    let job = match manager.with_slot(|slot| {
        if slot.job_id.as_deref() != Some(ctx.job_id.as_str()) || manager.is_disposed() {
            return None;
        }
        slot.job.clone()
    }) {
        Some(job) => job,
        None => return,
    };
    let config = job.get("config").cloned().unwrap_or(json!({}));
    let adapter = json!({
        "id": random_id("adap", 4),
        "characterId": ctx.character_id,
        "baseModelFamily": config["baseModelFamily"],
        "checkpointPath": config["baseCheckpointPath"],
        "triggerToken": config["triggerToken"],
        "fileLocation": output_text,
        "trainingConfig": config,
        "datasetVersion": "v1.0",
        "rank": config["rank"],
        "alpha": config["alpha"],
        "recommendedStrength": 0.85,
        "status": "trained",
        "validationImages": [],
    });
    let Ok(saved_adapter) = save_character_adapter(adapter) else {
        return;
    };
    let adapter_id = saved_adapter["id"].clone();
    manager.with_slot(|slot| {
        slot.last_saved_checkpoint = Some(output_text.clone());
        if let Some(job) = slot.job.as_mut() {
            job["status"] = json!("COMPLETED");
            job["adapterId"] = adapter_id.clone();
            job["completedAt"] = json!(chrono_now());
            job["outputAdapterPath"] = json!(output_text.clone());
        }
    });
    if let Some(job) = manager.with_slot(|slot| slot.job.clone()) {
        let _ = save_training_job(&job);
    }
    ctx.emit(
        "training-completed",
        json!({
            "jobId": ctx.job_id,
            "status": "COMPLETED",
            "adapterId": adapter_id,
        }),
    );
    ctx.emit(
        "resource-updated",
        json!({ "reason": "training_completed", "jobId": ctx.job_id }),
    );
}

// ---------------------------------------------------------------------------
// Process wiring
// ---------------------------------------------------------------------------

fn spawn_stdout_reader(
    ctx: Arc<JobContext>,
    stdout: impl tokio::io::AsyncRead + Unpin + Send + 'static,
) {
    tauri::async_runtime::spawn(async move {
        let manager = Arc::clone(&ctx.manager);
        let mut lines = tokio::io::BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if !ctx.is_still_active() {
                continue;
            }
            let mut failure: Option<String> = None;
            if is_json_object_candidate(&line) {
                match serde_json::from_str::<Value>(&line) {
                    Ok(parsed) if parsed.is_object() => {
                        if let Err(error) = handle_adapter_message(&ctx, &parsed) {
                            failure = Some(error);
                        }
                    }
                    Ok(_non_object) => ctx.append_log_and_emit(&line),
                    Err(error) => failure = Some(format!("{error}")),
                }
            } else {
                ctx.append_log_and_emit(&line);
            }
            if let Some(error) = failure {
                manager.fail_job(&ctx.job_id, &error);
            }
        }
    });
}

fn spawn_stderr_reader(
    ctx: Arc<JobContext>,
    stderr: impl tokio::io::AsyncRead + Unpin + Send + 'static,
) {
    tauri::async_runtime::spawn(async move {
        let manager = Arc::clone(&ctx.manager);
        let mut stderr = tokio::io::BufReader::new(stderr);
        let mut buffer = vec![0_u8; 8192];
        loop {
            match stderr.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    if !ctx.is_still_active() {
                        continue;
                    }
                    let text = String::from_utf8_lossy(&buffer[..read]).into_owned();
                    manager.with_slot(|slot| {
                        if slot.job_id.as_deref() != Some(ctx.job_id.as_str())
                            || manager.is_disposed()
                        {
                            return;
                        }
                        if let Some(job) = slot.job.as_mut() {
                            let current = job["logsText"].as_str().unwrap_or_default().to_string();
                            job["logsText"] = json!(format!("{current}{text}"));
                        }
                        ctx.emit("training-log", json!({"jobId": ctx.job_id, "line": text}));
                    });
                }
            }
        }
    });
}

fn spawn_close_watcher(ctx: Arc<JobContext>) {
    tauri::async_runtime::spawn(async move {
        let manager = Arc::clone(&ctx.manager);
        let exit_code = loop {
            match manager.poll_child_exit(&ctx.job_id) {
                Some(code) => break code,
                None => sleep(Duration::from_millis(CLOSE_POLL_INTERVAL_MS)).await,
            }
        };
        let status = manager.with_slot(|slot| {
            slot.job
                .as_ref()
                .and_then(|job| job.get("status"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        });
        if status == "RUNNING" || status == "QUEUED" {
            let message = match exit_code {
                Some(0) => {
                    "Training process exited without reporting a validated completion.".to_string()
                }
                other => format!(
                    "Training process exited with code {}",
                    match other {
                        Some(code) => code.to_string(),
                        None => "null".into(),
                    }
                ),
            };
            manager.fail_job(&ctx.job_id, &message);
        }
        let temp_dir = manager.snapshot_temp_dir(&ctx.job_id);
        manager.release_reservation(&ctx.job_id);
        TrainingManager::cleanup_dir(temp_dir);
        ctx.emit(
            "resource-updated",
            json!({ "reason": "training_released", "jobId": ctx.job_id }),
        );
    });
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

fn find_matching_resume_state_dir(
    resume_checkpoint_path: &Path,
    output_dir: &Path,
) -> Option<PathBuf> {
    let stem = resume_checkpoint_path.file_stem()?.to_str()?;
    let candidate = output_dir.join(format!("{stem}-state"));
    let meta = std::fs::symlink_metadata(&candidate).ok()?;
    if crate::path_safety::is_reparse_point(&meta) || !meta.is_dir() {
        return None;
    }
    if !is_inside_any_root(&candidate, std::slice::from_ref(&output_dir.to_path_buf())) {
        return None;
    }
    Some(crate::path_safety::strip_windows_verbatim_prefix(candidate))
}

#[tauri::command]
pub(crate) async fn start_character_training(
    app: AppHandle,
    manager: State<'_, Arc<TrainingManager>>,
    character_id: String,
    config: Value,
) -> Result<Value, String> {
    validate_bridged_id(&character_id)?;
    validate_config_shape(&config, false)?;
    let manager = manager.inner().clone();
    start_training(manager, app, character_id, config).await
}

async fn start_training(
    manager: Arc<TrainingManager>,
    app: AppHandle,
    character_id: String,
    config: Value,
) -> Result<Value, String> {
    if manager.is_disposed() {
        return Err("TrainingManager has been disposed after application shutdown.".into());
    }
    let job_id = random_id("train", 5);
    // Deliberately synchronous reservation, before any await (mirrors Electron).
    let reserved = manager.with_slot(|slot| {
        if slot.job_id.is_some() || slot.child.is_some() {
            return false;
        }
        slot.job_id = Some(job_id.clone());
        true
    });
    if !reserved {
        return Err(
            "A training job is already currently running. Please wait or cancel the current job."
                .into(),
        );
    }

    let flow = start_flow(
        Arc::clone(&manager),
        app,
        job_id.clone(),
        character_id,
        config,
    )
    .await;
    if let Err(error) = flow {
        let pid = manager.child_pid(&job_id);
        if pid.is_some() {
            terminate_process(Arc::clone(&manager), job_id.clone(), pid);
        }
        manager.fail_job(&job_id, &error);
        let temp_dir = manager.snapshot_temp_dir(&job_id);
        manager.release_reservation(&job_id);
        TrainingManager::cleanup_dir(temp_dir);
        return Err(error);
    }
    flow
}

async fn start_flow(
    manager: Arc<TrainingManager>,
    app: AppHandle,
    job_id: String,
    character_id: String,
    config: Value,
) -> Result<Value, String> {
    let cancelled_error = || "Training startup was cancelled by application shutdown.".to_string();
    let connection = open_vault_db()?;
    let character = get_character_from_db(&connection, &character_id)?
        .ok_or_else(|| format!("Character {character_id} not found."))?;
    drop(connection);

    let family = config["baseModelFamily"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    if !SUPPORTED_BASE_MODEL_FAMILIES.contains(&family.as_str()) {
        return Err(format!("Unsupported base model family: {family}"));
    }
    let base_checkpoint_path = raw_str(&config, "baseCheckpointPath")
        .or_else(|| raw_str(&character, "checkpointPath"))
        .map(str::to_string)
        .unwrap_or_default();
    if base_checkpoint_path.is_empty() {
        return Err(
            "A base model checkpoint must be configured on the character or training config."
                .into(),
        );
    }
    let mut normalized_config = config.clone();
    normalized_config["baseCheckpointPath"] = json!(base_checkpoint_path);

    let approved_root = managed_models_dir()?;
    let character_name = character["name"].as_str().unwrap_or_default().to_string();
    let output_dir = resolve_output_dir(&character_name, &normalized_config, &approved_root)?;
    let output_name = sanitize_output_name(&format!(
        "{}_{}_lora",
        sanitize_output_name(&character_name),
        family
    ));
    let expected_output_path =
        normalize_lexical(&output_dir.join(format!("{output_name}.safetensors")));
    let dir_slice = std::slice::from_ref(&output_dir);
    if !is_inside_any_root(&expected_output_path, dir_slice) {
        return Err("Training output name resolves outside the approved output directory.".into());
    }

    let dataset_items = build_dataset_items(&character, true);
    let epochs = num_or(&normalized_config["epochs"], 10.0) as i64;
    let repeats = num_or(&normalized_config["repeats"], 4.0).clamp(1.0, 50.0) as i64;
    let batch_size = num_or(&normalized_config["batchSize"], 1.0) as i64;
    let progress_max = epochs
        * ((dataset_items.len() * repeats as usize) as f64 / batch_size.max(1) as f64).ceil()
            as i64;

    let resume_checkpoint_path = trimmed_str(&normalized_config, "resumeFromCheckpoint")
        .map(|raw| {
            let candidate = normalize_lexical(&resolve_lexical(&cwd(), raw));
            let loras_root = approved_root.join("loras");
            if !is_inside_any_root(&candidate, std::slice::from_ref(&loras_root)) {
                return Err(
                    "Resume checkpoint must reside inside the managed models/loras directory."
                        .to_string(),
                );
            }
            let ext = candidate
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            if ext != "safetensors" {
                return Err("Resume checkpoint must be a .safetensors file.".to_string());
            }
            validate_safetensors_file(&candidate)?;
            Ok(candidate.to_string_lossy().into_owned())
        })
        .transpose()?;

    let job = json!({
        "id": job_id,
        "characterId": character_id,
        "adapterId": Value::Null,
        "baseModelFamily": family,
        "status": "QUEUED",
        "progressStep": 0,
        "progressMax": progress_max,
        "currentEpoch": 1,
        "totalEpochs": epochs,
        "loss": 0.25,
        "config": normalized_config,
        "errorMessage": Value::Null,
        "logsText": "",
        "outputAdapterPath": expected_output_path.to_string_lossy(),
        "submittedAt": chrono_now(),
        "startedAt": Value::Null,
    });
    manager.with_slot(|slot| {
        if slot.job_id.as_deref() == Some(job_id.as_str()) {
            slot.job = Some(job.clone());
        }
    });
    save_training_job(&job)?;

    let preflight = preflight_impl(&app, &character_id, Some(&normalized_config)).await?;
    if manager.is_disposed() || manager.active_job_id().as_deref() != Some(job_id.as_str()) {
        return Err(cancelled_error());
    }
    // Reclaim any resident ComfyUI models before starting LoRA training so both
    // processes do not compete for RTX VRAM.
    if let (Some(engine), Some(process)) = (
        app.try_state::<crate::resource_engine::ResourceEngine>(),
        app.try_state::<crate::native_runtime::RuntimeProcess>(),
    ) {
        let lease = engine.try_acquire_lease(
            crate::resource_engine::WorkloadKind::LoraTraining,
            job_id.clone(),
        )?;
        manager.with_slot(|slot| {
            if slot.job_id.as_deref() == Some(job_id.as_str()) {
                slot.lease = Some(lease);
            }
        });
        if let Ok(settings) = crate::native_runtime::settings_for_app(&app) {
            let _ = engine
                .prepare_for_workload(&app, process.inner(), &settings, None, None, 0, true)
                .await;
        }
    }
    if preflight["ready"].as_bool() != Some(true) {
        let blockers = preflight["blockers"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("; ")
            })
            .unwrap_or_default();
        return Err(format!("Cannot start training: {blockers}"));
    }

    let temp_dataset_dir = normalize_lexical(&training_temp_root().join("kirea-train-datasets"))
        .join(sanitize_output_name(&character_id))
        .join(&job_id);
    manager.with_slot(|slot| {
        if slot.job_id.as_deref() == Some(job_id.as_str()) {
            slot.temp_dir = Some(temp_dataset_dir.clone());
        }
    });
    export_dataset_to_disk(&temp_dataset_dir, &dataset_items, &character_name)?;
    if manager.is_disposed() || manager.active_job_id().as_deref() != Some(job_id.as_str()) {
        return Err(cancelled_error());
    }
    std::fs::create_dir_all(&output_dir).map_err(|e| format!("{e}"))?;

    let script_path = resolve_adapter_path(&app)
        .ok_or_else(|| "The sd-scripts training adapter was not found.".to_string())?;
    let sd_scripts_entry =
        resolve_sd_scripts_path_for_family(&app, Some(&script_path), Some(family.as_str()));
    let python_exe = raw_str(&preflight, "pythonPath")
        .unwrap_or("python")
        .to_string();
    let mut args: Vec<String> = vec![
        script_path.to_string_lossy().into_owned(),
        "--dataset_dir".into(),
        temp_dataset_dir.to_string_lossy().into_owned(),
        "--output_dir".into(),
        output_dir.to_string_lossy().into_owned(),
        "--output_name".into(),
        output_name,
        "--base_model_path".into(),
        base_checkpoint_path,
        "--trigger_token".into(),
        raw_str(&normalized_config, "triggerToken")
            .unwrap_or_default()
            .to_string(),
        "--base_model_family".into(),
        family.clone(),
        "--rank".into(),
        format_js_number(num_or(&normalized_config["rank"], 16.0)),
        "--alpha".into(),
        format_js_number(num_or(&normalized_config["alpha"], 16.0)),
        "--learning_rate".into(),
        format_js_number(num_or(&normalized_config["learningRate"], 0.0001)),
        "--epochs".into(),
        format_js_number(num_or(&normalized_config["epochs"], 10.0)),
        "--batch_size".into(),
        format_js_number(num_or(&normalized_config["batchSize"], 1.0)),
        "--resolution".into(),
        format_js_number(num_or(&normalized_config["resolution"], 1024.0)),
        "--gradient_accumulation_steps".into(),
        format_js_number(num_or(&normalized_config["gradientAccumulationSteps"], 1.0)),
        "--gradient_checkpointing".into(),
        match normalized_config["gradientCheckpointing"].as_bool() {
            Some(false) => "false".into(),
            _ => "true".into(),
        },
        "--save_every_n_epochs".into(),
        format_js_number(num_or(&normalized_config["saveEveryNEpochs"], 0.0)),
        "--repeats".into(),
        repeats.to_string(),
        "--precision".into(),
        raw_str(&normalized_config, "precision")
            .unwrap_or("fp16")
            .to_string(),
    ];
    if let Some(entry_dir) = sd_scripts_entry.as_ref().and_then(|p| p.parent()) {
        args.push("--sd_scripts_dir".into());
        args.push(entry_dir.to_string_lossy().into_owned());
    }
    if family == "anima" {
        let (qwen3_path, vae_path) = resolve_anima_companion_paths(&app, &normalized_config);
        if let Some(qwen3) = qwen3_path {
            args.push("--qwen3_path".into());
            args.push(qwen3.to_string_lossy().into_owned());
        }
        if let Some(vae) = vae_path {
            args.push("--vae_path".into());
            args.push(vae.to_string_lossy().into_owned());
        }
        args.push("--train_llm_adapter".into());
        args.push(match normalized_config["trainLlmAdapter"].as_bool() {
            Some(false) => "false".into(),
            _ => "true".into(),
        });
        args.push("--llm_adapter_lr".into());
        args.push(format_js_number(num_or(
            &normalized_config["llmAdapterLr"],
            0.00005,
        )));
        args.push("--timestep_sampling".into());
        args.push(
            raw_str(&normalized_config, "timestepSampling")
                .unwrap_or("sigmoid")
                .to_string(),
        );
        args.push("--discrete_flow_shift".into());
        args.push(format_js_number(num_or(
            &normalized_config["discreteFlowShift"],
            1.0,
        )));
        args.push("--optimizer_type".into());
        args.push(
            raw_str(&normalized_config, "optimizerType")
                .unwrap_or("AdamW8bit")
                .to_string(),
        );
        args.push("--lr_scheduler".into());
        args.push(
            raw_str(&normalized_config, "lrScheduler")
                .unwrap_or("cosine")
                .to_string(),
        );
        args.push("--lr_warmup_steps".into());
        args.push(format_js_number(num_or(
            &normalized_config["lrWarmupSteps"],
            40.0,
        )));
        let blocks_to_swap = normalized_config
            .get("blocksToSwap")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        if blocks_to_swap > 0 {
            args.push("--blocks_to_swap".into());
            args.push(blocks_to_swap.to_string());
        }
    }
    if let Some(sample_prompt) = trimmed_str(&normalized_config, "samplePrompt") {
        args.push("--sample_prompt".into());
        args.push(sample_prompt.to_string());
    }
    if let Some(ref resume_path) = resume_checkpoint_path {
        let resume_pb = PathBuf::from(resume_path);
        let state_dir = find_matching_resume_state_dir(&resume_pb, &output_dir).or_else(|| {
            resume_pb
                .parent()
                .and_then(|parent| find_matching_resume_state_dir(&resume_pb, parent))
        });
        if let Some(state_dir) = state_dir {
            args.push("--resume_state".into());
            args.push(state_dir.to_string_lossy().into_owned());
        } else {
            args.push("--network_weights".into());
            args.push(resume_path.clone());
        }
    }

    let mut job_running = manager
        .with_slot(|slot| slot.job.clone())
        .ok_or_else(cancelled_error)?;
    job_running["status"] = json!("RUNNING");
    job_running["startedAt"] = json!(chrono_now());
    job_running["logsText"] = json!(format!(
        "[INIT] Training job {job_id} started for {character_name} ({})\n",
        raw_str(&normalized_config, "triggerToken").unwrap_or_default()
    ));
    save_training_job(&job_running)?;
    manager.with_slot(|slot| {
        if slot.job_id.as_deref() == Some(job_id.as_str()) {
            slot.job = Some(job_running.clone());
            slot.loss_history.clear();
            slot.smoothed_loss = 0.0;
            slot.step_durations.clear();
            slot.last_saved_checkpoint = None;
        }
    });

    let mut command = Command::new(&python_exe);
    command
        .args(&args)
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        command.creation_flags(0x0800_0000);
    }
    let child = command.spawn().map_err(|error| format!("{error}"))?;
    let mut child = child;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    manager.set_running_child(&job_id, child);

    let ctx = Arc::new(JobContext {
        app: app.clone(),
        manager: Arc::clone(&manager),
        job_id: job_id.clone(),
        character_id: character_id.clone(),
        output_dir: output_dir.clone(),
        expected_output_path: expected_output_path.clone(),
        config: normalized_config.clone(),
    });
    let Some(stdout) = stdout else {
        return Err("Training process did not provide a stdout stream.".into());
    };
    spawn_stdout_reader(Arc::clone(&ctx), stdout);
    if let Some(stderr) = stderr {
        spawn_stderr_reader(Arc::clone(&ctx), stderr);
    }
    spawn_close_watcher(ctx);

    Ok(job_running)
}

#[tauri::command]
pub(crate) fn pause_character_training(
    app: AppHandle,
    manager: State<'_, Arc<TrainingManager>>,
    job_id: String,
) -> Result<Option<Value>, String> {
    validate_bridged_id(&job_id)?;
    let manager = manager.inner().clone();
    let pid = manager.with_slot(|slot| {
        if slot.job_id.as_deref() == Some(job_id.as_str()) {
            slot.child.as_ref().and_then(Child::id)
        } else {
            None
        }
    });
    if pid.is_none() {
        return Ok(None);
    }
    let Some(paused_job) = manager.mark_paused(&job_id) else {
        return Ok(None);
    };
    let output_path = paused_job["outputAdapterPath"].clone();
    terminate_process(manager, job_id.clone(), pid);
    let _ = app.emit(
        "training-completed",
        json!({
            "jobId": job_id,
            "status": "PAUSED",
            "outputPath": output_path,
        }),
    );
    let _ = app.emit(
        "resource-updated",
        json!({ "reason": "training_paused", "jobId": job_id }),
    );
    Ok(Some(paused_job))
}

#[tauri::command]
pub(crate) fn cancel_character_training(
    app: AppHandle,
    manager: State<'_, Arc<TrainingManager>>,
    job_id: String,
) -> Result<bool, String> {
    validate_bridged_id(&job_id)?;
    let manager = manager.inner().clone();
    // JS cancelTraining requires the live process handle and matching job id.
    let pid = manager.with_slot(|slot| {
        if slot.job_id.as_deref() == Some(job_id.as_str()) {
            slot.child.as_ref().and_then(Child::id)
        } else {
            None
        }
    });
    let Some(pid) = pid else { return Ok(false) };
    if !manager.mark_cancelled(&job_id) {
        return Ok(false);
    }
    terminate_process(manager, job_id.clone(), Some(pid));
    let _ = app.emit(
        "resource-updated",
        json!({ "reason": "training_cancelled", "jobId": job_id }),
    );
    Ok(true)
}

fn parse_epoch_from_filename(file_name: &str) -> Option<i64> {
    let re = Regex::new(r"-(\d{4,6})\.safetensors$").ok()?;
    let caps = re.captures(file_name)?;
    caps.get(1)?.as_str().parse::<i64>().ok()
}

fn is_safe_checkpoint_delete_target(
    target: &Path,
    characters_root: &Path,
) -> Result<PathBuf, String> {
    let canonical_root = std::fs::canonicalize(characters_root)
        .map_err(|_| "Training checkpoints root does not exist.".to_string())?;
    let meta = std::fs::symlink_metadata(target)
        .map_err(|_| "Training checkpoint file not found.".to_string())?;
    if crate::path_safety::is_reparse_point(&meta) || !meta.is_file() {
        return Err("Training checkpoint path is not a regular file.".into());
    }
    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if ext != "safetensors" {
        return Err("Only .safetensors checkpoints may be deleted.".into());
    }
    let canonical_target = std::fs::canonicalize(target)
        .map_err(|_| "Could not resolve training checkpoint path.".to_string())?;
    if !is_inside_any_root(&canonical_target, std::slice::from_ref(&canonical_root)) {
        return Err("Checkpoint path is outside the managed training directory.".into());
    }
    Ok(canonical_target)
}

fn find_checkpoint_preview_image(
    checkpoint_path: &Path,
    epoch_number: Option<i64>,
) -> Option<String> {
    let parent = checkpoint_path.parent()?;
    let sample_dir = parent.join("sample");
    if !sample_dir.is_dir() {
        return None;
    }
    let stem = checkpoint_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut candidates: Vec<(i64, PathBuf)> = Vec::new();
    let Ok(entries) = std::fs::read_dir(&sample_dir) else {
        return None;
    };
    let epoch_tag_e = epoch_number.map(|e| format!("_e{e:06}_"));
    let epoch_tag_dash = epoch_number.map(|e| format!("-{e:06}"));
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if crate::path_safety::is_reparse_point(&meta) || !meta.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
            continue;
        }
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let modified_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        if let (Some(te), Some(td)) = (&epoch_tag_e, &epoch_tag_dash) {
            if fname.contains(te.as_str()) || fname.contains(td.as_str()) {
                return Some(
                    crate::path_safety::strip_windows_verbatim_prefix(path)
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        } else if epoch_number.is_none() || (!stem.is_empty() && fname.starts_with(&stem)) {
            candidates.push((modified_ms, path));
        }
    }
    candidates.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    candidates.first().map(|(_, p)| {
        crate::path_safety::strip_windows_verbatim_prefix(p.clone())
            .to_string_lossy()
            .into_owned()
    })
}

fn collect_checkpoints_in_dir(dir: &Path, dataset_slug: &str, out: &mut Vec<Value>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if crate::path_safety::is_reparse_point(&meta) {
            continue;
        }
        if meta.is_dir() {
            let slug = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(dataset_slug);
            collect_checkpoints_in_dir(&path, slug, out);
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if ext != "safetensors" {
            continue;
        }
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        let epoch_number = parse_epoch_from_filename(&file_name);
        let preview_image_path = find_checkpoint_preview_image(&path, epoch_number);
        let modified_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let clean_path = crate::path_safety::strip_windows_verbatim_prefix(path);
        out.push(json!({
            "path": clean_path.to_string_lossy().into_owned(),
            "fileName": file_name,
            "datasetSlug": dataset_slug,
            "sizeBytes": meta.len(),
            "modifiedMs": modified_ms,
            "isEpochCheckpoint": epoch_number.is_some(),
            "epochNumber": epoch_number,
            "previewImagePath": preview_image_path,
        }));
    }
}

#[tauri::command]
pub(crate) fn list_training_checkpoints(
    character_id: Option<String>,
) -> Result<Vec<Value>, String> {
    let approved_root = managed_models_dir()?;
    let characters_root = approved_root.join("loras").join("characters");
    if !characters_root.is_dir() {
        return Ok(Vec::new());
    }
    let filter_slug = character_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|id| {
            let conn = open_vault_db().ok()?;
            let ch = get_character_from_db(&conn, id).ok()??;
            Some(sanitize_output_name(
                ch["name"].as_str().unwrap_or_default(),
            ))
        });
    let mut items = Vec::new();
    if let Some(slug) = filter_slug {
        let dir = characters_root.join(&slug);
        if dir.is_dir() {
            collect_checkpoints_in_dir(&dir, &slug, &mut items);
        }
    } else {
        collect_checkpoints_in_dir(&characters_root, "default", &mut items);
    }
    items.sort_by(|a, b| {
        b["modifiedMs"]
            .as_i64()
            .unwrap_or(0)
            .cmp(&a["modifiedMs"].as_i64().unwrap_or(0))
    });
    Ok(items)
}

#[tauri::command]
pub(crate) fn delete_training_checkpoint(checkpoint_path: String) -> Result<bool, String> {
    let approved_root = managed_models_dir()?;
    let characters_root = approved_root.join("loras").join("characters");
    let target = PathBuf::from(checkpoint_path.trim());
    let canonical = is_safe_checkpoint_delete_target(&target, &characters_root)?;
    std::fs::remove_file(&canonical)
        .map_err(|e| format!("Could not delete training checkpoint: {e}"))?;
    Ok(true)
}

#[tauri::command]
pub(crate) async fn install_trained_adapter_to_vault(
    app: AppHandle,
    source_path: String,
    display_name: Option<String>,
    _character_id: Option<String>,
    trigger_token: Option<String>,
    base_model_family: Option<String>,
) -> Result<Value, String> {
    let approved_root = managed_models_dir()?;
    let loras_root = approved_root.join("loras");
    let source = PathBuf::from(source_path.trim());
    let canonical_source =
        std::fs::canonicalize(&source).map_err(|_| "Source LoRA file not found.".to_string())?;
    let canonical_loras = std::fs::canonicalize(&loras_root)
        .map_err(|_| "Managed LoRAs directory does not exist.".to_string())?;
    if !is_inside_any_root(&canonical_source, std::slice::from_ref(&canonical_loras)) {
        return Err("Source LoRA must reside inside the managed models/loras directory.".into());
    }
    let ext = canonical_source
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if ext != "safetensors" {
        return Err("Only .safetensors LoRA adapters can be installed.".into());
    }
    validate_safetensors_file(&canonical_source)?;

    let settings = crate::native_runtime::settings_for_app(&app)?;
    let models_root =
        crate::download_manager::resolve_civitai_models_root(&settings, &approved_root);
    let install_subdir = training_install_subdir(base_model_family.as_deref());
    let dest_dir = models_root.join("loras").join(install_subdir);
    std::fs::create_dir_all(&dest_dir)
        .map_err(|e| format!("Could not create Model Hub LoRA directory: {e}"))?;

    let raw_stem = display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            canonical_source
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("trained_lora")
        });
    let safe_stem = sanitize_output_name(raw_stem);
    let file_name = format!("{safe_stem}.safetensors");
    let dest_path = dest_dir.join(&file_name);
    let tmp_path = dest_dir.join(format!("{file_name}.tmp"));

    std::fs::copy(&canonical_source, &tmp_path)
        .map_err(|e| format!("Could not copy LoRA into Model Hub: {e}"))?;
    if let Err(err) = validate_safetensors_file(&tmp_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    if dest_path.exists() {
        let _ = std::fs::remove_file(&dest_path);
    }
    std::fs::rename(&tmp_path, &dest_path)
        .map_err(|e| format!("Could not finalize installed LoRA file: {e}"))?;

    let models = crate::model_vault::scan_models_for_app(&app).await?;
    let clean_dest = crate::path_safety::strip_windows_verbatim_prefix(dest_path);
    let dest_str = clean_dest.to_string_lossy().into_owned();
    let matched_model = models
        .iter()
        .find(|m| m.file_path.eq_ignore_ascii_case(&dest_str))
        .cloned();
    let relative_path = matched_model
        .as_ref()
        .map(|m| m.relative_path.clone())
        .unwrap_or_else(|| format!("{install_subdir}\\{file_name}"));

    if let (Some(ref model), Some(trigger)) = (&matched_model, trigger_token.as_deref()) {
        let clean_trigger = trigger.trim();
        if !clean_trigger.is_empty() {
            let mut patch = serde_json::Map::new();
            patch.insert("triggerWords".into(), json!([clean_trigger]));
            if let Some(base) = base_model_family
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                patch.insert("baseModel".into(), json!(base));
            }
            let _ =
                crate::model_vault::update_model_metadata(model.id.clone(), Value::Object(patch));
        }
    }

    Ok(json!({
        "installedPath": dest_str,
        "relativePath": relative_path,
        "fileName": file_name,
        "modelCount": models.len(),
        "model": matched_model,
    }))
}

/// Mirror of TrainingManager.dispose(): fail the job, terminate the process,
/// release the reservation, and clean the temp dataset.
pub(crate) fn dispose_training(app: &AppHandle) {
    let Some(manager) = app.try_state::<Arc<TrainingManager>>() else {
        return;
    };
    let manager = manager.inner().clone();
    if manager.disposed.swap(true, Ordering::SeqCst) {
        return;
    }
    let (job_id, status, pid, temp_dir) = manager.with_slot(|slot| {
        (
            slot.job_id.clone(),
            slot.job
                .as_ref()
                .and_then(|job| job.get("status"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            slot.child.as_ref().and_then(Child::id),
            slot.temp_dir.clone(),
        )
    });
    let Some(job_id) = job_id else { return };
    if status == "RUNNING" || status == "QUEUED" {
        manager.fail_job(&job_id, "Training was interrupted by application shutdown.");
    }
    if pid.is_some() {
        terminate_process(manager.clone(), job_id.clone(), pid);
    }
    manager.release_reservation(&job_id);
    TrainingManager::cleanup_dir(temp_dir);
}

/// Mirror of reconcileInterruptedTrainingJobs(): startup reconciliation.
pub(crate) fn reconcile_interrupted_training_jobs() -> usize {
    let jobs = match list_all_training_jobs() {
        Ok(jobs) => jobs,
        Err(_) => return 0,
    };
    let completed_at = chrono_now();
    let mut count = 0_usize;
    for job in jobs {
        if !matches!(job["status"].as_str(), Some("RUNNING") | Some("QUEUED")) {
            continue;
        }
        let mut updated = job;
        updated["status"] = json!("FAILED");
        updated["adapterId"] = Value::Null;
        updated["errorMessage"] = json!("Training was interrupted by an application restart.");
        updated["completedAt"] = json!(completed_at.clone());
        if save_training_job(&updated).is_ok() {
            count += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_output_name_mirrors_js_rules() {
        assert_eq!(sanitize_output_name("  Hello World  "), "hello_world");
        assert_eq!(sanitize_output_name("A/B\\C::D"), "a_b_c_d");
        assert_eq!(sanitize_output_name("!!! ???"), "character_lora");
        assert_eq!(sanitize_output_name(""), "character_lora");
        assert_eq!(sanitize_output_name("éow-fox_9"), "ow-fox_9");
        let long = sanitize_output_name(&"a".repeat(200));
        assert_eq!(long.chars().count(), 128);
    }

    #[test]
    fn format_js_number_matches_string_coercion() {
        assert_eq!(format_js_number(16.0), "16");
        assert_eq!(format_js_number(0.0001), "0.0001");
        assert_eq!(format_js_number(1024.0), "1024");
        assert_eq!(format_js_number(0.0), "0");
    }

    #[test]
    fn json_num_renders_like_js_numbers() {
        assert_eq!(json_num(12.0), json!(12));
        assert_eq!(json_num(0.5), json!(0.5));
    }

    #[test]
    fn resolve_lexical_matches_node_semantics() {
        let base = Path::new("C:\\Users\\harris\\app");
        assert_eq!(
            resolve_lexical(base, "D:\\models\\loras"),
            PathBuf::from("D:\\models\\loras")
        );
        assert_eq!(
            resolve_lexical(base, "loras\\..\\checkpoints"),
            PathBuf::from("C:\\Users\\harris\\app\\checkpoints")
        );
        assert_eq!(
            resolve_lexical(base, ".."),
            PathBuf::from("C:\\Users\\harris")
        );
    }

    #[test]
    fn is_json_object_candidate_uses_raw_bounds() {
        assert!(is_json_object_candidate("{\"type\":\"step\"}"));
        assert!(!is_json_object_candidate(" {\"a\":1} "));
        assert!(!is_json_object_candidate("[1,2]"));
    }

    fn write_safetensors(path: &Path, header: &str, data: &[u8]) {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(header.len() as u64).to_le_bytes());
        bytes.extend_from_slice(header.as_bytes());
        bytes.extend_from_slice(data);
        std::fs::write(path, bytes).expect("write fixture");
    }

    #[test]
    fn validate_safetensors_file_accepts_valid_output() {
        let dir = std::env::temp_dir().join(format!("kirea_st_lora_{}", hex_lite()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ok.safetensors");
        write_safetensors(
            &file,
            "{\"__metadata__\":{\"format\":\"pt\"},\"layers.0.weight\":{\"dtype\":\"F32\",\"shape\":[2],\"data_offsets\":[0,8]}}",
            &[0_u8; 8],
        );
        assert!(validate_safetensors_file(&file).is_ok());

        let empty_tensor = dir.join("empty.safetensors");
        write_safetensors(
            &empty_tensor,
            "{\"a\":{\"dtype\":\"F32\",\"shape\":[0],\"data_offsets\":[0,0]}}",
            &[],
        );
        assert_eq!(
            validate_safetensors_file(&empty_tensor).unwrap_err(),
            "Safetensors output contains no nonempty tensor data."
        );

        let bad_offsets = dir.join("bad.safetensors");
        write_safetensors(
            &bad_offsets,
            "{\"a\":{\"dtype\":\"F32\",\"shape\":[4],\"data_offsets\":[0,99]}}",
            &[0_u8; 4],
        );
        assert_eq!(
            validate_safetensors_file(&bad_offsets).unwrap_err(),
            "Safetensors tensor a has invalid data offsets."
        );

        let not_object = dir.join("scalar.safetensors");
        write_safetensors(&not_object, "[1,2]", &[0_u8; 4]);
        assert_eq!(
            validate_safetensors_file(&not_object).unwrap_err(),
            "Safetensors output header must be a JSON object."
        );

        let truncated = dir.join("tiny.safetensors");
        std::fs::write(&truncated, b"ab").unwrap();
        assert_eq!(
            validate_safetensors_file(&truncated).unwrap_err(),
            "Safetensors output is empty or is not a regular file."
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn hex_lite() -> u128 {
        now_millis() ^ (std::process::id() as u128)
    }

    #[test]
    fn trigger_token_fallback_matches_js_regex() {
        assert_eq!(trigger_token_fallback("Mira Vane!"), "kirea_mira_vane_");
        assert_eq!(trigger_token_fallback("Ünïcode"), "kirea__n_code");
    }

    #[test]
    fn config_validation_bounds() {
        let valid = json!({
            "baseModelFamily": "illustrious",
            "baseCheckpointPath": "C:\\models\\base.safetensors",
            "triggerToken": "mira",
            "rank": 16,
            "alpha": 16,
            "learningRate": 0.0001,
            "epochs": 10,
            "batchSize": 1,
            "resolution": 1024
        });
        assert!(validate_config_shape(&valid, false).is_ok());
        assert!(validate_config_shape(&valid, true).is_ok());

        let partial = json!({"baseModelFamily": "pony", "epochs": 5});
        assert!(validate_config_shape(&partial, true).is_ok());
        assert!(validate_config_shape(&partial, false).is_err());

        let bad_family = json!({
            "baseModelFamily": "flux",
            "baseCheckpointPath": "x",
            "triggerToken": "t",
            "rank": 16,
            "alpha": 16,
            "learningRate": 0.0001,
            "epochs": 10,
            "batchSize": 1,
            "resolution": 1024
        });
        assert_eq!(
            validate_config_shape(&bad_family, false).unwrap_err(),
            "Invalid training config: baseModelFamily must be one of \"sdxl\", \"illustrious\", \"pony\", \"anima\"."
        );

        let mut unknown = valid.clone();
        unknown["mystery"] = json!(1);
        assert!(validate_config_shape(&unknown, false).is_err());

        let mut huge_rank = valid.clone();
        huge_rank["rank"] = json!(257);
        assert!(validate_config_shape(&huge_rank, false).is_err());

        // M08: saveEveryNEpochs = 0 is allowed, repeats 1..=50, resumeFromCheckpoint allowed
        let mut m08 = valid.clone();
        m08["saveEveryNEpochs"] = json!(0);
        m08["repeats"] = json!(4);
        m08["resumeFromCheckpoint"] =
            json!("C:\\models\\loras\\characters\\x\\x-000001.safetensors");
        assert!(validate_config_shape(&m08, false).is_ok());

        m08["repeats"] = json!(0);
        assert!(validate_config_shape(&m08, false).is_err());
        m08["repeats"] = json!(51);
        assert!(validate_config_shape(&m08, false).is_err());
        m08["repeats"] = json!(4);
        m08["resumeFromCheckpoint"] = json!("   ");
        assert!(validate_config_shape(&m08, false).is_err());
    }

    #[test]
    fn checkpoint_epoch_parser_and_delete_confinement() {
        assert_eq!(
            parse_epoch_from_filename("mira_il_lora-000002.safetensors"),
            Some(2)
        );
        assert_eq!(
            parse_epoch_from_filename("mira_il_lora-00010.safetensors"),
            Some(10)
        );
        assert_eq!(parse_epoch_from_filename("mira_il_lora.safetensors"), None);

        let dir = std::env::temp_dir().join(format!("kirea_ckpt_safe_{}", hex_lite()));
        let chars_root = dir.join("loras").join("characters");
        let ds_dir = chars_root.join("mira");
        let outside_dir = dir.join("outside");
        std::fs::create_dir_all(&ds_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let good = ds_dir.join("mira-000001.safetensors");
        let bad_ext = ds_dir.join("notes.txt");
        let outside = outside_dir.join("other.safetensors");
        std::fs::write(&good, b"x").unwrap();
        std::fs::write(&bad_ext, b"x").unwrap();
        std::fs::write(&outside, b"x").unwrap();

        assert!(is_safe_checkpoint_delete_target(&good, &chars_root).is_ok());
        assert!(is_safe_checkpoint_delete_target(&bad_ext, &chars_root).is_err());
        assert!(is_safe_checkpoint_delete_target(&outside, &chars_root).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn random_id_shape() {
        let id = random_id("train", 5);
        assert!(id.starts_with("train_"));
        let parts: Vec<&str> = id.split('_').collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[2].len(), 5);
    }

    #[test]
    fn anima_config_validation_and_install_subdir() {
        let valid_anima = json!({
            "baseModelFamily": "anima",
            "baseCheckpointPath": "C:\\models\\diffusion_models\\anima\\anima-aesthetic-v1.1.safetensors",
            "triggerToken": "kuroha",
            "rank": 32,
            "alpha": 16,
            "learningRate": 0.0001,
            "llmAdapterLr": 0.00005,
            "trainLlmAdapter": true,
            "epochs": 24,
            "repeats": 2,
            "batchSize": 1,
            "resolution": 1024,
            "gradientAccumulationSteps": 2,
            "gradientCheckpointing": true,
            "precision": "bf16",
            "optimizerType": "AdamW8bit",
            "lrScheduler": "cosine",
            "lrWarmupSteps": 40,
            "timestepSampling": "sigmoid",
            "discreteFlowShift": 1.0,
            "saveEveryNEpochs": 4,
            "blocksToSwap": 0,
            "samplePrompt": "kuroha, 1girl, solo, portrait"
        });
        assert!(validate_config_shape(&valid_anima, false).is_ok());

        let mut bad_opt = valid_anima.clone();
        bad_opt["optimizerType"] = json!("SGD");
        assert!(validate_config_shape(&bad_opt, false).is_err());

        let mut bad_swap = valid_anima.clone();
        bad_swap["blocksToSwap"] = json!(40);
        assert!(validate_config_shape(&bad_swap, false).is_err());

        assert_eq!(training_install_subdir(Some("anima")), "anima");
        assert_eq!(training_install_subdir(Some("Anima")), "anima");
        assert_eq!(
            training_install_subdir(Some("illustrious")),
            "kirea_trained"
        );
        assert_eq!(training_install_subdir(None), "kirea_trained");
        assert_eq!(recommend_anima_blocks_to_swap(16376), 0);
        assert_eq!(recommend_anima_blocks_to_swap(12288), 8);
        assert_eq!(recommend_anima_blocks_to_swap(8192), 16);
    }

    #[test]
    fn anima_checkpoint_inspection_and_preview_lookup() {
        let dir = std::env::temp_dir().join(format!("kirea_anima_inspect_{}", hex_lite()));
        let sample_dir = dir.join("sample");
        std::fs::create_dir_all(&sample_dir).unwrap();

        let ckpt_28 = dir.join("kuroha_anima-000004.safetensors");
        let header_28 = "{\"blocks.0.attn.q.weight\":{\"dtype\":\"BF16\",\"shape\":[1],\"data_offsets\":[0,2]},\"blocks.27.mlp.weight\":{\"dtype\":\"BF16\",\"shape\":[1],\"data_offsets\":[0,2]},\"llm_adapter.blocks.0.q.weight\":{\"dtype\":\"BF16\",\"shape\":[1],\"data_offsets\":[0,2]}}";
        write_safetensors(&ckpt_28, header_28, &[0_u8; 2]);
        let (adv_28, blk_28) = inspect_base_checkpoint(&ckpt_28, Some("anima")).unwrap();
        assert!(blk_28.is_none());
        assert!(adv_28.is_empty());

        let ckpt_40 = dir.join("kuroha_40b.safetensors");
        let header_40 = "{\"blocks.0.attn.q.weight\":{\"dtype\":\"BF16\",\"shape\":[1],\"data_offsets\":[0,2]},\"blocks.39.mlp.weight\":{\"dtype\":\"BF16\",\"shape\":[1],\"data_offsets\":[0,2]}}";
        write_safetensors(&ckpt_40, header_40, &[0_u8; 2]);
        let (adv_40, blk_40) = inspect_base_checkpoint(&ckpt_40, Some("anima")).unwrap();
        assert!(blk_40.is_none());
        assert!(adv_40.iter().any(|a| a.contains("40 DiT blocks")));
        assert!(adv_40.iter().any(|a| a.contains("llm_adapter")));

        let preview_e4 = sample_dir.join("kuroha_anima_e000004_00_20261227.png");
        let preview_latest = sample_dir.join("kuroha_anima_e000024_00_20261227.png");
        std::fs::write(&preview_e4, b"png").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(15));
        std::fs::write(&preview_latest, b"png").unwrap();

        let matched_e4 = find_checkpoint_preview_image(&ckpt_28, Some(4)).unwrap();
        assert!(matched_e4.ends_with("kuroha_anima_e000004_00_20261227.png"));
        let final_ckpt = dir.join("kuroha_anima.safetensors");
        let matched_final = find_checkpoint_preview_image(&final_ckpt, None).unwrap();
        assert!(matched_final.ends_with("kuroha_anima_e000024_00_20261227.png"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resume_state_lookup_and_mark_paused_behavior() {
        let dir = std::env::temp_dir().join(format!("kirea_resume_state_{}", hex_lite()));
        let ckpt = dir.join("probe_anima_lora-000001.safetensors");
        let state_dir = dir.join("probe_anima_lora-000001-state");
        std::fs::create_dir_all(&state_dir).unwrap();
        std::fs::write(&ckpt, b"weights").unwrap();

        let found = find_matching_resume_state_dir(&ckpt, &dir).unwrap();
        assert!(found.ends_with("probe_anima_lora-000001-state"));

        let missing = dir.join("probe_anima_lora-000002.safetensors");
        assert!(find_matching_resume_state_dir(&missing, &dir).is_none());

        let mgr = TrainingManager::new();
        mgr.with_slot(|slot| {
            slot.job_id = Some("train_pause_1".into());
            slot.last_saved_checkpoint = Some(ckpt.to_string_lossy().into_owned());
            slot.job = Some(json!({
                "id": "train_pause_1",
                "characterId": "ds_test",
                "baseModelFamily": "anima",
                "status": "RUNNING",
                "progressStep": 4,
                "progressMax": 8,
                "currentEpoch": 1,
                "totalEpochs": 2,
                "loss": 0.061,
                "config": {},
                "errorMessage": Value::Null,
                "logsText": "",
                "outputAdapterPath": Value::Null,
                "submittedAt": "2026-12-27T00:00:00Z",
            }));
        });
        let paused = mgr.mark_paused("train_pause_1").expect("mark paused");
        assert_eq!(paused["status"], "PAUSED");
        assert!(paused["errorMessage"].is_null());
        assert_eq!(
            paused["outputAdapterPath"].as_str().unwrap(),
            ckpt.to_string_lossy().as_ref()
        );
        // Second pause should no-op once status is PAUSED
        assert!(mgr.mark_paused("train_pause_1").is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
