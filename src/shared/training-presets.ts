import type { CharacterTrainingConfig } from "./types";

export interface TrainingHardwarePreset {
  id: "vram_8" | "vram_12" | "vram_16" | "vram_24";
  label: string;
  targetVramGB: number;
  summary: string;
  rank: number;
  alpha: number;
  resolution: number;
  batchSize: number;
  gradientAccumulationSteps: number;
  gradientCheckpointing: boolean;
  precision: "fp16" | "bf16" | "fp32";
  learningRate: number;
  epochs: number;
  repeats: number;
  saveEveryNEpochs: number;
}

export const TRAINING_HARDWARE_PRESETS: TrainingHardwarePreset[] = [
  {
    id: "vram_8",
    label: "8 GB Safe",
    targetVramGB: 8,
    summary: "Compact 512px LoRA with gradient checkpointing and accumulation.",
    rank: 8,
    alpha: 8,
    resolution: 512,
    batchSize: 1,
    gradientAccumulationSteps: 4,
    gradientCheckpointing: true,
    precision: "fp16",
    learningRate: 1e-4,
    epochs: 8,
    repeats: 4,
    saveEveryNEpochs: 2,
  },
  {
    id: "vram_12",
    label: "12 GB Balanced",
    targetVramGB: 12,
    summary: "768px training tuned for RTX 3060/4070-class GPUs.",
    rank: 16,
    alpha: 16,
    resolution: 768,
    batchSize: 1,
    gradientAccumulationSteps: 2,
    gradientCheckpointing: true,
    precision: "bf16",
    learningRate: 1e-4,
    epochs: 10,
    repeats: 4,
    saveEveryNEpochs: 2,
  },
  {
    id: "vram_16",
    label: "16 GB Studio",
    targetVramGB: 16,
    summary: "Recommended for RTX 4070 Ti SUPER — native 1024px bf16 stability.",
    rank: 16,
    alpha: 16,
    resolution: 1024,
    batchSize: 1,
    gradientAccumulationSteps: 1,
    gradientCheckpointing: true,
    precision: "bf16",
    learningRate: 1e-4,
    epochs: 10,
    repeats: 4,
    saveEveryNEpochs: 2,
  },
  {
    id: "vram_24",
    label: "24 GB High Detail",
    targetVramGB: 24,
    summary: "Rank 32 at 1024px with batch size 2 for rich style/likeness fidelity.",
    rank: 32,
    alpha: 16,
    resolution: 1024,
    batchSize: 2,
    gradientAccumulationSteps: 1,
    gradientCheckpointing: false,
    precision: "bf16",
    learningRate: 8e-5,
    epochs: 12,
    repeats: 4,
    saveEveryNEpochs: 2,
  },
];

export function recommendTrainingPresetId(vramTotalMB: number): TrainingHardwarePreset["id"] {
  const gb = vramTotalMB / 1024;
  if (gb >= 22) return "vram_24";
  if (gb >= 14.5) return "vram_16";
  if (gb >= 10.5) return "vram_12";
  return "vram_8";
}

export function applyTrainingPreset(
  current: CharacterTrainingConfig,
  presetId: TrainingHardwarePreset["id"]
): CharacterTrainingConfig {
  const preset =
    TRAINING_HARDWARE_PRESETS.find((item) => item.id === presetId) ??
    TRAINING_HARDWARE_PRESETS[2]!;
  return {
    ...current,
    rank: preset.rank,
    alpha: preset.alpha,
    resolution: preset.resolution,
    batchSize: preset.batchSize,
    gradientAccumulationSteps: preset.gradientAccumulationSteps,
    gradientCheckpointing: preset.gradientCheckpointing,
    precision: preset.precision,
    learningRate: preset.learningRate,
    epochs: preset.epochs,
    repeats: preset.repeats,
    saveEveryNEpochs: preset.saveEveryNEpochs,
  };
}

export function isRiskyFp16CheckpointName(fileNameOrPath: string): boolean {
  const lower = fileNameOrPath.toLowerCase();
  return lower.includes(".fp16.") || lower.includes("_fp16") || lower.includes("-fp16");
}

export function cleanCaptionTags(caption: string): string {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const part of caption.split(",")) {
    const trimmed = part.trim();
    if (!trimmed) continue;
    const key = trimmed.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(trimmed);
  }
  return out.join(", ");
}

export function ensureTriggerInCaption(caption: string, triggerToken: string): string {
  const trigger = triggerToken.trim();
  const cleaned = cleanCaptionTags(caption);
  if (!trigger) return cleaned;
  const parts = cleaned ? cleaned.split(",").map((p) => p.trim()) : [];
  if (parts.some((p) => p.toLowerCase() === trigger.toLowerCase())) return cleaned;
  return parts.length > 0 ? `${trigger}, ${cleaned}` : trigger;
}

export interface AnimaCharacterTrainingPreset {
  id: "anima_character_validated";
  label: string;
  baseModelFamily: "anima";
  recommendedBaseModel: string;
  summary: string;
  rank: number;
  alpha: number;
  learningRate: number;
  llmAdapterLr: number;
  trainLlmAdapter: boolean;
  epochs: number;
  repeats: number;
  batchSize: number;
  gradientAccumulationSteps: number;
  gradientCheckpointing: boolean;
  resolution: number;
  precision: "bf16";
  optimizerType: "AdamW8bit";
  lrScheduler: "cosine";
  lrWarmupSteps: number;
  timestepSampling: "sigmoid";
  discreteFlowShift: number;
  saveEveryNEpochs: number;
  recommendedStrengthMin: number;
  recommendedStrengthMax: number;
}

/** Validated Kuroha baseline configuration for 28-block Anima character LoRAs (~8.5 GiB peak VRAM on RTX 4070 Ti SUPER). */
export const ANIMA_CHARACTER_PRESET: AnimaCharacterTrainingPreset = {
  id: "anima_character_validated",
  label: "Anima Character (Validated)",
  baseModelFamily: "anima",
  recommendedBaseModel: "anima-aesthetic-v1.1.safetensors",
  summary: "Validated 28-block DiT + llm_adapter baseline (auto-remaps to 40b/52b).",
  rank: 32,
  alpha: 16,
  learningRate: 1e-4,
  llmAdapterLr: 5e-5,
  trainLlmAdapter: true,
  epochs: 24,
  repeats: 2,
  batchSize: 1,
  gradientAccumulationSteps: 2,
  gradientCheckpointing: true,
  resolution: 1024,
  precision: "bf16",
  optimizerType: "AdamW8bit",
  lrScheduler: "cosine",
  lrWarmupSteps: 40,
  timestepSampling: "sigmoid",
  discreteFlowShift: 1.0,
  saveEveryNEpochs: 4,
  recommendedStrengthMin: 0.75,
  recommendedStrengthMax: 0.9,
};

export function recommendAnimaBlocksToSwap(vramTotalMB?: number): number {
  const mb = vramTotalMB ?? 16384;
  if (mb >= 14500) return 0;
  if (mb >= 11500) return 8;
  return 16;
}

export function applyAnimaCharacterPreset(
  current: CharacterTrainingConfig,
  vramTotalMB?: number
): CharacterTrainingConfig {
  return {
    ...current,
    baseModelFamily: ANIMA_CHARACTER_PRESET.baseModelFamily,
    rank: ANIMA_CHARACTER_PRESET.rank,
    alpha: ANIMA_CHARACTER_PRESET.alpha,
    learningRate: ANIMA_CHARACTER_PRESET.learningRate,
    llmAdapterLr: ANIMA_CHARACTER_PRESET.llmAdapterLr,
    trainLlmAdapter: ANIMA_CHARACTER_PRESET.trainLlmAdapter,
    epochs: ANIMA_CHARACTER_PRESET.epochs,
    repeats: ANIMA_CHARACTER_PRESET.repeats,
    batchSize: ANIMA_CHARACTER_PRESET.batchSize,
    gradientAccumulationSteps: ANIMA_CHARACTER_PRESET.gradientAccumulationSteps,
    gradientCheckpointing: ANIMA_CHARACTER_PRESET.gradientCheckpointing,
    resolution: ANIMA_CHARACTER_PRESET.resolution,
    precision: ANIMA_CHARACTER_PRESET.precision,
    optimizerType: ANIMA_CHARACTER_PRESET.optimizerType,
    lrScheduler: ANIMA_CHARACTER_PRESET.lrScheduler,
    lrWarmupSteps: ANIMA_CHARACTER_PRESET.lrWarmupSteps,
    timestepSampling: ANIMA_CHARACTER_PRESET.timestepSampling,
    discreteFlowShift: ANIMA_CHARACTER_PRESET.discreteFlowShift,
    saveEveryNEpochs: ANIMA_CHARACTER_PRESET.saveEveryNEpochs,
    blocksToSwap: recommendAnimaBlocksToSwap(vramTotalMB),
  };
}

export interface TrainingDatasetValidationSummary {
  valid: boolean;
  selectedCount: number;
  emptyCaptionCount: number;
  missingTriggerCount: number;
  lowResCount: number;
  nonMultiple16Count: number;
  blockers: string[];
  warnings: string[];
}

export function validateTrainingDatasetItems(
  items: Array<{
    filePath?: string;
    caption?: string;
    width?: number | null;
    height?: number | null;
    selected?: boolean;
  }>,
  triggerToken: string,
  baseModelFamily: string
): TrainingDatasetValidationSummary {
  const active = items.filter((item) => item.selected !== false);
  const selectedCount = active.length;
  const isAnima = baseModelFamily.toLowerCase() === "anima";
  const trigger = triggerToken.trim().toLowerCase();

  let emptyCaptionCount = 0;
  let missingTriggerCount = 0;
  let lowResCount = 0;
  let nonMultiple16Count = 0;

  for (const item of active) {
    const caption = (item.caption ?? "").trim();
    if (!caption) {
      emptyCaptionCount += 1;
      if (trigger) missingTriggerCount += 1;
    } else if (trigger && !caption.toLowerCase().includes(trigger)) {
      missingTriggerCount += 1;
    }
    const w = typeof item.width === "number" ? item.width : null;
    const h = typeof item.height === "number" ? item.height : null;
    if (w !== null && h !== null && w > 0 && h > 0) {
      if (Math.min(w, h) < 512) lowResCount += 1;
      if (isAnima && (w % 16 !== 0 || h % 16 !== 0)) nonMultiple16Count += 1;
    }
  }

  const blockers: string[] = [];
  const warnings: string[] = [];

  if (selectedCount < 2) {
    blockers.push(`Need at least 2 approved images (currently ${selectedCount}).`);
  } else if (isAnima && selectedCount < 12) {
    warnings.push(
      `Only ${selectedCount} images selected; 12–50 diverse images give stronger Anima likeness and outfit independence.`
    );
  } else if (!isAnima && selectedCount < 6) {
    warnings.push(
      `Only ${selectedCount} images selected; 6–15 diverse images are recommended.`
    );
  }

  if (selectedCount > 0 && emptyCaptionCount === selectedCount && !trigger) {
    blockers.push("All captions are empty and no trigger token is set.");
  } else if (emptyCaptionCount > 0) {
    warnings.push(`${emptyCaptionCount} image(s) have empty captions.`);
  }

  if (trigger && missingTriggerCount > 0) {
    warnings.push(
      `${missingTriggerCount} caption(s) do not contain "${triggerToken.trim()}". Place the trigger first for keep_tokens = 1.`
    );
  }

  if (lowResCount > 0) {
    warnings.push(
      `${lowResCount} image(s) have a shortest side below 512px (1024×1024 or 1024×1536 recommended).`
    );
  }

  if (isAnima && nonMultiple16Count > 0) {
    warnings.push(
      `${nonMultiple16Count} image(s) are not multiples of 16px; Anima bucket_reso_steps=16 will crop/fit automatically.`
    );
  }

  return {
    valid: blockers.length === 0,
    selectedCount,
    emptyCaptionCount,
    missingTriggerCount,
    lowResCount,
    nonMultiple16Count,
    blockers,
    warnings,
  };
}

export function bulkReplaceCaptionText(
  caption: string,
  search: string,
  replaceWith: string
): string {
  const needle = search.trim();
  if (!needle) return cleanCaptionTags(caption);
  return cleanCaptionTags(caption.split(needle).join(replaceWith.trim()));
}
