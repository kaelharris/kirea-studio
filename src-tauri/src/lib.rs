use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use tauri::Manager;
use tauri_plugin_opener::OpenerExt;
use url::Url;

pub mod credential_store;
mod path_safety;
pub mod settings_store;

use credential_store::{CredentialKind, CredentialStore};
use path_safety::{canonicalize_approved_path, is_reparse_point};
use settings_store::{default_settings, AppSettings, SettingsPatch, SettingsStore};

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

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            native_bootstrap,
            open_external_url,
            get_settings,
            update_settings,
            set_civitai_api_key,
            set_huggingface_token,
            open_path
        ])
        .run(tauri::generate_context!())
        .expect("error while running Kirea Studio Tauri preview");
}

#[cfg(test)]
mod tests {
    use super::{native_bootstrap, validate_external_https_url};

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
}
