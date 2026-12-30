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

  it("provides presets and readiness evaluation for LTX-2.5 distilled workflows", () => {
    expect(MOTION_QUALITY_PRESETS.ltx25_distilled.length).toBeGreaterThanOrEqual(3);
    expect(MOTION_QUALITY_PRESETS.ltx25_distilled[0]?.steps).toBe(8);
    expect(MOTION_QUALITY_PRESETS.ltx25_distilled[0]?.cfg).toBe(1.0);

    const t2v = WORKFLOW_TEMPLATES.find((w) => w.id === "t2v_ltx25_distilled");
    const i2v = WORKFLOW_TEMPLATES.find((w) => w.id === "i2v_ltx25_distilled");
    expect(t2v).toBeDefined();
    expect(i2v).toBeDefined();

    const ltx25Models = [
      makeModel({
        name: "ltx-2.5-22b-distilled-transformer-comfy-int8-convrot.safetensors",
        category: "diffusion_model",
        architecture: "ltx_video",
      }),
      makeModel({
        name: "gemma4-12b-with-proj-ltx-2.5-comfy-int8-convrot.safetensors",
        category: "text_encoder",
        architecture: "unknown",
      }),
      makeModel({
        name: "ltx-2.5-video-vae-conv-bf16.safetensors",
        category: "vae",
        architecture: "unknown",
      }),
      makeModel({
        name: "ltx-2.5-audio-vae-bf16.safetensors",
        category: "vae",
        architecture: "unknown",
      }),
    ];

    expect(evaluateVideoReadiness(t2v, ltx25Models)?.ready).toBe(true);
    expect(evaluateVideoReadiness(i2v, ltx25Models)?.ready).toBe(true);
    // Missing audio VAE must report not ready
    expect(evaluateVideoReadiness(t2v, ltx25Models.slice(0, 3))?.ready).toBe(false);
  });
});
