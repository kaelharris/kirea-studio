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

    // Characters, Video, and Stories are bridged; canvas PNG/PDF export remains
    // Electron-only until the export milestone.
    const mockedListCharacters = vi.mocked(invoke);
    mockedListCharacters.mockResolvedValueOnce([]);
    await expect(kirea.listCharacters()).resolves.toEqual([]);
    expect(mockedInvoke).toHaveBeenCalledWith("list_characters");

    mockedInvoke.mockResolvedValueOnce([]);
    await expect(kirea.listVideos()).resolves.toEqual([]);
    expect(mockedInvoke).toHaveBeenCalledWith("list_videos");

    mockedInvoke.mockResolvedValueOnce([]);
    await expect(kirea.listStories()).resolves.toEqual([]);
    expect(mockedInvoke).toHaveBeenLastCalledWith("list_stories");

    await expect(kirea.exportCanvasPng("canvas-1")).rejects.toThrow(
      "outside the current Tauri Image Studio parity scope"
    );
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

    await expect(kirea.exportCanvasPdf("cv1")).rejects.toThrow(
      "outside the current Tauri Image Studio parity scope"
    );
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
});
