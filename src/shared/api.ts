import type {
  CivitaiConnectionTest,
  CivitaiDownloadTask,
  CivitaiModelSummary,
  CivitaiSearchQuery,
  CivitaiSearchResult,
} from "./civitai";
import type {
  HuggingFaceCompatibilityReport,
  HuggingFaceCompatibilityRequest,
  HuggingFaceConnectionTest,
  HuggingFaceRepoDetails,
  HuggingFaceSearchQuery,
  HuggingFaceSearchResult,
  HuggingFaceStartRequest,
} from "./huggingface";
import type {
  AppDiagnostics,
  AppSettings,
  CharacterAdapter,
  CharacterReference,
  CharacterTrainingConfig,
  CharacterTrainingJob,
  CharacterTrainingTelemetry,
  CollectionRecord,
  ComfyLaunchPlan,
  CuratedModelCatalogItem,
  DownloadTask,
  GeneratedImageRecord,
  GeneratedVideoRecord,
  GenerationJob,
  GenerationRequest,
  GpuStats,
  InstalledAdapterResult,
  LoraRecipe,
  LoraRecipeInput,
  ModelArchitecture,
  ModelCategory,
  ModelMetadataPatch,
  ModelRecord,
  OutputFormat,
  PromptRecord,
  ReclaimResult,
  RecoverableJobRecord,
  ResourceProfile,
  ResourceSnapshot,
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
  WorkflowTemplate,
} from "./types";
import type {
  InstalledWorkflowFile,
  WorkflowArchivePreview,
  WorkflowFileAnalysisResult,
  WorkflowImportReport,
  WorkflowInstallResult,
  WorkflowRevalidationResult,
} from "./workflow-import";
import type {
  UpdateChannel,
  UpdateInstallResult,
  UpdateState,
} from "./update-types";
import type {
  CivitaiWorkflowImportPreview,
  CivitaiWorkflowImportRequest,
  CivitaiWorkflowSearchQuery,
  CivitaiWorkflowSearchResult,
  CivitaiWorkflowSummary,
} from "./civitai-workflows";
import type {
  LibraryBatchCollectionResult,
  LibraryBatchDeleteResult,
  LibraryBatchExportResult,
  LibraryBatchFavoriteResult,
  LibraryMediaQuery,
  LibraryMediaResult,
} from "./library";
import type {
  CanvasHandoffResult,
  CanvasStudioDocument,
} from "./canvas-studio";
import type { SavedSmartCollection } from "./smart-collections";

export interface RuntimeReleaseInfo {
  tagName: string;
  assetName: string;
  downloadUrl: string;
  sizeBytes: number;
  sha256: string | null;
  releaseUrl: string;
  publishedAt: string;
  compatibilityNote: string;
}

export interface CredentialProviderDiagnostic {
  status: "ok" | "missing" | "needs_reauth";
  message?: string;
}

export interface CredentialDiagnostics {
  civitai: CredentialProviderDiagnostic;
  huggingface: CredentialProviderDiagnostic;
}

export interface LibraryFilters {
  search?: string;
  favoriteOnly?: boolean;
  collectionId?: string | null;
  sortBy?: "newest" | "oldest" | "name";
  limit?: number;
}

export interface TrainingDatasetSummary {
  id: string;
  name: string;
  description?: string;
  triggerToken?: string;
  triggerWords: string[];
  architecture: ModelArchitecture;
  checkpointPath?: string | null;
  checkpointName: string | null;
  referenceCount: number;
  approvedCount?: number;
  includedCount?: number;
  references: CharacterReference[];
  createdAt?: string;
  updatedAt?: string;
}

export interface KireaDesktopApi {
  // App & diagnostics
  getDiagnostics(): Promise<AppDiagnostics>;
  exportLogs(): Promise<string | null>;
  openPath(targetPath: string): Promise<void>;
  openExternalUrl(url: string): Promise<void>;
  pickDirectory(title?: string): Promise<string | null>;
  pickImage(): Promise<string | null>;
  getFileDataUrl(filePath: string): Promise<string>;

  // Settings
  getSettings(): Promise<AppSettings>;
  updateSettings(partial: Partial<AppSettings>): Promise<AppSettings>;

  // Application updates
  getUpdateState(): Promise<UpdateState>;
  checkForUpdates(): Promise<UpdateState>;
  downloadUpdate(): Promise<UpdateState>;
  cancelUpdateDownload(): Promise<UpdateState>;
  dismissUpdate(): Promise<UpdateState>;
  setUpdateChannel(channel: UpdateChannel): Promise<UpdateState>;
  installUpdate(force?: boolean): Promise<UpdateInstallResult>;
  onUpdateStateChanged(cb: (state: UpdateState) => void): () => void;

  // Hardware, Resource Engine & runtime
  getHardwareStats(): Promise<GpuStats>;
  getResourceSnapshot(): Promise<ResourceSnapshot>;
  reclaimResources(stopOwned?: boolean): Promise<ReclaimResult>;
  getResourceProfilePlan(profile?: ResourceProfile): Promise<ComfyLaunchPlan>;
  getRuntimeState(): Promise<RuntimeState>;
  discoverRuntime(): Promise<RuntimeState>;
  testRuntimeConnection(): Promise<RuntimeState>;
  startRuntime(mode?: RuntimeMode): Promise<RuntimeState>;
  stopRuntime(): Promise<RuntimeState>;
  getRuntimeLogs(): Promise<string[]>;
  checkRuntimeRelease(): Promise<RuntimeReleaseInfo>;
  installManagedRuntime(): Promise<{ downloadTaskId: string; release: RuntimeReleaseInfo }>;

  // Models & catalog
  scanModels(): Promise<ModelRecord[]>;
  listModels(category?: ModelCategory): Promise<ModelRecord[]>;
  deleteModel(filePath: string): Promise<void>;
  updateModelMetadata(modelId: string, patch: ModelMetadataPatch): Promise<ModelRecord>;
  getModelPreview(modelId: string): Promise<string | null>;
  importModelPreview(modelId: string, sourceFilePath?: string): Promise<ModelRecord | null>;
  getCuratedCatalog(): Promise<CuratedModelCatalogItem[]>;

  // LoRA recipes
  listLoraRecipes(): Promise<LoraRecipe[]>;
  saveLoraRecipe(input: LoraRecipeInput): Promise<LoraRecipe>;
  deleteLoraRecipe(id: string): Promise<void>;

  // LoRA Training (preserved from retired Character Studio)
  listTrainingDatasets(): Promise<TrainingDatasetSummary[]>;
  createTrainingDataset(input: {
    name: string;
    triggerToken: string;
    architecture?: string;
    checkpointPath?: string | null;
    checkpointName?: string | null;
  }): Promise<TrainingDatasetSummary>;
  deleteTrainingDataset(datasetId: string): Promise<boolean>;
  addTrainingDatasetImages(input: {
    datasetId: string;
    filePaths: string[];
    defaultCaption?: string;
    approved?: boolean;
  }): Promise<CharacterReference[]>;
  importTrainingDatasetFolder(input: {
    datasetId: string;
    folderPath: string;
    approved?: boolean;
  }): Promise<{
    addedCount: number;
    captionedCount: number;
    totalCount: number;
    items: CharacterReference[];
  }>;
  updateTrainingDatasetItem(input: {
    datasetId: string;
    itemId: string;
    caption?: string;
    category?: string;
    approvalStatus?: string;
    includedInTraining?: boolean;
  }): Promise<CharacterReference>;
  bulkUpdateTrainingCaptions(input: {
    datasetId: string;
    mode: "prefix_trigger" | "append_tag" | "replace" | "set_all" | "clean";
    text: string;
    replaceWith?: string;
    onlyIncluded?: boolean;
  }): Promise<number>;
  removeTrainingDatasetItem(datasetId: string, itemId: string): Promise<boolean>;
  listTrainingJobs(characterId?: string): Promise<CharacterTrainingJob[]>;
  listTrainingAdapters(characterId?: string): Promise<CharacterAdapter[]>;
  deleteTrainingAdapter(characterId: string, adapterId: string): Promise<boolean>;
  preflightCharacterTraining(
    characterId: string,
    config?: Partial<CharacterTrainingConfig>
  ): Promise<TrainingPreflightResult>;
  startCharacterTraining(
    characterId: string,
    config: CharacterTrainingConfig
  ): Promise<CharacterTrainingJob>;
  pauseCharacterTraining(jobId: string): Promise<CharacterTrainingJob | null>;
  cancelCharacterTraining(jobId: string): Promise<boolean>;
  listTrainingCheckpoints(characterId?: string): Promise<TrainingCheckpointSummary[]>;
  deleteTrainingCheckpoint(checkpointPath: string): Promise<boolean>;
  installTrainedAdapterToVault(input: {
    sourcePath: string;
    displayName?: string;
    characterId?: string;
    triggerToken?: string;
    baseModelFamily?: string;
  }): Promise<InstalledAdapterResult>;

  // Stories
  listStories(): Promise<Story[]>;
  getStory(id: string): Promise<Story | null>;
  saveStory(input: StoryInput): Promise<Story>;
  deleteStory(id: string): Promise<boolean>;
  saveStoryScene(input: StorySceneInput): Promise<Story>;
  deleteStoryScene(storyId: string, sceneId: string): Promise<Story | null>;
  reorderStoryScenes(storyId: string, sceneIds: string[]): Promise<Story | null>;
  setStorySceneCast(
    storyId: string,
    sceneId: string,
    cast: StorySceneCastInput[]
  ): Promise<Story | null>;
  selectStorySceneImage(
    storyId: string,
    sceneId: string,
    imageId: string | null
  ): Promise<Story | null>;
  planStoryScene(storyId: string, sceneId: string): Promise<StoryScenePlan>;
  generateStoryScene(storyId: string, sceneId: string): Promise<GenerationJob[]>;
  generateStory(storyId: string): Promise<GenerationJob[]>;

  // Story canvases & exports
  listCanvases(storyId?: string): Promise<StoryCanvas[]>;
  saveCanvas(input: StoryCanvasInput): Promise<StoryCanvas>;
  deleteCanvas(id: string): Promise<boolean>;
  saveCanvasItem(input: StoryCanvasItemInput): Promise<StoryCanvas>;
  deleteCanvasItem(canvasId: string, itemId: string): Promise<StoryCanvas | null>;
  reorderCanvasItems(
    canvasId: string,
    itemIds: string[]
  ): Promise<StoryCanvas | null>;
  syncCanvas(canvasId: string): Promise<StoryCanvas | null>;
  exportCanvasPng(canvasId: string): Promise<StoryExportResult | null>;
  exportCanvasPdf(canvasId: string): Promise<StoryExportResult | null>;
  openCanvasExportFolder(storyId: string): Promise<string>;
  listStoryExports(storyId?: string): Promise<StoryExportRecord[]>;

  // Canvas 2.0 non-destructive layered studio
  listCanvasDocuments(): Promise<CanvasStudioDocument[]>;
  saveCanvasDocument(document: CanvasStudioDocument): Promise<CanvasStudioDocument>;
  deleteCanvasDocument(id: string): Promise<boolean>;
  exportCanvasStudioPng(
    pngDataUrl: string,
    defaultName: string,
    targetPath?: string | null
  ): Promise<string | null>;
  exportCanvasStudioPdf(
    pngDataUrl: string,
    title: string,
    width: number,
    height: number,
    defaultName: string,
    targetPath?: string | null
  ): Promise<string | null>;
  prepareCanvasHandoff(
    pngDataUrl: string,
    maskDataUrl: string | null,
    docId: string
  ): Promise<CanvasHandoffResult>;

  // Downloads
  listDownloads(): Promise<DownloadTask[]>;
  startModelDownload(catalogItemId: string): Promise<DownloadTask>;
  pauseDownload(id: string): Promise<boolean>;
  resumeDownload(id: string): Promise<DownloadTask | null>;
  cancelDownload(id: string): Promise<boolean>;
  clearCompletedDownloads(): Promise<number>;

  // Civitai Hub
  searchCivitaiModels(query: CivitaiSearchQuery): Promise<CivitaiSearchResult>;
  getCivitaiModelDetails(modelId: number): Promise<CivitaiModelSummary>;
  startCivitaiDownload(modelId: number, versionId: number, targetArchitecture?: ModelArchitecture): Promise<CivitaiDownloadTask>;
  pauseCivitaiDownload(id: string): Promise<boolean>;
  resumeCivitaiDownload(id: string): Promise<CivitaiDownloadTask | null>;
  cancelCivitaiDownload(id: string): Promise<boolean>;
  retryCivitaiDownload(id: string): Promise<CivitaiDownloadTask | null>;
  listCivitaiDownloads(): Promise<CivitaiDownloadTask[]>;
  clearCompletedCivitaiDownloads(): Promise<number>;
  clearDownloadHistory(): Promise<{ generic: number; civitai: number }>;
  setCivitaiApiKey(apiKey: string): Promise<{ hasApiKey: boolean }>;
  getCredentialDiagnostics(): Promise<CredentialDiagnostics>;
  testCivitaiConnection(): Promise<CivitaiConnectionTest>;

  // Hugging Face Hub
  searchHuggingFaceModels(query: HuggingFaceSearchQuery): Promise<HuggingFaceSearchResult>;
  getHuggingFaceRepo(repoId: string, revision?: string): Promise<HuggingFaceRepoDetails>;
  checkHuggingFaceCompatibility(
    request: HuggingFaceCompatibilityRequest
  ): Promise<HuggingFaceCompatibilityReport>;
  startHuggingFaceDownloads(request: HuggingFaceStartRequest): Promise<DownloadTask[]>;
  setHuggingFaceToken(token: string): Promise<{ hasToken: boolean }>;
  testHuggingFaceConnection(): Promise<HuggingFaceConnectionTest>;
  searchCivitaiWorkflows(
    query: CivitaiWorkflowSearchQuery
  ): Promise<CivitaiWorkflowSearchResult>;
  getCivitaiWorkflowDetails(modelId: number): Promise<CivitaiWorkflowSummary>;
  prepareCivitaiWorkflowImport(
    request: CivitaiWorkflowImportRequest
  ): Promise<CivitaiWorkflowImportPreview>;

  // Workflows & generation
  listWorkflows(): Promise<WorkflowTemplate[]>;
  getSamplersAndSchedulers(): Promise<{ samplers: string[]; schedulers: string[] }>;
  analyzeWorkflowUrl(url: string): Promise<WorkflowImportReport>;
  analyzeWorkflowFile(): Promise<WorkflowFileAnalysisResult | null>;
  analyzeWorkflowArchiveFile(): Promise<WorkflowArchivePreview | null>;
  installWorkflowImport(previewId: string): Promise<WorkflowInstallResult>;
  listInstalledWorkflows(): Promise<InstalledWorkflowFile[]>;
  revealInstalledWorkflow(filePath: string): Promise<void>;
  removeInstalledWorkflow(filePath: string): Promise<boolean>;
  revalidateInstalledWorkflow(filePath: string): Promise<WorkflowRevalidationResult>;
  reimportInstalledWorkflow(filePath: string): Promise<WorkflowImportReport>;
  validateJob(req: GenerationRequest): Promise<ValidationIssue[]>;
  submitJob(req: GenerationRequest): Promise<GenerationJob[]>;
  listJobs(): Promise<GenerationJob[]>;
  cancelJob(jobId: string): Promise<boolean>;
  retryJob(jobId: string): Promise<GenerationJob[]>;
  deleteJob(jobId: string): Promise<boolean>;
  deleteJobs(jobIds: string[]): Promise<number>;

  // Library, collections & prompts
  listLibraryMedia(query?: LibraryMediaQuery): Promise<LibraryMediaResult>;
  listImages(filters?: LibraryFilters): Promise<GeneratedImageRecord[]>;
  toggleImageFavorite(id: string): Promise<GeneratedImageRecord | null>;
  updateImageMeta(
    id: string,
    updates: { tags?: string[]; collectionId?: string | null; storyId?: string | null }
  ): Promise<GeneratedImageRecord | null>;
  deleteImage(id: string): Promise<void>;
  exportImage(id: string, format: OutputFormat, stripMetadata: boolean): Promise<string | null>;
  batchDeleteLibraryMedia(ids: string[]): Promise<LibraryBatchDeleteResult>;
  batchExportLibraryMedia(ids: string[], destinationDir: string): Promise<LibraryBatchExportResult>;
  batchSetLibraryCollection(ids: string[], collectionId: string | null): Promise<LibraryBatchCollectionResult>;
  batchSetLibraryFavorite(ids: string[], favorite: boolean): Promise<LibraryBatchFavoriteResult>;
  batchSetLibraryProject(ids: string[], storyId: string | null): Promise<LibraryBatchCollectionResult>;
  listImageVersions(id: string): Promise<GeneratedImageRecord[]>;
  relinkImageFile(id: string, newPath: string): Promise<GeneratedImageRecord>;
  listRecoverableJobs(limit?: number): Promise<RecoverableJobRecord[]>;
  restoreImageFromJob(jobId: string, filePathOverride?: string | null): Promise<GeneratedImageRecord>;
  listSmartCollections(): Promise<SavedSmartCollection[]>;
  saveSmartCollection(collection: SavedSmartCollection): Promise<SavedSmartCollection[]>;
  deleteSmartCollection(id: string): Promise<SavedSmartCollection[]>;
  listVideos(): Promise<GeneratedVideoRecord[]>;
  toggleVideoFavorite(id: string): Promise<GeneratedVideoRecord | null>;
  deleteVideo(id: string): Promise<void>;
  exportVideo(id: string): Promise<string | null>;
  listCollections(): Promise<CollectionRecord[]>;
  createCollection(name: string, description?: string): Promise<CollectionRecord>;
  deleteCollection(id: string): Promise<void>;
  listPrompts(): Promise<PromptRecord[]>;
  savePrompt(record: {
    id?: string;
    title: string;
    prompt: string;
    negativePrompt: string;
    tags?: string[];
    favorite?: boolean;
  }): Promise<PromptRecord>;
  deletePrompt(id: string): Promise<void>;

  // Event listeners (returning unsubscribe function)
  onRuntimeChanged(cb: (state: RuntimeState) => void): () => void;
  onResourceUpdated(cb: (payload: { reason: string; at: string }) => void): () => void;
  onJobUpdated(cb: (job: GenerationJob) => void): () => void;
  onDownloadUpdated(cb: (task: DownloadTask) => void): () => void;
  onCivitaiDownloadProgress(cb: (task: CivitaiDownloadTask) => void): () => void;
  onImageCreated(cb: (image: GeneratedImageRecord) => void): () => void;
  onVideoCreated(cb: (video: GeneratedVideoRecord) => void): () => void;
  onTrainingProgress(
    cb: (payload: { jobId: string; step: number; maxSteps: number; epoch?: number; loss?: number | null }) => void
  ): () => void;
  onTrainingLog(cb: (payload: { jobId: string; line: string }) => void): () => void;
  onTrainingCompleted(
    cb: (payload: { jobId: string; status: string; adapterId?: string | null; error?: string }) => void
  ): () => void;
  onTrainingTelemetry(
    cb: (telemetry: CharacterTrainingTelemetry) => void
  ): () => void;
}

declare global {
  interface Window {
    kirea: KireaDesktopApi;
  }
}

