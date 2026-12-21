import { convertFileSrc, invoke, isTauri } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { KireaDesktopApi, LibraryFilters, RuntimeReleaseInfo } from "../../shared/api";
import { CURATED_MODEL_CATALOG } from "../../shared/presets";
import type {
  AppDiagnostics,
  AppSettings,
  CharacterAdapter,
  CharacterIdentityCore,
  CharacterKnowledge,
  CharacterOutfit,
  CharacterProfile,
  CharacterProfileInput,
  CharacterReferenceRole,
  CharacterTrainingConfig,
  CharacterTrainingJob,
  CharacterTrainingTelemetry,
  CollectionRecord,
  DatasetValidationReport,
  DownloadTask,
  GeneratedImageRecord,
  GenerationJob,
  GenerationRequest,
  GpuStats,
  LoraRecipe,
  LoraRecipeInput,
  ModelArchitecture,
  ModelMetadataPatch,
  ModelRecord,
  OutputFormat,
  PromptRecord,
  RuntimeMode,
  RuntimeState,
  Story,
  StoryCanvas,
  StoryCanvasInput,
  StoryCanvasItemInput,
  StoryExportRecord,
  StoryInput,
  StorySceneCastInput,
  StorySceneInput,
  StoryScenePlan,
  TrainingPreflightResult,
  ValidationIssue,
} from "../../shared/types";
import type {
  LibraryBatchCollectionResult,
  LibraryBatchDeleteResult,
  LibraryBatchExportResult,
  LibraryBatchFavoriteResult,
  LibraryMediaQuery,
  LibraryMediaResult,
} from "../../shared/library";
import type {
  CivitaiConnectionTest,
  CivitaiDownloadTask,
  CivitaiModelSummary,
  CivitaiSearchQuery,
  CivitaiSearchResult,
} from "../../shared/civitai";
import type {
  PixelAnimationInput,
  PixelAssetDetail,
  PixelAssetFilters,
  PixelAssetRecord,
  PixelAssetVersion,
  PixelCharacter,
  PixelCharacterInput,
  PixelExportFormat,
  PixelExportOptions,
  PixelExportResult,
  PixelFrameInput,
  PixelGenerateInput,
  PixelImportInput,
  PixelProject,
  PixelProjectInput,
  PixelSavedPalette,
  PixelSavedPaletteInput,
} from "../../shared/pixel-types";
import type {
  HuggingFaceCompatibilityReport,
  HuggingFaceCompatibilityRequest,
  HuggingFaceConnectionTest,
  HuggingFaceRepoDetails,
  HuggingFaceSearchQuery,
  HuggingFaceSearchResult,
  HuggingFaceStartRequest,
} from "../../shared/huggingface";
import type {
  UpdateChannel,
  UpdateInstallResult,
  UpdateState,
} from "../../shared/update-types";
import { WORKFLOW_TEMPLATES } from "../../shared/workflow-templates";
import type {
  CivitaiWorkflowImportPreview,
  CivitaiWorkflowImportRequest,
  CivitaiWorkflowSearchQuery,
  CivitaiWorkflowSearchResult,
  CivitaiWorkflowSummary,
} from "../../shared/civitai-workflows";
import type {
  InstalledWorkflowFile,
  WorkflowArchivePreview,
  WorkflowFileAnalysisResult,
  WorkflowImportReport,
  WorkflowInstallResult,
  WorkflowRevalidationResult,
} from "../../shared/workflow-import";

declare global {
  interface Window {
    __kireaNativeCreateBridgeInstalled?: boolean;
  }
}

export function validateExternalHttpsUrl(rawUrl: string): string {
  if (!rawUrl || rawUrl.length > 2048 || rawUrl.trim() !== rawUrl) {
    throw new Error(
      "External URL must contain 1 to 2048 characters."
    );
  }
  let parsed: URL;
  try {
    parsed = new URL(rawUrl);
  } catch {
    throw new Error("External URL is invalid.");
  }
  if (parsed.protocol !== "https:" || !parsed.hostname || parsed.username || parsed.password) {
    throw new Error("Only credential-free HTTPS URLs may be opened externally.");
  }
  return parsed.toString();
}

export async function getNativeFileDataUrl(filePath: string): Promise<string> {
  if (!isTauri()) {
    return window.kirea.getFileDataUrl(filePath);
  }
  return invoke<string>("get_file_data_url", { filePath });
}

function subscribeTauriEvent<T>(eventName: string, cb: (payload: T) => void): () => void {
  let active = true;
  let unlisten: UnlistenFn | null = null;
  void listen<T>(eventName, (event) => {
    if (active) cb(event.payload);
  }).then((fn) => {
    if (active) {
      unlisten = fn;
    } else {
      fn();
    }
  });
  return () => {
    active = false;
    if (unlisten) {
      unlisten();
      unlisten = null;
    }
  };
}

export function installNativeImageStudioBridge(): void {
  if (!isTauri() || window.__kireaNativeCreateBridgeInstalled) return;
  window.__kireaNativeCreateBridgeInstalled = true;

  const imageStudioBridge: Partial<KireaDesktopApi> = {
    // App & Diagnostics
    getDiagnostics: () => invoke<AppDiagnostics>("get_diagnostics"),
    exportLogs: () => invoke<string | null>("export_logs"),
    openPath: (targetPath: string) => invoke<void>("open_path", { targetPath }),
    openExternalUrl: (rawUrl: string) =>
      invoke<void>("open_external_url", { rawUrl: validateExternalHttpsUrl(rawUrl) }),
    pickDirectory: (title?: string) =>
      invoke<string | null>("pick_directory", { title: title ?? null }),
    pickImage: () => invoke<string | null>("pick_native_image"),
    getFileDataUrl: (filePath: string) => invoke<string>("get_file_data_url", { filePath }),
    getUpdateState: () => invoke<UpdateState>("get_update_state"),
    checkForUpdates: () => invoke<UpdateState>("check_for_updates"),
    downloadUpdate: () => invoke<UpdateState>("download_update"),
    cancelUpdateDownload: () => invoke<UpdateState>("cancel_update_download"),
    dismissUpdate: () => invoke<UpdateState>("dismiss_update"),
    setUpdateChannel: (channel: UpdateChannel) =>
      invoke<UpdateState>("set_update_channel", { channel }),
    installUpdate: (force?: boolean) =>
      invoke<UpdateInstallResult>("install_update", { forceRaw: force ?? null }),

    // Settings
    getSettings: () => invoke<AppSettings>("get_settings"),
    updateSettings: (partial: Partial<AppSettings>) =>
      invoke<AppSettings>("update_settings", { patch: partial }),

    // Hardware & Runtime
    getHardwareStats: () => invoke<GpuStats>("get_hardware_stats"),
    getRuntimeState: () => invoke<RuntimeState>("get_runtime_state"),
    discoverRuntime: () => invoke<RuntimeState>("discover_runtime"),
    testRuntimeConnection: () => invoke<RuntimeState>("test_runtime_connection"),
    startRuntime: (mode?: RuntimeMode) =>
      invoke<RuntimeState>("start_runtime", { mode: mode ?? null }),
    stopRuntime: () => invoke<RuntimeState>("stop_runtime"),
    getRuntimeLogs: () => invoke<string[]>("get_runtime_logs"),
    checkRuntimeRelease: () => invoke<RuntimeReleaseInfo>("check_runtime_release"),
    installManagedRuntime: () =>
      invoke<{ downloadTaskId: string; release: RuntimeReleaseInfo }>("install_managed_runtime"),

    // Models & Recipes
    scanModels: () => invoke<ModelRecord[]>("scan_models"),
    listModels: (category?: ModelRecord["category"]) =>
      invoke<ModelRecord[]>("list_models", { category: category ?? null }),
    deleteModel: (filePath: string) => invoke<void>("delete_model", { filePath }),
    updateModelMetadata: (modelId: string, patch: ModelMetadataPatch) =>
      invoke<ModelRecord>("update_model_metadata", { modelId, patch }),
    getModelPreview: async (modelId: string) => {
      const previewUrl = await invoke<string | null>("get_model_preview", { modelId });
      if (!previewUrl || !previewUrl.startsWith("kirea-media://")) return previewUrl;
      return `${convertFileSrc("", "kirea-media")}${previewUrl.slice("kirea-media://".length)}`;
    },
    importModelPreview: (modelId: string, sourceFilePath?: string) =>
      invoke<ModelRecord | null>("import_model_preview", {
        modelId,
        sourceFilePath: sourceFilePath ?? null,
      }),
    getCuratedCatalog: async () => CURATED_MODEL_CATALOG,
    listLoraRecipes: () => invoke<LoraRecipe[]>("list_lora_recipes"),
    saveLoraRecipe: (input: LoraRecipeInput) =>
      invoke<LoraRecipe>("save_lora_recipe", { input }),
    deleteLoraRecipe: (id: string) => invoke<void>("delete_lora_recipe", { id }),

    // Downloads
    listDownloads: () => invoke<DownloadTask[]>("list_downloads"),
    startModelDownload: (catalogItemId: string) =>
      invoke<DownloadTask>("start_model_download", { catalogItemId }),
    pauseDownload: (id: string) => invoke<boolean>("pause_download", { id }),
    resumeDownload: (id: string) => invoke<DownloadTask | null>("resume_download", { id }),
    cancelDownload: (id: string) => invoke<boolean>("cancel_download", { id }),
    clearCompletedDownloads: () => invoke<number>("clear_completed_downloads"),

    // Civitai Hub
    searchCivitaiModels: (query: CivitaiSearchQuery) =>
      invoke<CivitaiSearchResult>("search_civitai_models", { query }),
    getCivitaiModelDetails: (modelId: number) =>
      invoke<CivitaiModelSummary>("get_civitai_model_details", { modelId }),
    startCivitaiDownload: (
      modelId: number,
      versionId: number,
      targetArchitecture?: ModelArchitecture
    ) =>
      invoke<CivitaiDownloadTask>("start_civitai_download", {
        request: {
          modelId,
          versionId,
          targetArchitecture: targetArchitecture ?? null,
        },
      }),
    pauseCivitaiDownload: (id: string) =>
      invoke<boolean>("pause_civitai_download", { id }),
    resumeCivitaiDownload: (id: string) =>
      invoke<CivitaiDownloadTask | null>("resume_civitai_download", { id }),
    cancelCivitaiDownload: (id: string) =>
      invoke<boolean>("cancel_civitai_download", { id }),
    retryCivitaiDownload: (id: string) =>
      invoke<CivitaiDownloadTask | null>("retry_civitai_download", { id }),
    listCivitaiDownloads: () => invoke<CivitaiDownloadTask[]>("list_civitai_downloads"),
    clearCompletedCivitaiDownloads: () =>
      invoke<number>("clear_completed_civitai_downloads"),
    clearDownloadHistory: async () => ({
      generic: await invoke<number>("clear_completed_downloads"),
      civitai: await invoke<number>("clear_completed_civitai_downloads"),
    }),

    // Credentials
    setCivitaiApiKey: (apiKey: string) =>
      invoke<{ hasApiKey: boolean }>("set_civitai_api_key", { apiKey }),
    testCivitaiConnection: () => invoke<CivitaiConnectionTest>("test_civitai_connection"),
    setHuggingFaceToken: (token: string) =>
      invoke<{ hasToken: boolean }>("set_huggingface_token", { token }),
    testHuggingFaceConnection: () =>
      invoke<HuggingFaceConnectionTest>("test_huggingface_connection"),
    searchHuggingFaceModels: (query: HuggingFaceSearchQuery) =>
      invoke<HuggingFaceSearchResult>("search_huggingface_models", { query }),
    getHuggingFaceRepo: (repoId: string, revision?: string) =>
      invoke<HuggingFaceRepoDetails>("get_huggingface_repo", {
        repoId,
        revision: revision ?? null,
      }),
    checkHuggingFaceCompatibility: (request: HuggingFaceCompatibilityRequest) =>
      invoke<HuggingFaceCompatibilityReport>("check_huggingface_compatibility", {
        request,
      }),
    startHuggingFaceDownloads: (request: HuggingFaceStartRequest) =>
      invoke<DownloadTask[]>("start_huggingface_downloads", { request }),

    // Workflows & Generation
    listWorkflows: async () => WORKFLOW_TEMPLATES,
    getSamplersAndSchedulers: () =>
      invoke<{ samplers: string[]; schedulers: string[] }>("get_samplers_and_schedulers"),
    validateJob: (req: GenerationRequest) =>
      invoke<ValidationIssue[]>("validate_job", { request: req }),
    submitJob: (req: GenerationRequest) =>
      invoke<GenerationJob[]>("submit_job", { request: req }),
    listJobs: () => invoke<GenerationJob[]>("list_jobs"),
    cancelJob: (jobId: string) => invoke<boolean>("cancel_job", { jobId }),
    retryJob: (jobId: string) => invoke<GenerationJob[]>("retry_job", { jobId }),
    deleteJob: (jobId: string) => invoke<boolean>("delete_job", { jobId }),
    deleteJobs: (jobIds: string[]) => invoke<number>("delete_jobs", { jobIds }),

    // Library, Collections & Prompts
    listLibraryMedia: (query?: LibraryMediaQuery) =>
      invoke<LibraryMediaResult>("list_library_media", { query: query ?? null }),
    listImages: (filters?: LibraryFilters) =>
      invoke<GeneratedImageRecord[]>("list_images", { filters: filters ?? null }),
    toggleImageFavorite: (id: string) =>
      invoke<GeneratedImageRecord | null>("toggle_image_favorite", { id }),
    updateImageMeta: (
      id: string,
      updates: { tags?: string[]; collectionId?: string | null; favorite?: boolean }
    ) => invoke<void>("update_image_meta", { id, updates }),
    deleteImage: (id: string) => invoke<void>("delete_image", { id }),
    exportImage: (id: string, format: OutputFormat, stripMetadata: boolean) =>
      invoke<string | null>("export_image", { id, format, stripMetadata }),
    batchDeleteLibraryMedia: (ids: string[]) =>
      invoke<LibraryBatchDeleteResult>("batch_delete_library_media", { ids }),
    batchExportLibraryMedia: (ids: string[], destinationDir: string) =>
      invoke<LibraryBatchExportResult>("batch_export_library_media", {
        ids,
        destinationDir,
      }),
    batchSetLibraryCollection: (ids: string[], collectionId: string | null) =>
      invoke<LibraryBatchCollectionResult>("batch_set_library_collection", {
        ids,
        collectionId: collectionId ?? null,
      }),
    batchSetLibraryFavorite: (ids: string[], favorite: boolean) =>
      invoke<LibraryBatchFavoriteResult>("batch_set_library_favorite", {
        ids,
        favorite,
      }),
    listCollections: () => invoke<CollectionRecord[]>("list_collections"),
    createCollection: (name: string, description?: string) =>
      invoke<CollectionRecord>("create_collection", {
        name,
        description: description ?? null,
      }),
    deleteCollection: (id: string) => invoke<void>("delete_collection", { id }),
    listPrompts: () => invoke<PromptRecord[]>("list_prompts"),
    savePrompt: (record: Partial<PromptRecord> & { title: string; prompt: string }) =>
      invoke<PromptRecord>("save_prompt", { record }),
    deletePrompt: (id: string) => invoke<void>("delete_prompt", { id }),

    // Characters
    listCharacters: () => invoke<CharacterProfile[]>("list_characters"),
    saveCharacter: (input: CharacterProfileInput) =>
      invoke<CharacterProfile>("save_character", { input }),
    deleteCharacter: (id: string) => invoke<boolean>("delete_character", { id }),
    pickCharacterReference: (characterId: string, role?: CharacterReferenceRole) =>
      invoke<CharacterProfile | null>("pick_character_reference", {
        characterId,
        role: role ?? null,
      }),
    addCharacterReferenceFromImage: (
      characterId: string,
      imageId: string,
      role?: CharacterReferenceRole,
      caption?: string
    ) =>
      invoke<CharacterProfile | null>("add_character_reference_from_image", {
        characterId,
        imageId,
        role: role ?? null,
        caption: caption ?? null,
      }),
    updateCharacterReference: (
      characterId: string,
      referenceId: string,
      patch: Parameters<KireaDesktopApi["updateCharacterReference"]>[2]
    ) =>
      invoke<CharacterProfile | null>("update_character_reference", {
        characterId,
        referenceId,
        patch,
      }),
    removeCharacterReference: (characterId: string, referenceId: string) =>
      invoke<CharacterProfile | null>("remove_character_reference", {
        characterId,
        referenceId,
      }),
    getCharacterPreview: (characterId: string) =>
      invoke<string | null>("get_character_preview", { id: characterId }),
    saveCharacterDna: (
      characterId: string,
      dna: Partial<CharacterIdentityCore>,
      knowledge?: Partial<CharacterKnowledge>
    ) =>
      invoke<CharacterProfile>("save_character_dna", {
        characterId,
        dna,
        knowledge: knowledge ?? null,
      }),
    listCharacterOutfits: (characterId: string) =>
      invoke<CharacterOutfit[]>("list_character_outfits", { characterId }),
    saveCharacterOutfit: (outfit: Omit<CharacterOutfit, "createdAt" | "updatedAt">) =>
      invoke<CharacterOutfit>("save_character_outfit", { outfit }),
    deleteCharacterOutfit: (characterId: string, outfitId: string) =>
      invoke<boolean>("delete_character_outfit", { characterId, outfitId }),
    listCharacterAdapters: (characterId: string) =>
      invoke<CharacterAdapter[]>("list_character_adapters", { characterId }),
    saveCharacterAdapter: (adapter: Omit<CharacterAdapter, "createdAt" | "updatedAt">) =>
      invoke<CharacterAdapter>("save_character_adapter", { adapter }),
    deleteCharacterAdapter: (characterId: string, adapterId: string) =>
      invoke<boolean>("delete_character_adapter", { characterId, adapterId }),
    cropCharacterReference: (
      characterId: string,
      referenceId: string,
      crop: Parameters<KireaDesktopApi["cropCharacterReference"]>[2]
    ) =>
      invoke<CharacterProfile | null>("crop_character_reference", {
        characterId,
        referenceId,
        crop,
      }),
    validateCharacterDataset: (characterId: string) =>
      invoke<DatasetValidationReport>("validate_character_dataset", { characterId }),
    exportCharacterDataset: (characterId: string, exportDir?: string) =>
      invoke<{ success: boolean; exportPath: string; count: number }>(
        "export_character_dataset",
        { characterId, exportDir: exportDir ?? null }
      ),
    listCharacterTrainingJobs: (characterId: string) =>
      invoke<CharacterTrainingJob[]>("list_character_training_jobs", { characterId }),
    preflightCharacterTraining: (characterId: string, config?: Partial<CharacterTrainingConfig>) =>
      invoke<TrainingPreflightResult>("preflight_character_training", {
        characterId,
        config: config ?? null,
      }),
    startCharacterTraining: (characterId: string, config: CharacterTrainingConfig) =>
      invoke<CharacterTrainingJob>("start_character_training", { characterId, config }),
    cancelCharacterTraining: (jobId: string) =>
      invoke<boolean>("cancel_character_training", { jobId }),

    // Stories & Story Canvas (PNG/PDF canvas export stays Electron-only)
    listStories: () => invoke<Story[]>("list_stories"),
    getStory: (id: string) => invoke<Story | null>("get_story", { id }),
    saveStory: (input: StoryInput) => invoke<Story>("save_story", { input }),
    deleteStory: (id: string) => invoke<boolean>("delete_story", { id }),
    saveStoryScene: (input: StorySceneInput) =>
      invoke<Story>("save_story_scene", { input }),
    deleteStoryScene: (storyId: string, sceneId: string) =>
      invoke<Story | null>("delete_story_scene", { storyId, sceneId }),
    reorderStoryScenes: (storyId: string, sceneIds: string[]) =>
      invoke<Story | null>("reorder_story_scenes", { storyId, sceneIds }),
    setStorySceneCast: (
      storyId: string,
      sceneId: string,
      cast: StorySceneCastInput[]
    ) => invoke<Story | null>("set_story_scene_cast", { storyId, sceneId, cast }),
    selectStorySceneImage: (
      storyId: string,
      sceneId: string,
      imageId: string | null
    ) => invoke<Story | null>("select_story_scene_image", { storyId, sceneId, imageId }),
    planStoryScene: (storyId: string, sceneId: string) =>
      invoke<StoryScenePlan>("plan_story_scene", { storyId, sceneId }),
    generateStoryScene: (storyId: string, sceneId: string) =>
      invoke<GenerationJob[]>("generate_story_scene", { storyId, sceneId }),
    generateStory: (storyId: string) => invoke<GenerationJob[]>("generate_story", { storyId }),
    listCanvases: (storyId?: string) =>
      invoke<StoryCanvas[]>("list_canvases", { storyId: storyId ?? null }),
    saveCanvas: (input: StoryCanvasInput) => invoke<StoryCanvas>("save_canvas", { input }),
    deleteCanvas: (id: string) => invoke<boolean>("delete_canvas", { id }),
    saveCanvasItem: (input: StoryCanvasItemInput) =>
      invoke<StoryCanvas>("save_canvas_item", { input }),
    deleteCanvasItem: (canvasId: string, itemId: string) =>
      invoke<StoryCanvas | null>("delete_canvas_item", { canvasId, itemId }),
    reorderCanvasItems: (canvasId: string, itemIds: string[]) =>
      invoke<StoryCanvas | null>("reorder_canvas_items", { canvasId, itemIds }),
    syncCanvas: (canvasId: string) =>
      invoke<StoryCanvas | null>("sync_canvas", { canvasId }),
    listStoryExports: (storyId?: string) =>
      invoke<StoryExportRecord[]>("list_story_exports", { storyId: storyId ?? null }),
    openCanvasExportFolder: (storyId: string) =>
      invoke<string>("open_canvas_export_folder", { storyId }),

    // Pixel Studio (package planning, pixel-AI backend and sprite-kiln channels stay
    // Electron-only; they fall through to the Proxy rejection below, and zip/godot/
    // unity/phaser exports are rejected bridge-side in the Rust export command).
    listPixelProjects: () => invoke<PixelProject[]>("list_pixel_projects"),
    savePixelProject: (input: PixelProjectInput) =>
      invoke<PixelProject>("save_pixel_project", { input }),
    deletePixelProject: (id: string) => invoke<boolean>("delete_pixel_project", { id }),
    listPixelCharacters: (projectId?: string) =>
      invoke<PixelCharacter[]>("list_pixel_characters", { projectId: projectId ?? null }),
    savePixelCharacter: (input: PixelCharacterInput) =>
      invoke<PixelCharacter>("save_pixel_character", { input }),
    deletePixelCharacter: (id: string) => invoke<boolean>("delete_pixel_character", { id }),
    generatePixelCharacterViews: (characterId: string, seed?: number, width?: number, height?: number) =>
      invoke<PixelAssetDetail[]>("generate_pixel_character_views", {
        characterId,
        seed: seed ?? null,
        width: width ?? null,
        height: height ?? null,
      }),
    listPixelAssets: (filters?: PixelAssetFilters) =>
      invoke<PixelAssetRecord[]>("list_pixel_assets", { filters: filters ?? null }),
    getPixelAsset: (id: string) => invoke<PixelAssetDetail>("get_pixel_asset", { id }),
    generatePixelAsset: (input: PixelGenerateInput) =>
      invoke<PixelAssetDetail>("generate_pixel_asset", { input }),
    importPixelAsset: (input: PixelImportInput) =>
      invoke<PixelAssetDetail>("import_pixel_asset", { input }),
    savePixelAssetFrames: (
      assetId: string,
      frames: PixelFrameInput[],
      dimensions?: { width: number; height: number },
      palette?: string[]
    ) =>
      invoke<PixelAssetDetail>("save_pixel_asset_frames", {
        input: { assetId, frames, ...(dimensions ?? {}), ...(palette ? { palette } : {}) },
      }),
    savePixelAssetAnimations: (assetId: string, animations: PixelAnimationInput[]) =>
      invoke<PixelAssetDetail>("save_pixel_asset_animations", {
        input: { assetId, animations },
      }),
    savePixelAssetPalette: (assetId: string, palette: string[]) =>
      invoke<PixelAssetDetail>("save_pixel_asset_palette", { input: { assetId, palette } }),
    listPixelAssetVersions: (assetId: string) =>
      invoke<PixelAssetVersion[]>("list_pixel_asset_versions", { id: assetId }),
    getPixelAssetVersion: (assetId: string, version: number) =>
      invoke<PixelAssetDetail>("get_pixel_asset_version", { input: { assetId, version } }),
    restorePixelAssetVersion: (assetId: string, version: number) =>
      invoke<PixelAssetDetail>("restore_pixel_asset_version", { input: { assetId, version } }),
    listPixelPalettes: () => invoke<PixelSavedPalette[]>("list_pixel_palettes"),
    savePixelPalette: (input: PixelSavedPaletteInput) =>
      invoke<PixelSavedPalette>("save_pixel_palette", { input }),
    deletePixelPalette: (id: string) => invoke<boolean>("delete_pixel_palette", { id }),
    renamePixelAsset: (id: string, name: string) =>
      invoke<PixelAssetRecord>("rename_pixel_asset", { id, name }),
    duplicatePixelAsset: (id: string, name?: string) =>
      invoke<PixelAssetDetail>("duplicate_pixel_asset", { id, name: name ?? null }),
    deletePixelAsset: (id: string) => invoke<boolean>("delete_pixel_asset", { id }),
    exportPixelAsset: (id: string, format: PixelExportFormat, options?: PixelExportOptions) =>
      invoke<PixelExportResult>("export_pixel_asset", {
        input: { assetId: id, format, options: options ?? null },
      }),
    openPixelExportFolder: (assetId: string) =>
      invoke<string>("open_pixel_export_folder", { assetId }),
    pickPixelReferenceImage: () => invoke<string | null>("pick_pixel_reference_image"),

    // Workflow import (the file dialogs need a real click, so analyzeWorkflowFile /
    // analyzeWorkflowArchiveFile are live-verified only by contract, not CDP flow).
    analyzeWorkflowUrl: (url: string) =>
      invoke<WorkflowImportReport>("analyze_workflow_url", { url }),
    analyzeWorkflowFile: () =>
      invoke<WorkflowFileAnalysisResult | null>("analyze_workflow_file"),
    analyzeWorkflowArchiveFile: () =>
      invoke<WorkflowArchivePreview | null>("analyze_workflow_archive_file"),
    installWorkflowImport: (previewId: string) =>
      invoke<WorkflowInstallResult>("install_workflow_import", { previewId }),
    listInstalledWorkflows: () => invoke<InstalledWorkflowFile[]>("list_installed_workflows"),
    revealInstalledWorkflow: (filePath: string) =>
      invoke<void>("reveal_installed_workflow", { filePath }),
    removeInstalledWorkflow: (filePath: string) =>
      invoke<boolean>("remove_installed_workflow", { filePath }),
    revalidateInstalledWorkflow: (filePath: string) =>
      invoke<WorkflowRevalidationResult>("revalidate_installed_workflow", { filePath }),
    reimportInstalledWorkflow: (filePath: string) =>
      invoke<WorkflowImportReport>("reimport_installed_workflow", { filePath }),
    searchCivitaiWorkflows: (query: CivitaiWorkflowSearchQuery) =>
      invoke<CivitaiWorkflowSearchResult>("search_civitai_workflows", {
        request: query ?? null,
      }),
    getCivitaiWorkflowDetails: (modelId: number) =>
      invoke<CivitaiWorkflowSummary>("get_civitai_workflow_details", { modelId }),
    prepareCivitaiWorkflowImport: (request: CivitaiWorkflowImportRequest) =>
      invoke<CivitaiWorkflowImportPreview>("prepare_civitai_workflow_import", { request }),

    // Videos
    listVideos: () => invoke("list_videos"),
    toggleVideoFavorite: (id: string) => invoke("toggle_video_favorite", { id }),
    deleteVideo: (id: string) => invoke<void>("delete_video", { id }),
    exportVideo: (id: string) => invoke<string | null>("export_video", { id }),

    // Events
    onVideoCreated: (cb: (video: import("../../shared/types").GeneratedVideoRecord) => void) =>
      subscribeTauriEvent("video-created", cb),
    onRuntimeChanged: (cb: (state: RuntimeState) => void) =>
      subscribeTauriEvent<RuntimeState>("runtime-changed", cb),
    onUpdateStateChanged: (cb: (state: UpdateState) => void) =>
      subscribeTauriEvent<UpdateState>("update-changed", cb),
    onJobUpdated: (cb: (job: GenerationJob) => void) =>
      subscribeTauriEvent<GenerationJob>("job-updated", cb),
    onImageCreated: (cb: (image: GeneratedImageRecord) => void) =>
      subscribeTauriEvent<GeneratedImageRecord>("image-created", cb),
    onDownloadUpdated: (cb: (task: DownloadTask) => void) =>
      subscribeTauriEvent<DownloadTask>("download-updated", cb),
    onCivitaiDownloadProgress: (cb: (task: CivitaiDownloadTask) => void) =>
      subscribeTauriEvent<CivitaiDownloadTask>("civitai-download-progress", cb),
    onTrainingProgress: (
      cb: (payload: {
        jobId: string;
        step: number;
        maxSteps: number;
        epoch?: number;
        loss?: number | null;
      }) => void
    ) =>
      subscribeTauriEvent<{
        jobId: string;
        step: number;
        maxSteps: number;
        epoch?: number;
        loss?: number | null;
      }>("training-progress", cb),
    onTrainingLog: (cb: (payload: { jobId: string; line: string }) => void) =>
      subscribeTauriEvent<{ jobId: string; line: string }>("training-log", cb),
    onTrainingCompleted: (
      cb: (payload: {
        jobId: string;
        status: string;
        adapterId?: string | null;
        error?: string;
      }) => void
    ) =>
      subscribeTauriEvent<{
        jobId: string;
        status: string;
        adapterId?: string | null;
        error?: string;
      }>("training-completed", cb),
    onTrainingTelemetry: (cb: (telemetry: CharacterTrainingTelemetry) => void) =>
      subscribeTauriEvent<CharacterTrainingTelemetry>("training-telemetry", cb),
  };

  // Explicit error reporting for out-of-scope modules (Video, Pixel, Story, Characters, Cloud Downloaders)
  void (undefined as unknown as ModelArchitecture);

  window.kirea = new Proxy(imageStudioBridge as KireaDesktopApi, {
    get(target, property, receiver) {
      if (Reflect.has(target, property)) {
        return Reflect.get(target, property, receiver);
      }
      const name = String(property);
      if (name.startsWith("on")) {
        return () => () => undefined;
      }
      return async () => {
        throw new Error(
          `window.kirea.${name} is outside the current Tauri Image Studio parity scope.`
        );
      };
    },
  });
}

export const installNativeCreateBridge = installNativeImageStudioBridge;
