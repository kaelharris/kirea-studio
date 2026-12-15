use comfy_client::{ComfyApiClient, ComfySystemStats};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::Manager;
use tauri_plugin_opener::OpenerExt;
use url::Url;

mod comfy_client;
pub mod credential_store;
mod native_generation;
mod native_runtime;
mod path_safety;
pub mod settings_store;

use credential_store::{CredentialKind, CredentialStore};
use path_safety::{
    canonicalize_approved_path, canonicalize_existing_path, is_reparse_point, PathSafetyError,
};
use settings_store::{default_settings, AppSettings, SettingsPatch, SettingsStore};

const MAX_APPROVED_INPUT_FILES: usize = 4096;
const MAX_IMAGE_DATA_URL_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Default)]
struct ApprovedInputFiles(Mutex<HashSet<PathBuf>>);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct NativeBootstrap {
    app_version: &'static str,
    platform: &'static str,
    architecture: &'static str,
}

#[tauri::command]
fn native_bootstrap() -> NativeBootstrap {
    NativeBootstrap {
        app_version: env!("CARGO_PKG_VERSION"),
        platform: std::env::consts::OS,
        architecture: std::env::consts::ARCH,
    }
}

fn validate_external_https_url(raw_url: &str) -> Result<Url, String> {
    if raw_url.is_empty() || raw_url.len() > 2048 || raw_url.trim() != raw_url {
        return Err(
            "External URL must contain 1 to 2048 bytes with no surrounding whitespace.".into(),
        );
    }

    let url = Url::parse(raw_url).map_err(|_| "External URL is invalid.".to_string())?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Only credential-free HTTPS URLs may be opened externally.".into());
    }
    Ok(url)
}

#[tauri::command]
fn open_external_url(app: tauri::AppHandle, raw_url: String) -> Result<(), String> {
    let url = validate_external_https_url(&raw_url)?;
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(|error| format!("Could not open external URL: {error}"))
}

fn resolve_legacy_user_data_dir() -> Result<PathBuf, String> {
    let roaming_app_data = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| "Windows APPDATA environment variable is unavailable.".to_string())?;
    let profile = roaming_app_data.join("ai-image-studio-desktop");
    let metadata = fs::symlink_metadata(&profile)
        .map_err(|error| format!("Could not access the existing Kirea profile: {error}"))?;
    if is_reparse_point(&metadata) {
        return Err("The existing Kirea profile is a symbolic link or reparse point.".into());
    }
    if !metadata.is_dir() {
        return Err("The existing Kirea profile is not a directory.".into());
    }
    fs::canonicalize(&profile)
        .map_err(|error| format!("Could not resolve the existing Kirea profile: {error}"))
}

fn settings_context(
    app: &tauri::AppHandle,
) -> Result<(SettingsStore, AppSettings, CredentialStore), String> {
    let user_data_dir = resolve_legacy_user_data_dir()?;
    let database_path = SettingsStore::legacy_database_path(
        user_data_dir
            .parent()
            .ok_or_else(|| "The Kirea profile has no parent directory.".to_string())?,
    );
    let pictures_dir = app
        .path()
        .picture_dir()
        .map_err(|error| format!("Could not resolve the Pictures directory: {error}"))?;
    let defaults = default_settings(&user_data_dir, &pictures_dir);
    let settings = SettingsStore::open(database_path).map_err(|error| error.to_string())?;
    let credentials = CredentialStore::new(user_data_dir);
    Ok((settings, defaults, credentials))
}

fn apply_credential_status(
    settings: &mut AppSettings,
    credentials: &CredentialStore,
) -> Result<(), String> {
    settings.civitai_api_key_set = credentials
        .has_secret(CredentialKind::Civitai)
        .map_err(|error| error.to_string())?;
    settings.huggingface_token_set = Some(
        credentials
            .has_secret(CredentialKind::HuggingFace)
            .map_err(|error| error.to_string())?,
    );
    Ok(())
}

#[tauri::command]
fn get_settings(app: tauri::AppHandle) -> Result<AppSettings, String> {
    let (store, defaults, credentials) = settings_context(&app)?;
    let mut settings = store.load(&defaults).map_err(|error| error.to_string())?;
    apply_credential_status(&mut settings, &credentials)?;
    Ok(settings)
}

#[tauri::command]
async fn get_comfy_system_stats(app: tauri::AppHandle) -> Result<ComfySystemStats, String> {
    let (store, defaults, _) = settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let client = ComfyApiClient::new(&settings.comfy_host, settings.comfy_port)?;
    client.get_system_stats().await
}

#[tauri::command]
fn update_settings(app: tauri::AppHandle, patch: Value) -> Result<AppSettings, String> {
    let (store, defaults, credentials) = settings_context(&app)?;
    let patch = SettingsPatch::parse_json(patch).map_err(|error| error.to_string())?;
    let mut settings = store
        .save(&defaults, &patch)
        .map_err(|error| error.to_string())?;
    apply_credential_status(&mut settings, &credentials)?;
    Ok(settings)
}

#[tauri::command]
fn set_civitai_api_key(api_key: String) -> Result<bool, String> {
    let credentials = CredentialStore::new(resolve_legacy_user_data_dir()?);
    credentials
        .set(CredentialKind::Civitai, &api_key)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn set_huggingface_token(token: String) -> Result<bool, String> {
    let credentials = CredentialStore::new(resolve_legacy_user_data_dir()?);
    credentials
        .set(CredentialKind::HuggingFace, &token)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn open_path(app: tauri::AppHandle, target_path: String) -> Result<(), String> {
    if target_path.is_empty() || target_path.encode_utf16().count() > 1024 {
        return Err("Path must contain 1 to 1024 characters.".into());
    }

    let (store, defaults, _) = settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let user_data_dir = resolve_legacy_user_data_dir()?;
    let pictures_dir = app
        .path()
        .picture_dir()
        .map_err(|error| format!("Could not resolve the Pictures directory: {error}"))?;

    let mut approved_roots = vec![
        user_data_dir.clone(),
        user_data_dir.join("logs"),
        pictures_dir.join("Kirea Studio"),
        user_data_dir.join("models"),
        user_data_dir.join("runtime").join("comfyui-managed"),
    ];
    approved_roots.extend(
        [
            settings.output_directory,
            settings.download_directory,
            settings.external_comfy_path,
            settings.managed_comfy_path,
        ]
        .into_iter()
        .filter(|path| !path.is_empty())
        .map(PathBuf::from),
    );
    approved_roots.extend(
        settings
            .extra_model_dirs
            .into_iter()
            .filter(|path| !path.is_empty())
            .map(PathBuf::from),
    );

    let resolved = canonicalize_approved_path(&PathBuf::from(target_path), &approved_roots)
        .map_err(|error| error.to_string())?;
    let resolved_text = resolved.to_string_lossy().into_owned();
    if resolved.is_file() {
        app.opener()
            .reveal_item_in_dir(resolved_text)
            .map_err(|error| format!("Could not reveal path: {error}"))
    } else {
        app.opener()
            .open_path(resolved_text, None::<&str>)
            .map_err(|error| format!("Could not open path: {error}"))
    }
}

fn image_mime_type(path: &Path) -> Result<&'static str, String> {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => Ok("image/png"),
        Some("jpg" | "jpeg") => Ok("image/jpeg"),
        Some("webp") => Ok("image/webp"),
        _ => Err("Unsupported image extension.".into()),
    }
}

fn image_data_url(path: &Path) -> Result<String, String> {
    let mime = image_mime_type(path)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000);
    }
    let file = options
        .open(path)
        .map_err(|error| format!("Could not read image: {error}"))?;
    let metadata = file
        .metadata()
        .map_err(|error| format!("Could not inspect image: {error}"))?;
    if is_reparse_point(&metadata) || !metadata.is_file() {
        return Err("Image path is not a regular file.".into());
    }
    if metadata.len() > MAX_IMAGE_DATA_URL_BYTES {
        return Err("Image exceeds the 64 MiB in-memory preview limit.".into());
    }
    let prefix = format!("data:{mime};base64,");
    let encoded_capacity = (metadata.len() as usize).div_ceil(3) * 4;
    let mut output = Vec::with_capacity(prefix.len() + encoded_capacity);
    output.extend_from_slice(prefix.as_bytes());
    let mut encoder =
        base64::write::EncoderWriter::new(output, &base64::engine::general_purpose::STANDARD);
    let mut limited_file = file.take(MAX_IMAGE_DATA_URL_BYTES + 1);
    let bytes_read = io::copy(&mut limited_file, &mut encoder)
        .map_err(|error| format!("Could not read image: {error}"))?;
    let output = encoder
        .finish()
        .map_err(|error| format!("Could not encode image: {error}"))?;
    if bytes_read > MAX_IMAGE_DATA_URL_BYTES {
        return Err("Image exceeds the 64 MiB in-memory preview limit.".into());
    }
    String::from_utf8(output).map_err(|error| format!("Could not encode image: {error}"))
}

fn resolve_media_path(
    requested: &Path,
    approved_roots: &[PathBuf],
    approved_inputs: &HashSet<PathBuf>,
) -> Result<PathBuf, String> {
    match canonicalize_approved_path(requested, approved_roots) {
        Ok(path) => Ok(path),
        Err(PathSafetyError::OutsideApprovedRoots) => {
            let selected =
                canonicalize_existing_path(requested).map_err(|error| error.to_string())?;
            if approved_inputs.contains(&selected) {
                Ok(selected)
            } else {
                Err("Unauthorized image path access rejected.".into())
            }
        }
        Err(error) => Err(error.to_string()),
    }
}

#[tauri::command]
async fn pick_native_image(app: tauri::AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;

    let dialog_app = app.clone();
    let selected = tauri::async_runtime::spawn_blocking(move || {
        dialog_app
            .dialog()
            .file()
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
    let canonical = canonicalize_existing_path(&selected).map_err(|error| error.to_string())?;
    image_mime_type(&canonical)?;
    if !canonical.is_file() {
        return Err("The selected image is not a regular file.".into());
    }

    let approved = app.state::<ApprovedInputFiles>();
    let mut paths = approved
        .0
        .lock()
        .map_err(|_| "The approved input path registry is unavailable.".to_string())?;
    if !paths.contains(&canonical) && paths.len() >= MAX_APPROVED_INPUT_FILES {
        return Err(
            "Too many external input images are open; restart Kirea Studio to clear the limit."
                .into(),
        );
    }
    paths.insert(canonical.clone());
    Ok(Some(canonical.to_string_lossy().into_owned()))
}

#[tauri::command]
fn get_file_data_url(app: tauri::AppHandle, file_path: String) -> Result<String, String> {
    if file_path.is_empty() || file_path.encode_utf16().count() > 1024 {
        return Err("Image path must contain 1 to 1024 characters.".into());
    }

    let (store, defaults, _) = settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let user_data_dir = resolve_legacy_user_data_dir()?;
    let pictures_dir = app
        .path()
        .picture_dir()
        .map_err(|error| format!("Could not resolve the Pictures directory: {error}"))?;
    let media_roots = [
        settings.output_directory,
        pictures_dir
            .join("Kirea Studio")
            .to_string_lossy()
            .into_owned(),
        user_data_dir
            .join("cache")
            .join("inputs")
            .to_string_lossy()
            .into_owned(),
        user_data_dir.join("cache").to_string_lossy().into_owned(),
    ]
    .into_iter()
    .filter(|path| !path.is_empty())
    .map(PathBuf::from)
    .collect::<Vec<_>>();
    let requested = PathBuf::from(file_path);
    let approved = app.state::<ApprovedInputFiles>();
    let canonical = {
        let paths = approved
            .0
            .lock()
            .map_err(|_| "The approved input path registry is unavailable.".to_string())?;
        resolve_media_path(&requested, &media_roots, &paths)?
    };
    image_data_url(&canonical)
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(ApprovedInputFiles::default())
        .manage(native_runtime::RuntimeProcess::default())
        .manage(native_generation::ActiveGenerations::default())
        .setup(|app| {
            let app_handle = app.handle().clone();
            let process = app
                .state::<native_runtime::RuntimeProcess>()
                .inner()
                .clone();
            if settings_context(&app_handle)
                .and_then(|(store, defaults, _)| {
                    store.load(&defaults).map_err(|error| error.to_string())
                })
                .is_ok_and(|settings| settings.auto_start_runtime)
            {
                tauri::async_runtime::spawn(async move {
                    if let Err(error) =
                        native_runtime::start_runtime_on_startup(app_handle, process).await
                    {
                        eprintln!("Kirea ComfyUI auto-start failed: {error}");
                    }
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                if let Some(process) = window.try_state::<native_runtime::RuntimeProcess>() {
                    native_runtime::stop_owned_runtime(process.inner());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            native_bootstrap,
            open_external_url,
            get_settings,
            get_comfy_system_stats,
            native_runtime::get_runtime_state,
            native_runtime::test_runtime_connection,
            native_runtime::start_runtime,
            native_runtime::stop_runtime,
            native_runtime::get_comfy_create_support,
            native_generation::get_native_create_data,
            native_generation::toggle_native_image_favorite,
            native_generation::submit_generation,
            native_generation::cancel_generation,
            update_settings,
            set_civitai_api_key,
            set_huggingface_token,
            open_path,
            pick_native_image,
            get_file_data_url
        ])
        .run(tauri::generate_context!())
        .expect("error while running Kirea Studio Tauri preview");
}

#[cfg(test)]
mod tests {
    use super::{
        image_data_url, native_bootstrap, resolve_media_path, validate_external_https_url,
    };
    use std::collections::HashSet;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn bootstrap_reports_compiled_runtime_metadata() {
        let bootstrap = native_bootstrap();

        assert_eq!(bootstrap.platform, std::env::consts::OS);
        assert_eq!(bootstrap.architecture, std::env::consts::ARCH);
        assert!(!bootstrap.app_version.is_empty());
    }

    #[test]
    fn external_url_command_accepts_only_bounded_credential_free_https_urls() {
        assert_eq!(
            validate_external_https_url("https://example.com/path")
                .expect("valid URL")
                .as_str(),
            "https://example.com/path"
        );
        for invalid in [
            "http://example.com",
            "javascript:alert(1)",
            "https://user:pass@example.com",
            " https://example.com",
            "",
        ] {
            assert!(validate_external_https_url(invalid).is_err(), "{invalid}");
        }
        assert!(validate_external_https_url(&format!("https://{}", "a".repeat(2048))).is_err());
    }

    #[test]
    fn image_data_url_preserves_supported_media_type_and_bytes() {
        let path = std::env::temp_dir().join(format!(
            "kirea-image-data-url-{}-{}.PNG",
            std::process::id(),
            NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&path, [0x89, b'P', b'N', b'G']).expect("write fixture");

        assert_eq!(
            image_data_url(&path).expect("encode image fixture"),
            "data:image/png;base64,iVBORw=="
        );
        fs::remove_file(path).expect("remove fixture");
    }

    #[test]
    fn image_data_url_rejects_unsupported_media_types() {
        let path = std::env::temp_dir().join(format!(
            "kirea-image-data-url-{}-{}.unsupported",
            std::process::id(),
            NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&path, b"fixture").expect("write fixture");

        assert_eq!(
            image_data_url(&path).expect_err("reject unsupported extension"),
            "Unsupported image extension."
        );
        fs::remove_file(path).expect("remove fixture");
    }

    #[test]
    fn image_data_url_rejects_files_over_the_preview_limit() {
        let path = std::env::temp_dir().join(format!(
            "kirea-image-data-url-{}-{}.png",
            std::process::id(),
            NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let file = fs::File::create(&path).expect("create sparse fixture");
        file.set_len(64 * 1024 * 1024 + 1)
            .expect("size sparse fixture");
        drop(file);

        assert_eq!(
            image_data_url(&path).expect_err("reject oversized image"),
            "Image exceeds the 64 MiB in-memory preview limit."
        );
        fs::remove_file(path).expect("remove fixture");
    }

    #[test]
    fn media_access_requires_an_approved_root_or_a_native_selection() {
        let directory = std::env::temp_dir().join(format!(
            "kirea-media-authorization-{}-{}",
            std::process::id(),
            NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let approved_root = directory.join("approved");
        let external = directory.join("external");
        fs::create_dir_all(&approved_root).expect("create approved fixture root");
        fs::create_dir_all(&external).expect("create external fixture root");
        let selected = external.join("selected.png");
        let unselected = external.join("unselected.png");
        fs::write(&selected, b"selected").expect("write selected fixture");
        fs::write(&unselected, b"unselected").expect("write unselected fixture");
        let approved_inputs =
            HashSet::from([fs::canonicalize(&selected).expect("canonical selected fixture")]);

        assert_eq!(
            resolve_media_path(
                &selected,
                std::slice::from_ref(&approved_root),
                &approved_inputs
            )
            .expect("allow native selection"),
            fs::canonicalize(&selected).expect("canonical selected fixture")
        );
        assert_eq!(
            resolve_media_path(
                &unselected,
                std::slice::from_ref(&approved_root),
                &approved_inputs
            )
            .expect_err("reject arbitrary external file"),
            "Unauthorized image path access rejected."
        );
        fs::remove_dir_all(directory).expect("remove authorization fixtures");
    }
}
