import { describe, expect, it } from "vitest";
import {
  TRAINING_HARDWARE_PRESETS,
  applyTrainingPreset,
  bulkReplaceCaptionText,
  cleanCaptionTags,
  ensureTriggerInCaption,
  isRiskyFp16CheckpointName,
  recommendTrainingPresetId,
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
});
