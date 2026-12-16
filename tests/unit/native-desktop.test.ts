import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  isTauri: vi.fn(() => true),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => undefined),
}));

import { invoke } from "@tauri-apps/api/core";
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

    // Characters and Video are now bridged; Stories remain out of scope until ported.
    const mockedListCharacters = vi.mocked(invoke);
    mockedListCharacters.mockResolvedValueOnce([]);
    await expect(kirea.listCharacters()).resolves.toEqual([]);
    expect(mockedInvoke).toHaveBeenCalledWith("list_characters");

    mockedInvoke.mockResolvedValueOnce([]);
    await expect(kirea.listVideos()).resolves.toEqual([]);
    expect(mockedInvoke).toHaveBeenCalledWith("list_videos");

    await expect(kirea.listStories()).rejects.toThrow(
      "outside the current Tauri Image Studio parity scope"
    );
  });
});
