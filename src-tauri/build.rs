fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "native_bootstrap",
            "open_external_url",
            "get_settings",
            "get_comfy_system_stats",
            "get_runtime_state",
            "test_runtime_connection",
            "start_runtime",
            "stop_runtime",
            "get_comfy_create_support",
            "get_native_create_data",
            "toggle_native_image_favorite",
            "submit_generation",
            "cancel_generation",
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
