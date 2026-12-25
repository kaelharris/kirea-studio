import { ANIMA_DEFAULT_NEGATIVE } from "./workflow-templates";
import type { ModelSamplingProfile } from "./sampling-profiles";
import type {
  GenerationMode,
  GenerationRequest,
  LoraSelection,
  ModelArchitecture,
} from "./types";

export const GENERIC_DEFAULT_NEGATIVE =
  "blurry, lowres, watermark, artifacts, distorted anatomy";

export interface CheckpointSwitchInput {
  prevDraft: GenerationRequest;
  nextCheckpoint: string;
  prevArch: ModelArchitecture;
  nextArch: ModelArchitecture;
  prevProfile: ModelSamplingProfile;
  nextProfile: ModelSamplingProfile;
  nextWorkflowId: string;
  nextDims: { width: number; height: number };
  nextLoras: LoraSelection[];
  uiMode: "creative" | "advanced";
  keepManualOverridesAcrossModels: boolean;
  lastAutoNegative: string | null;
}

export interface CheckpointSwitchResult {
  patch: Partial<GenerationRequest>;
  appliedPreset: boolean;
  resetSamplingMode: boolean;
  negativeWasAutoApplied: boolean;
  nextAutoNegative: string | null;
}

function isTurboVariant(profile: ModelSamplingProfile): boolean {
  return (profile.modelVariant ?? "").toLowerCase() === "turbo";
}

function normalizeText(value: string | null | undefined): string {
  return (value ?? "").trim();
}

/**
 * Pure transition helper for switching checkpoints in Create.
 * Guarantees each model's dedicated preset applies cleanly with zero settings leakage,
 * while preserving user-typed custom negative prompts and optional Advanced-mode manual
 * overrides across same-architecture / same-variant checkpoints.
 */
export function computeCheckpointSwitchPatch(
  input: CheckpointSwitchInput
): CheckpointSwitchResult {
  const {
    prevDraft,
    nextCheckpoint,
    prevArch,
    nextArch,
    prevProfile,
    nextProfile,
    nextWorkflowId,
    nextDims,
    nextLoras,
    uiMode,
    keepManualOverridesAcrossModels,
    lastAutoNegative,
  } = input;

  const sameCheckpoint = prevDraft.checkpoint === nextCheckpoint;
  const sameFamilyAndVariant =
    nextArch === prevArch && isTurboVariant(nextProfile) === isTurboVariant(prevProfile);

  const shouldPreserveOverrides =
    sameCheckpoint ||
    (uiMode === "advanced" && keepManualOverridesAcrossModels && sameFamilyAndVariant);

  const locked = new Set(nextProfile.lockedParameters ?? []);
  const mode: GenerationMode = prevDraft.mode;

  const patch: Partial<GenerationRequest> = {
    checkpoint: nextCheckpoint,
    workflowId: nextWorkflowId,
    width: nextDims.width,
    height: nextDims.height,
    loras: nextLoras,
  };

  let appliedPreset = false;
  let resetSamplingMode = false;

  if (!shouldPreserveOverrides) {
    patch.steps = nextProfile.sampling.steps;
    patch.sampler = nextProfile.sampling.sampler;
    patch.scheduler = nextProfile.sampling.scheduler;
    patch.cfg = nextProfile.sampling.cfg;
    patch.modelShift = nextProfile.sampling.modelShift ?? null;
    patch.denoise =
      mode === "img2img"
        ? nextArch === "moss_image"
          ? 1.0
          : nextProfile.sampling.denoise ?? prevDraft.denoise
        : 1.0;
    appliedPreset = true;
    resetSamplingMode = true;
  } else {
    // Locked distilled parameters (e.g., Turbo CFG 1.0) are always enforced.
    if (locked.has("cfg")) {
      patch.cfg = nextProfile.sampling.cfg;
    }
    if (locked.has("steps")) {
      patch.steps = nextProfile.sampling.steps;
    }
    if (mode === "img2img" && nextArch === "moss_image") {
      patch.denoise = 1.0;
    }
  }

  // Negative prompt hygiene: update only empty/default/auto-applied negatives so user custom
  // negative prompts are never clobbered.
  const prevNeg = normalizeText(prevDraft.negativePrompt);
  const autoNegCandidates = new Set(
    [
      "",
      GENERIC_DEFAULT_NEGATIVE,
      ANIMA_DEFAULT_NEGATIVE,
      normalizeText(lastAutoNegative),
      normalizeText(prevProfile.modelPreset?.negativePrompt),
    ].filter((v) => v !== null && v !== undefined)
  );
  const isPrevAutoOrDefault = autoNegCandidates.has(prevNeg);

  let negativeWasAutoApplied = false;
  let nextAutoNegative: string | null = lastAutoNegative;

  if (!sameCheckpoint && isPrevAutoOrDefault) {
    const targetNeg =
      normalizeText(nextProfile.modelPreset?.negativePrompt) ||
      (nextArch === "anima" ? ANIMA_DEFAULT_NEGATIVE : GENERIC_DEFAULT_NEGATIVE);
    patch.negativePrompt = targetNeg;
    negativeWasAutoApplied = true;
    nextAutoNegative = targetNeg;
  } else if (!isPrevAutoOrDefault) {
    nextAutoNegative = null;
  }

  return {
    patch,
    appliedPreset,
    resetSamplingMode,
    negativeWasAutoApplied,
    nextAutoNegative,
  };
}
