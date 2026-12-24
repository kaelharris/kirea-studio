import { describe, expect, it } from "vitest";
import {
  MOTION_CAMERA_PRESETS,
  MOTION_QUALITY_PRESETS,
  composeMotionPrompt,
  evaluateVideoReadiness,
} from "../../src/shared/motion-presets";
import { WORKFLOW_TEMPLATES } from "../../src/shared/workflow-templates";
import type { ModelRecord } from "../../src/shared/types";

function makeModel(overrides: Partial<ModelRecord>): ModelRecord {
  return {
    id: overrides.name ?? "m1",
    name: overrides.name ?? "model.safetensors",
    relativePath: overrides.relativePath ?? overrides.name ?? "model.safetensors",
    filePath: overrides.filePath ?? `C:\\models\\${overrides.name ?? "model.safetensors"}`,
    category: overrides.category ?? "checkpoint",
    architecture: overrides.architecture ?? "unknown",
    sizeBytes: 1_000_000_000,
    sha256: null,
    sourceRoot: "C:\\models",
    isDuplicate: false,
    duplicateOf: null,
    isIncomplete: false,
    compatibleWorkflows: [],
    license: null,
    description: null,
    installed: true,
    lastSeenAt: "2026-12-24T00:00:00Z",
    ...overrides,
  };
}

describe("motion-presets", () => {
  it("provides presets for both Wan 2.1 and LTX-Video families", () => {
    expect(MOTION_QUALITY_PRESETS.wan21_t2v.length).toBeGreaterThanOrEqual(3);
    expect(MOTION_QUALITY_PRESETS.ltx_video.length).toBeGreaterThanOrEqual(3);
    expect(MOTION_CAMERA_PRESETS.some((p) => p.id === "dolly_in")).toBe(true);
  });

  it("composes camera phrasing without duplicating an existing hint", () => {
    const first = composeMotionPrompt("neon alley rain", "dolly_in", "subtle");
    expect(first).toContain("neon alley rain");
    expect(first).toContain("push-in");
    const second = composeMotionPrompt(first, "dolly_in", "subtle");
    expect(second).toBe(first);
    expect(composeMotionPrompt("plain prompt", "none", "balanced")).toBe("plain prompt");
  });

  it("evaluates video model readiness accurately when models are missing or installed", () => {
    const wanWf = WORKFLOW_TEMPLATES.find((w) => w.id === "t2v_wan21_1_3b");
    const ltxWf = WORKFLOW_TEMPLATES.find((w) => w.id === "i2v_ltx_2b");
    expect(wanWf).toBeDefined();
    expect(ltxWf).toBeDefined();

    // Machine-like state: only t5xxl_fp16 is installed
    const partial = [
      makeModel({
        name: "t5xxl_fp16.safetensors",
        category: "text_encoder",
        architecture: "flux",
      }),
    ];
    const wanMissing = evaluateVideoReadiness(wanWf, partial);
    expect(wanMissing?.ready).toBe(false);
    expect(wanMissing?.baseModels.length).toBe(0);
    expect(wanMissing?.missingCompanions.length).toBeGreaterThanOrEqual(1);

    const ltxPartial = evaluateVideoReadiness(ltxWf, partial);
    expect(ltxPartial?.ready).toBe(false);
    expect(ltxPartial?.presentCompanions.length).toBe(1);
    expect(ltxPartial?.missingCompanions.length).toBe(0);

    // Complete LTX install
    const ltxFull = [
      ...partial,
      makeModel({
        name: "ltx-video-2b-v0.9.5.safetensors",
        category: "checkpoint",
        architecture: "ltx_video",
      }),
    ];
    expect(evaluateVideoReadiness(ltxWf, ltxFull)?.ready).toBe(true);
  });
});
