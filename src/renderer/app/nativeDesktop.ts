import { convertFileSrc, invoke, isTauri } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  CredentialDiagnostics,
  KireaDesktopApi,
  LibraryFilters,
  RuntimeReleaseInfo,
  TrainingDatasetSummary,
} from "../../shared/api";
import { CURATED_MODEL_CATALOG } from "../../shared/presets";
import type {
  AppDiagnostics,
  AppSettings,
  CharacterAdapter,
  CharacterTrainingConfig,
  CharacterTrainingJob,
  CharacterTrainingTelemetry,
  CollectionRecord,
  DownloadTask,
  GeneratedImageRecord,
  GenerationJob,
  GenerationRequest,
  GpuStats,
  InstalledAdapterResult,
  LoraRecipe,
  LoraRecipeInput,
  ModelArchitecture,
  ModelMetadataPatch,
  ModelRecord,
  OutputFormat,
  PromptRecord,
  RecoverableJobRecord,
  RuntimeMode,
  RuntimeState,
  Story,
  StoryCanvas,
  StoryCanvasInput,
  StoryCanvasItemInput,
  StoryExportRecord,
  StoryExportResult,
  StoryInput,
  StorySceneCastInput,
  StorySceneInput,
  StoryScenePlan,
  TrainingCheckpointSummary,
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
  CanvasHandoffResult,
  CanvasStudioDocument,
} from "../../shared/canvas-studio";
import type { SavedSmartCollection } from "../../shared/smart-collections";
import type {
  CivitaiConnectionTest,
  CivitaiDownloadTask,
  CivitaiModelSummary,
  CivitaiSearchQuery,
  CivitaiSearchResult,
} from "../../shared/civitai";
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
    getResourceSnapshot: () => invoke("get_resource_snapshot"),
    reclaimResources: (stopOwned?: boolean) =>
      invoke("reclaim_resources", { stopOwned: stopOwned ?? false }),
    getResourceProfilePlan: (profile?: string) =>
      invoke("get_resource_profile_plan", { profile: profile ?? null }),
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
    getCredentialDiagnostics: () =>
      invoke<CredentialDiagnostics>("get_credential_diagnostics"),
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
      updates: { tags?: string[]; collectionId?: string | null; storyId?: string | null; favorite?: boolean }
    ) => invoke<GeneratedImageRecord | null>("update_image_meta", { id, updates }),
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
    batchSetLibraryProject: (ids: string[], storyId: string | null) =>
      invoke<LibraryBatchCollectionResult>("batch_set_library_project", {
        ids,
        storyId: storyId ?? null,
      }),
    listImageVersions: (id: string) =>
      invoke<GeneratedImageRecord[]>("list_image_versions", { id }),
    relinkImageFile: (id: string, newPath: string) =>
      invoke<GeneratedImageRecord>("relink_image_file", { id, newPath }),
    listRecoverableJobs: (limit?: number) =>
      invoke<RecoverableJobRecord[]>("list_recoverable_jobs", { limit: limit ?? null }),
    restoreImageFromJob: (jobId: string, filePathOverride?: string | null) =>
      invoke<GeneratedImageRecord>("restore_image_from_job", {
        jobId,
        filePathOverride: filePathOverride ?? null,
      }),
    listSmartCollections: () =>
      invoke<SavedSmartCollection[]>("list_smart_collections"),
    saveSmartCollection: (collection: SavedSmartCollection) =>
      invoke<SavedSmartCollection[]>("save_smart_collection", { collection }),
    deleteSmartCollection: (id: string) =>
      invoke<SavedSmartCollection[]>("delete_smart_collection", { id }),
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

    // LoRA Training (preserved from retired Character Studio)
    listTrainingDatasets: () =>
      invoke<TrainingDatasetSummary[]>("list_training_datasets"),
    createTrainingDataset: (input: {
      name: string;
      triggerToken: string;
      architecture?: string;
      checkpointPath?: string | null;
      checkpointName?: string | null;
    }) =>
      invoke<TrainingDatasetSummary>("create_training_dataset", {
        name: input.name,
        triggerToken: input.triggerToken,
        architecture: input.architecture ?? null,
        checkpointPath: input.checkpointPath ?? null,
        checkpointName: input.checkpointName ?? null,
      }),
    deleteTrainingDataset: (datasetId: string) =>
      invoke<boolean>("delete_training_dataset", { datasetId }),
    addTrainingDatasetImages: (input: {
      datasetId: string;
      filePaths: string[];
      defaultCaption?: string;
      approved?: boolean;
    }) =>
      invoke<import("../../shared/types").CharacterReference[]>("add_training_dataset_images", {
        datasetId: input.datasetId,
        filePaths: input.filePaths,
        defaultCaption: input.defaultCaption ?? null,
        approved: input.approved ?? null,
      }),
    importTrainingDatasetFolder: (input: {
      datasetId: string;
      folderPath: string;
      approved?: boolean;
    }) =>
      invoke<{
        addedCount: number;
        captionedCount: number;
        totalCount: number;
        items: import("../../shared/types").CharacterReference[];
      }>("import_training_dataset_folder", {
        datasetId: input.datasetId,
        folderPath: input.folderPath,
        approved: input.approved ?? null,
      }),
    updateTrainingDatasetItem: (input: {
      datasetId: string;
      itemId: string;
      caption?: string;
      category?: string;
      approvalStatus?: string;
      includedInTraining?: boolean;
    }) =>
      invoke<import("../../shared/types").CharacterReference>("update_training_dataset_item", {
        datasetId: input.datasetId,
        itemId: input.itemId,
        caption: input.caption ?? null,
        category: input.category ?? null,
        approvalStatus: input.approvalStatus ?? null,
        includedInTraining: input.includedInTraining ?? null,
      }),
    bulkUpdateTrainingCaptions: (input: {
      datasetId: string;
      mode: "prefix_trigger" | "append_tag" | "replace" | "set_all" | "clean";
      text: string;
      replaceWith?: string;
      onlyIncluded?: boolean;
    }) =>
      invoke<number>("bulk_update_training_captions", {
        datasetId: input.datasetId,
        mode: input.mode,
        text: input.text,
        replaceWith: input.replaceWith ?? null,
        onlyIncluded: input.onlyIncluded ?? null,
      }),
    removeTrainingDatasetItem: (datasetId: string, itemId: string) =>
      invoke<boolean>("remove_training_dataset_item", { datasetId, itemId }),
    listTrainingJobs: (characterId?: string) =>
      invoke<CharacterTrainingJob[]>("list_training_jobs", {
        characterId: characterId ?? null,
      }),
    listTrainingAdapters: (characterId?: string) =>
      invoke<CharacterAdapter[]>("list_training_adapters", {
        characterId: characterId ?? null,
      }),
    deleteTrainingAdapter: (characterId: string, adapterId: string) =>
      invoke<boolean>("delete_training_adapter", { characterId, adapterId }),
    preflightCharacterTraining: (characterId: string, config?: Partial<CharacterTrainingConfig>) =>
      invoke<TrainingPreflightResult>("preflight_character_training", {
        characterId,
        config: config ?? null,
      }),
    startCharacterTraining: (characterId: string, config: CharacterTrainingConfig) =>
      invoke<CharacterTrainingJob>("start_character_training", { characterId, config }),
    pauseCharacterTraining: (jobId: string) =>
      invoke<CharacterTrainingJob | null>("pause_character_training", { jobId }),
    cancelCharacterTraining: (jobId: string) =>
      invoke<boolean>("cancel_character_training", { jobId }),
    listTrainingCheckpoints: (characterId?: string) =>
      invoke<TrainingCheckpointSummary[]>("list_training_checkpoints", {
        characterId: characterId ?? null,
      }),
    deleteTrainingCheckpoint: (checkpointPath: string) =>
      invoke<boolean>("delete_training_checkpoint", { checkpointPath }),
    installTrainedAdapterToVault: (input: {
      sourcePath: string;
      displayName?: string;
      characterId?: string;
      triggerToken?: string;
      baseModelFamily?: string;
    }) =>
      invoke<InstalledAdapterResult>("install_trained_adapter_to_vault", {
        sourcePath: input.sourcePath,
        displayName: input.displayName ?? null,
        characterId: input.characterId ?? null,
        triggerToken: input.triggerToken ?? null,
        baseModelFamily: input.baseModelFamily ?? null,
      }),

    // Canvas (Stories & Storyboard Canvas with native PNG/PDF export)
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
    exportCanvasPng: (canvasId: string) =>
      invoke<StoryExportResult | null>("export_canvas_png", { canvasId }),
    exportCanvasPdf: (canvasId: string) =>
      invoke<StoryExportResult | null>("export_canvas_pdf", { canvasId }),

    // Canvas 2.0 layered studio
    listCanvasDocuments: () =>
      invoke<CanvasStudioDocument[]>("list_canvas_documents"),
    saveCanvasDocument: (document: CanvasStudioDocument) =>
      invoke<CanvasStudioDocument>("save_canvas_document", { document }),
    deleteCanvasDocument: (id: string) =>
      invoke<boolean>("delete_canvas_document", { id }),
    exportCanvasStudioPng: (
      pngDataUrl: string,
      defaultName: string,
      targetPath?: string | null
    ) =>
      invoke<string | null>("export_canvas_studio_png", {
        pngDataUrl,
        defaultName,
        targetPath: targetPath ?? null,
      }),
    exportCanvasStudioPdf: (
      pngDataUrl: string,
      title: string,
      width: number,
      height: number,
      defaultName: string,
      targetPath?: string | null
    ) =>
      invoke<string | null>("export_canvas_studio_pdf", {
        pngDataUrl,
        title,
        width,
        height,
        defaultName,
        targetPath: targetPath ?? null,
      }),
    prepareCanvasHandoff: (
      pngDataUrl: string,
      maskDataUrl: string | null,
      docId: string
    ) =>
      invoke<CanvasHandoffResult>("prepare_canvas_handoff", {
        pngDataUrl,
        maskDataUrl: maskDataUrl ?? null,
        docId,
      }),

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
    onResourceUpdated: (cb: (payload: { reason: string; at: string }) => void) =>
      subscribeTauriEvent<{ reason: string; at: string }>("resource-updated", cb),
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
          `window.kirea.${name} is not available in this desktop build.`
        );
      };
    },
  });
}

export const installNativeCreateBridge = installNativeImageStudioBridge;
