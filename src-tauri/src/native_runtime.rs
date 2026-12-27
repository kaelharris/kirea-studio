use crate::comfy_client::ComfyApiClient;
use crate::path_safety::{
    canonicalize_existing_path, is_reparse_point, strip_windows_verbatim_prefix,
};
use crate::{resolve_legacy_user_data_dir, settings_context};
use serde::Serialize;
use serde_json::json;
use std::collections::{HashSet, VecDeque};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager, State};

const MAX_RUNTIME_LOG_LINES: usize = 500;
const DISCOVERED_PATHS_CACHE_TTL: Duration = Duration::from_secs(60);

type DiscoveredPathsCache = Mutex<Option<(Vec<String>, Instant)>>;
static DISCOVERED_PATHS_CACHE: OnceLock<DiscoveredPathsCache> = OnceLock::new();

pub(crate) fn invalidate_discovered_paths_cache() {
    if let Some(cache) = DISCOVERED_PATHS_CACHE.get() {
        if let Ok(mut guard) = cache.lock() {
            *guard = None;
        }
    }
}

pub(crate) fn discover_existing_comfy_paths_cached(force_refresh: bool) -> Vec<String> {
    let cache = DISCOVERED_PATHS_CACHE.get_or_init(|| Mutex::new(None));
    if !force_refresh {
        if let Ok(guard) = cache.lock() {
            if let Some((ref paths, cached_at)) = *guard {
                if cached_at.elapsed() < DISCOVERED_PATHS_CACHE_TTL {
                    return paths.clone();
                }
            }
        }
    }
    let fresh = discover_existing_comfy_paths();
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((fresh.clone(), Instant::now()));
    }
    fresh
}

#[derive(Clone, Default)]
pub(crate) struct RuntimeProcess {
    child: Arc<Mutex<Option<Child>>>,
    logs: Arc<Mutex<VecDeque<String>>>,
}

impl RuntimeProcess {
    pub(crate) fn append_log(&self, line: &str) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return;
        }
        let stamped = format!("[{}] {trimmed}", chrono_now());
        if let Ok(mut guard) = self.logs.lock() {
            if guard.len() >= MAX_RUNTIME_LOG_LINES {
                guard.pop_front();
            }
            guard.push_back(stamped);
        }
    }

    pub(crate) fn logs(&self) -> Vec<String> {
        self.logs
            .lock()
            .map(|guard| guard.iter().cloned().collect())
            .unwrap_or_default()
    }
}

fn chrono_now() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".into())
}

#[derive(Debug, Clone)]
pub(crate) struct ResolvedComfyLayout {
    pub(crate) root_path: PathBuf,
    pub(crate) comfy_dir: PathBuf,
    pub(crate) main_py_path: PathBuf,
    pub(crate) python_exe_path: PathBuf,
    pub(crate) kind: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RuntimeState {
    pub(crate) status: &'static str,
    pub(crate) mode: String,
    pub(crate) api_url: String,
    pub(crate) comfy_version: Option<String>,
    pub(crate) python_version: Option<String>,
    pub(crate) pytorch_version: Option<String>,
    pub(crate) managed_pid: Option<u32>,
    pub(crate) managed_owned: bool,
    pub(crate) detected_external_paths: Vec<String>,
    pub(crate) installed_managed_path: Option<String>,
    pub(crate) is_configured_path_valid: bool,
    pub(crate) last_error: Option<String>,
    pub(crate) devices: Vec<crate::comfy_client::ComfyDevice>,
    pub(crate) node_types_count: u32,
    pub(crate) warnings: Vec<String>,
    pub(crate) ws_connected: bool,
}

// Python child stdout/stderr can contain non-UTF-8 locale bytes; strict line reading
// would drop the pipe and make later ComfyUI writes fail with EINVAL.
fn spawn_output_reader<R: Read + Send + 'static>(
    mut reader: R,
    log_proc: RuntimeProcess,
    prefix: &'static str,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut chunk = [0_u8; 8192];
        let mut pending: Vec<u8> = Vec::new();
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => {
                    pending.extend_from_slice(&chunk[..read]);
                    while let Some(newline) = pending.iter().position(|byte| *byte == b'\n') {
                        let mut line: Vec<u8> = pending.drain(..=newline).collect();
                        line.pop();
                        if line.last() == Some(&b'\r') {
                            line.pop();
                        }
                        let text = String::from_utf8_lossy(&line);
                        log_proc.append_log(&format!("{prefix} {text}"));
                    }
                    if pending.len() > 64 * 1024 {
                        let text = String::from_utf8_lossy(&pending);
                        log_proc.append_log(&format!("{prefix} {text}"));
                        pending.clear();
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        if !pending.is_empty() {
            let text = String::from_utf8_lossy(&pending);
            log_proc.append_log(&format!("{prefix} {text}"));
        }
    })
}

fn is_regular_non_reparse_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|metadata| !is_reparse_point(&metadata) && metadata.is_file())
        .unwrap_or(false)
}

pub(crate) fn resolve_comfy_install_layout(candidate_root: &str) -> Option<ResolvedComfyLayout> {
    if candidate_root.trim().is_empty() {
        return None;
    }
    let resolved = PathBuf::from(candidate_root);
    if !resolved.exists() {
        return None;
    }
    let canonical = strip_windows_verbatim_prefix(canonicalize_existing_path(&resolved).ok()?);

    // Check 1: Portable distribution (<root>/ComfyUI/main.py + <root>/python_embeded/python.exe)
    let portable_comfy = canonical.join("ComfyUI");
    let portable_main = portable_comfy.join("main.py");
    let portable_python = canonical.join("python_embeded").join("python.exe");
    if is_regular_non_reparse_file(&portable_main) && is_regular_non_reparse_file(&portable_python)
    {
        return Some(ResolvedComfyLayout {
            root_path: canonical,
            comfy_dir: portable_comfy,
            main_py_path: portable_main,
            python_exe_path: portable_python,
            kind: "portable",
        });
    }

    // Check 1b: <root>/ComfyUI directly inside portable folder
    let direct_main = canonical.join("main.py");
    if let Some(parent) = canonical.parent() {
        let parent_python = parent.join("python_embeded").join("python.exe");
        if is_regular_non_reparse_file(&direct_main) && is_regular_non_reparse_file(&parent_python)
        {
            return Some(ResolvedComfyLayout {
                root_path: parent.to_path_buf(),
                comfy_dir: canonical,
                main_py_path: direct_main,
                python_exe_path: parent_python,
                kind: "portable",
            });
        }
    }

    // Check 2: Nested ComfyUI_windows_portable
    let nested_portable = canonical.join("ComfyUI_windows_portable");
    if nested_portable.is_dir() {
        if let Some(found) = resolve_comfy_install_layout(&nested_portable.to_string_lossy()) {
            return Some(found);
        }
    }

    // Check 3: Source/Git install with local venv
    for comfy_dir in [canonical.clone(), portable_comfy] {
        let main_py = comfy_dir.join("main.py");
        if !is_regular_non_reparse_file(&main_py) {
            continue;
        }
        let mut venv_candidates = vec![
            comfy_dir.join(".venv").join("Scripts").join("python.exe"),
            comfy_dir.join("venv").join("Scripts").join("python.exe"),
        ];
        if let Some(parent) = comfy_dir.parent() {
            venv_candidates.push(parent.join(".venv").join("Scripts").join("python.exe"));
            venv_candidates.push(parent.join("venv").join("Scripts").join("python.exe"));
        }
        for py in venv_candidates {
            if is_regular_non_reparse_file(&py) {
                return Some(ResolvedComfyLayout {
                    root_path: comfy_dir.clone(),
                    comfy_dir,
                    main_py_path: main_py,
                    python_exe_path: py,
                    kind: "venv",
                });
            }
        }
        return Some(ResolvedComfyLayout {
            root_path: comfy_dir.clone(),
            comfy_dir,
            main_py_path: main_py,
            python_exe_path: PathBuf::from("python"),
            kind: "system_python",
        });
    }

    None
}

fn count_shallow_model_files(comfy_dir: &Path) -> usize {
    let mut count = 0_usize;
    for sub in ["checkpoints", "diffusion_models", "unet", "loras"] {
        let dir = comfy_dir.join("models").join(sub);
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if name.starts_with("put_") {
                continue;
            }
            if matches!(
                path.extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase)
                    .as_deref(),
                Some("safetensors" | "ckpt" | "pt" | "pth" | "gguf" | "bin")
            ) {
                count += 1;
                if count >= 25 {
                    return count;
                }
            }
        }
    }
    count
}

pub(crate) fn discover_existing_comfy_paths() -> Vec<String> {
    let mut seen = HashSet::<String>::new();
    let mut candidates = Vec::<(String, usize, usize)>::new();
    let mut order = 0_usize;

    let mut add_if_valid = |candidate: &Path| {
        let Some(layout) = resolve_comfy_install_layout(&candidate.to_string_lossy()) else {
            return;
        };
        let key = layout.comfy_dir.to_string_lossy().to_ascii_lowercase();
        if !seen.insert(key) {
            return;
        }
        let python_score = if matches!(layout.kind, "portable" | "venv") {
            100
        } else {
            0
        };
        let model_score = count_shallow_model_files(&layout.comfy_dir) * 2;
        candidates.push((
            layout.comfy_dir.to_string_lossy().into_owned(),
            python_score + model_score,
            order,
        ));
        order += 1;
    };

    if let Some(app_data) = std::env::var_os("APPDATA").map(PathBuf::from) {
        let config_json = app_data.join("ComfyUI").join("config.json");
        if let Ok(raw) = fs::read_to_string(&config_json) {
            if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(base_path) = parsed.get("basePath").and_then(serde_json::Value::as_str)
                {
                    add_if_valid(Path::new(base_path));
                }
            }
        }
        let desktop_installs = app_data.join("Comfy Desktop").join("installations.json");
        if let Ok(raw) = fs::read_to_string(&desktop_installs) {
            if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&raw) {
                let items: Vec<&serde_json::Value> = match &parsed {
                    serde_json::Value::Array(arr) => arr.iter().collect(),
                    serde_json::Value::Object(map) => map.values().collect(),
                    _ => Vec::new(),
                };
                for item in items {
                    if let Some(base_path) =
                        item.get("basePath").and_then(serde_json::Value::as_str)
                    {
                        add_if_valid(Path::new(base_path));
                    }
                    if let Some(p) = item.get("path").and_then(serde_json::Value::as_str) {
                        add_if_valid(Path::new(p));
                    }
                }
            }
        }
    }

    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        let docs = home.join("Documents");
        let mut direct = vec![
            docs.join("ComfyUI"),
            docs.join("ComfyUI_windows_portable"),
            docs.join("comfy").join("ComfyUI"),
            home.join("ComfyUI"),
            home.join("ComfyUI_windows_portable"),
            PathBuf::from("C:\\ComfyUI"),
            PathBuf::from("C:\\ComfyUI_windows_portable"),
        ];
        let comfy_docs = docs.join("ComfyUI");
        if let Ok(entries) = fs::read_dir(&comfy_docs) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    direct.push(entry.path());
                    direct.push(entry.path().join("ComfyUI"));
                }
            }
        }
        for path in direct {
            add_if_valid(&path);
        }
    }

    candidates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.cmp(&b.2)));
    candidates.into_iter().map(|entry| entry.0).collect()
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CliFlagSupport {
    pub(crate) database_url: bool,
    pub(crate) user_directory: bool,
    pub(crate) disable_auto_launch: bool,
    pub(crate) disable_manager_ui: bool,
    pub(crate) lowvram: bool,
    pub(crate) normalvram: bool,
    pub(crate) highvram: bool,
    pub(crate) cpu: bool,
    pub(crate) disable_smart_memory: bool,
    pub(crate) reserve_vram: bool,
    pub(crate) fast: bool,
    pub(crate) extra_model_paths_config: bool,
}

pub(crate) fn detect_cli_flag_support(comfy_dir: &Path) -> CliFlagSupport {
    let content =
        fs::read_to_string(comfy_dir.join("comfy").join("cli_args.py")).unwrap_or_default();
    CliFlagSupport {
        database_url: content.contains("--database-url"),
        user_directory: content.contains("--user-directory"),
        disable_auto_launch: content.contains("--disable-auto-launch"),
        disable_manager_ui: content.contains("--disable-manager-ui"),
        lowvram: content.contains("--lowvram"),
        normalvram: content.contains("--normalvram"),
        highvram: content.contains("--highvram"),
        cpu: content.contains("--cpu"),
        disable_smart_memory: content.contains("--disable-smart-memory"),
        reserve_vram: content.contains("--reserve-vram"),
        fast: content.contains("--fast"),
        extra_model_paths_config: content.contains("--extra-model-paths-config"),
    }
}

pub(crate) fn settings_for_app(
    app: &tauri::AppHandle,
) -> Result<crate::settings_store::AppSettings, String> {
    let (store, defaults, _) = settings_context(app)?;
    store.load(&defaults).map_err(|error| error.to_string())
}

fn runtime_client(settings: &crate::settings_store::AppSettings) -> Result<ComfyApiClient, String> {
    ComfyApiClient::new(&settings.comfy_host, settings.comfy_port)
}

pub(crate) fn active_layout(
    settings: &crate::settings_store::AppSettings,
) -> Option<ResolvedComfyLayout> {
    let target = if settings.runtime_mode == "managed" {
        &settings.managed_comfy_path
    } else {
        &settings.external_comfy_path
    };
    resolve_comfy_install_layout(target)
}

pub(crate) fn process_snapshot(process: &RuntimeProcess) -> Result<(Option<u32>, bool), String> {
    let mut child = process
        .child
        .lock()
        .map_err(|_| "The native runtime process state is unavailable.".to_string())?;
    let Some(current) = child.as_mut() else {
        return Ok((None, false));
    };
    match current
        .try_wait()
        .map_err(|error| format!("Could not inspect the owned ComfyUI process: {error}"))?
    {
        Some(_) => {
            *child = None;
            Ok((None, false))
        }
        None => Ok((Some(current.id()), true)),
    }
}

pub(crate) async fn make_runtime_state(
    app: &tauri::AppHandle,
    process: &RuntimeProcess,
    fetch_node_count: bool,
) -> Result<RuntimeState, String> {
    let settings = settings_for_app(app)?;
    let (managed_pid, managed_owned) = process_snapshot(process)?;
    let detected_external_paths = discover_existing_comfy_paths_cached(false);
    let installed_managed_path = resolve_comfy_install_layout(&settings.managed_comfy_path)
        .map(|l| l.root_path.to_string_lossy().into_owned());
    let is_configured_path_valid = active_layout(&settings).is_some();

    let client = runtime_client(&settings)?;
    let stats = client.get_system_stats().await;
    let (mut status, stats, mut last_error) = match stats {
        Ok(stats) => ("connected", Some(stats), None),
        Err(error) => ("disconnected", None, Some(error)),
    };
    // Install-phase overrides mirror the stored Electron state until a command resets it.
    let install_slot = app
        .try_state::<crate::runtime_lifecycle::ManagedInstallState>()
        .and_then(|state| state.snapshot());
    if let Some(slot) = &install_slot {
        status = slot.status;
        last_error = slot.last_error.clone();
    }
    let node_types_count = if status == "connected" && fetch_node_count {
        client.get_node_types_count().await.unwrap_or(0)
    } else {
        0
    };
    let (comfy_version, python_version, pytorch_version, devices) = stats
        .map(|stats| {
            (
                stats.comfy_version,
                stats.python_version,
                stats.pytorch_version,
                stats.devices,
            )
        })
        .unwrap_or((None, None, None, Vec::new()));

    let mut warnings = Vec::new();
    if status == "connected"
        && (devices.is_empty() || devices.iter().all(|d| d.device_type == "cpu"))
    {
        warnings.push(
            "Connected ComfyUI reported CPU-only execution; NVIDIA CUDA was not listed.".into(),
        );
    }

    let host_formatted = if settings.comfy_host.contains(':') {
        format!("[{}]", settings.comfy_host)
    } else {
        settings.comfy_host.clone()
    };

    Ok(RuntimeState {
        status,
        mode: settings.runtime_mode.clone(),
        api_url: format!("http://{}:{}", host_formatted, settings.comfy_port),
        comfy_version,
        python_version,
        pytorch_version,
        managed_pid,
        managed_owned,
        detected_external_paths,
        installed_managed_path,
        is_configured_path_valid,
        last_error,
        devices,
        node_types_count,
        warnings,
        ws_connected: status == "connected",
    })
}

fn emit_runtime_state(app: &tauri::AppHandle, state: &RuntimeState) {
    let _ = app.emit("runtime-changed", state);
}

// Electron's updateState() from test/start/stop overwrites the install-phase status;
// Tauri mirrors that by resetting the override slot.
fn clear_install_slot(app: &tauri::AppHandle) {
    if let Some(state) = app.try_state::<crate::runtime_lifecycle::ManagedInstallState>() {
        state.set(None);
    }
}

#[tauri::command]
pub(crate) async fn get_runtime_state(
    app: tauri::AppHandle,
    process: State<'_, RuntimeProcess>,
) -> Result<RuntimeState, String> {
    make_runtime_state(&app, process.inner(), false).await
}

#[tauri::command]
pub(crate) async fn discover_runtime(
    app: tauri::AppHandle,
    process: State<'_, RuntimeProcess>,
) -> Result<RuntimeState, String> {
    invalidate_discovered_paths_cache();
    let state = make_runtime_state(&app, process.inner(), false).await?;
    emit_runtime_state(&app, &state);
    Ok(state)
}

#[tauri::command]
pub(crate) async fn test_runtime_connection(
    app: tauri::AppHandle,
    process: State<'_, RuntimeProcess>,
) -> Result<RuntimeState, String> {
    clear_install_slot(&app);
    let state = make_runtime_state(&app, process.inner(), true).await?;
    emit_runtime_state(&app, &state);
    Ok(state)
}

#[tauri::command]
pub(crate) fn get_runtime_logs(process: State<'_, RuntimeProcess>) -> Vec<String> {
    process.logs()
}

#[tauri::command]
pub(crate) async fn get_samplers_and_schedulers(
    app: tauri::AppHandle,
) -> Result<serde_json::Value, String> {
    let settings = settings_for_app(&app)?;
    if let Ok(client) = runtime_client(&settings) {
        if let Ok((samplers, schedulers)) = client.get_samplers_and_schedulers().await {
            if !samplers.is_empty() && !schedulers.is_empty() {
                return Ok(json!({ "samplers": samplers, "schedulers": schedulers }));
            }
        }
    }
    Ok(json!({
        "samplers": [
            "euler",
            "euler_ancestral",
            "dpmpp_2m",
            "dpmpp_2m_sde",
            "dpmpp_sde",
            "res_multistep",
            "ddim",
            "uni_pc"
        ],
        "schedulers": [
            "normal",
            "karras",
            "exponential",
            "sgm_uniform",
            "simple",
            "ddim_uniform"
        ]
    }))
}

async fn start_runtime_inner(
    app: &tauri::AppHandle,
    process: &RuntimeProcess,
    override_mode: Option<String>,
) -> Result<RuntimeState, String> {
    clear_install_slot(app);
    let mut settings = settings_for_app(app)?;
    if let Some(mode) = override_mode {
        if mode == "external" || mode == "managed" {
            settings.runtime_mode = mode;
        }
    }

    let client = runtime_client(&settings)?;
    if client.get_system_stats().await.is_ok() {
        process.append_log(&format!(
            "Attached to already-running ComfyUI instance at http://{}:{}",
            settings.comfy_host, settings.comfy_port
        ));
        let state = make_runtime_state(app, process, true).await?;
        emit_runtime_state(app, &state);
        return Ok(state);
    }

    let layout = active_layout(&settings).ok_or_else(|| {
        if settings.runtime_mode == "managed" {
            "Managed ComfyUI runtime is not installed yet.".to_string()
        } else {
            format!(
                "Valid ComfyUI installation was not found at '{}'.",
                settings.external_comfy_path
            )
        }
    })?;

    let user_data_dir = resolve_legacy_user_data_dir()?;
    let comfy_out_dir = user_data_dir.join("temp").join("comfy-out");
    let comfy_tmp_dir = user_data_dir.join("temp").join("comfy-tmp");
    let comfy_input_dir = user_data_dir.join("cache").join("inputs");
    let comfy_user_dir = user_data_dir.join("cache").join("comfy-user");
    let comfy_db_path = user_data_dir.join("cache").join("comfy-transient.sqlite");
    fs::create_dir_all(&comfy_out_dir)
        .map_err(|error| format!("Could not create ComfyUI temp output dir: {error}"))?;
    fs::create_dir_all(&comfy_tmp_dir)
        .map_err(|error| format!("Could not create ComfyUI temp dir: {error}"))?;
    fs::create_dir_all(&comfy_input_dir)
        .map_err(|error| format!("Could not create ComfyUI input dir: {error}"))?;
    fs::create_dir_all(&comfy_user_dir)
        .map_err(|error| format!("Could not create ComfyUI user dir: {error}"))?;

    let flags = detect_cli_flag_support(&layout.comfy_dir);
    let mut args = vec![
        "-u".to_string(),
        layout.main_py_path.to_string_lossy().into_owned(),
        "--listen".into(),
        settings.comfy_host.clone(),
        "--port".into(),
        settings.comfy_port.to_string(),
        "--output-directory".into(),
        comfy_out_dir.to_string_lossy().into_owned(),
        "--temp-directory".into(),
        comfy_tmp_dir.to_string_lossy().into_owned(),
        "--input-directory".into(),
        comfy_input_dir.to_string_lossy().into_owned(),
        "--preview-method".into(),
        "auto".into(),
    ];
    if flags.disable_auto_launch {
        args.push("--disable-auto-launch".into());
    }
    if flags.disable_manager_ui {
        args.push("--disable-manager-ui".into());
    }
    if flags.user_directory {
        args.push("--user-directory".into());
        args.push(comfy_user_dir.to_string_lossy().into_owned());
    }
    if flags.database_url {
        args.push("--database-url".into());
        args.push(format!("sqlite:///{}", comfy_db_path.to_string_lossy()));
    }
    let hw = crate::hardware_stats::detect_hardware_stats(&[]).await;
    let (res_profile, res_config) =
        crate::resource_engine::ResourceConfig::from_settings(&settings, hw.vram_total_mb);
    let launch_plan = crate::resource_engine::plan_comfy_launch_args(
        res_profile,
        &res_config,
        hw.vram_total_mb,
        &flags,
    );
    process.append_log(&format!("[resource] {}", launch_plan.rationale));
    args.extend(launch_plan.args.iter().cloned());
    if let Some(engine) = app.try_state::<crate::resource_engine::ResourceEngine>() {
        engine.record_launch_plan(launch_plan).await;
    }
    if flags.fast && res_profile == crate::resource_engine::ResourceProfile::Performance {
        args.push("--fast".into());
    }
    if flags.extra_model_paths_config {
        if let Ok(remap_yaml) = crate::anima_lora_remap::ensure_remapped_loras_yaml(&user_data_dir)
        {
            if remap_yaml.is_file() {
                args.push("--extra-model-paths-config".into());
                args.push(remap_yaml.to_string_lossy().into_owned());
            }
        }
        if settings.runtime_mode == "managed" {
            let managed_yaml = layout.comfy_dir.join("extra_model_paths.yaml");
            if managed_yaml.is_file() {
                args.push("--extra-model-paths-config".into());
                args.push(managed_yaml.to_string_lossy().into_owned());
            }
        }
    }

    process.append_log(&format!(
        "Launching {} ComfyUI ({}) via {} on {}:{}",
        settings.runtime_mode,
        layout.kind,
        layout.python_exe_path.display(),
        settings.comfy_host,
        settings.comfy_port
    ));

    {
        let mut current = process
            .child
            .lock()
            .map_err(|_| "The native runtime process state is unavailable.".to_string())?;
        if let Some(child) = current.as_mut() {
            if child
                .try_wait()
                .map_err(|error| format!("Could not inspect the owned ComfyUI process: {error}"))?
                .is_none()
            {
                return Err("Kirea's ComfyUI process is already starting.".into());
            }
            *current = None;
        }
        let mut command = Command::new(&layout.python_exe_path);
        command
            .args(&args)
            .current_dir(&layout.comfy_dir)
            .env("PYTHONUNBUFFERED", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut spawned = command
            .spawn()
            .map_err(|error| format!("Could not start configured ComfyUI: {error}"))?;

        if let Some(stdout) = spawned.stdout.take() {
            spawn_output_reader(stdout, process.clone(), "[out]");
        }
        if let Some(stderr) = spawned.stderr.take() {
            spawn_output_reader(stderr, process.clone(), "[err]");
        }

        *current = Some(spawned);
    }

    let launch_started = Instant::now();
    let probe_deadline = launch_started + Duration::from_secs(90);
    let probe_port = u16::try_from(settings.comfy_port)
        .map_err(|_| format!("Invalid ComfyUI port: {}", settings.comfy_port))?;
    let mut tcp_ready = false;

    while Instant::now() < probe_deadline {
        if !tcp_ready {
            let connect = tokio::time::timeout(
                Duration::from_millis(150),
                tokio::net::TcpStream::connect((settings.comfy_host.as_str(), probe_port)),
            )
            .await;
            if matches!(connect, Ok(Ok(_))) {
                tcp_ready = true;
                let tcp_ready_ms = launch_started.elapsed().as_millis();
                process.append_log(&format!("[startup] tcp_ready_ms={tcp_ready_ms}"));
            }
        } else if client.get_system_stats().await.is_ok() {
            let api_ready_ms = launch_started.elapsed().as_millis();
            process.append_log(&format!("[startup] api_ready_ms={api_ready_ms}"));
            let state = make_runtime_state(app, process, false).await?;
            emit_runtime_state(app, &state);

            let bg_app = app.clone();
            let bg_client = client.clone();
            let mut bg_state = state.clone();
            tauri::async_runtime::spawn(async move {
                if let Ok(count) = bg_client.get_node_types_count().await {
                    bg_state.node_types_count = count;
                    emit_runtime_state(&bg_app, &bg_state);
                }
            });
            return Ok(state);
        }

        let (pid, owned) = process_snapshot(process)?;
        if !owned || pid.is_none() {
            let tail = process.logs();
            let recent: String = tail
                .iter()
                .rev()
                .take(6)
                .cloned()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n");
            return Err(format!(
                "The configured ComfyUI process exited before its API became ready.\n{recent}"
            ));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Err("ComfyUI did not become ready within 90 seconds.".into())
}

pub(crate) async fn start_runtime_on_startup(
    app: tauri::AppHandle,
    process: RuntimeProcess,
) -> Result<RuntimeState, String> {
    start_runtime_inner(&app, &process, None).await
}

#[tauri::command]
pub(crate) async fn start_runtime(
    app: tauri::AppHandle,
    mode: Option<String>,
    process: State<'_, RuntimeProcess>,
) -> Result<RuntimeState, String> {
    start_runtime_inner(&app, process.inner(), mode).await
}

#[tauri::command]
pub(crate) async fn stop_runtime(
    app: tauri::AppHandle,
    process: State<'_, RuntimeProcess>,
) -> Result<RuntimeState, String> {
    clear_install_slot(&app);
    let owned_child = {
        let mut child = process
            .child
            .lock()
            .map_err(|_| "The native runtime process state is unavailable.".to_string())?;
        child.take()
    };
    if let Some(mut owned) = owned_child {
        if owned
            .try_wait()
            .map_err(|error| format!("Could not inspect the owned ComfyUI process: {error}"))?
            .is_none()
        {
            let pid = owned.id();
            process.append_log(&format!("Stopping owned ComfyUI process (PID {pid})..."));
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let _ = Command::new("taskkill")
                    .args(["/PID", &pid.to_string(), "/T", "/F"])
                    .creation_flags(0x0800_0000)
                    .output();
            }
            let _ = owned.kill();
            let _ = owned.wait();
        }
    }
    let state = make_runtime_state(&app, process.inner(), false).await?;
    emit_runtime_state(&app, &state);
    Ok(state)
}

pub(crate) fn stop_owned_runtime(process: &RuntimeProcess) {
    if let Ok(mut child) = process.child.lock() {
        if let Some(mut child) = child.take() {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let _ = Command::new("taskkill")
                    .args(["/PID", &child.id().to_string(), "/T", "/F"])
                    .creation_flags(0x0800_0000)
                    .output();
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::spawn_output_reader;

    #[test]
    fn output_reader_decodes_non_utf8_bytes_lossily_and_keeps_reading() {
        let path =
            std::env::temp_dir().join(format!("kirea-runtime-log-test-{}.bin", std::process::id()));
        std::fs::write(
            &path,
            [
                b'o', b'k', 0xB2, b'\n', b'n', b'e', b'x', b't', b'\r', b'\n',
            ],
        )
        .expect("write fixture log");
        let reader = std::fs::File::open(&path).expect("open fixture log");
        let process = crate::native_runtime::RuntimeProcess::default();
        let logs = process.clone();
        spawn_output_reader(reader, process, "[err]")
            .join()
            .expect("reader thread");
        let lines = logs.logs();
        assert_eq!(lines.len(), 2, "lines: {lines:?}");
        assert!(lines[0].contains("[err] ok\u{FFFD}"));
        assert!(lines[1].ends_with("[err] next"));
        let _ = std::fs::remove_file(&path);
    }
}
