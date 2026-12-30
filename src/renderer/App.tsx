import React, { Suspense } from "react";
import { Cpu, ListOrdered, Play, Wand2 } from "lucide-react";
import { Toaster } from "sonner";
import {
  dimensionBoundsFromWorkflow,
  resolveDimensionsForAspect,
} from "../shared/aspect-ratios";
import {
  ARCHITECTURE_LABELS,
  evaluateLoraCompatibility,
  getEffectiveArchitecture,
  getEffectiveModelInfo,
} from "../shared/model-utils";
import { resolveModelSamplingProfile } from "../shared/model-presets";
import { computeCheckpointSwitchPatch } from "../shared/preset-switch";
import { detectModelVariant } from "../shared/sampling-profiles";
import type { GeneratedImageRecord, PerformanceProfile } from "../shared/types";
import type { CanvasToCreatePayload } from "./components/canvas/CanvasStudioWorkspace";
import type { ModelHubFilterRequest } from "./components/create/create-helpers";
import { RuntimeSetupBanner } from "./components/RuntimeSetupBanner";
import { Badge, Button, ContextMenuProvider, isInteractiveKeyboardTarget } from "./components/ui/Primitives";
import { CreatePage } from "./pages/CreatePage";
import { SidebarNav } from "./app/SidebarNav";
import { JobStatusAnnouncer } from "./app/JobStatusAnnouncer";
import { UpdateNotice } from "./components/UpdateNotice";
import { useAppController } from "./app/useAppController";

const LibraryPage = React.lazy(() =>
  import("./pages/LibraryPage").then((m) => ({ default: m.LibraryPage }))
);
const StoryStudioPage = React.lazy(() =>
  import("./pages/StoryStudioPage").then((m) => ({ default: m.StoryStudioPage }))
);
const VideoStudioPage = React.lazy(() =>
  import("./pages/VideoStudioPage").then((m) => ({ default: m.VideoStudioPage }))
);
const ModelsPage = React.lazy(() =>
  import("./pages/ModelsPage").then((m) => ({ default: m.ModelsPage }))
);
const TrainingPage = React.lazy(() =>
  import("./pages/TrainingPage").then((m) => ({ default: m.TrainingPage }))
);
const SettingsPage = React.lazy(() =>
  import("./pages/SettingsPage").then((m) => ({ default: m.SettingsPage }))
);
const WorkflowsPage = React.lazy(() =>
  import("./pages/WorkflowsPage").then((m) => ({ default: m.WorkflowsPage }))
);
const QueuePage = React.lazy(() =>
  import("./pages/QueuePage").then((m) => ({ default: m.QueuePage }))
);
const HomePage = React.lazy(() =>
  import("./pages/HomePage").then((m) => ({ default: m.HomePage }))
);
const ExplorePage = React.lazy(() =>
  import("./pages/ExplorePage").then((m) => ({ default: m.ExplorePage }))
);
const ImagePreviewModal = React.lazy(() =>
  import("./components/ImagePreviewModal").then((m) => ({ default: m.ImagePreviewModal }))
);

const WorkspaceFallback: React.FC = () => (
  <div className="flex h-48 items-center justify-center text-small text-fg-subtle">
    Loading workspace…
  </div>
);

export const App: React.FC = () => {
  const {
    activePage,
    setActivePage,
    settings,
    setSettings,
    resolvedTheme,
    runtime,
    updateState,
    hardware,
    models,
    setModels,
    catalog,
    downloads,
    civitaiDownloads,
    workflows,
    samplersAndSchedulers,
    jobs,
    setJobs,
    images,
    setImages,
    collections,
    setCollections,
    prompts,
    setPrompts,
    recipes,
    characters,
    stories,
    canvases,
    activeCharacterId,
    setActiveCharacterId,
    activeRecipeId,
    setActiveRecipeId,
    draft,
    setDraft,
    inspectedImage,
    setInspectedImage,
    startingRuntime,
    pushToast,
    activeWorkCount,
    handleUpdateSettings,
    handleCheckForUpdates,
    handleDownloadUpdate,
    handleCancelUpdateDownload,
    handleDismissUpdate,
    handleSetUpdateChannel,
    handleInstallUpdate,
    handleStartRuntime,
    handleStopRuntime,
    handleTestConnection,
    handleApplyPreset,
    handleUpscaleImage,
    handleReuseImageSettings,
    handleSendImageToWorkflow,
    handleToggleFavorite,
    handleUpdateImageMeta,
    handleDeleteImage,
    handleDeleteJob,
    handleDeleteJobs,
    handleClearDownloadHistory,
    handleRemoveMissingImages,
    handleSaveRecipe,
    handleDeleteRecipe,
    handleLoadRecipe,
    handleSaveStory,
    handleDeleteStory,
    handleSaveStoryScene,
    handleDeleteStoryScene,
    handleReorderStoryScenes,
    handleSelectStorySceneImage,
    handleGenerateStoryScene,
    handleGenerateStory,
    handleSaveCanvas,
    handleDeleteCanvas,
    handleSaveCanvasItem,
    handleDeleteCanvasItem,
    handleReorderCanvasItems,
    handleSyncCanvas,
    handleExportCanvasPng,
    handleExportCanvasPdf,
    handleOpenCanvasExportFolder,
  } = useAppController();

  const [libraryFocus, setLibraryFocus] = React.useState<{
    videoId?: string;
  } | null>(null);
  const clearLibraryFocus = React.useCallback(() => setLibraryFocus(null), []);
  const [pendingCanvasImages, setPendingCanvasImages] = React.useState<
    GeneratedImageRecord[] | null
  >(null);
  const consumePendingCanvasImages = React.useCallback(
    () => setPendingCanvasImages(null),
    []
  );
  const handleSendToCanvas = React.useCallback(
    (imgs: GeneratedImageRecord | GeneratedImageRecord[]) => {
      const list = Array.isArray(imgs) ? imgs : [imgs];
      if (list.length === 0) return;
      setPendingCanvasImages(list);
      setActivePage("stories");
    },
    [setActivePage]
  );
  const [pendingMotionStartFrame, setPendingMotionStartFrame] = React.useState<string | null>(null);
  const consumePendingMotionStartFrame = React.useCallback(
    () => setPendingMotionStartFrame(null),
    []
  );
  const handleSendToMotion = React.useCallback(
    (img: GeneratedImageRecord) => {
      setPendingMotionStartFrame(img.filePath);
      setActivePage("video");
      pushToast("Loaded image as Motion I2V start frame.");
    },
    [setActivePage, pushToast]
  );

  // Zero-animation keyboard navigation across the 7 workspaces (Ctrl+1..Ctrl+7).
  React.useEffect(() => {
    const map: Record<string, Parameters<typeof setActivePage>[0]> = {
      "1": "create",
      "2": "stories",
      "3": "video",
      "4": "library",
      "5": "models",
      "6": "training",
      "7": "settings",
    };
    const onKeyDown = (event: KeyboardEvent): void => {
      if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey) return;
      const targetPage = map[event.key];
      if (!targetPage) return;
      if (isInteractiveKeyboardTarget(event.target)) return;
      if (document.querySelector('[role="dialog"]')) return;
      event.preventDefault();
      setActivePage(targetPage);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [setActivePage]);
  const handleSendCanvasToCreate = React.useCallback(
    (payload: CanvasToCreatePayload) => {
      setDraft((prev) => {
        const currentCkpt = models.find((m) => m.relativePath === prev.checkpoint);
        const arch = currentCkpt ? getEffectiveArchitecture(currentCkpt) : "sdxl";
        const candidatePrefixes =
          payload.mode === "inpaint"
            ? [`inpaint_${arch}`, `i2i_${arch}`, "inpaint_sdxl", "i2i_sdxl"]
            : payload.mode === "outpaint"
              ? [`outpaint_${arch}`, `inpaint_${arch}`, `i2i_${arch}`, "outpaint_sdxl", "i2i_sdxl"]
              : [`i2i_${arch}`, "i2i_sdxl"];
        const matchedWf =
          workflows.find(
            (w) =>
              w.mode === "img2img" &&
              candidatePrefixes.some((p) => w.id.startsWith(p))
          ) ??
          workflows.find((w) => w.mode === "img2img");
        return {
          ...prev,
          mode: "img2img",
          workflowId: matchedWf?.id ?? (prev.workflowId.startsWith("t2i_") ? prev.workflowId.replace(/^t2i_/, "i2i_") : prev.workflowId),
          workspaceWorkflow: payload.mode,
          inputImagePath: payload.imagePath,
          maskDataUrl: payload.maskDataUrl ?? null,
          outpaintPadding: payload.outpaintPadding ?? null,
          denoise: payload.mode === "inpaint" || payload.mode === "outpaint" ? 0.85 : 0.65,
          prompt: payload.prompt ? payload.prompt : prev.prompt,
          storyId: payload.projectId ?? prev.storyId,
        };
      });
      setActivePage("create");
      pushToast(
        payload.mode === "outpaint"
          ? "Loaded canvas & outpaint frame into Create Studio."
          : payload.mode === "inpaint"
            ? "Loaded canvas & mask into Create Inpaint."
            : "Loaded canvas composition into Create Studio."
      );
    },
    [models, workflows, setDraft, setActivePage, pushToast]
  );
  const [modelsFilterRequest, setModelsFilterRequest] =
    React.useState<ModelHubFilterRequest | null>(null);
  const openModelsWithFilter = React.useCallback(
    (filter?: ModelHubFilterRequest) => {
      if (filter) setModelsFilterRequest(filter);
      setActivePage("models");
    },
    [setActivePage]
  );
  const consumeModelsFilter = React.useCallback(
    () => setModelsFilterRequest(null),
    []
  );

  // The viewer navigates within the collection that launched it. Pages that
  // show a filtered list pass that list so arrow keys cannot escape the filter.
  const [viewerImageIds, setViewerImageIds] = React.useState<string[] | null>(
    null
  );
  const openImageInspector = React.useCallback(
    (img: GeneratedImageRecord, collection?: GeneratedImageRecord[]) => {
      setViewerImageIds(collection ? collection.map((item) => item.id) : null);
      setInspectedImage(img);
    },
    [setInspectedImage]
  );
  const closeImageInspector = React.useCallback(() => {
    setViewerImageIds(null);
    setInspectedImage(null);
  }, [setInspectedImage]);
  const viewerImages = React.useMemo(() => {
    if (!viewerImageIds) return null;
    const byId = new Map(images.map((img) => [img.id, img]));
    return viewerImageIds.flatMap((id) => {
      const match = byId.get(id);
      return match ? [match] : [];
    });
  }, [viewerImageIds, images]);

  // Show the setup banner only when ComfyUI is unconfigured/invalid; when a valid
  // local install is ready on Standby, Generate auto-starts it in 1 click without
  // duplicating the top-bar Start Engine control.
  const showRuntimeBanner =
    runtime.status !== "connected" &&
    !runtime.isConfiguredPathValid &&
    (activePage === "home" ||
      activePage === "create" ||
      activePage === "video" ||
      activePage === "workflows");

  return (
    <ContextMenuProvider>
      <div className="h-screen w-screen overflow-hidden flex bg-bg text-fg">
      <SidebarNav
        activePage={activePage}
        activeWorkCount={activeWorkCount}
        theme={resolvedTheme}
        followsSystem={settings.theme === "system"}
        onSelectPage={setActivePage}
        onToggleTheme={() =>
          void handleUpdateSettings({
            theme: resolvedTheme === "dark" ? "light" : "dark",
          })
        }
      />

      {/* MAIN CONTENT SHELL */}
      <div className="flex-1 flex flex-col min-w-0 overflow-hidden">
        {/* TOP STATUS BAR */}
        <header className="studio-status h-10 shrink-0 px-3.5 sm:px-4 border-b border-border bg-surface flex items-center justify-between gap-3">
          <div className="flex items-center gap-2 min-w-0">
            <Cpu className="w-3.5 h-3.5 text-fg-subtle shrink-0" />
            <span className="text-xs font-medium text-fg-muted truncate">
              {hardware?.name ?? "No NVIDIA GPU detected"}
            </span>
            {hardware?.available && (
              <span className="font-mono text-[11px] text-fg-subtle tabular-nums hidden lg:inline">
                {Math.round((hardware.vramFreeMB / 1024) * 10) / 10} /{" "}
                {Math.round((hardware.vramTotalMB / 1024) * 10) / 10} GB free
              </span>
            )}
          </div>

          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={() => setActivePage("queue")}
              aria-label={activeWorkCount > 0 ? `Queue, ${activeWorkCount} active` : "Queue"}
              title="Queue & Jobs"
              className={`inline-flex items-center gap-1.5 h-6 px-2 rounded-sm font-mono text-[10px] font-medium uppercase tracking-[0.06em] border transition-colors cursor-pointer ${
                activePage === "queue"
                  ? "border-border-strong bg-surface-subtle text-fg"
                  : activeWorkCount > 0
                    ? "border-accent/30 bg-accent-soft text-accent-hover"
                    : "border-transparent text-fg-subtle hover:text-fg hover:bg-surface-subtle/60"
              }`}
            >
              <ListOrdered className="w-3 h-3" />
              <span className="hidden sm:inline">Queue</span>
              {activeWorkCount > 0 && (
                <span className="tabular-nums font-semibold">{activeWorkCount}</span>
              )}
            </button>

            <Badge
              tone={
                runtime.status === "connected"
                  ? "success"
                  : runtime.status === "error"
                    ? "danger"
                    : runtime.status === "starting"
                      ? "warning"
                      : "neutral"
              }
            >
              <span
                className={`w-1.5 h-1.5 rounded-full ${
                  runtime.status === "connected"
                    ? "bg-success"
                    : runtime.status === "error"
                      ? "bg-danger"
                      : runtime.status === "starting"
                        ? "bg-warning animate-pulse"
                        : "bg-fg-subtle"
                }`}
              />
              {runtime.status === "connected"
                ? `Engine Ready${runtime.comfyVersion ? ` · v${runtime.comfyVersion}` : ""}`
                : runtime.status === "disconnected"
                  ? "Standby"
                  : runtime.status}
            </Badge>

            {runtime.status !== "connected" &&
              runtime.isConfiguredPathValid &&
              !showRuntimeBanner && (
              <Button
                size="sm"
                variant="primary"
                loading={startingRuntime || runtime.status === "starting"}
                onClick={() => void handleStartRuntime()}
              >
                <Play className="w-3 h-3" />
                Start Engine
              </Button>
            )}

            {activePage !== "create" && activePage !== "home" && (
              <Button
                size="sm"
                variant="secondary"
                onClick={() => setActivePage("create")}
              >
                <Wand2 className="w-3 h-3" />
                Create
              </Button>
            )}
          </div>
        </header>

        {/* WORKSPACE VIEWPORT */}
        <main
          className={
            activePage === "create"
              ? "flex-1 min-h-0 overflow-hidden"
              : "flex-1 overflow-y-auto"
          }
        >
          <div
            className={`mx-auto w-full ${
              activePage === "create"
                ? "flex h-full min-h-0 flex-col max-w-none gap-2 p-2 sm:p-2.5"
                : activePage === "video"
                  ? "max-w-none p-2 sm:p-2.5 space-y-2.5"
                  : "max-w-[1680px] p-3.5 sm:p-4 space-y-3.5"
            }`}
          >
          {showRuntimeBanner && (
            <RuntimeSetupBanner
              runtime={runtime}
              starting={startingRuntime}
              onStartRuntime={() => void handleStartRuntime()}
              onTestConnection={() => void handleTestConnection()}
              onNavigate={setActivePage}
            />
          )}

          <Suspense fallback={<WorkspaceFallback />}>

          {activePage === "home" && (
            <HomePage
              runtime={runtime}
              hardware={hardware}
              models={models}
              images={images}
              jobs={jobs}
              downloads={downloads}
              onNavigate={setActivePage}
              onApplyPreset={handleApplyPreset}
              onInspectImage={openImageInspector}
              onStartMode={(mode) => {
                setDraft((p) => ({
                  ...p,
                  mode,
                  workflowId:
                    mode === "img2img" ? "i2i_sdxl_base" : "t2i_sdxl_base",
                }));
                setActivePage("create");
              }}
            />
          )}

          {activePage === "explore" && (
            <ExplorePage
              prompts={prompts}
              recipes={recipes}
              activeRecipeId={activeRecipeId}
              models={models}
              onApplyPreset={handleApplyPreset}
              onLoadRecipe={handleLoadRecipe}
              onSaveRecipe={handleSaveRecipe}
              onDeleteRecipe={handleDeleteRecipe}
              onApplyPrompt={(prompt, negativePrompt) => {
                setDraft((p) => ({ ...p, prompt, negativePrompt }));
                setActivePage("create");
                pushToast("Loaded prompt into Create Studio.");
              }}
              onSavePrompt={async (rec) => {
                const saved = await window.kirea.savePrompt(rec);
                setPrompts((prev) => [
                  saved,
                  ...prev.filter((p) => p.id !== saved.id),
                ]);
              }}
              onDeletePrompt={async (id) => {
                await window.kirea.deletePrompt(id);
                setPrompts((prev) => prev.filter((p) => p.id !== id));
              }}
              onToast={pushToast}
            />
          )}

          {activePage === "create" && (
            <CreatePage
              draft={draft}
              setDraft={setDraft}
              settings={settings}
              runtime={runtime}
              models={models}
              workflows={workflows}
              samplersAndSchedulers={samplersAndSchedulers}
              hardware={hardware}
              jobs={jobs}
              images={images}
              recipes={recipes}
              characters={[]}
              activeCharacterId={null}
              onSelectCharacter={() => undefined}
              onOpenCharacters={() => setActivePage("training")}
              activeRecipeId={activeRecipeId}
              onSelectRecipe={setActiveRecipeId}
              onSaveRecipe={handleSaveRecipe}
              onChangeProfile={async (profile: PerformanceProfile) => {
                await handleUpdateSettings({ performanceProfile: profile });
              }}
              onInspectImage={openImageInspector}
              onToggleFavorite={handleToggleFavorite}
              onDeleteImage={handleDeleteImage}
              onDeleteJob={handleDeleteJob}
              onSavePrompt={async (rec) => {
                const saved = await window.kirea.savePrompt(rec);
                setPrompts((prev) => [
                  saved,
                  ...prev.filter((p) => p.id !== saved.id),
                ]);
              }}
              onUpdateSettings={handleUpdateSettings}
              onOpenModels={openModelsWithFilter}
              onToast={pushToast}
            />
          )}

          {activePage === "video" && (
            <VideoStudioPage
              workflows={workflows}
              models={models}
              images={images}
              settings={settings}
              runtime={runtime}
              hardware={hardware}
              jobs={jobs}
              initialVideoId={libraryFocus?.videoId}
              initialStartFramePath={pendingMotionStartFrame}
              onConsumeStartFrame={consumePendingMotionStartFrame}
              onFocusApplied={clearLibraryFocus}
              onOpenModels={openModelsWithFilter}
              onToast={pushToast}
            />
          )}

          {activePage === "library" && (
            <LibraryPage
              images={images}
              collections={collections}
              stories={stories}
              density={settings.galleryLayout}
              onInspectImage={openImageInspector}
              onReuseSettings={handleReuseImageSettings}
              onSendToWorkflow={handleSendImageToWorkflow}
              onSendToCanvas={handleSendToCanvas}
              onSendToMotion={handleSendToMotion}
              onToggleFavorite={handleToggleFavorite}
              onDeleteImage={handleDeleteImage}
              onRemoveMissing={handleRemoveMissingImages}
              onCreateCollection={async (name, desc) => {
                const col = await window.kirea.createCollection(name, desc);
                setCollections((prev) => [...prev, col]);
                pushToast(`Created collection '${col.name}'.`);
              }}
              onDeleteCollection={async (id) => {
                await window.kirea.deleteCollection(id);
                setCollections((prev) => prev.filter((c) => c.id !== id));
                setImages(await window.kirea.listImages());
                pushToast("Deleted collection.");
              }}
              onOpenVideo={(videoId) => {
                setLibraryFocus({ videoId });
                setActivePage("video");
              }}
              onNavigate={setActivePage}
              onToast={pushToast}
            />
          )}

          {activePage === "training" && (
            <TrainingPage
              models={models}
              images={images}
              hardware={hardware}
              onModelsChanged={setModels}
              onUseLoraInCreate={(relativePath, triggerToken) => {
                setDraft((prev) => {
                  const exists = prev.loras.some((l) => l.name === relativePath);
                  const nextLoras = exists
                    ? prev.loras
                    : [
                        ...prev.loras,
                        { name: relativePath, strengthModel: 0.85, strengthClip: 0.85 },
                      ];
                  const nextPrompt =
                    triggerToken && !prev.prompt.toLowerCase().includes(triggerToken.toLowerCase())
                      ? prev.prompt.trim()
                        ? `${triggerToken}, ${prev.prompt}`
                        : triggerToken
                      : prev.prompt;
                  return { ...prev, loras: nextLoras, prompt: nextPrompt };
                });
                setActivePage("create");
                pushToast(`Added trained LoRA (${relativePath}) to Create.`);
              }}
              onToast={pushToast}
            />
          )}

          {activePage === "stories" && (
            <StoryStudioPage
              stories={stories}
              canvases={canvases}
              characters={characters}
              models={models}
              recipes={recipes}
              images={images}
              jobs={jobs}
              settings={settings}
              onSaveStory={handleSaveStory}
              onDeleteStory={handleDeleteStory}
              onSaveScene={handleSaveStoryScene}
              onDeleteScene={handleDeleteStoryScene}
              onReorderScenes={handleReorderStoryScenes}
              onSelectSceneImage={handleSelectStorySceneImage}
              onGenerateScene={handleGenerateStoryScene}
              onGenerateStory={handleGenerateStory}
              onSaveCanvas={handleSaveCanvas}
              onDeleteCanvas={handleDeleteCanvas}
              onSaveCanvasItem={handleSaveCanvasItem}
              onDeleteCanvasItem={handleDeleteCanvasItem}
              onReorderCanvasItems={handleReorderCanvasItems}
              onSyncCanvas={handleSyncCanvas}
              onExportCanvasPng={handleExportCanvasPng}
              onExportCanvasPdf={handleExportCanvasPdf}
              onOpenCanvasExportFolder={handleOpenCanvasExportFolder}
              onInspectImage={openImageInspector}
              pendingCanvasImages={pendingCanvasImages}
              onConsumePendingCanvasImages={consumePendingCanvasImages}
              onSendCanvasToCreate={handleSendCanvasToCreate}
              onToast={pushToast}
            />
          )}

          {activePage === "models" && (
            <ModelsPage
              models={models}
              images={images}
              catalog={catalog}
              downloads={downloads}
              civitaiDownloads={civitaiDownloads}
              settings={settings}
              hardware={hardware}
              workflows={workflows}
              initialFilter={modelsFilterRequest}
              onConsumeInitialFilter={consumeModelsFilter}
              managedModelsRootHint={
                settings.cacheDirectory
                  ? settings.cacheDirectory.replace(/[\\/]cache$/i, "\\models")
                  : ""
              }
              onScanModels={async () => {
                const scanned = await window.kirea.scanModels();
                setModels(scanned);
              }}
              onUpdateModelMetadata={async (modelId, patch) => {
                const updated = await window.kirea.updateModelMetadata(
                  modelId,
                  patch
                );
                setModels((prev) =>
                  prev.map((m) => (m.id === updated.id ? updated : m))
                );
                return updated;
              }}
              onImportPreview={async (modelId, sourceFilePath) => {
                const updated = await window.kirea.importModelPreview(modelId, sourceFilePath);
                if (updated) {
                  setModels((prev) =>
                    prev.map((m) => (m.id === updated.id ? updated : m))
                  );
                }
                return updated;
              }}
              onClearDownloadHistory={handleClearDownloadHistory}
              onUpdateSettings={handleUpdateSettings}
              onOpenSettings={() => setActivePage("settings")}
              onUseModel={(model) => {
                if (model.category === "lora") {
                  const info = getEffectiveModelInfo(model);
                  const currentCkpt = models.find((m) => m.relativePath === draft.checkpoint);
                  const currentArch = currentCkpt
                    ? getEffectiveArchitecture(currentCkpt)
                    : "unknown";
                  const compat = evaluateLoraCompatibility(info.architecture, currentArch);
                  if (!compat.compatible && currentArch !== "unknown" && info.architecture !== "unknown") {
                    pushToast(
                      `${info.name} (${ARCHITECTURE_LABELS[info.architecture]}) is incompatible with ${ARCHITECTURE_LABELS[currentArch]}. Switch the base model first.`,
                      "error"
                    );
                    return;
                  }
                  const activeWf = workflows.find((w) => w.id === draft.workflowId);
                  const isIllustrious =
                    activeWf?.id === "t2i_illustrious_base" ||
                    activeWf?.id === "i2i_illustrious_base" ||
                    (currentArch === "illustrious" &&
                      (draft.workflowId === "t2i_sdxl_base" || draft.workflowId === "i2i_sdxl_base"));
                  const maxLoras = isIllustrious ? 10 : (activeWf?.maxLoras ?? 4);
                  if (draft.loras.some((l) => l.name === model.relativePath)) {
                    pushToast(`${info.name} is already in the LoRA stack.`);
                    return;
                  }
                  if (draft.loras.length >= maxLoras) {
                    pushToast(
                      `The active workflow accepts at most ${maxLoras} LoRAs.`,
                      "error"
                    );
                    return;
                  }
                  setDraft((p) => ({
                    ...p,
                    loras: [
                      ...p.loras,
                      {
                        name: model.relativePath,
                        strengthModel: 0.85,
                        strengthClip: 0.85,
                      },
                    ],
                  }));
                  setActivePage("create");
                  pushToast(
                    compat.level === "cross-paired"
                      ? `Added ${info.name} (SDXL-family cross-pair with ${ARCHITECTURE_LABELS[currentArch]}).`
                      : `Added ${info.name} to the LoRA stack.`
                  );
                  return;
                }

                if (model.category === "upscale") {
                  setDraft((p) => ({
                    ...p,
                    mode: "upscale",
                    workflowId: "upscale_model_v1",
                    upscale: {
                      upscaler: model.relativePath,
                      scale: p.upscale?.scale ?? 4,
                    },
                  }));
                  setActivePage("create");
                  pushToast(`Selected ${getEffectiveModelInfo(model).name} in Upscale Studio.`);
                  return;
                }

                const arch = getEffectiveArchitecture(model);
                const variant = detectModelVariant(model.relativePath);
                const profile = resolveModelSamplingProfile({
                  modelPath: `${model.relativePath} ${model.name}`,
                  family: arch,
                  variant,
                  task: "txt2img",
                });
                const isBase = model.relativePath.toLowerCase().includes("moss_image_base_");
                const isTurbo = variant === "turbo" || model.name.toLowerCase().includes("turbo");
                const fallbackWfId =
                  arch === "z_image"
                    ? "t2i_z_image_turbo"
                    : arch === "anima"
                      ? "t2i_anima_base"
                      : arch === "krea2"
                        ? "t2i_krea2_base"
                        : arch === "illustrious"
                          ? "t2i_illustrious_base"
                          : arch === "moss_image"
                            ? isTurbo
                              ? "t2i_moss_image_turbo"
                              : isBase
                                ? "t2i_moss_image_base"
                                : "t2i_moss_image"
                            : arch === "sd15"
                              ? "t2i_sd15_base"
                              : "t2i_sdxl_base";
                const profileWf = workflows.find(
                  (w) => w.id === profile.workflowId && w.mode === "txt2img"
                );
                const wfId = profileWf?.id ?? fallbackWfId;
                const wf = workflows.find((w) => w.id === wfId);
                const dims = resolveDimensionsForAspect(
                  draft.aspectRatio,
                  arch,
                  settings.performanceProfile,
                  dimensionBoundsFromWorkflow(wf)
                );
                const maxLoras =
                  arch === "illustrious" || wfId === "t2i_illustrious_base"
                    ? 10
                    : (wf?.maxLoras ?? 4);
                const compatibleLoras = draft.loras.filter((sel) => {
                  const found = models.find((m) => m.relativePath === sel.name);
                  if (!found) return false;
                  return evaluateLoraCompatibility(getEffectiveArchitecture(found), arch).compatible;
                });
                const droppedCount = draft.loras.length - Math.min(compatibleLoras.length, maxLoras);

                setDraft((p) => {
                  const prevArch = getEffectiveArchitecture(
                    models.find((m) => m.relativePath === p.checkpoint) ?? model
                  );
                  const prevProfile = resolveModelSamplingProfile({
                    modelPath: p.checkpoint,
                    family: prevArch,
                    variant: detectModelVariant(p.checkpoint),
                    task: p.mode,
                  });
                  const result = computeCheckpointSwitchPatch({
                    prevDraft: { ...p, mode: "txt2img" },
                    nextCheckpoint: model.relativePath,
                    prevArch,
                    nextArch: arch,
                    prevProfile,
                    nextProfile: profile,
                    nextWorkflowId: wfId,
                    nextDims: dims,
                    nextLoras: compatibleLoras.slice(0, maxLoras),
                    uiMode: "creative",
                    keepManualOverridesAcrossModels: false,
                    lastAutoNegative: null,
                  });
                  return {
                    ...p,
                    mode: "txt2img",
                    workspaceWorkflow: "generate",
                    ...result.patch,
                    denoise: 1.0,
                  };
                });
                setActivePage("create");
                const presetNote = profile.modelPreset ? ` (${profile.modelPreset.name} preset)` : "";
                const prunedNote = droppedCount > 0 ? ` · ${droppedCount} incompatible LoRA${droppedCount === 1 ? "" : "s"} cleared` : "";
                pushToast(`Loaded ${getEffectiveModelInfo(model).name}${presetNote}${prunedNote}.`);
              }}
              onDeleteModel={async (filePath) => {
                await window.kirea.deleteModel(filePath);
                setModels(await window.kirea.listModels());
                pushToast("Deleted app-managed model.");
              }}
              onToast={pushToast}
            />
          )}

          {activePage === "workflows" && (
            <WorkflowsPage
              workflows={workflows}
              models={models}
              runtime={runtime}
              onToast={pushToast}
              onUseWorkflow={(wf) => {
                const installedUpscaler =
                  models.find((m) => m.installed && m.category === "upscale")
                    ?.relativePath ?? "lanczos";
                setDraft((p) =>
                  wf.mode === "upscale"
                    ? {
                        ...p,
                        mode: "upscale",
                        workflowId: wf.id,
                        upscale: {
                          upscaler: p.upscale?.upscaler || installedUpscaler,
                          scale: p.upscale?.scale ?? 4,
                        },
                      }
                    : {
                        ...p,
                        mode: wf.mode,
                        workflowId: wf.id,
                        steps: wf.defaults.steps,
                        cfg: wf.defaults.cfg,
                        sampler: wf.defaults.sampler,
                        scheduler: wf.defaults.scheduler,
                        denoise: wf.defaults.denoise,
                        width: wf.defaults.width,
                        height: wf.defaults.height,
                      }
                );
                setActivePage("create");
                pushToast(`Loaded workflow '${wf.name}'.`);
              }}
            />
          )}

          {activePage === "queue" && (
            <QueuePage
              jobs={jobs}
              models={models}
              downloads={downloads}
              onNavigate={setActivePage}
              onClearDownloads={handleClearDownloadHistory}
              onDeleteJob={handleDeleteJob}
              onDeleteJobs={handleDeleteJobs}
              onToast={pushToast}
            />
          )}

          {activePage === "settings" && (
            <SettingsPage
              settings={settings}
              runtime={runtime}
              hardware={hardware}
              downloads={downloads}
              samplersAndSchedulers={samplersAndSchedulers}
              updateState={updateState}
              onUpdateSettings={handleUpdateSettings}
              onStartRuntime={handleStartRuntime}
              onStopRuntime={handleStopRuntime}
              onTestConnection={handleTestConnection}
              onCheckForUpdates={handleCheckForUpdates}
              onDownloadUpdate={handleDownloadUpdate}
              onCancelUpdateDownload={handleCancelUpdateDownload}
              onInstallUpdate={handleInstallUpdate}
              onSetUpdateChannel={handleSetUpdateChannel}
              onNavigate={setActivePage}
              onToast={pushToast}
            />
          )}
          </Suspense>
          </div>
        </main>
      </div>

      {/* GLOBAL IMAGE METADATA LIGHTBOX */}
      {inspectedImage !== null && (
        <Suspense fallback={null}>
          <ImagePreviewModal
            image={inspectedImage}
            images={viewerImages ?? images}
            onSelectImage={setInspectedImage}
            collections={collections}
            characters={[]}
            models={models}
            onClose={closeImageInspector}
            onReuseSettings={handleReuseImageSettings}
            onUpscaleImage={handleUpscaleImage}
            onSendToWorkflow={handleSendImageToWorkflow}
            onSendToCanvas={handleSendToCanvas}
            onSendToMotion={handleSendToMotion}
            onToggleFavorite={handleToggleFavorite}
            onUpdateMeta={handleUpdateImageMeta}
            onAddToCharacter={async () => undefined}
            onDelete={handleDeleteImage}
            onToast={pushToast}
          />
        </Suspense>
      )}

      <UpdateNotice
        state={updateState}
        onDownload={() => void handleDownloadUpdate()}
        onCancel={() => void handleCancelUpdateDownload()}
        onLater={() => void handleDismissUpdate()}
        onInstall={handleInstallUpdate}
      />

      <Toaster
        theme={resolvedTheme}
        position="bottom-right"
        duration={4500}
        closeButton
        visibleToasts={3}
        gap={8}
        offset={16}
        toastOptions={{
          duration: 4500,
          style: {
            background: "var(--surface-elevated)",
            color: "var(--fg)",
            border: "1px solid var(--border-strong)",
            borderRadius: "var(--radius-lg)",
            boxShadow: "var(--shadow-float)",
            fontFamily: "var(--font-sans)",
          },
        }}
      />
      <JobStatusAnnouncer jobs={jobs} />
    </div>
  </ContextMenuProvider>
);
};
