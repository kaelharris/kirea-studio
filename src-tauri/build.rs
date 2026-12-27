fn sync_bundled_file(src: &std::path::Path, dst: &std::path::Path, required: bool) {
    if !src.is_file() {
        if required {
            panic!("Required bundled resource missing: {}", src.display());
        }
        return;
    }
    let src_bytes = std::fs::read(src)
        .unwrap_or_else(|e| panic!("Failed to read bundled resource {}: {e}", src.display()));
    let up_to_date = std::fs::read(dst)
        .map(|dst_bytes| dst_bytes == src_bytes)
        .unwrap_or(false);
    if up_to_date {
        return;
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)
            .unwrap_or_else(|e| panic!("Failed to create resource dir {}: {e}", parent.display()));
    }
    std::fs::write(dst, src_bytes)
        .unwrap_or_else(|e| panic!("Failed to write bundled resource {}: {e}", dst.display()));
}

fn sync_bundled_resources() {
    println!("cargo:rerun-if-changed=../external/training/sd_scripts_adapter.py");
    println!("cargo:rerun-if-changed=../external/bin/7za.exe");

    let Ok(out_dir) = std::env::var("OUT_DIR") else {
        return;
    };
    let out_path = std::path::PathBuf::from(out_dir);
    // OUT_DIR is <target>/<profile>/build/<crate-hash>/out — walk 3 parents up to <target>/<profile>.
    let Some(profile_dir) = out_path.ancestors().nth(3) else {
        return;
    };
    let manifest_dir = std::path::PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".to_string()),
    );

    sync_bundled_file(
        &manifest_dir.join("../external/training/sd_scripts_adapter.py"),
        &profile_dir.join("training/sd_scripts_adapter.py"),
        true,
    );
    sync_bundled_file(
        &manifest_dir.join("../external/bin/7za.exe"),
        &profile_dir.join("bin/7za.exe"),
        false,
    );
}

fn main() {
    sync_bundled_resources();
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "native_bootstrap",
            "open_external_url",
            "open_path",
            "pick_directory",
            "pick_native_image",
            "get_file_data_url",
            "get_diagnostics",
            "export_logs",
            "get_settings",
            "update_settings",
            "get_hardware_stats",
            "get_comfy_system_stats",
            "get_resource_snapshot",
            "reclaim_resources",
            "get_resource_profile_plan",
            "set_civitai_api_key",
            "get_credential_diagnostics",
            "test_civitai_connection",
            "set_huggingface_token",
            "test_huggingface_connection",
            "get_runtime_state",
            "discover_runtime",
            "test_runtime_connection",
            "start_runtime",
            "stop_runtime",
            "get_runtime_logs",
            "get_samplers_and_schedulers",
            "check_runtime_release",
            "install_managed_runtime",
            "get_update_state",
            "check_for_updates",
            "download_update",
            "cancel_update_download",
            "dismiss_update",
            "set_update_channel",
            "install_update",
            "scan_models",
            "list_models",
            "update_model_metadata",
            "get_model_preview",
            "import_model_preview",
            "delete_model",
            "validate_job",
            "submit_job",
            "list_jobs",
            "cancel_job",
            "retry_job",
            "delete_job",
            "delete_jobs",
            "list_images",
            "list_library_media",
            "toggle_image_favorite",
            "update_image_meta",
            "delete_image",
            "export_image",
            "batch_delete_library_media",
            "batch_export_library_media",
            "batch_set_library_collection",
            "batch_set_library_favorite",
            "batch_set_library_project",
            "list_image_versions",
            "relink_image_file",
            "list_recoverable_jobs",
            "restore_image_from_job",
            "list_smart_collections",
            "save_smart_collection",
            "delete_smart_collection",
            "list_collections",
            "create_collection",
            "delete_collection",
            "list_prompts",
            "save_prompt",
            "delete_prompt",
            "list_lora_recipes",
            "save_lora_recipe",
            "delete_lora_recipe",
            "list_videos",
            "toggle_video_favorite",
            "delete_video",
            "export_video",
            "list_training_datasets",
            "create_training_dataset",
            "delete_training_dataset",
            "add_training_dataset_images",
            "import_training_dataset_folder",
            "update_training_dataset_item",
            "bulk_update_training_captions",
            "remove_training_dataset_item",
            "list_training_jobs",
            "list_training_adapters",
            "delete_training_adapter",
            "preflight_character_training",
            "start_character_training",
            "pause_character_training",
            "cancel_character_training",
            "list_training_checkpoints",
            "delete_training_checkpoint",
            "install_trained_adapter_to_vault",
            "list_downloads",
            "start_model_download",
            "pause_download",
            "resume_download",
            "cancel_download",
            "clear_completed_downloads",
            "search_civitai_models",
            "get_civitai_model_details",
            "start_civitai_download",
            "list_civitai_downloads",
            "pause_civitai_download",
            "resume_civitai_download",
            "retry_civitai_download",
            "cancel_civitai_download",
            "clear_completed_civitai_downloads",
            "search_huggingface_models",
            "get_huggingface_repo",
            "check_huggingface_compatibility",
            "start_huggingface_downloads",
            "list_stories",
            "get_story",
            "save_story",
            "delete_story",
            "save_story_scene",
            "delete_story_scene",
            "reorder_story_scenes",
            "set_story_scene_cast",
            "select_story_scene_image",
            "list_canvases",
            "save_canvas",
            "delete_canvas",
            "save_canvas_item",
            "delete_canvas_item",
            "reorder_canvas_items",
            "sync_canvas",
            "list_story_exports",
            "open_canvas_export_folder",
            "export_canvas_png",
            "export_canvas_pdf",
            "list_canvas_documents",
            "save_canvas_document",
            "delete_canvas_document",
            "export_canvas_studio_png",
            "export_canvas_studio_pdf",
            "prepare_canvas_handoff",
            "plan_story_scene",
            "generate_story_scene",
            "generate_story",
            "analyze_workflow_url",
            "analyze_workflow_file",
            "analyze_workflow_archive_file",
            "install_workflow_import",
            "list_installed_workflows",
            "reveal_installed_workflow",
            "remove_installed_workflow",
            "revalidate_installed_workflow",
            "reimport_installed_workflow",
            "search_civitai_workflows",
            "get_civitai_workflow_details",
            "prepare_civitai_workflow_import",
            "get_tag_intelligence_status",
            "get_tag_model_catalog",
            "download_tag_model_pack",
            "probe_local_tag_llm",
            "release_tag_intelligence_llm",
            "ai_suggest_tags",
        ]),
    ))
    .expect("failed to build Tauri application metadata");
}
