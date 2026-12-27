import { describe, expect, it } from "vitest";
import {
  ANIMA_CHARACTER_PRESET,
  TRAINING_HARDWARE_PRESETS,
  applyAnimaCharacterPreset,
  applyTrainingPreset,
  bulkReplaceCaptionText,
  cleanCaptionTags,
  ensureTriggerInCaption,
  isRiskyFp16CheckpointName,
  recommendAnimaBlocksToSwap,
  recommendTrainingPresetId,
  validateTrainingDatasetItems,
} from "../../src/shared/training-presets";
import type { CharacterTrainingConfig } from "../../src/shared/types";

const BASE_CONFIG: CharacterTrainingConfig = {
  baseModelFamily: "illustrious",
  baseCheckpointPath: "C:\\models\\NovaCartoonILV6.safetensors",
  triggerToken: "kirea_style",
  rank: 16,
  alpha: 16,
  learningRate: 1e-4,
  epochs: 10,
  batchSize: 1,
  resolution: 1024,
  precision: "bf16",
};

describe("training-presets", () => {
  it("recommends the matching VRAM preset across GPU tiers", () => {
    expect(recommendTrainingPresetId(8192)).toBe("vram_8");
    expect(recommendTrainingPresetId(12288)).toBe("vram_12");
    expect(recommendTrainingPresetId(16384)).toBe("vram_16");
    expect(recommendTrainingPresetId(24576)).toBe("vram_24");
  });

  it("applies hardware preset parameters without dropping base checkpoint or trigger", () => {
    const next = applyTrainingPreset(BASE_CONFIG, "vram_16");
    expect(next.precision).toBe("bf16");
    expect(next.resolution).toBe(1024);
    expect(next.baseCheckpointPath).toBe(BASE_CONFIG.baseCheckpointPath);
    expect(next.triggerToken).toBe(BASE_CONFIG.triggerToken);
    expect(TRAINING_HARDWARE_PRESETS.length).toBe(4);
  });

  it("detects risky fp16 base checkpoints for LoRA training", () => {
    expect(isRiskyFp16CheckpointName("flanime_v50f.fp16.safetensors")).toBe(true);
    expect(isRiskyFp16CheckpointName("model_fp16.safetensors")).toBe(true);
    expect(isRiskyFp16CheckpointName("NovaCartoonILV6.safetensors")).toBe(false);
  });

  it("cleans, prefixes triggers, and bulk-replaces captions cleanly", () => {
    expect(cleanCaptionTags(" 1girl, silver hair , 1girl,  , blue eyes ")).toBe(
      "1girl, silver hair, blue eyes"
    );
    expect(ensureTriggerInCaption("1girl, blue eyes", "kirea_style")).toBe(
      "kirea_style, 1girl, blue eyes"
    );
    expect(ensureTriggerInCaption("KIREA_STYLE, 1girl", "kirea_style")).toBe(
      "KIREA_STYLE, 1girl"
    );
    expect(bulkReplaceCaptionText("1girl, blue coat, solo", "blue coat", "crimson cloak")).toBe(
      "1girl, crimson cloak, solo"
    );
  });

  it("applies validated Anima character preset with VRAM-aware block swapping", () => {
    expect(ANIMA_CHARACTER_PRESET.rank).toBe(32);
    expect(ANIMA_CHARACTER_PRESET.alpha).toBe(16);
    expect(ANIMA_CHARACTER_PRESET.llmAdapterLr).toBe(5e-5);
    expect(ANIMA_CHARACTER_PRESET.epochs).toBe(24);
    expect(ANIMA_CHARACTER_PRESET.repeats).toBe(2);
    expect(ANIMA_CHARACTER_PRESET.precision).toBe("bf16");

    expect(recommendAnimaBlocksToSwap(16376)).toBe(0);
    expect(recommendAnimaBlocksToSwap(12288)).toBe(8);
    expect(recommendAnimaBlocksToSwap(8192)).toBe(16);

    const applied = applyAnimaCharacterPreset(
      {
        ...BASE_CONFIG,
        qwen3Path: "C:\\models\\text_encoders\\qwen_3_06b_base.safetensors",
        vaePath: "C:\\models\\vae\\qwen_image_vae.safetensors",
      },
      12288
    );
    expect(applied.baseModelFamily).toBe("anima");
    expect(applied.blocksToSwap).toBe(8);
    expect(applied.trainLlmAdapter).toBe(true);
    expect(applied.optimizerType).toBe("AdamW8bit");
    expect(applied.lrScheduler).toBe("cosine");
    expect(applied.lrWarmupSteps).toBe(40);
    expect(applied.saveEveryNEpochs).toBe(4);
    expect(applied.baseCheckpointPath).toBe(BASE_CONFIG.baseCheckpointPath);
    expect(applied.triggerToken).toBe(BASE_CONFIG.triggerToken);
    expect(applied.qwen3Path).toContain("qwen_3_06b_base");
  });

  it("validates dataset captions, trigger coverage, resolution, and Anima 16px alignment", () => {
    const empty = validateTrainingDatasetItems([{ caption: "", selected: true }], "", "anima");
    expect(empty.valid).toBe(false);
    expect(empty.blockers.length).toBeGreaterThanOrEqual(2);

    const partial = validateTrainingDatasetItems(
      [
        { caption: "kuroha, 1girl, solo", width: 1024, height: 1024, selected: true },
        { caption: "1girl, solo", width: 500, height: 1000, selected: true },
        { caption: "", width: 1024, height: 1536, selected: true },
        { caption: "ignored", width: 100, height: 100, selected: false },
      ],
      "kuroha",
      "anima"
    );
    expect(partial.valid).toBe(true);
    expect(partial.selectedCount).toBe(3);
    expect(partial.emptyCaptionCount).toBe(1);
    expect(partial.missingTriggerCount).toBe(2);
    expect(partial.lowResCount).toBe(1);
    expect(partial.nonMultiple16Count).toBe(1);
    expect(partial.warnings.length).toBeGreaterThanOrEqual(4);
  });
});
