import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const read = (file: string) => readFileSync(file, "utf8");

describe("M09 flagship polish & interaction reductions", () => {
  it("defines unified Atelier easing curves and segmented control styles", () => {
    const css = read("src/renderer/index.css");
    expect(css).toContain("--ease-out: cubic-bezier(0.23, 1, 0.32, 1)");
    expect(css).toContain(".atelier-segmented");
    expect(css).toContain(".atelier-seg-item");
    expect(css).toContain("prefers-reduced-motion: reduce");
  });

  it("uses the unified segmented control across Create, Canvas, Motion, Model Hub, and Training", () => {
    for (const page of [
      "src/renderer/pages/CreatePage.tsx",
      "src/renderer/pages/StoryStudioPage.tsx",
      "src/renderer/pages/VideoStudioPage.tsx",
      "src/renderer/pages/ModelsPage.tsx",
      "src/renderer/pages/TrainingPage.tsx",
    ]) {
      expect(read(page)).toContain("atelier-segmented");
    }
  });

  it("wires Ctrl+1..7 workspace navigation and Library -> Motion I2V handoff", () => {
    const app = read("src/renderer/App.tsx");
    expect(app).toContain("Ctrl+1..Ctrl+7");
    expect(app).toContain("handleSendToMotion");
    expect(app).toContain("onSendToMotion={handleSendToMotion}");
    expect(read("src/renderer/app/SidebarNav.tsx")).toContain("Ctrl+");
  });

  it("consolidates System settings into 5 clean sections without dropping features", () => {
    const settings = read("src/renderer/pages/SettingsPage.tsx");
    expect(settings).toContain('"Runtime & Engine"');
    expect(settings).toContain('"Resource & Defaults"');
    expect(settings).toContain('"Storage & Paths"');
    expect(settings).toContain('"Providers & Keys"');
    expect(settings).toContain('"Updates & Diagnostics"');
    expect(settings).not.toContain('"Civitai Hub"');
    expect(settings).not.toContain('"Hugging Face Hub"');
  });

  it("allows 1-click generation from Standby when ComfyUI path is valid", () => {
    const video = read("src/renderer/pages/VideoStudioPage.tsx");
    expect(video).toContain("runtimeReadyOrAutoStart");
    expect(video).toContain("Start & Generate video");
    const gen = read("src-tauri/src/native_generation.rs");
    expect(gen).toContain("start_runtime_on_startup");
    expect(gen).not.toContain("if settings.auto_start_runtime {");
  });
});
