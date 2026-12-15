use serde::Serialize;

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

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![native_bootstrap])
        .run(tauri::generate_context!())
        .expect("error while running Kirea Studio Tauri preview");
}

#[cfg(test)]
mod tests {
    use super::native_bootstrap;

    #[test]
    fn bootstrap_reports_compiled_runtime_metadata() {
        let bootstrap = native_bootstrap();

        assert_eq!(bootstrap.platform, std::env::consts::OS);
        assert_eq!(bootstrap.architecture, std::env::consts::ARCH);
        assert!(!bootstrap.app_version.is_empty());
    }
}
