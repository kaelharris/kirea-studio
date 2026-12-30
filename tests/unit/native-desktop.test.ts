import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({
  convertFileSrc: vi.fn((path: string, protocol: string) => `http://${protocol}.localhost/${path}`),
  invoke: vi.fn(),
  isTauri: vi.fn(() => true),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => undefined),
}));

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  installNativeImageStudioBridge,
  validateExternalHttpsUrl,
} from "../../src/renderer/app/nativeDesktop";

describe("validateExternalHttpsUrl", () => {
  it("accepts HTTPS URLs and returns their canonical form", () => {
    expect(validateExternalHttpsUrl("https://example.com/path")).toBe(
      "https://example.com/path"
    );
  });

  it.each([
    ["http://example.com", "Only credential-free HTTPS URLs may be opened externally."],
    ["javascript:alert(1)", "Only credential-free HTTPS URLs may be opened externally."],
    ["https://user:pass@example.com", "Only credential-free HTTPS URLs may be opened externally."],
    ["not a url", "External URL is invalid."],
    ["", "External URL must contain 1 to 2048 characters."],
    ["https://" + "a".repeat(2048), "External URL must contain 1 to 2048 characters."],
  ])("rejects %s", (url, message) => {
    expect(() => validateExternalHttpsUrl(url)).toThrow(message);
  });
});

describe("installNativeImageStudioBridge", () => {
  afterEach(() => {
    const win = globalThis as unknown as {
      window?: Record<string, unknown>;
    };
    delete win.window;
    vi.clearAllMocks();
  });

  it("installs the Image Studio bridge and explicitly rejects out-of-scope APIs", async () => {
    const mockWindow: Record<string, unknown> = {};
    Object.defineProperty(globalThis, "window", {
      value: mockWindow,
      configurable: true,
      writable: true,
    });

    installNativeImageStudioBridge();
    const kirea = mockWindow.kirea as typeof window.kirea;
    expect(kirea).toBeDefined();

    const mockedInvoke = vi.mocked(invoke);
    mockedInvoke.mockResolvedValueOnce([]);
    await expect(kirea.listModels()).resolves.toEqual([]);
    expect(mockedInvoke).toHaveBeenCalledWith("list_models", { category: null });

    const workflows = await kirea.listWorkflows();
    expect(workflows.some((w) => w.id === "t2i_sdxl_base")).toBe(true);
    expect(workflows.some((w) => w.id === "upscale_model_v1")).toBe(true);

    const catalog = await kirea.getCuratedCatalog();
    expect(catalog.length).toBeGreaterThan(0);

    // Training, Video, Stories, and Canvas export are all bridged in Tauri.
    mockedInvoke.mockResolvedValueOnce([]);
    await expect(kirea.listTrainingDatasets()).resolves.toEqual([]);
    expect(mockedInvoke).toHaveBeenLastCalledWith("list_training_datasets");

    mockedInvoke.mockResolvedValueOnce([]);
    await expect(kirea.listTrainingJobs("char-1")).resolves.toEqual([]);
    expect(mockedInvoke).toHaveBeenLastCalledWith("list_training_jobs", {
      characterId: "char-1",
    });

    mockedInvoke.mockResolvedValueOnce([]);
    await expect(kirea.listTrainingAdapters()).resolves.toEqual([]);
    expect(mockedInvoke).toHaveBeenLastCalledWith("list_training_adapters", {
      characterId: null,
    });

    mockedInvoke.mockResolvedValueOnce(true);
    await expect(kirea.deleteTrainingAdapter("char-1", "ad-1")).resolves.toBe(true);
    expect(mockedInvoke).toHaveBeenLastCalledWith("delete_training_adapter", {
      characterId: "char-1",
      adapterId: "ad-1",
    });

    mockedInvoke.mockResolvedValueOnce([]);
    await expect(kirea.listVideos()).resolves.toEqual([]);
    expect(mockedInvoke).toHaveBeenLastCalledWith("list_videos");

    mockedInvoke.mockResolvedValueOnce([]);
    await expect(kirea.listStories()).resolves.toEqual([]);
    expect(mockedInvoke).toHaveBeenLastCalledWith("list_stories");

    mockedInvoke.mockResolvedValueOnce(null);
    await expect(kirea.exportCanvasPng("canvas-1")).resolves.toBeNull();
    expect(mockedInvoke).toHaveBeenLastCalledWith("export_canvas_png", {
      canvasId: "canvas-1",
    });
  });

  it("bridges story, scene planning, and canvas commands to Tauri", async () => {
    const mockWindow: Record<string, unknown> = {};
    Object.defineProperty(globalThis, "window", {
      value: mockWindow,
      configurable: true,
      writable: true,
    });

    installNativeImageStudioBridge();
    const kirea = mockWindow.kirea as typeof window.kirea;
    const mockedInvoke = vi.mocked(invoke);
    mockedInvoke.mockResolvedValue(undefined);

    await kirea.getStory("st1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("get_story", { id: "st1" });

    await kirea.saveStory({ title: "T" });
    expect(mockedInvoke).toHaveBeenLastCalledWith("save_story", {
      input: { title: "T" },
    });

    await kirea.deleteStory("st1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("delete_story", { id: "st1" });

    await kirea.saveStoryScene({ storyId: "st1", prompt: "p" });
    expect(mockedInvoke).toHaveBeenLastCalledWith("save_story_scene", {
      input: { storyId: "st1", prompt: "p" },
    });

    await kirea.deleteStoryScene("st1", "sc1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("delete_story_scene", {
      storyId: "st1",
      sceneId: "sc1",
    });

    await kirea.reorderStoryScenes("st1", ["a", "b"]);
    expect(mockedInvoke).toHaveBeenLastCalledWith("reorder_story_scenes", {
      storyId: "st1",
      sceneIds: ["a", "b"],
    });

    await kirea.setStorySceneCast("st1", "sc1", [{ characterId: "c1" }]);
    expect(mockedInvoke).toHaveBeenLastCalledWith("set_story_scene_cast", {
      storyId: "st1",
      sceneId: "sc1",
      cast: [{ characterId: "c1" }],
    });

    await kirea.selectStorySceneImage("st1", "sc1", null);
    expect(mockedInvoke).toHaveBeenLastCalledWith("select_story_scene_image", {
      storyId: "st1",
      sceneId: "sc1",
      imageId: null,
    });

    await kirea.planStoryScene("st1", "sc1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("plan_story_scene", {
      storyId: "st1",
      sceneId: "sc1",
    });

    await kirea.generateStoryScene("st1", "sc1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("generate_story_scene", {
      storyId: "st1",
      sceneId: "sc1",
    });

    await kirea.generateStory("st1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("generate_story", {
      storyId: "st1",
    });

    await kirea.listCanvases();
    expect(mockedInvoke).toHaveBeenLastCalledWith("list_canvases", {
      storyId: null,
    });
    await kirea.listCanvases("st1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("list_canvases", {
      storyId: "st1",
    });

    await kirea.saveCanvas({ storyId: "st1", name: "Board" });
    expect(mockedInvoke).toHaveBeenLastCalledWith("save_canvas", {
      input: { storyId: "st1", name: "Board" },
    });

    await kirea.deleteCanvas("cv1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("delete_canvas", { id: "cv1" });

    await kirea.saveCanvasItem({ canvasId: "cv1", imageId: "img1" });
    expect(mockedInvoke).toHaveBeenLastCalledWith("save_canvas_item", {
      input: { canvasId: "cv1", imageId: "img1" },
    });

    await kirea.deleteCanvasItem("cv1", "it1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("delete_canvas_item", {
      canvasId: "cv1",
      itemId: "it1",
    });

    await kirea.reorderCanvasItems("cv1", ["a"]);
    expect(mockedInvoke).toHaveBeenLastCalledWith("reorder_canvas_items", {
      canvasId: "cv1",
      itemIds: ["a"],
    });

    await kirea.syncCanvas("cv1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("sync_canvas", {
      canvasId: "cv1",
    });

    await kirea.listStoryExports();
    expect(mockedInvoke).toHaveBeenLastCalledWith("list_story_exports", {
      storyId: null,
    });

    await kirea.openCanvasExportFolder("st1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("open_canvas_export_folder", {
      storyId: "st1",
    });

    mockedInvoke.mockResolvedValueOnce(null);
    await expect(kirea.exportCanvasPdf("cv1")).resolves.toBeNull();
    expect(mockedInvoke).toHaveBeenLastCalledWith("export_canvas_pdf", {
      canvasId: "cv1",
    });
  });

  it("rewrites cached model preview URLs for the Tauri custom protocol", async () => {
    const mockWindow: Record<string, unknown> = {};
    Object.defineProperty(globalThis, "window", {
      value: mockWindow,
      configurable: true,
      writable: true,
    });

    installNativeImageStudioBridge();
    const kirea = mockWindow.kirea as typeof window.kirea;
    const mockedInvoke = vi.mocked(invoke);

    mockedInvoke.mockResolvedValueOnce("kirea-media://image/?p=C%3A%5Cpreview.webp");
    await expect(kirea.getModelPreview("model-1")).resolves.toBe(
      "http://kirea-media.localhost/image/?p=C%3A%5Cpreview.webp"
    );

    mockedInvoke.mockResolvedValueOnce(null);
    await expect(kirea.getModelPreview("model-2")).resolves.toBeNull();
  });

  it("bridges downloads, Civitai Hub, and progress events to Tauri commands", async () => {
    const mockWindow: Record<string, unknown> = {};
    Object.defineProperty(globalThis, "window", {
      value: mockWindow,
      configurable: true,
      writable: true,
    });

    installNativeImageStudioBridge();
    const kirea = mockWindow.kirea as typeof window.kirea;
    const mockedInvoke = vi.mocked(invoke);

    mockedInvoke.mockResolvedValueOnce([]);
    await expect(kirea.listDownloads()).resolves.toEqual([]);
    expect(mockedInvoke).toHaveBeenLastCalledWith("list_downloads");

    mockedInvoke.mockResolvedValueOnce({});
    await kirea.startModelDownload("sd-1-5-pruned-emaonly");
    expect(mockedInvoke).toHaveBeenLastCalledWith("start_model_download", {
      catalogItemId: "sd-1-5-pruned-emaonly",
    });

    mockedInvoke.mockResolvedValueOnce(true);
    await expect(kirea.pauseDownload("dl_1")).resolves.toBe(true);
    expect(mockedInvoke).toHaveBeenLastCalledWith("pause_download", { id: "dl_1" });

    mockedInvoke.mockResolvedValueOnce({});
    await kirea.resumeDownload("dl_1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("resume_download", { id: "dl_1" });

    mockedInvoke.mockResolvedValueOnce(true);
    await expect(kirea.cancelDownload("dl_1")).resolves.toBe(true);
    expect(mockedInvoke).toHaveBeenLastCalledWith("cancel_download", { id: "dl_1" });

    mockedInvoke.mockResolvedValueOnce({ items: [], nextCursor: null });
    await kirea.searchCivitaiModels({ query: "anime", limit: 12 });
    expect(mockedInvoke).toHaveBeenLastCalledWith("search_civitai_models", {
      query: { query: "anime", limit: 12 },
    });

    mockedInvoke.mockResolvedValueOnce({});
    await kirea.getCivitaiModelDetails(42);
    expect(mockedInvoke).toHaveBeenLastCalledWith("get_civitai_model_details", {
      modelId: 42,
    });

    mockedInvoke.mockResolvedValueOnce({});
    await kirea.startCivitaiDownload(42, 99, "illustrious" as never);
    expect(mockedInvoke).toHaveBeenLastCalledWith("start_civitai_download", {
      request: { modelId: 42, versionId: 99, targetArchitecture: "illustrious" },
    });

    mockedInvoke.mockResolvedValueOnce(true);
    await expect(kirea.pauseCivitaiDownload("civitai_99")).resolves.toBe(true);
    expect(mockedInvoke).toHaveBeenLastCalledWith("pause_civitai_download", {
      id: "civitai_99",
    });

    mockedInvoke.mockResolvedValueOnce({});
    await kirea.resumeCivitaiDownload("civitai_99");
    expect(mockedInvoke).toHaveBeenLastCalledWith("resume_civitai_download", {
      id: "civitai_99",
    });

    mockedInvoke.mockResolvedValueOnce(true);
    await expect(kirea.cancelCivitaiDownload("civitai_99")).resolves.toBe(true);
    expect(mockedInvoke).toHaveBeenLastCalledWith("cancel_civitai_download", {
      id: "civitai_99",
    });

    mockedInvoke.mockResolvedValueOnce({});
    await kirea.retryCivitaiDownload("civitai_99");
    expect(mockedInvoke).toHaveBeenLastCalledWith("retry_civitai_download", {
      id: "civitai_99",
    });

    mockedInvoke.mockResolvedValueOnce([]);
    await expect(kirea.listCivitaiDownloads()).resolves.toEqual([]);
    expect(mockedInvoke).toHaveBeenLastCalledWith("list_civitai_downloads");

    mockedInvoke.mockResolvedValueOnce({ items: [], nextCursor: null });
    await kirea.searchHuggingFaceModels({ query: "wan", limit: 12 });
    expect(mockedInvoke).toHaveBeenLastCalledWith("search_huggingface_models", {
      query: { query: "wan", limit: 12 },
    });

    mockedInvoke.mockResolvedValueOnce({});
    await kirea.getHuggingFaceRepo("Wan-AI/Wan2.1-T2V-1.3B", "v1.0");
    expect(mockedInvoke).toHaveBeenLastCalledWith("get_huggingface_repo", {
      repoId: "Wan-AI/Wan2.1-T2V-1.3B",
      revision: "v1.0",
    });

    mockedInvoke.mockResolvedValueOnce({});
    await kirea.checkHuggingFaceCompatibility({
      repoId: "Wan-AI/Wan2.1-T2V-1.3B",
      selectedPaths: ["wan2.1_t2v_1.3b.safetensors"],
    });
    expect(mockedInvoke).toHaveBeenLastCalledWith("check_huggingface_compatibility", {
      request: {
        repoId: "Wan-AI/Wan2.1-T2V-1.3B",
        selectedPaths: ["wan2.1_t2v_1.3b.safetensors"],
      },
    });

    mockedInvoke.mockResolvedValueOnce([]);
    await kirea.startHuggingFaceDownloads({
      repoId: "Wan-AI/Wan2.1-T2V-1.3B",
      files: [
        { path: "wan2.1_t2v_1.3b.safetensors", category: "checkpoint" },
      ],
    });
    expect(mockedInvoke).toHaveBeenLastCalledWith("start_huggingface_downloads", {
      request: {
        repoId: "Wan-AI/Wan2.1-T2V-1.3B",
        files: [
          { path: "wan2.1_t2v_1.3b.safetensors", category: "checkpoint" },
        ],
      },
    });

    mockedInvoke.mockResolvedValueOnce(2);
    mockedInvoke.mockResolvedValueOnce(3);
    await expect(kirea.clearDownloadHistory()).resolves.toEqual({
      generic: 2,
      civitai: 3,
    });
    expect(mockedInvoke).toHaveBeenCalledWith("clear_completed_downloads");
    expect(mockedInvoke).toHaveBeenCalledWith("clear_completed_civitai_downloads");

    const unsubDownload = kirea.onDownloadUpdated(() => undefined);
    const unsubCivitai = kirea.onCivitaiDownloadProgress(() => undefined);
    expect(vi.mocked(listen)).toHaveBeenCalledWith(
      "download-updated",
      expect.any(Function)
    );
    expect(vi.mocked(listen)).toHaveBeenCalledWith(
      "civitai-download-progress",
      expect.any(Function)
    );
    unsubDownload();
    unsubCivitai();

    mockedInvoke.mockResolvedValueOnce({ ready: true });
    await kirea.preflightCharacterTraining("char-1", { epochs: 8 });
    expect(mockedInvoke).toHaveBeenLastCalledWith("preflight_character_training", {
      characterId: "char-1",
      config: { epochs: 8 },
    });
    await kirea.preflightCharacterTraining("char-1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("preflight_character_training", {
      characterId: "char-1",
      config: null,
    });

    mockedInvoke.mockResolvedValueOnce({ id: "train_1" });
    await kirea.startCharacterTraining("char-1", {
      baseModelFamily: "illustrious",
      baseCheckpointPath: "models/checkpoint.safetensors",
      triggerToken: "mira",
      rank: 16,
      alpha: 16,
      learningRate: 0.0001,
      epochs: 10,
      batchSize: 1,
      resolution: 1024,
    });
    expect(mockedInvoke).toHaveBeenLastCalledWith("start_character_training", {
      characterId: "char-1",
      config: {
        baseModelFamily: "illustrious",
        baseCheckpointPath: "models/checkpoint.safetensors",
        triggerToken: "mira",
        rank: 16,
        alpha: 16,
        learningRate: 0.0001,
        epochs: 10,
        batchSize: 1,
        resolution: 1024,
      },
    });

    mockedInvoke.mockResolvedValueOnce(true);
    await expect(kirea.cancelCharacterTraining("train_1")).resolves.toBe(true);
    expect(mockedInvoke).toHaveBeenLastCalledWith("cancel_character_training", {
      jobId: "train_1",
    });

    const unsubTraining = kirea.onTrainingProgress(() => undefined);
    kirea.onTrainingLog(() => undefined);
    kirea.onTrainingCompleted(() => undefined);
    const unsubTelemetry = kirea.onTrainingTelemetry(() => undefined);
    expect(vi.mocked(listen)).toHaveBeenCalledWith(
      "training-progress",
      expect.any(Function)
    );
    expect(vi.mocked(listen)).toHaveBeenCalledWith(
      "training-log",
      expect.any(Function)
    );
    expect(vi.mocked(listen)).toHaveBeenCalledWith(
      "training-completed",
      expect.any(Function)
    );
    expect(vi.mocked(listen)).toHaveBeenCalledWith(
      "training-telemetry",
      expect.any(Function)
    );
    unsubTraining();
    unsubTelemetry();
  });

  it("does not expose retired Pixel Studio or Character Studio commands", () => {
    const mockWindow: Record<string, unknown> = {};
    Object.defineProperty(globalThis, "window", {
      value: mockWindow,
      configurable: true,
      writable: true,
    });

    installNativeImageStudioBridge();
    const kirea = mockWindow.kirea as Record<string, unknown>;
    for (const retired of [
      "listCharacters",
      "saveCharacter",
      "deleteCharacter",
      "listPixelProjects",
      "listPixelAssets",
      "generatePixelAsset",
      "exportPixelAsset",
    ]) {
      expect(Object.prototype.hasOwnProperty.call(kirea, retired)).toBe(false);
    }
  });

  it("bridges workflow import and Civitai workflow browser channels", async () => {
    const mockWindow: Record<string, unknown> = {};
    Object.defineProperty(globalThis, "window", {
      value: mockWindow,
      configurable: true,
      writable: true,
    });

    installNativeImageStudioBridge();
    const kirea = mockWindow.kirea as typeof window.kirea;
    const mockedInvoke = vi.mocked(invoke);
    mockedInvoke.mockResolvedValue(undefined);

    await kirea.analyzeWorkflowUrl("https://example.test/w.json");
    expect(mockedInvoke).toHaveBeenLastCalledWith("analyze_workflow_url", {
      url: "https://example.test/w.json",
    });

    await kirea.analyzeWorkflowFile();
    expect(mockedInvoke).toHaveBeenLastCalledWith("analyze_workflow_file");

    await kirea.analyzeWorkflowArchiveFile();
    expect(mockedInvoke).toHaveBeenLastCalledWith("analyze_workflow_archive_file");

    await kirea.installWorkflowImport("preview-1");
    expect(mockedInvoke).toHaveBeenLastCalledWith("install_workflow_import", {
      previewId: "preview-1",
    });

    await kirea.listInstalledWorkflows();
    expect(mockedInvoke).toHaveBeenLastCalledWith("list_installed_workflows");

    await kirea.revealInstalledWorkflow("C:\\wf\\one.json");
    expect(mockedInvoke).toHaveBeenLastCalledWith("reveal_installed_workflow", {
      filePath: "C:\\wf\\one.json",
    });

    await kirea.removeInstalledWorkflow("C:\\wf\\one.json");
    expect(mockedInvoke).toHaveBeenLastCalledWith("remove_installed_workflow", {
      filePath: "C:\\wf\\one.json",
    });

    await kirea.revalidateInstalledWorkflow("C:\\wf\\one.json");
    expect(mockedInvoke).toHaveBeenLastCalledWith("revalidate_installed_workflow", {
      filePath: "C:\\wf\\one.json",
    });

    await kirea.reimportInstalledWorkflow("C:\\wf\\one.json");
    expect(mockedInvoke).toHaveBeenLastCalledWith("reimport_installed_workflow", {
      filePath: "C:\\wf\\one.json",
    });

    await kirea.searchCivitaiWorkflows({ query: "flux", limit: 12 });
    expect(mockedInvoke).toHaveBeenLastCalledWith("search_civitai_workflows", {
      request: { query: "flux", limit: 12 },
    });
    await kirea.searchCivitaiWorkflows(undefined as never);
    expect(mockedInvoke).toHaveBeenLastCalledWith("search_civitai_workflows", {
      request: null,
    });

    await kirea.getCivitaiWorkflowDetails(42);
    expect(mockedInvoke).toHaveBeenLastCalledWith("get_civitai_workflow_details", {
      modelId: 42,
    });

    await kirea.prepareCivitaiWorkflowImport({ modelId: 42, versionId: 7 });
    expect(mockedInvoke).toHaveBeenLastCalledWith("prepare_civitai_workflow_import", {
      request: { modelId: 42, versionId: 7 },
    });
  });

  it("maps the managed runtime lifecycle calls onto the bridged commands", async () => {
    const mockWindow: Record<string, unknown> = {};
    Object.defineProperty(globalThis, "window", {
      value: mockWindow,
      configurable: true,
      writable: true,
    });

    installNativeImageStudioBridge();
    const kirea = mockWindow.kirea as typeof window.kirea;
    const mockedInvoke = vi.mocked(invoke);
    mockedInvoke.mockResolvedValue(undefined);

    await kirea.checkRuntimeRelease();
    expect(mockedInvoke).toHaveBeenLastCalledWith("check_runtime_release");

    await kirea.installManagedRuntime();
    expect(mockedInvoke).toHaveBeenLastCalledWith("install_managed_runtime");
  });

  it("maps the updater calls and event subscription onto the bridged commands", async () => {
    const mockWindow: Record<string, unknown> = {};
    Object.defineProperty(globalThis, "window", {
      value: mockWindow,
      configurable: true,
      writable: true,
    });

    installNativeImageStudioBridge();
    const kirea = mockWindow.kirea as typeof window.kirea;
    const mockedInvoke = vi.mocked(invoke);
    mockedInvoke.mockResolvedValue(undefined);

    await kirea.getUpdateState();
    expect(mockedInvoke).toHaveBeenLastCalledWith("get_update_state");
    await kirea.checkForUpdates();
    expect(mockedInvoke).toHaveBeenLastCalledWith("check_for_updates");
    await kirea.downloadUpdate();
    expect(mockedInvoke).toHaveBeenLastCalledWith("download_update");
    await kirea.cancelUpdateDownload();
    expect(mockedInvoke).toHaveBeenLastCalledWith("cancel_update_download");
    await kirea.dismissUpdate();
    expect(mockedInvoke).toHaveBeenLastCalledWith("dismiss_update");
    await kirea.setUpdateChannel("prerelease");
    expect(mockedInvoke).toHaveBeenLastCalledWith("set_update_channel", {
      channel: "prerelease",
    });
    await kirea.installUpdate(true);
    expect(mockedInvoke).toHaveBeenLastCalledWith("install_update", {
      forceRaw: true,
    });
    await kirea.installUpdate();
    expect(mockedInvoke).toHaveBeenLastCalledWith("install_update", {
      forceRaw: null,
    });

    kirea.onUpdateStateChanged(() => undefined);
    expect(vi.mocked(listen)).toHaveBeenCalledWith("update-changed", expect.any(Function));
  });

  it("bridges Resource Engine snapshot, reclaim, plan, and event channels", async () => {
    const mockWindow: Record<string, unknown> = {};
    Object.defineProperty(globalThis, "window", {
      value: mockWindow,
      configurable: true,
      writable: true,
    });

    installNativeImageStudioBridge();
    const kirea = mockWindow.kirea as typeof window.kirea;
    const mockedInvoke = vi.mocked(invoke);
    mockedInvoke.mockResolvedValue(undefined);

    await kirea.getResourceSnapshot();
    expect(mockedInvoke).toHaveBeenLastCalledWith("get_resource_snapshot");

    await kirea.reclaimResources();
    expect(mockedInvoke).toHaveBeenLastCalledWith("reclaim_resources", { stopOwned: false });

    await kirea.reclaimResources(true);
    expect(mockedInvoke).toHaveBeenLastCalledWith("reclaim_resources", { stopOwned: true });

    await kirea.getResourceProfilePlan("eco");
    expect(mockedInvoke).toHaveBeenLastCalledWith("get_resource_profile_plan", { profile: "eco" });

    kirea.onResourceUpdated(() => undefined);
    expect(vi.mocked(listen)).toHaveBeenCalledWith("resource-updated", expect.any(Function));
  });

  it("bridges v1.1.1 audit gap closures for credentials, batch collections, canvas handoff, and image meta", async () => {
    const mockWindow: Record<string, unknown> = {};
    Object.defineProperty(globalThis, "window", {
      value: mockWindow,
      configurable: true,
      writable: true,
    });

    installNativeImageStudioBridge();
    const kirea = mockWindow.kirea as typeof window.kirea;
    const mockedInvoke = vi.mocked(invoke);

    const diagnostics = {
      civitai: { status: "ok" as const },
      huggingface: { status: "missing" as const },
    };
    mockedInvoke.mockResolvedValueOnce(diagnostics);
    await expect(kirea.getCredentialDiagnostics()).resolves.toEqual(diagnostics);
    expect(mockedInvoke).toHaveBeenLastCalledWith("get_credential_diagnostics");

    const batchResult = {
      updatedCount: 1,
      skippedCount: 0,
      notFoundIds: [],
    };
    mockedInvoke.mockResolvedValueOnce(batchResult);
    await expect(kirea.batchSetLibraryCollection(["image:img_1"], "col_1")).resolves.toEqual(
      batchResult
    );
    expect(mockedInvoke).toHaveBeenLastCalledWith("batch_set_library_collection", {
      ids: ["image:img_1"],
      collectionId: "col_1",
    });

    const handoffResult = {
      inputImagePath: "C:\\handoffs\\comp.png",
      imagePath: "C:\\handoffs\\comp.png",
      maskPath: "C:\\handoffs\\mask.png",
    };
    mockedInvoke.mockResolvedValueOnce(handoffResult);
    await expect(
      kirea.prepareCanvasHandoff("data:image/png;base64,AA==", "data:image/png;base64,BB==", "cdoc_1")
    ).resolves.toEqual(handoffResult);
    expect(mockedInvoke).toHaveBeenLastCalledWith("prepare_canvas_handoff", {
      pngDataUrl: "data:image/png;base64,AA==",
      maskDataUrl: "data:image/png;base64,BB==",
      docId: "cdoc_1",
    });

    const updatedImage = { id: "img_1", tags: ["hero"], collectionId: "col_1" };
    mockedInvoke.mockResolvedValueOnce(updatedImage);
    await expect(
      kirea.updateImageMeta("img_1", { tags: ["hero"], collectionId: "col_1" })
    ).resolves.toEqual(updatedImage);
    expect(mockedInvoke).toHaveBeenLastCalledWith("update_image_meta", {
      id: "img_1",
      updates: { tags: ["hero"], collectionId: "col_1" },
    });
  });
});
