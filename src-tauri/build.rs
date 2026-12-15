fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "native_bootstrap",
            "open_external_url",
            "get_settings",
            "get_comfy_system_stats",
            "update_settings",
            "set_civitai_api_key",
            "set_huggingface_token",
            "open_path",
            "pick_native_image",
            "get_file_data_url",
        ]),
    ))
    .expect("failed to build Tauri application metadata");
}
