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

export function bulkReplaceCaptionText(
  caption: string,
  search: string,
  replaceWith: string
): string {
  const needle = search.trim();
  if (!needle) return cleanCaptionTags(caption);
  return cleanCaptionTags(caption.split(needle).join(replaceWith.trim()));
}
