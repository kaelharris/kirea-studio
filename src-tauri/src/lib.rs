use serde::Serialize;
use tauri_plugin_opener::OpenerExt;
use url::Url;

pub mod credential_store;
pub mod settings_store;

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

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            native_bootstrap,
            open_external_url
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
