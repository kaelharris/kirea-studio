import { describe, expect, it } from "vitest";
import {
  MODEL_PRESETS,
  findModelPreset,
  normalizeRequestedClipSkip,
  resolveAppliedClipSkip,
  resolveModelSamplingProfile,
  supportsClipSkipArchitecture,
} from "../../src/shared/model-presets";
import { MODEL_SAMPLING_PROFILES } from "../../src/shared/sampling-profiles";
import type { ModelArchitecture } from "../../src/shared/types";

interface InstalledModelExpectation {
  path: string;
  family: ModelArchitecture;
  variant: string;
  workflowId: string;
  steps: number;
  sampler: string;
  scheduler: string;
  cfg: number;
  img2imgWorkflowId: string;
  lockedCfg?: boolean;
}

const INSTALLED_MODELS: InstalledModelExpectation[] = [
  {
    path: "anima/2.9V8.safetensors",
    family: "anima",
    variant: "base",
    workflowId: "t2i_anima_base",
    steps: 32,
    sampler: "euler_ancestral",
    scheduler: "simple",
    cfg: 4.5,
    img2imgWorkflowId: "i2i_anima_base",
  },
  {
    path: "anima/DeltaMix 3.8B V8.safetensors",
    family: "anima",
    variant: "base",
    workflowId: "t2i_anima_base",
    steps: 32,
    sampler: "euler_ancestral",
    scheduler: "sgm_uniform",
    cfg: 4.5,
    img2imgWorkflowId: "i2i_anima_base",
  },
  {
    path: "anima/NovaCartoonAMV30.safetensors",
    family: "anima",
    variant: "base",
    workflowId: "t2i_anima_base",
    steps: 25,
    sampler: "euler_ancestral",
    scheduler: "normal",
    cfg: 5.0,
    img2imgWorkflowId: "i2i_anima_base",
  },
  {
    path: "anima/Rimixoa.safetensors",
    family: "anima",
    variant: "base",
    workflowId: "t2i_anima_base",
    steps: 32,
    sampler: "er_sde",
    scheduler: "simple",
    cfg: 3.0,
    img2imgWorkflowId: "i2i_anima_base",
  },
  {
    path: "anima/hentai_studio_quality-000008.safetensors",
    family: "anima",
    variant: "base",
    workflowId: "t2i_anima_base",
    steps: 30,
    sampler: "er_sde",
    scheduler: "simple",
    cfg: 5.0,
    img2imgWorkflowId: "i2i_anima_base",
  },
  {
    path: "illustrious/Animixy².safetensors",
    family: "illustrious",
    variant: "base",
    workflowId: "t2i_illustrious_base",
    steps: 28,
    sampler: "euler_ancestral",
    scheduler: "normal",
    cfg: 6.0,
    img2imgWorkflowId: "i2i_illustrious_base",
  },
  {
    path: "illustrious/NovaCartoonILV6.safetensors",
    family: "illustrious",
    variant: "base",
    workflowId: "t2i_illustrious_base",
    steps: 25,
    sampler: "euler_ancestral",
    scheduler: "normal",
    cfg: 4.0,
    img2imgWorkflowId: "i2i_illustrious_base",
  },
  {
    path: "illustrious/One obsession_3D V2.safetensors",
    family: "illustrious",
    variant: "base",
    workflowId: "t2i_illustrious_base",
    steps: 30,
    sampler: "euler_ancestral",
    scheduler: "normal",
    cfg: 4.5,
    img2imgWorkflowId: "i2i_illustrious_base",
  },
  {
    path: "illustrious/PlatinumXXX_00001_.safetensors",
    family: "illustrious",
    variant: "base",
    workflowId: "t2i_illustrious_base",
    steps: 14,
    sampler: "lcm",
    scheduler: "karras",
    cfg: 2.0,
    img2imgWorkflowId: "i2i_illustrious_base",
  },
  {
    path: "illustrious/SemiRealMMv5.safetensors",
    family: "illustrious",
    variant: "base",
    workflowId: "t2i_illustrious_base",
    steps: 30,
    sampler: "dpmpp_2m",
    scheduler: "karras",
    cfg: 5.0,
    img2imgWorkflowId: "i2i_illustrious_base",
  },
  {
    path: "illustrious/WAI-Nsfw-Illustrious-17.safetensors",
    family: "illustrious",
    variant: "base",
    workflowId: "t2i_illustrious_base",
    steps: 28,
    sampler: "euler_ancestral",
    scheduler: "normal",
    cfg: 6.0,
    img2imgWorkflowId: "i2i_illustrious_base",
  },
  {
    path: "illustrious/WaiSnackMix_ILXL_1.1.safetensors",
    family: "illustrious",
    variant: "base",
    workflowId: "t2i_illustrious_base",
    steps: 28,
    sampler: "euler_ancestral",
    scheduler: "simple",
    cfg: 5.0,
    img2imgWorkflowId: "i2i_illustrious_base",
  },
  {
    path: "illustrious/flanime_v50f.fp16.safetensors",
    family: "illustrious",
    variant: "base",
    workflowId: "t2i_illustrious_base",
    steps: 30,
    sampler: "euler",
    scheduler: "normal",
    cfg: 5.5,
    img2imgWorkflowId: "i2i_illustrious_base",
  },
  {
    path: "illustrious/hyphoria_v0_02.safetensors",
    family: "illustrious",
    variant: "base",
    workflowId: "t2i_illustrious_base",
    steps: 28,
    sampler: "euler_ancestral",
    scheduler: "normal",
    cfg: 3.0,
    img2imgWorkflowId: "i2i_illustrious_base",
  },
  {
    path: "illustrious/pdav53h.safetensors",
    family: "illustrious",
    variant: "base",
    workflowId: "t2i_illustrious_base",
    steps: 30,
    sampler: "euler_ancestral",
    scheduler: "normal",
    cfg: 6.5,
    img2imgWorkflowId: "i2i_illustrious_base",
  },
  {
    path: "krea2/Krea2cocoamix004.safetensors",
    family: "krea2",
    variant: "turbo",
    workflowId: "t2i_krea2_base",
    steps: 8,
    sampler: "euler",
    scheduler: "simple",
    cfg: 1.0,
    img2imgWorkflowId: "i2i_krea2_base",
    lockedCfg: true,
  },
  {
    path: "krea2/lustify-v10-krea-turbo-fp8.safetensors",
    family: "krea2",
    variant: "turbo",
    workflowId: "t2i_krea2_base",
    steps: 8,
    sampler: "euler",
    scheduler: "simple",
    cfg: 1.0,
    img2imgWorkflowId: "i2i_krea2_base",
    lockedCfg: true,
  },
  {
    path: "moss_image/PornMaster_Moss_MIX_V2_int8_convrot.safetensors",
    family: "moss_image",
    variant: "sft",
    workflowId: "t2i_moss_image",
    steps: 20,
    sampler: "euler",
    scheduler: "simple",
    cfg: 2.5,
    img2imgWorkflowId: "i2i_moss_image_edit",
  },
  {
    path: "moss_image/Realism By Stable Yogi Moss V2.0 INT8-ConvRot C92.safetensors",
    family: "moss_image",
    variant: "turbo",
    workflowId: "t2i_moss_image",
    steps: 8,
    sampler: "er_sde",
    scheduler: "beta",
    cfg: 1.0,
    img2imgWorkflowId: "i2i_moss_image_edit",
    lockedCfg: true,
  },
];

describe("installed model presets", () => {
  it("covers every installed primary checkpoint", () => {
    for (const model of INSTALLED_MODELS) {
      const preset = findModelPreset(model.path, model.family);
      expect(preset, `no preset for ${model.path}`).not.toBeNull();
    }
  });

  it.each(INSTALLED_MODELS)("auto-selects settings for $path", (model) => {
    const txt2img = resolveModelSamplingProfile({
      modelPath: model.path,
      family: model.family,
      task: "txt2img",
    });
    expect(txt2img.modelPreset).toBeDefined();
    expect(txt2img.modelFamily).toBe(model.family);
    expect(txt2img.modelVariant).toBe(model.variant);
    expect(txt2img.workflowId).toBe(model.workflowId);
    expect(txt2img.sampling.steps).toBe(model.steps);
    expect(txt2img.sampling.sampler).toBe(model.sampler);
    expect(txt2img.sampling.scheduler).toBe(model.scheduler);
    expect(txt2img.sampling.cfg).toBe(model.cfg);
    expect(txt2img.sampling.denoise).toBe(1);
    expect(Boolean(txt2img.lockedParameters?.includes("cfg"))).toBe(Boolean(model.lockedCfg));

    const img2img = resolveModelSamplingProfile({
      modelPath: model.path,
      family: model.family,
      task: "img2img",
    });
    expect(img2img.workflowId).toBe(model.img2imgWorkflowId);
    if (model.family === "moss_image") {
      expect(img2img.sampling.denoise).toBe(1);
    } else {
      expect(img2img.sampling.denoise).toBeGreaterThan(0);
      expect(img2img.sampling.denoise).toBeLessThan(1);
    }
    expect(img2img.task).toBe("img2img");
  });

  it("matches Windows-style relative paths and model display names", () => {
    const preset = resolveModelSamplingProfile({
      modelPath: "anima\\NovaCartoonAMV30.safetensors",
      family: "anima",
      task: "txt2img",
    });
    expect(preset.modelPreset?.id).toBe("anima_novacartoon_amv30");
    expect(preset.modelPreset?.positivePrefix).toContain("score_9");
  });

  it("exposes prompt hints, trigger words and source on the resolved profile", () => {
    const wai = resolveModelSamplingProfile({
      modelPath: "illustrious/WAI-Nsfw-Illustrious-17.safetensors",
      family: "illustrious",
      task: "txt2img",
    });
    expect(wai.modelPreset?.negativePrompt).toContain("bad quality");
    expect(wai.modelPreset?.sourceUrl).toBe("https://civitai.com/models/827184");

    const platinum = resolveModelSamplingProfile({
      modelPath: "illustrious/PlatinumXXX_00001_.safetensors",
      family: "illustrious",
      task: "txt2img",
    });
    expect(platinum.modelPreset?.triggerWords).toContain("western comics (style)");
  });

  it("does not apply a preset from another family", () => {
    expect(findModelPreset("illustrious/WAI-Nsfw-Illustrious-17.safetensors", "anima")).toBeNull();
  });

  it("falls back to the family profile for unknown checkpoints", () => {
    const profile = resolveModelSamplingProfile({
      modelPath: "sdxl/someUnknownCheckpoint.safetensors",
      family: "sdxl",
      task: "txt2img",
    });
    expect(profile.modelPreset).toBeUndefined();
    expect(profile.id).toBe("sdxl_base_txt2img");
    expect(profile.workflowId).toBe("t2i_sdxl_base");
  });

  it("keeps every preset workflow id paired with a known sampling profile workflow", () => {
    const knownWorkflows = new Set(MODEL_SAMPLING_PROFILES.map((p) => p.workflowId));
    for (const preset of MODEL_PRESETS) {
      if (preset.workflowId.txt2img) expect(knownWorkflows.has(preset.workflowId.txt2img)).toBe(true);
      if (preset.workflowId.img2img) expect(knownWorkflows.has(preset.workflowId.img2img)).toBe(true);
    }
  });
});

describe("family sampling profiles (official values)", () => {
  it("Krea 2 RAW uses 52 steps, Euler/Simple, CFG 3.5", () => {
    const raw = MODEL_SAMPLING_PROFILES.find((p) => p.id === "krea2_raw_txt2img")!;
    expect(raw.sampling).toMatchObject({ steps: 52, sampler: "euler", scheduler: "simple", cfg: 3.5 });
    expect(raw.provenance.confidence).toBe("official");
    const rawEdit = MODEL_SAMPLING_PROFILES.find((p) => p.id === "krea2_raw_img2img")!;
    expect(rawEdit.sampling).toMatchObject({ sampler: "euler", scheduler: "simple", cfg: 3.5 });
    expect(rawEdit.sampling.denoise).toBeLessThan(1);
  });

  it("Krea 2 Turbo uses 8 steps, Euler/Simple, CFG locked at 1.0", () => {
    const turbo = MODEL_SAMPLING_PROFILES.find((p) => p.id === "krea2_turbo_txt2img")!;
    expect(turbo.sampling).toMatchObject({ steps: 8, sampler: "euler", scheduler: "simple", cfg: 1.0 });
    expect(turbo.lockedParameters).toContain("cfg");
    expect(turbo.provenance.confidence).toBe("official");
    const turboEdit = MODEL_SAMPLING_PROFILES.find((p) => p.id === "krea2_turbo_img2img")!;
    expect(turboEdit.sampling).toMatchObject({ steps: 8, sampler: "euler", scheduler: "simple", cfg: 1.0, denoise: 0.65 });
  });

  it("Anima uses official ER SDE / Simple at 30 steps CFG 4.0", () => {
    const anima = resolveModelSamplingProfile({
      modelPath: "anima/unknownAnima.safetensors",
      family: "anima",
      task: "txt2img",
    });
    expect(anima.modelPreset).toBeUndefined();
    expect(anima.sampling).toMatchObject({ steps: 30, sampler: "er_sde", scheduler: "simple", cfg: 4.0 });
    expect(anima.provenance.confidence).toBe("official");
  });
});

describe("creator-recommended Clip Skip", () => {
  it("applies model-specific Clip Skip only on compatible architectures", () => {
    const nova = resolveModelSamplingProfile({
      modelPath: "illustrious/NovaCartoonILV6.safetensors",
      family: "illustrious",
      task: "txt2img",
    });
    expect(nova.modelPreset?.clipSkip).toBe(2);
    expect(resolveAppliedClipSkip(nova, "illustrious")).toBe(2);
    expect(resolveAppliedClipSkip(nova, "sdxl")).toBe(2);
    expect(resolveAppliedClipSkip(nova, "flux")).toBeNull();
    expect(resolveAppliedClipSkip(nova, "moss_image")).toBeNull();
    expect(resolveAppliedClipSkip(nova, "anima")).toBeNull();

    const flanime = resolveModelSamplingProfile({
      modelPath: "illustrious/flanime_v50f.fp16.safetensors",
      family: "illustrious",
      task: "txt2img",
    });
    expect(resolveAppliedClipSkip(flanime, "illustrious")).toBe(2);
  });

  it("does not apply Clip Skip when the matched preset does not recommend it", () => {
    const wai = resolveModelSamplingProfile({
      modelPath: "illustrious/WAI-Nsfw-Illustrious-17.safetensors",
      family: "illustrious",
      task: "txt2img",
    });
    expect(wai.modelPreset?.clipSkip).toBeUndefined();
    expect(resolveAppliedClipSkip(wai, "illustrious")).toBeNull();

    const fallback = resolveModelSamplingProfile({
      modelPath: "sdxl/unknown.safetensors",
      family: "sdxl",
      task: "txt2img",
    });
    expect(resolveAppliedClipSkip(fallback, "sdxl")).toBeNull();
  });

  it("rejects explicit Clip Skip on unsupported architectures and out-of-range values", () => {
    expect(supportsClipSkipArchitecture("illustrious")).toBe(true);
    expect(supportsClipSkipArchitecture("moss_image")).toBe(false);
    expect(normalizeRequestedClipSkip(2, "illustrious")).toBe(2);
    expect(normalizeRequestedClipSkip(2, "flux")).toBeNull();
    expect(normalizeRequestedClipSkip(2, "moss_image")).toBeNull();
    expect(normalizeRequestedClipSkip(0, "illustrious")).toBeNull();
    expect(normalizeRequestedClipSkip(13, "illustrious")).toBeNull();
    expect(normalizeRequestedClipSkip(null, "illustrious")).toBeNull();
  });
});
