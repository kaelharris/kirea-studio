import { describe, expect, it } from "vitest";
import { findModelPreset, resolveModelSamplingProfile } from "../../src/shared/model-presets";
import { detectModelVariant, findSamplingProfile, isProfileCustomized } from "../../src/shared/sampling-profiles";
import { evaluateHardwareFit, summarizeModelPreset } from "../../src/shared/model-intelligence";
import { computeCheckpointSwitchPatch, GENERIC_DEFAULT_NEGATIVE } from "../../src/shared/preset-switch";
import { ANIMA_DEFAULT_NEGATIVE } from "../../src/shared/workflow-templates";
import type { GenerationRequest, GpuStats, ModelRecord } from "../../src/shared/types";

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

  it("switches cleanly across 8 checkpoints with zero leaked settings and preserves custom negative prompts", () => {
    const sequence: Array<{
      checkpoint: string;
      arch: "anima" | "illustrious";
      expectedSteps: number;
      expectedSampler: string;
      expectedScheduler: string;
      expectedCfg: number;
    }> = [
      { checkpoint: "anima\\2.9V8.safetensors", arch: "anima", expectedSteps: 32, expectedSampler: "er_sde", expectedScheduler: "sgm_uniform", expectedCfg: 4.5 },
      { checkpoint: "anima\\Kaleido.safetensors", arch: "anima", expectedSteps: 30, expectedSampler: "er_sde", expectedScheduler: "sgm_uniform", expectedCfg: 4.8 },
      { checkpoint: "anima\\One obsession_animaV5turbo.safetensors", arch: "anima", expectedSteps: 8, expectedSampler: "euler", expectedScheduler: "simple", expectedCfg: 1.0 },
      { checkpoint: "anima\\anima-aesthetic-v1.1.safetensors", arch: "anima", expectedSteps: 30, expectedSampler: "er_sde", expectedScheduler: "simple", expectedCfg: 4.0 },
      { checkpoint: "anima\\DeltaMix 3.8B V8.safetensors", arch: "anima", expectedSteps: 32, expectedSampler: "euler_ancestral", expectedScheduler: "sgm_uniform", expectedCfg: 4.5 },
      { checkpoint: "anima\\beretMix_Anima_MangaColor_v20.safetensors", arch: "anima", expectedSteps: 32, expectedSampler: "er_sde", expectedScheduler: "beta", expectedCfg: 4.0 },
      { checkpoint: "anima\\Rimixoa.safetensors", arch: "anima", expectedSteps: 32, expectedSampler: "er_sde", expectedScheduler: "simple", expectedCfg: 3.0 },
      { checkpoint: "illustrious\\SteinIllustrious-V17-2.safetensors", arch: "illustrious", expectedSteps: 32, expectedSampler: "dpmpp_2m", expectedScheduler: "karras", expectedCfg: 4.5 },
    ];

    let draft = {
      prompt: "test prompt",
      negativePrompt: GENERIC_DEFAULT_NEGATIVE,
      checkpoint: "sdxl\\old.safetensors",
      workflowId: "t2i_sdxl_base",
      mode: "txt2img",
      width: 1024,
      height: 1024,
      steps: 28,
      sampler: "dpmpp_2m_sde",
      scheduler: "karras",
      cfg: 6.5,
      modelShift: 5.5,
      denoise: 1.0,
      loras: [],
    } as unknown as GenerationRequest;

    let prevArch: "sdxl" | "anima" | "illustrious" = "sdxl";
    let prevProfile = resolveModelSamplingProfile({ modelPath: draft.checkpoint, family: "sdxl", task: "txt2img" });
    let lastAutoNegative: string | null = GENERIC_DEFAULT_NEGATIVE;

    for (const item of sequence) {
      const nextProfile = resolveModelSamplingProfile({
        modelPath: item.checkpoint,
        family: item.arch,
        variant: detectModelVariant(item.checkpoint),
        task: "txt2img",
      });
      const res = computeCheckpointSwitchPatch({
        prevDraft: draft,
        nextCheckpoint: item.checkpoint,
        prevArch,
        nextArch: item.arch,
        prevProfile,
        nextProfile,
        nextWorkflowId: nextProfile.workflowId ?? "t2i_anima_base",
        nextDims: { width: 832, height: 1216 },
        nextLoras: [],
        uiMode: "creative",
        keepManualOverridesAcrossModels: false,
        lastAutoNegative,
      });

      expect(res.appliedPreset).toBe(true);
      expect(res.patch.steps).toBe(item.expectedSteps);
      expect(res.patch.sampler).toBe(item.expectedSampler);
      expect(res.patch.scheduler).toBe(item.expectedScheduler);
      expect(res.patch.cfg).toBe(item.expectedCfg);
      expect(res.patch.modelShift).toBe(nextProfile.sampling.modelShift ?? null);
      if (item.arch === "anima") {
        expect(res.patch.negativePrompt).toBe(nextProfile.modelPreset?.negativePrompt || ANIMA_DEFAULT_NEGATIVE);
      }

      draft = { ...draft, ...res.patch };
      prevArch = item.arch;
      prevProfile = nextProfile;
      lastAutoNegative = res.nextAutoNegative;
    }

    // Custom user negative prompt must never be clobbered on switch
    const customNeg = "extra fingers, chibi, 3d render";
    const kaleidoProfile = resolveModelSamplingProfile({ modelPath: "anima\\Kaleido.safetensors", family: "anima", task: "txt2img" });
    const customRes = computeCheckpointSwitchPatch({
      prevDraft: { ...draft, negativePrompt: customNeg },
      nextCheckpoint: "anima\\Kaleido.safetensors",
      prevArch,
      nextArch: "anima",
      prevProfile,
      nextProfile: kaleidoProfile,
      nextWorkflowId: "t2i_anima_base",
      nextDims: { width: 832, height: 1216 },
      nextLoras: [],
      uiMode: "creative",
      keepManualOverridesAcrossModels: false,
      lastAutoNegative,
    });
    expect(customRes.patch.negativePrompt).toBeUndefined();
    expect(customRes.negativeWasAutoApplied).toBe(false);
    expect(customRes.nextAutoNegative).toBeNull();
  });

  it("preserves Advanced manual overrides only within same family/variant and always enforces Turbo locked CFG", () => {
    const v8Profile = resolveModelSamplingProfile({ modelPath: "anima\\2.9V8.safetensors", family: "anima", task: "txt2img" });
    const kaleidoProfile = resolveModelSamplingProfile({ modelPath: "anima\\Kaleido.safetensors", family: "anima", task: "txt2img" });
    const turboProfile = resolveModelSamplingProfile({
      modelPath: "anima\\One obsession_animaV5turbo.safetensors",
      family: "anima",
      variant: detectModelVariant("anima\\One obsession_animaV5turbo.safetensors"),
      task: "txt2img",
    });

    const manualDraft = {
      prompt: "test",
      negativePrompt: "custom neg",
      checkpoint: "anima\\2.9V8.safetensors",
      workflowId: "t2i_anima_base",
      mode: "txt2img",
      width: 832,
      height: 1216,
      steps: 44,
      sampler: "euler",
      scheduler: "beta",
      cfg: 3.7,
      modelShift: 5.0,
      denoise: 1.0,
      loras: [],
    } as unknown as GenerationRequest;

    // Same family, non-turbo -> non-turbo in Advanced mode keeps overrides
    const sameFam = computeCheckpointSwitchPatch({
      prevDraft: manualDraft,
      nextCheckpoint: "anima\\Kaleido.safetensors",
      prevArch: "anima",
      nextArch: "anima",
      prevProfile: v8Profile,
      nextProfile: kaleidoProfile,
      nextWorkflowId: "t2i_anima_base",
      nextDims: { width: 832, height: 1216 },
      nextLoras: [],
      uiMode: "advanced",
      keepManualOverridesAcrossModels: true,
      lastAutoNegative: null,
    });
    expect(sameFam.appliedPreset).toBe(false);
    expect(sameFam.patch.steps).toBeUndefined();
    expect(sameFam.patch.cfg).toBeUndefined();
    expect(sameFam.patch.modelShift).toBeUndefined();

    // Switching from non-turbo to Turbo resets to distilled recipe & locks CFG 1.0 / 8 steps
    const toTurbo = computeCheckpointSwitchPatch({
      prevDraft: manualDraft,
      nextCheckpoint: "anima\\One obsession_animaV5turbo.safetensors",
      prevArch: "anima",
      nextArch: "anima",
      prevProfile: v8Profile,
      nextProfile: turboProfile,
      nextWorkflowId: "t2i_anima_base",
      nextDims: { width: 832, height: 1216 },
      nextLoras: [],
      uiMode: "advanced",
      keepManualOverridesAcrossModels: true,
      lastAutoNegative: null,
    });
    expect(toTurbo.appliedPreset).toBe(true);
    expect(toTurbo.patch.steps).toBe(8);
    expect(toTurbo.patch.cfg).toBe(1.0);

    // Same Turbo checkpoint keeps non-locked overrides (e.g. 8-10 step range, sampler) while still enforcing locked CFG 1.0
    const sameTurbo = computeCheckpointSwitchPatch({
      prevDraft: { ...manualDraft, checkpoint: "anima\\One obsession_animaV5turbo.safetensors", steps: 10, cfg: 6.5 },
      nextCheckpoint: "anima\\One obsession_animaV5turbo.safetensors",
      prevArch: "anima",
      nextArch: "anima",
      prevProfile: turboProfile,
      nextProfile: turboProfile,
      nextWorkflowId: "t2i_anima_base",
      nextDims: { width: 832, height: 1216 },
      nextLoras: [],
      uiMode: "advanced",
      keepManualOverridesAcrossModels: true,
      lastAutoNegative: null,
    });
    expect(sameTurbo.patch.cfg).toBe(1.0);
    expect(sameTurbo.patch.steps).toBeUndefined();
    expect(sameTurbo.patch.sampler).toBeUndefined();
  });

  it("downgrades hardware fit when external apps occupy VRAM", () => {
    const busyHw = {
      available: true,
      name: "RTX 4070 Ti SUPER",
      driverVersion: "590.0",
      cudaVersion: "13.0",
      vramTotalMB: 16376,
      vramFreeMB: 2269,
      vramUsedMB: 13793,
      vramUsedPct: 84.2,
      systemRamTotalMB: 31850,
      systemRamFreeMB: 14000,
      systemRamUsedPct: 56.0,
      diskFreeGB: {},
      recommendedMaxBatch: 4,
      advisories: [],
      externalGpuApps: ["llama-server.exe"],
      externalVramWarning: "llama-server.exe is occupying GPU VRAM (13.5 GB used, 2.2 GB free of 16 GB).",
    } as GpuStats;

    const fit = evaluateHardwareFit({
      sizeBytes: 4.1 * 1024 ** 3,
      architecture: "anima",
      hardware: busyHw,
    });
    expect(fit.tone).toBe("danger");
    expect(fit.level).toBe("insufficient");
    expect(fit.label).toContain("GPU busy");
    expect(fit.detail).toContain("llama-server.exe");
    expect(fit.recommendedProfile).toBe("eco");
  });
});
