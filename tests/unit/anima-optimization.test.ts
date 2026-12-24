import { describe, expect, it } from "vitest";
import { findModelPreset, resolveModelSamplingProfile } from "../../src/shared/model-presets";
import { detectModelVariant, findSamplingProfile, isProfileCustomized } from "../../src/shared/sampling-profiles";
import { summarizeModelPreset } from "../../src/shared/model-intelligence";
import type { ModelRecord } from "../../src/shared/types";

const INSTALLED_ANIMA_FILES = [
  "anima\\2.9V8.safetensors",
  "anima\\Anima-2.9B-preview-v1_int8_convrot.safetensors",
  "anima\\Atomix_Anima_V2.safetensors",
  "anima\\BlackberryPieAnima.safetensors",
  "anima\\DarkBubble_HyperB_A2.1.safetensors",
  "anima\\DeltaMix 3.8B V8.safetensors",
  "anima\\Diving-Anima_v9.0.safetensors",
  "anima\\Hoseki_LustrousMix_animaBaseV1_v1.safetensors",
  "anima\\IrokaAnima-int8_convrot.safetensors",
  "anima\\Kaleido.safetensors",
  "anima\\NovaAnimeAMV802B.safetensors",
  "anima\\NovaCartoonAMV30.safetensors",
  "anima\\One obsession_anima29B_v2.safetensors",
  "anima\\One obsession_animaV5turbo.safetensors",
  "anima\\QualityLearningMaturaAnimaV10.safetensors",
  "anima\\Rimixoa.safetensors",
  "anima\\anima-aesthetic-v1.1.safetensors",
  "anima\\beretMix_Anima_MangaColor_v20.safetensors",
  "anima\\hentai_studio_quality-000008.safetensors",
];

function stubModel(relativePath: string, architecture: ModelRecord["architecture"]): ModelRecord {
  const name = relativePath.split(/[\\/]/).pop()?.replace(/\.[^.]+$/, "") ?? relativePath;
  return {
    id: relativePath,
    name,
    category: architecture === "anima" ? "diffusion_model" : "checkpoint",
    architecture,
    filePath: `C:\\models\\${relativePath}`,
    relativePath,
    sourceRoot: "C:\\models",
    sizeBytes: 4 * 1024 ** 3,
    sha256: null,
    isDuplicate: false,
    duplicateOf: null,
    isIncomplete: false,
    compatibleWorkflows: [],
    license: null,
    description: null,
    installed: true,
    lastSeenAt: "2026-12-24T00:00:00Z",
    metadata: null,
    discovery: null,
  };
}

describe("Anima optimization presets & profiles", () => {
  it("resolves every installed Anima checkpoint to a specific per-model preset", () => {
    for (const rel of INSTALLED_ANIMA_FILES) {
      const preset = findModelPreset(rel, "anima");
      expect(preset, `Missing per-model preset for ${rel}`).not.toBeNull();
      const profile = resolveModelSamplingProfile({
        modelPath: rel,
        family: "anima",
        variant: detectModelVariant(rel),
        task: "txt2img",
      });
      expect(profile.workflowId).toBe("t2i_anima_base");
      expect(profile.modelPreset?.id).toBe(preset?.id);
    }
  });

  it("assigns official distilled turbo recipe to One Obsession Anima V5 Turbo and Anima turbo family", () => {
    const familyTurbo = findSamplingProfile("anima", "turbo", "txt2img");
    expect(familyTurbo.sampling).toMatchObject({
      steps: 8,
      sampler: "euler",
      scheduler: "simple",
      cfg: 1.0,
    });
    expect(familyTurbo.lockedParameters).toContain("cfg");

    const v5Turbo = resolveModelSamplingProfile({
      modelPath: "anima\\One obsession_animaV5turbo.safetensors",
      family: "anima",
      variant: detectModelVariant("anima\\One obsession_animaV5turbo.safetensors"),
      task: "txt2img",
    });
    expect(v5Turbo.modelVariant).toBe("turbo");
    expect(v5Turbo.sampling).toMatchObject({
      steps: 8,
      sampler: "euler",
      scheduler: "simple",
      cfg: 1.0,
    });
    expect(v5Turbo.lockedParameters).toContain("cfg");

    const summary = summarizeModelPreset(
      stubModel("anima\\One obsession_animaV5turbo.safetensors", "anima")
    );
    expect(summary?.label).toContain("Turbo");
    expect(summary?.label).toContain("CFG 1");
  });

  it("resolves Kaleido, Aesthetic v1.1, beretMix, and SteinIllustrious V17-2 accurately", () => {
    const aesthetic = resolveModelSamplingProfile({
      modelPath: "anima\\anima-aesthetic-v1.1.safetensors",
      family: "anima",
      task: "txt2img",
    });
    expect(aesthetic.sampling).toMatchObject({ steps: 30, sampler: "er_sde", scheduler: "simple", cfg: 4.0 });

    const kaleido = resolveModelSamplingProfile({
      modelPath: "anima\\Kaleido.safetensors",
      family: "anima",
      task: "txt2img",
    });
    expect(kaleido.sampling).toMatchObject({ steps: 30, sampler: "er_sde", scheduler: "sgm_uniform", cfg: 4.8 });

    const beret = resolveModelSamplingProfile({
      modelPath: "anima\\beretMix_Anima_MangaColor_v20.safetensors",
      family: "anima",
      task: "txt2img",
    });
    expect(beret.sampling).toMatchObject({ steps: 32, sampler: "er_sde", scheduler: "beta", cfg: 4.0 });

    const stein = resolveModelSamplingProfile({
      modelPath: "illustrious\\SteinIllustrious-V17-2.safetensors",
      family: "illustrious",
      task: "txt2img",
    });
    expect(stein.workflowId).toBe("t2i_illustrious_base");
    expect(stein.sampling).toMatchObject({ steps: 32, sampler: "dpmpp_2m", scheduler: "karras", cfg: 4.5 });
  });

  it("tracks modelShift overrides inside isProfileCustomized", () => {
    const base = findSamplingProfile("anima", "base", "txt2img");
    expect(
      isProfileCustomized(base, {
        steps: base.sampling.steps,
        sampler: base.sampling.sampler,
        scheduler: base.sampling.scheduler,
        cfg: base.sampling.cfg,
        modelShift: null,
      })
    ).toBe(false);
    expect(
      isProfileCustomized(base, {
        steps: base.sampling.steps,
        sampler: base.sampling.sampler,
        scheduler: base.sampling.scheduler,
        cfg: base.sampling.cfg,
        modelShift: 4.0,
      })
    ).toBe(true);
  });
});
