import { describe, expect, it } from "vitest";
import {
  canUseModelInCreate,
  countCompatibleBaseModelsForLora,
  countCompatibleLorasForModel,
  evaluateHardwareFit,
  evaluateModelDependencies,
  getArchitectureCapabilities,
  summarizeModelPreset,
} from "../../src/shared/model-intelligence";
import { isMossWorkflowReady } from "../../src/shared/moss-image";
import type { GpuStats, ModelArchitecture, ModelCategory, ModelRecord } from "../../src/shared/types";

function makeModel(
  relativePath: string,
  category: ModelCategory,
  architecture: ModelArchitecture,
  sizeBytes = 0
): ModelRecord {
  const name = relativePath.split(/[\\/]/).pop()?.replace(/\.[^.]+$/, "") ?? relativePath;
  return {
    id: relativePath,
    name,
    category,
    architecture,
    filePath: `C:\\models\\${relativePath}`,
    relativePath,
    sourceRoot: "C:\\models",
    sizeBytes,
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

const makeGpu = (vramTotalMB: number): GpuStats => ({
  available: true,
  name: `Test GPU ${vramTotalMB} MiB`,
  vramTotalMB,
  vramUsedMB: 1024,
  vramFreeMB: vramTotalMB - 1024,
  systemRamTotalMB: 32768,
  systemRamFreeMB: 16384,
  driverVersion: "600.00",
  cudaVersion: "12.8",
  diskFreeGB: {},
  recommendedMaxBatch: 1,
  advisories: [],
});

const GIB = 1024 ** 3;

describe("model-intelligence", () => {
  it("enables Create handoff for split diffusion models while excluding unsupported/video models", () => {
    expect(canUseModelInCreate(makeModel("illustrious\\base.safetensors", "checkpoint", "illustrious"))).toBe(true);
    expect(canUseModelInCreate(makeModel("anima\\2.9V8.safetensors", "diffusion_model", "anima"))).toBe(true);
    expect(canUseModelInCreate(makeModel("moss_image\\PornMaster_Moss_MIX_V2_int8_convrot.safetensors", "diffusion_model", "moss_image"))).toBe(true);
    expect(canUseModelInCreate(makeModel("krea2\\lustify.safetensors", "diffusion_model", "krea2"))).toBe(true);
    expect(canUseModelInCreate(makeModel("z_image\\turbo.safetensors", "diffusion_model", "z_image"))).toBe(true);
    expect(canUseModelInCreate(makeModel("flux\\dev.safetensors", "diffusion_model", "flux"))).toBe(false);
    expect(canUseModelInCreate(makeModel("wan\\wan2.1.safetensors", "diffusion_model", "wan_video"))).toBe(false);
    expect(canUseModelInCreate(makeModel("lora\\style.safetensors", "lora", "illustrious"))).toBe(false);
  });

  it("evaluates split-pipeline dependencies accurately including community MOSS fine-tunes", () => {
    const emptyModels: ModelRecord[] = [];
    expect(evaluateModelDependencies("illustrious", emptyModels).ready).toBe(true);
    expect(evaluateModelDependencies("anima", emptyModels).ready).toBe(false);
    expect(evaluateModelDependencies("krea2", emptyModels).ready).toBe(false);
    expect(evaluateModelDependencies("moss_image", emptyModels).ready).toBe(false);
    expect(evaluateModelDependencies("z_image", emptyModels).ready).toBe(false);

    const installed = [
      makeModel("anima\\2.9V8.safetensors", "diffusion_model", "anima", 5.4 * GIB),
      makeModel("qwen_3_06b_base.safetensors", "text_encoder", "anima", 1.1 * GIB),
      makeModel("qwen_image_vae.safetensors", "vae", "anima", 0.24 * GIB),
      makeModel("krea2\\lustify.safetensors", "checkpoint", "krea2", 11.9 * GIB),
      makeModel("qwen3vl_4b_fp8_scaled.safetensors", "text_encoder", "krea2", 4.9 * GIB),
      makeModel("ae.safetensors", "vae", "flux", 0.31 * GIB),
      makeModel("moss_image\\PornMaster_Moss_MIX_V2_int8_convrot.safetensors", "diffusion_model", "moss_image", 5.0 * GIB),
      makeModel("qwen3.5_9b_w4a8_gptq.safetensors", "text_encoder", "unknown", 6.8 * GIB),
      makeModel("flux2-vae_small.safetensors", "vae", "moss_image", 0.23 * GIB),
      makeModel("qwen_3_4b.safetensors", "text_encoder", "z_image", 7.5 * GIB),
    ];

    expect(evaluateModelDependencies("anima", installed).ready).toBe(true);
    expect(evaluateModelDependencies("krea2", installed).ready).toBe(true);
    expect(evaluateModelDependencies("moss_image", installed).ready).toBe(true);
    expect(isMossWorkflowReady(installed, "t2i_moss_image")).toBe(true);
    expect(evaluateModelDependencies("z_image", installed).ready).toBe(true);
    // Edit workflow still flags missing MOSS Edit LoRA.
    expect(evaluateModelDependencies("moss_image", installed, "i2i_moss_image_edit").ready).toBe(false);
  });

  it("classifies hardware VRAM fit across 8/12/16/24 GB GPUs", () => {
    const fit16Optimal = evaluateHardwareFit({
      sizeBytes: 6.5 * GIB,
      architecture: "illustrious",
      hardware: makeGpu(16376),
    });
    expect(fit16Optimal.level).toBe("optimal");

    const fit8Tight = evaluateHardwareFit({
      sizeBytes: 6.5 * GIB,
      architecture: "illustrious",
      hardware: makeGpu(8192),
    });
    expect(fit8Tight.level).toBe("offload");
    expect(fit8Tight.recommendedProfile).toBe("eco");

    const fit12Tight = evaluateHardwareFit({
      sizeBytes: 6.5 * GIB,
      architecture: "sdxl",
      hardware: makeGpu(12288),
    });
    expect(["optimal", "tight"]).toContain(fit12Tight.level);

    const fit24Krea = evaluateHardwareFit({
      sizeBytes: 12 * GIB,
      architecture: "krea2",
      hardware: makeGpu(24576),
    });
    expect(["optimal", "tight"]).toContain(fit24Krea.level);

    const noGpu = evaluateHardwareFit({
      sizeBytes: 6.5 * GIB,
      architecture: "sdxl",
      hardware: null,
    });
    expect(noGpu.level).toBe("unknown");
  });

  it("counts compatible LoRAs and base models honoring strict family rules", () => {
    const inventory = [
      makeModel("illustrious\\il1.safetensors", "checkpoint", "illustrious"),
      makeModel("anima\\a1.safetensors", "diffusion_model", "anima"),
      makeModel("loras\\il_a.safetensors", "lora", "illustrious"),
      makeModel("loras\\il_b.safetensors", "lora", "illustrious"),
      makeModel("loras\\sdxl_a.safetensors", "lora", "sdxl"),
      makeModel("loras\\pony_a.safetensors", "lora", "pony"),
      makeModel("loras\\anima_a.safetensors", "lora", "anima"),
    ];

    expect(countCompatibleLorasForModel(inventory[0]!, inventory)).toEqual({
      exact: 2,
      crossPaired: 1,
      total: 3,
    });
    expect(countCompatibleLorasForModel(inventory[1]!, inventory)).toEqual({
      exact: 1,
      crossPaired: 0,
      total: 1,
    });
    expect(countCompatibleBaseModelsForLora("illustrious", inventory)).toEqual({
      exact: 1,
      crossPaired: 0,
      total: 1,
    });
    expect(countCompatibleBaseModelsForLora("pony", inventory)).toEqual({
      exact: 0,
      crossPaired: 0,
      total: 0,
    });
  });

  it("exposes capabilities and preset summaries", () => {
    expect(getArchitectureCapabilities("moss_image").fixedImg2ImgDenoise).toBe(1.0);
    expect(getArchitectureCapabilities("illustrious").maxLoras).toBe(10);
    const preset = summarizeModelPreset(makeModel("anima\\2.9V8.safetensors", "diffusion_model", "anima"));
    expect(preset?.label).toContain("32s");
    expect(summarizeModelPreset(makeModel("loras\\x.safetensors", "lora", "anima"))).toBeNull();
  });
});
