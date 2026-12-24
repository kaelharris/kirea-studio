use crate::download_manager::{DownloadManager, StartDownloadInput};
use crate::native_runtime::{resolve_comfy_install_layout, RuntimeProcess};
use crate::resolve_legacy_user_data_dir;
use crate::workflow_import::iso_millisecond_string;
use regex::Regex;
use serde::Serialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use tauri::{Emitter, State};

const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/Comfy-Org/ComfyUI/releases/latest";
const COMPATIBILITY_NOTE: &str = "Official Comfy-Org Windows 10/11 64-bit Portable NVIDIA CUDA build with embedded isolated Python runtime.";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OfficialComfyReleaseInfo {
    pub(crate) tag_name: String,
    pub(crate) asset_name: String,
    pub(crate) download_url: String,
    pub(crate) size_bytes: u64,
    pub(crate) sha256: Option<String>,
    pub(crate) release_url: String,
    pub(crate) published_at: String,
    pub(crate) compatibility_note: String,
}

// The Electron manager stores status/lastError incrementally; Tauri derives state from
// live probes, so install-phase overrides live in this shared slot instead. Commands
// that would overwrite status via updateState() on the Electron side clear the slot.
#[derive(Debug, Clone)]
pub(crate) struct ManagedStatusSlot {
    pub(crate) status: &'static str,
    pub(crate) last_error: Option<String>,
}

#[derive(Clone, Default)]
pub(crate) struct ManagedInstallState {
    slot: Arc<Mutex<Option<ManagedStatusSlot>>>,
}

impl ManagedInstallState {
    pub(crate) fn set(&self, slot: Option<ManagedStatusSlot>) {
        if let Ok(mut guard) = self.slot.lock() {
            *guard = slot;
        }
    }

    pub(crate) fn snapshot(&self) -> Option<ManagedStatusSlot> {
        self.slot.lock().ok().and_then(|guard| guard.clone())
    }
}

fn asset_name(asset: &Value) -> String {
    asset
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

// Mirrors ComfyRuntimeManager.checkLatestOfficialRelease() asset selection + digest parsing.
pub(crate) fn map_latest_release(data: &Value) -> Result<OfficialComfyReleaseInfo, String> {
    let tag_name = data
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let primary =
        Regex::new(r"(?i)ComfyUI_windows_portable_nvidia.*\.7z$").map_err(|e| e.to_string())?;
    let fallback = Regex::new(r"(?i)windows.*nvidia.*\.7z$").map_err(|e| e.to_string())?;
    let digest = Regex::new(r"^sha256:([a-fA-F0-9]{64})$").map_err(|e| e.to_string())?;
    let empty = Vec::new();
    let assets = data
        .get("assets")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let picked = assets
        .iter()
        .find(|asset| primary.is_match(&asset_name(asset)))
        .or_else(|| {
            assets
                .iter()
                .find(|asset| fallback.is_match(&asset_name(asset)))
        });
    let Some(asset) = picked else {
        return Err(format!(
            "Release {tag_name} did not include ComfyUI_windows_portable_nvidia.7z asset."
        ));
    };
    let sha256 = asset
        .get("digest")
        .and_then(Value::as_str)
        .and_then(|value| digest.captures(value))
        .and_then(|caps| caps.get(1))
        .map(|matched| matched.as_str().to_ascii_lowercase());
    Ok(OfficialComfyReleaseInfo {
        tag_name: tag_name.to_string(),
        asset_name: asset_name(asset),
        download_url: asset
            .get("browser_download_url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        size_bytes: asset
            .get("size")
            .and_then(Value::as_u64)
            .or_else(|| asset.get("size").and_then(Value::as_f64).map(|v| v as u64))
            .unwrap_or(0),
        sha256,
        release_url: data
            .get("html_url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        published_at: data
            .get("published_at")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        compatibility_note: COMPATIBILITY_NOTE.to_string(),
    })
}

pub(crate) async fn fetch_latest_official_release() -> Result<OfficialComfyReleaseInfo, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .user_agent(concat!("KireaStudio/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| error.to_string())?;
    let response = client
        .get(GITHUB_LATEST_RELEASE_URL)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(|error| format!("GitHub Releases check failed ({error})"))?;
    if !response.status().is_success() {
        return Err(format!(
            "GitHub Releases check failed ({})",
            response.status().as_u16()
        ));
    }
    let data: Value = response
        .json()
        .await
        .map_err(|error| format!("GitHub Releases check failed ({error})"))?;
    map_latest_release(&data)
}

// serde_json orders object keys alphabetically unless preserve_order is on, so the
// manifest is assembled as text to keep the Electron JSON.stringify field order.
fn json_escaped(value: &str) -> String {
    Value::String(value.to_string()).to_string()
}

fn render_runtime_manifest(
    comfy_dir: &str,
    python_exe: &str,
    release: &OfficialComfyReleaseInfo,
) -> String {
    let sha256 = match &release.sha256 {
        Some(value) => json_escaped(value),
        None => "null".to_string(),
    };
    format!(
        "{{\n  \"version\": {},\n  \"installedAt\": {},\n  \"sourceUrl\": {},\n  \"assetName\": {},\n  \"sha256\": {},\n  \"comfyDir\": {},\n  \"pythonExe\": {}\n}}",
        json_escaped(&release.tag_name),
        json_escaped(&iso_millisecond_string(SystemTime::now())),
        json_escaped(&release.release_url),
        json_escaped(&release.asset_name),
        sha256,
        json_escaped(comfy_dir),
        json_escaped(python_exe),
    )
}

#[derive(Debug)]
pub(crate) enum FinalizeOutcome {
    Installed { comfy_root: PathBuf },
    LayoutMissing,
}

// Mirrors finalizeManagedRuntimeSetup(): layout check, isolated extra_model_paths.yaml,
// runtime-manifest.json, and the resulting managed path. File write failures are logged
// on the Electron side but never abort the install, so they are ignored here too.
pub(crate) fn finalize_managed_runtime_setup_files(
    extract_dir: &Path,
    release: &OfficialComfyReleaseInfo,
    user_data_dir: &Path,
) -> FinalizeOutcome {
    let Some(layout) = resolve_comfy_install_layout(&extract_dir.to_string_lossy()) else {
        return FinalizeOutcome::LayoutMissing;
    };
    let managed_models = user_data_dir.join("models");
    let yaml_content = [
        "kirea_managed_models:",
        &format!("    base_path: {}", managed_models.to_string_lossy()),
        "    checkpoints: checkpoints",
        "    loras: loras",
        "    vae: vae",
        "    upscale_models: upscale_models",
        "    controlnet: controlnet",
        "    embeddings: embeddings",
        "    diffusion_models: diffusion_models",
        "    text_encoders: text_encoders",
        "",
    ]
    .join("\n");
    let _ = std::fs::write(
        layout.comfy_dir.join("extra_model_paths.yaml"),
        yaml_content,
    );
    let manifest_value = render_runtime_manifest(
        &layout.comfy_dir.to_string_lossy(),
        &layout.python_exe_path.to_string_lossy(),
        release,
    );
    let _ = std::fs::write(extract_dir.join("runtime-manifest.json"), manifest_value);
    FinalizeOutcome::Installed {
        comfy_root: layout.root_path,
    }
}

fn emit_current_state(app: &tauri::AppHandle, process: &RuntimeProcess) {
    let handle = app.clone();
    let process = process.clone();
    tauri::async_runtime::spawn(async move {
        if let Ok(state) = crate::native_runtime::make_runtime_state(&handle, &process, false).await
        {
            let _ = handle.emit("runtime-changed", state);
        }
    });
}

// Mirrors installManagedRuntime(): archive lands in <userData>/downloads, extraction goes
// to the configured managed path or the default managed runtime dir, with the fixed
// task id/kind/title/source/license metadata the Electron download record carries.
pub(crate) fn build_managed_runtime_download_input(
    release: &OfficialComfyReleaseInfo,
    managed_comfy_path: &str,
    user_data_dir: &Path,
) -> StartDownloadInput {
    let archive_path = user_data_dir.join("downloads").join(format!(
        "ComfyUI_windows_portable_nvidia_{}.7z",
        release.tag_name
    ));
    let extract_dir = if managed_comfy_path.is_empty() {
        user_data_dir
            .join("runtime")
            .join("comfyui-managed")
            .to_string_lossy()
            .into_owned()
    } else {
        managed_comfy_path.to_string()
    };
    StartDownloadInput {
        id: Some(format!("comfy_runtime_{}", release.tag_name)),
        kind: "comfy_runtime".into(),
        title: format!("ComfyUI Windows Portable NVIDIA ({})", release.tag_name),
        url: release.download_url.clone(),
        target_path: archive_path.to_string_lossy().into_owned(),
        category: Some("runtime".into()),
        source_name: Some("GitHub Official Releases (Comfy-Org/ComfyUI)".into()),
        license_name: Some("GPL-3.0 (External Managed Subprocess)".into()),
        expected_sha256: release.sha256.clone(),
        expected_bytes: Some(release.size_bytes),
        extract_to_dir: Some(extract_dir),
    }
}

pub(crate) async fn install_managed_runtime_inner(
    app: &tauri::AppHandle,
    process: &RuntimeProcess,
    downloads: &DownloadManager,
    managed: &ManagedInstallState,
) -> Result<Value, String> {
    managed.set(Some(ManagedStatusSlot {
        status: "installing",
        last_error: None,
    }));
    emit_current_state(app, process);

    let settings = crate::native_runtime::settings_for_app(app)?;
    let release = match fetch_latest_official_release().await {
        Ok(release) => release,
        Err(error) => {
            managed.set(Some(ManagedStatusSlot {
                status: "error",
                last_error: Some(error.clone()),
            }));
            emit_current_state(app, process);
            return Err(error);
        }
    };

    let user_data_dir = resolve_legacy_user_data_dir()?;
    let input = build_managed_runtime_download_input(
        &release,
        &settings.managed_comfy_path,
        &user_data_dir,
    );
    let task_id = input.id.clone().unwrap_or_default();
    let extract_dir = input
        .extract_to_dir
        .clone()
        .unwrap_or_else(|| user_data_dir.to_string_lossy().into_owned());
    let task = match downloads.start_download(input).await {
        Ok(task) => task,
        Err(error) => {
            managed.set(Some(ManagedStatusSlot {
                status: "error",
                last_error: Some(error.clone()),
            }));
            emit_current_state(app, process);
            return Err(error);
        }
    };

    let manager = downloads.clone();
    let app_monitor = app.clone();
    let process_monitor = process.clone();
    let managed_monitor = managed.clone();
    let release_monitor = release.clone();
    tauri::async_runtime::spawn(async move {
        monitor_managed_install(
            manager,
            app_monitor,
            process_monitor,
            managed_monitor,
            release_monitor,
            extract_dir,
            task.id,
        )
        .await;
    });

    Ok(json!({
        "downloadTaskId": task_id,
        "release": release,
    }))
}

async fn monitor_managed_install(
    manager: DownloadManager,
    app: tauri::AppHandle,
    process: RuntimeProcess,
    managed: ManagedInstallState,
    release: OfficialComfyReleaseInfo,
    extract_dir: String,
    task_id: String,
) {
    loop {
        let Some(task) = manager.get_task(&task_id) else {
            return;
        };
        match task.status.as_str() {
            "completed" => {
                let Ok(user_data_dir) = resolve_legacy_user_data_dir() else {
                    managed.set(None);
                    return;
                };
                match finalize_managed_runtime_setup_files(
                    Path::new(&extract_dir),
                    &release,
                    &user_data_dir,
                ) {
                    FinalizeOutcome::Installed { comfy_root } => {
                        process.append_log(&format!(
                            "Installed managed ComfyUI {} at {}",
                            release.tag_name,
                            comfy_root.to_string_lossy()
                        ));
                        managed.set(None);
                    }
                    FinalizeOutcome::LayoutMissing => {
                        managed.set(Some(ManagedStatusSlot {
                            status: "error",
                            last_error: Some(
                                "Extracted ComfyUI archive did not contain ComfyUI/main.py.".into(),
                            ),
                        }));
                    }
                }
                emit_current_state(&app, &process);
                return;
            }
            "failed" | "cancelled" => {
                let message = task
                    .error
                    .clone()
                    .filter(|value| !value.is_empty())
                    .unwrap_or_else(|| "Managed runtime installation stopped.".to_string());
                managed.set(Some(ManagedStatusSlot {
                    status: "disconnected",
                    last_error: Some(message),
                }));
                emit_current_state(&app, &process);
                return;
            }
            "pending" | "downloading" | "verifying" | "extracting" => {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            _ => return,
        }
    }
}

#[tauri::command]
pub(crate) async fn check_runtime_release() -> Result<OfficialComfyReleaseInfo, String> {
    fetch_latest_official_release().await
}

#[tauri::command]
pub(crate) async fn install_managed_runtime(
    app: tauri::AppHandle,
    process: State<'_, RuntimeProcess>,
    downloads: State<'_, DownloadManager>,
    managed: State<'_, ManagedInstallState>,
) -> Result<Value, String> {
    install_managed_runtime_inner(&app, process.inner(), downloads.inner(), managed.inner()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release_fixture() -> OfficialComfyReleaseInfo {
        OfficialComfyReleaseInfo {
            tag_name: "v0.3.40".into(),
            asset_name: "ComfyUI_windows_portable_nvidia.7z".into(),
            download_url: "https://github.com/Comfy-Org/ComfyUI/releases/download/v0.3.40/ComfyUI_windows_portable_nvidia.7z".into(),
            size_bytes: 2_700_000_000,
            sha256: Some("a1b2c3d4e5f60718293a4b5c6d7e8f90123456789012345678901234567890ab".into()),
            release_url: "https://github.com/Comfy-Org/ComfyUI/releases/tag/v0.3.40".into(),
            published_at: "2026-11-01T00:00:00Z".into(),
            compatibility_note: COMPATIBILITY_NOTE.into(),
        }
    }

    fn temp_case(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("kirea-runtime-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn maps_primary_nvidia_asset_with_uppercase_digest() {
        let data = json!({
            "tag_name": "v0.3.40",
            "html_url": "https://github.com/Comfy-Org/ComfyUI/releases/tag/v0.3.40",
            "published_at": "2026-11-01T00:00:00Z",
            "assets": [
                {"name": "other.zip", "size": 1, "browser_download_url": "https://x/other.zip"},
                {
                    "name": "ComfyUI_windows_portable_nvidia_cu126.7z",
                    "size": 2_700_000_000_u64,
                    "browser_download_url": "https://gh/ComfyUI_windows_portable_nvidia_cu126.7z",
                    "digest": "sha256:A1B2C3D4E5F60718293A4B5C6D7E8F90123456789012345678901234567890AB"
                }
            ]
        });
        let info = map_latest_release(&data).expect("release maps");
        assert_eq!(info.tag_name, "v0.3.40");
        assert_eq!(info.asset_name, "ComfyUI_windows_portable_nvidia_cu126.7z");
        assert_eq!(info.size_bytes, 2_700_000_000);
        assert_eq!(
            info.sha256.as_deref(),
            Some("a1b2c3d4e5f60718293a4b5c6d7e8f90123456789012345678901234567890ab")
        );
        assert_eq!(info.compatibility_note, COMPATIBILITY_NOTE);
    }

    #[test]
    fn falls_back_to_windows_nvidia_pattern_and_missing_digest_is_null() {
        let data = json!({
            "tag_name": "v0.3.41",
            "html_url": "u",
            "published_at": "p",
            "assets": [
                {"name": "ComfyUI_macos.7z", "size": 5, "browser_download_url": "b1"},
                {"name": "CUDA_windows_portable_nvidia.7z", "size": 10, "browser_download_url": "b2"}
            ]
        });
        let info = map_latest_release(&data).expect("fallback asset");
        assert_eq!(info.asset_name, "CUDA_windows_portable_nvidia.7z");
        assert_eq!(info.sha256, None);
    }

    #[test]
    fn rejects_release_without_installable_asset() {
        let data = json!({
            "tag_name": "v0.3.42",
            "html_url": "u",
            "published_at": "p",
            "assets": [{"name": "ComfyUI.zip", "size": 1, "browser_download_url": "b"}]
        });
        let error = map_latest_release(&data).unwrap_err();
        assert_eq!(
            error,
            "Release v0.3.42 did not include ComfyUI_windows_portable_nvidia.7z asset."
        );
    }

    #[test]
    fn rejects_malformed_digest_with_lowercase_capture_only() {
        let data = json!({
            "tag_name": "v1", "html_url": "u", "published_at": "p",
            "assets": [{
                "name": "ComfyUI_windows_portable_nvidia.7z", "size": 2,
                "browser_download_url": "b", "digest": "sha256:xyz"
            }]
        });
        let info = map_latest_release(&data).expect("maps");
        assert_eq!(info.sha256, None);
    }

    #[test]
    fn finalize_writes_isolated_yaml_and_ordered_manifest() {
        let case = temp_case("finalize");
        let comfy_dir = case.join("ComfyUI");
        std::fs::create_dir_all(&comfy_dir).unwrap();
        std::fs::create_dir_all(case.join("python_embeded")).unwrap();
        std::fs::write(comfy_dir.join("main.py"), "print('comfy')").unwrap();
        std::fs::write(case.join("python_embeded/python.exe"), "MZ").unwrap();
        let user_data = case.join("userdata");
        std::fs::create_dir_all(&user_data).unwrap();

        let outcome = finalize_managed_runtime_setup_files(&case, &release_fixture(), &user_data);
        assert!(matches!(outcome, FinalizeOutcome::Installed { .. }));

        let yaml = std::fs::read_to_string(comfy_dir.join("extra_model_paths.yaml")).unwrap();
        let expected = [
            "kirea_managed_models:",
            &format!(
                "    base_path: {}",
                user_data.join("models").to_string_lossy()
            ),
            "    checkpoints: checkpoints",
            "    loras: loras",
            "    vae: vae",
            "    upscale_models: upscale_models",
            "    controlnet: controlnet",
            "    embeddings: embeddings",
            "    diffusion_models: diffusion_models",
            "    text_encoders: text_encoders",
            "",
        ]
        .join("\n");
        assert_eq!(yaml, expected);

        let manifest_raw = std::fs::read_to_string(case.join("runtime-manifest.json")).unwrap();
        let order: Vec<usize> = [
            "\"version\"",
            "\"installedAt\"",
            "\"sourceUrl\"",
            "\"assetName\"",
            "\"sha256\"",
            "\"comfyDir\"",
            "\"pythonExe\"",
        ]
        .iter()
        .map(|key| {
            manifest_raw
                .find(key)
                .unwrap_or_else(|| panic!("manifest missing {key}: {manifest_raw}"))
        })
        .collect();
        assert!(
            order.windows(2).all(|w| w[0] < w[1]),
            "manifest key order: {order:?}"
        );
        let parsed: Value = serde_json::from_str(&manifest_raw).unwrap();
        assert_eq!(parsed["version"], "v0.3.40");
        assert_eq!(
            parsed["sha256"],
            "a1b2c3d4e5f60718293a4b5c6d7e8f90123456789012345678901234567890ab"
        );
        assert_eq!(
            parsed["comfyDir"],
            Value::String(comfy_dir.to_string_lossy().into_owned())
        );
        assert_eq!(
            parsed["pythonExe"],
            Value::String(
                case.join("python_embeded")
                    .join("python.exe")
                    .to_string_lossy()
                    .into_owned()
            )
        );
        let installed_at = parsed["installedAt"].as_str().unwrap();
        assert!(
            Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z$")
                .unwrap()
                .is_match(installed_at),
            "installedAt shape: {installed_at}"
        );
        assert!(
            !manifest_raw.ends_with('\n'),
            "JSON.stringify has no trailing newline"
        );
        std::fs::remove_dir_all(&case).unwrap();
    }

    #[test]
    fn builds_download_input_with_default_and_custom_managed_paths() {
        let user_data = PathBuf::from("C:\\Users\\h\\AppData\\Roaming\\ai-image-studio-desktop");
        let defaults = build_managed_runtime_download_input(&release_fixture(), "", &user_data);
        assert_eq!(defaults.id.as_deref(), Some("comfy_runtime_v0.3.40"));
        assert_eq!(defaults.kind, "comfy_runtime");
        assert_eq!(
            defaults.title,
            "ComfyUI Windows Portable NVIDIA (v0.3.40)".to_string()
        );
        assert_eq!(
            defaults.target_path,
            user_data
                .join("downloads")
                .join("ComfyUI_windows_portable_nvidia_v0.3.40.7z")
                .to_string_lossy()
        );
        assert_eq!(
            defaults.extract_to_dir.as_deref(),
            Some(
                user_data
                    .join("runtime")
                    .join("comfyui-managed")
                    .to_string_lossy()
                    .as_ref()
            )
        );
        assert_eq!(defaults.category.as_deref(), Some("runtime"));
        assert_eq!(
            defaults.source_name.as_deref(),
            Some("GitHub Official Releases (Comfy-Org/ComfyUI)")
        );
        assert_eq!(
            defaults.license_name.as_deref(),
            Some("GPL-3.0 (External Managed Subprocess)")
        );
        assert_eq!(defaults.expected_bytes, Some(2_700_000_000));
        assert_eq!(
            defaults.expected_sha256.as_deref(),
            Some("a1b2c3d4e5f60718293a4b5c6d7e8f90123456789012345678901234567890ab")
        );

        let custom = build_managed_runtime_download_input(
            &release_fixture(),
            "D:\\ComfyUI-managed",
            &user_data,
        );
        assert_eq!(
            custom.extract_to_dir.as_deref(),
            Some("D:\\ComfyUI-managed")
        );
    }

    #[test]
    fn finalize_reports_missing_layout_without_writing_files() {
        let case = temp_case("no-layout");
        let user_data = case.join("userdata");
        let outcome = finalize_managed_runtime_setup_files(&case, &release_fixture(), &user_data);
        assert!(matches!(outcome, FinalizeOutcome::LayoutMissing));
        assert!(!case.join("runtime-manifest.json").exists());
        std::fs::remove_dir_all(&case).unwrap();
    }
}

#[cfg(test)]
mod differential_dump_tests {
    //! #[ignore] dump harness for scripts/verify-runtime-node.mjs: reads the shared
    //! GitHub-release payload corpus (KIREA_RUNTIME_FIXTURES), runs the Rust mirror of
    //! checkLatestOfficialRelease's mapping, and writes JSONL verdicts
    //! (KIREA_RUNTIME_DUMP) for Node to deep-compare against the transpiled
    //! TypeScript source of truth.
    use super::*;

    #[test]
    #[ignore = "runtime differential dump gate; driven by scripts/verify-runtime-node.mjs"]
    fn dump_runtime_differential_cases() {
        let fixtures_path =
            std::env::var("KIREA_RUNTIME_FIXTURES").expect("KIREA_RUNTIME_FIXTURES must be set");
        let dump_path =
            std::env::var("KIREA_RUNTIME_DUMP").expect("KIREA_RUNTIME_DUMP must be set");
        let raw = std::fs::read_to_string(&fixtures_path).expect("fixtures file readable");
        let cases: Vec<Value> = serde_json::from_str(&raw).expect("fixtures json");
        let mut lines = String::new();
        for case in &cases {
            let id = case["id"].as_str().unwrap_or_default().to_string();
            match map_latest_release(&case["payload"]) {
                Ok(info) => {
                    lines.push_str(&json!({"id": id, "ok": true, "out": info}).to_string());
                }
                Err(error) => {
                    lines.push_str(&json!({"id": id, "ok": false, "err": error}).to_string());
                }
            }
            lines.push('\n');
        }
        std::fs::write(&dump_path, lines).expect("dump writable");
    }
}
