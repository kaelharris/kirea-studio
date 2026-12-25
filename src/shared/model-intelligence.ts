import {
  ARCHITECTURE_LABELS,
  evaluateLoraCompatibility,
  getEffectiveArchitecture,
  isGenerationSupportedArchitecture,
} from "./model-utils";
import { resolveModelSamplingProfile } from "./model-presets";
import { detectModelVariant } from "./sampling-profiles";
import type {
  GpuStats,
  ModelArchitecture,
  ModelCategory,
  ModelRecord,
  ResourceProfile,
} from "./types";

export interface ArchitectureCapabilities {
  architecture: ModelArchitecture;
  label: string;
  splitPipeline: boolean;
  supportedModes: Array<"txt2img" | "img2img" | "inpaint" | "outpaint" | "upscale">;
  maxLoras: number;
  nativeDim: number;
  dimStep: number;
  fixedImg2ImgDenoise: number | null;
  summary: string;
}

const CAPABILITIES: Record<ModelArchitecture, ArchitectureCapabilities> = {
  sd15: {
    architecture: "sd15",
    label: ARCHITECTURE_LABELS.sd15,
    splitPipeline: false,
    supportedModes: ["txt2img", "img2img", "inpaint", "outpaint", "upscale"],
    maxLoras: 4,
    nativeDim: 512,
    dimStep: 8,
    fixedImg2ImgDenoise: null,
    summary: "Single-file checkpoint · 512–768 px · up to 4 LoRAs",
  },
  sdxl: {
    architecture: "sdxl",
    label: ARCHITECTURE_LABELS.sdxl,
    splitPipeline: false,
    supportedModes: ["txt2img", "img2img", "inpaint", "outpaint", "upscale"],
    maxLoras: 4,
    nativeDim: 1024,
    dimStep: 8,
    fixedImg2ImgDenoise: null,
    summary: "Single-file checkpoint · 1024 px · up to 4 LoRAs",
  },
  illustrious: {
    architecture: "illustrious",
    label: ARCHITECTURE_LABELS.illustrious,
    splitPipeline: false,
    supportedModes: ["txt2img", "img2img", "inpaint", "outpaint", "upscale"],
    maxLoras: 10,
    nativeDim: 1024,
    dimStep: 8,
    fixedImg2ImgDenoise: null,
    summary: "SDXL-derived anime · 1024 px · up to 10 LoRAs",
  },
  pony: {
    architecture: "pony",
    label: ARCHITECTURE_LABELS.pony,
    splitPipeline: false,
    supportedModes: ["txt2img", "img2img", "inpaint", "outpaint", "upscale"],
    maxLoras: 4,
    nativeDim: 1024,
    dimStep: 8,
    fixedImg2ImgDenoise: null,
    summary: "Pony score-tag checkpoint · 1024 px · Pony LoRAs only",
  },
  anima: {
    architecture: "anima",
    label: ARCHITECTURE_LABELS.anima,
    splitPipeline: true,
    supportedModes: ["txt2img", "img2img"],
    maxLoras: 4,
    nativeDim: 1024,
    dimStep: 16,
    fixedImg2ImgDenoise: null,
    summary: "Split DiT · Qwen3-0.6B + qwen_image_vae · 1024 px",
  },
  krea2: {
    architecture: "krea2",
    label: ARCHITECTURE_LABELS.krea2,
    splitPipeline: true,
    supportedModes: ["txt2img", "img2img"],
    maxLoras: 4,
    nativeDim: 1024,
    dimStep: 16,
    fixedImg2ImgDenoise: null,
    summary: "Split pipeline · Qwen3-VL-4B + AE VAE · 1024 px",
  },
  moss_image: {
    architecture: "moss_image",
    label: ARCHITECTURE_LABELS.moss_image,
    splitPipeline: true,
    supportedModes: ["txt2img", "img2img"],
    maxLoras: 8,
    nativeDim: 1024,
    dimStep: 16,
    fixedImg2ImgDenoise: 1.0,
    summary: "Split pipeline · Qwen3.5-9B + FLUX.2 small VAE · edit denoise 1.0",
  },
  z_image: {
    architecture: "z_image",
    label: ARCHITECTURE_LABELS.z_image,
    splitPipeline: true,
    supportedModes: ["txt2img"],
    maxLoras: 2,
    nativeDim: 1024,
    dimStep: 16,
    fixedImg2ImgDenoise: null,
    summary: "Turbo split DiT · Qwen3-4B + AE VAE · 4–8 steps",
  },
  flux: {
    architecture: "flux",
    label: ARCHITECTURE_LABELS.flux,
    splitPipeline: true,
    supportedModes: [],
    maxLoras: 0,
    nativeDim: 1024,
    dimStep: 16,
    fixedImg2ImgDenoise: null,
    summary: "Catalog/preview only — no shipped image workflow yet",
  },
  ltx_video: {
    architecture: "ltx_video",
    label: ARCHITECTURE_LABELS.ltx_video,
    splitPipeline: true,
    supportedModes: [],
    maxLoras: 0,
    nativeDim: 768,
    dimStep: 32,
    fixedImg2ImgDenoise: null,
    summary: "Video model — open in Motion workspace",
  },
  wan_video: {
    architecture: "wan_video",
    label: ARCHITECTURE_LABELS.wan_video,
    splitPipeline: true,
    supportedModes: [],
    maxLoras: 0,
    nativeDim: 832,
    dimStep: 16,
    fixedImg2ImgDenoise: null,
    summary: "Video model — open in Motion workspace",
  },
  unknown: {
    architecture: "unknown",
    label: ARCHITECTURE_LABELS.unknown,
    splitPipeline: false,
    supportedModes: ["txt2img", "img2img"],
    maxLoras: 4,
    nativeDim: 1024,
    dimStep: 8,
    fixedImg2ImgDenoise: null,
    summary: "Unknown architecture — manual workflow override allowed",
  },
};

export function getArchitectureCapabilities(
  arch: ModelArchitecture
): ArchitectureCapabilities {
  return CAPABILITIES[arch] ?? CAPABILITIES.unknown;
}

const CREATE_DIFFUSION_ARCHS = new Set<ModelArchitecture>([
  "z_image",
  "anima",
  "moss_image",
  "krea2",
]);

/** Single source of truth for whether a vault model can be launched into Create. */
export function canUseModelInCreate(
  model: Pick<ModelRecord, "installed" | "category" | "architecture" | "metadata">
): boolean {
  if (!model.installed) return false;
  const arch = model.metadata?.architectureOverride ?? model.architecture;
  if (!isGenerationSupportedArchitecture(arch)) return false;
  if (model.category === "checkpoint" || model.category === "upscale") {
    return true;
  }
  return model.category === "diffusion_model" && CREATE_DIFFUSION_ARCHS.has(arch);
}

export interface DependencyCheckItem {
  id: string;
  label: string;
  category: ModelCategory;
  required: boolean;
  installedName?: string;
  hint: string;
}

export interface ModelDependencyStatus {
  ready: boolean;
  splitPipeline: boolean;
  present: DependencyCheckItem[];
  missing: DependencyCheckItem[];
  summary: string;
  catalogHint?: string;
}

function modelText(model: ModelRecord): string {
  return `${model.name} ${model.relativePath}`.replace(/\\/g, "/").toLowerCase();
}

function findInstalled(
  models: ModelRecord[],
  category: ModelCategory,
  predicate: (lower: string) => boolean
): ModelRecord | undefined {
  return models.find(
    (m) => m.installed && m.category === category && predicate(modelText(m))
  );
}

const matchQwen35NineB = (v: string): boolean =>
  v.includes("qwen3.5_9b") ||
  v.includes("qwen3.5-9b") ||
  v.includes("qwen3_5_9b") ||
  v.includes("qwen35_9b");

const matchFlux2SmallVae = (v: string): boolean =>
  v.includes("flux2-vae_small") ||
  v.includes("flux2_vae_small") ||
  v.includes("flux2-vae-small");

const matchQwen3VL4B = (v: string): boolean =>
  v.includes("qwen3vl_4b") || v.includes("qwen3_vl_4b") || v.includes("qwen3-vl-4b");

/** Matches the exact component resolution used in `src-tauri/src/workflow_graph.rs`. */
export function evaluateModelDependencies(
  arch: ModelArchitecture,
  models: ModelRecord[],
  workflowId?: string
): ModelDependencyStatus {
  const present: DependencyCheckItem[] = [];
  const missing: DependencyCheckItem[] = [];

  const pushCheck = (
    id: string,
    label: string,
    category: ModelCategory,
    required: boolean,
    hint: string,
    match: ModelRecord | undefined
  ) => {
    const item: DependencyCheckItem = {
      id,
      label,
      category,
      required,
      installedName: match?.name,
      hint,
    };
    if (match) present.push(item);
    else if (required) missing.push(item);
  };

  if (arch === "anima") {
    pushCheck(
      "anima-encoder",
      "Qwen3-0.6B text encoder",
      "text_encoder",
      true,
      "qwen_3_06b_base.safetensors",
      findInstalled(models, "text_encoder", (v) => v.includes("qwen_3_06b"))
    );
    pushCheck(
      "anima-vae",
      "Qwen Image VAE",
      "vae",
      true,
      "qwen_image_vae.safetensors",
      findInstalled(models, "vae", (v) => v.includes("qwen_image_vae"))
    );
    return {
      ready: missing.length === 0,
      splitPipeline: true,
      present,
      missing,
      summary:
        missing.length === 0
          ? "All Anima dependencies ready"
          : `Missing: ${missing.map((m) => m.label).join(", ")}`,
      catalogHint: missing.length > 0 ? "Install in Model Hub → Discover / Catalog" : undefined,
    };
  }

  if (arch === "krea2") {
    pushCheck(
      "krea2-encoder",
      "Qwen3-VL-4B text encoder",
      "text_encoder",
      true,
      "qwen3vl_4b_fp8_scaled.safetensors",
      findInstalled(models, "text_encoder", matchQwen3VL4B)
    );
    pushCheck(
      "krea2-vae",
      "AE VAE",
      "vae",
      true,
      "ae.safetensors",
      findInstalled(models, "vae", (v) => v.includes("ae"))
    );
    return {
      ready: missing.length === 0,
      splitPipeline: true,
      present,
      missing,
      summary:
        missing.length === 0
          ? "All Krea 2 dependencies ready"
          : `Missing: ${missing.map((m) => m.label).join(", ")}`,
      catalogHint: missing.length > 0 ? "Install in Model Hub → Discover / Catalog" : undefined,
    };
  }

  if (arch === "moss_image") {
    pushCheck(
      "moss-encoder",
      "Qwen3.5-9B text encoder",
      "text_encoder",
      true,
      "qwen3.5_9b_w4a8_gptq.safetensors",
      findInstalled(models, "text_encoder", matchQwen35NineB)
    );
    pushCheck(
      "moss-vae",
      "FLUX.2 small VAE",
      "vae",
      true,
      "flux2-vae_small.safetensors",
      findInstalled(models, "vae", matchFlux2SmallVae)
    );
    if (workflowId === "i2i_moss_image_edit") {
      pushCheck(
        "moss-edit-lora",
        "MOSS Edit LoRA",
        "lora",
        true,
        "moss_image_edit_lora_rank_64_bf16.safetensors",
        findInstalled(models, "lora", (v) => v.includes("moss") && v.includes("edit"))
      );
    } else if (
      workflowId === "i2i_moss_image_color_control" ||
      workflowId === "i2i_moss_image_depth_control"
    ) {
      pushCheck(
        "moss-control-lora",
        "MOSS Color/Depth Control LoRA",
        "lora",
        true,
        "moss_image_color_depth_control.safetensors",
        findInstalled(
          models,
          "lora",
          (v) => v.includes("moss") && (v.includes("control") || (v.includes("color") && v.includes("depth")))
        )
      );
    }
    return {
      ready: missing.length === 0,
      splitPipeline: true,
      present,
      missing,
      summary:
        missing.length === 0
          ? "All MOSS-Image dependencies ready"
          : `Missing: ${missing.map((m) => m.label).join(", ")}`,
      catalogHint: missing.length > 0 ? "Install in Model Hub → Curated Catalog" : undefined,
    };
  }

  if (arch === "z_image") {
    pushCheck(
      "z-encoder",
      "Qwen3-4B text encoder",
      "text_encoder",
      true,
      "qwen_3_4b.safetensors",
      findInstalled(models, "text_encoder", (v) => v.includes("qwen_3_4b"))
    );
    pushCheck(
      "z-vae",
      "AE VAE",
      "vae",
      true,
      "ae.safetensors",
      findInstalled(models, "vae", (v) => v.includes("ae"))
    );
    return {
      ready: missing.length === 0,
      splitPipeline: true,
      present,
      missing,
      summary:
        missing.length === 0
          ? "All Z-Image dependencies ready"
          : `Missing: ${missing.map((m) => m.label).join(", ")}`,
      catalogHint: missing.length > 0 ? "Install in Model Hub → Discover / Catalog" : undefined,
    };
  }

  if (arch === "flux") {
    return {
      ready: false,
      splitPipeline: true,
      present,
      missing: [
        {
          id: "flux-workflow",
          label: "Flux image workflow",
          category: "checkpoint",
          required: true,
          hint: "No shipped image workflow yet",
        },
      ],
      summary: "No shipped image workflow yet",
    };
  }

  if (arch === "ltx_video" || arch === "wan_video") {
    return {
      ready: false,
      splitPipeline: true,
      present,
      missing: [
        {
          id: "video-workspace",
          label: "Motion video workspace",
          category: "diffusion_model",
          required: true,
          hint: "Use Motion workspace for video models",
        },
      ],
      summary: "Video model — open in Motion workspace",
    };
  }

  // Single-file checkpoints (SD1.5, SDXL, Illustrious, Pony, unknown) embed CLIP + VAE.
  const optVae =
    arch === "sd15"
      ? findInstalled(models, "vae", (v) => v.includes("vae-ft-mse") || v.includes("kl-f8"))
      : arch === "sdxl" || arch === "illustrious" || arch === "pony"
        ? findInstalled(models, "vae", (v) => v.includes("sdxl_vae") || v.includes("pppanimix"))
        : undefined;
  if (optVae) {
    present.push({
      id: "optional-vae",
      label: "Optional external VAE",
      category: "vae",
      required: false,
      installedName: optVae.name,
      hint: "Embedded VAE used automatically if unset",
    });
  }
  return {
    ready: true,
    splitPipeline: false,
    present,
    missing: [],
    summary: "Embedded CLIP & VAE — ready",
  };
}

export type HardwareFitLevel =
  | "optimal"
  | "tight"
  | "offload"
  | "insufficient"
  | "unknown";

export interface HardwareFitAssessment {
  level: HardwareFitLevel;
  tone: "success" | "warning" | "danger" | "neutral";
  estimatedVramGB: number;
  vramTotalGB: number;
  recommendedProfile: ResourceProfile;
  label: string;
  detail: string;
}

const DEFAULT_WEIGHT_GB: Partial<Record<ModelArchitecture, number>> = {
  sd15: 2.1,
  sdxl: 6.5,
  illustrious: 6.5,
  pony: 6.5,
  anima: 4.5,
  moss_image: 5.0,
  krea2: 12.0,
  z_image: 6.0,
  flux: 12.0,
  wan_video: 10.0,
  ltx_video: 6.0,
};

const SPLIT_DEP_GB: Partial<Record<ModelArchitecture, number>> = {
  anima: 1.35,
  krea2: 5.2,
  moss_image: 7.1,
  z_image: 7.8,
  flux: 9.4,
};

const GIB = 1024 ** 3;

export function evaluateHardwareFit(input: {
  sizeBytes: number;
  architecture: ModelArchitecture;
  models?: ModelRecord[];
  hardware: GpuStats | null;
  resourceProfile?: ResourceProfile | null;
}): HardwareFitAssessment {
  const { sizeBytes, architecture, models, hardware } = input;
  const baseGB =
    sizeBytes > 0 ? sizeBytes / GIB : (DEFAULT_WEIGHT_GB[architecture] ?? 6.0);

  let depGB = SPLIT_DEP_GB[architecture] ?? 0;
  if (models && depGB > 0) {
    // Prefer real scanned dependency file sizes when present locally.
    const status = evaluateModelDependencies(architecture, models);
    if (status.present.length > 0 && status.missing.length === 0) {
      let measured = 0;
      for (const item of status.present) {
        if (!item.required || !item.installedName) continue;
        const found = models.find(
          (m) => m.installed && m.category === item.category && m.name === item.installedName
        );
        if (found && found.sizeBytes > 0) measured += found.sizeBytes / GIB;
      }
      if (measured > 0) depGB = measured;
    }
  }

  const overheadGB = 1.8;
  const estimatedVramGB = Math.round((baseGB + depGB + overheadGB) * 10) / 10;

  if (!hardware || !hardware.available || hardware.vramTotalMB <= 0) {
    return {
      level: "unknown",
      tone: "neutral",
      estimatedVramGB,
      vramTotalGB: 0,
      recommendedProfile: "adaptive",
      label: `~${estimatedVramGB.toFixed(1)} GB est.`,
      detail: "No NVIDIA GPU detected to compare VRAM headroom.",
    };
  }

  const vramTotalGB = Math.round((hardware.vramTotalMB / 1024) * 10) / 10;
  const vramFreeGB =
    hardware.vramFreeMB > 0
      ? Math.round((hardware.vramFreeMB / 1024) * 10) / 10
      : vramTotalGB;
  if (hardware.externalVramWarning) {
    return {
      level: vramFreeGB < 3.5 ? "insufficient" : "offload",
      tone: vramFreeGB < 3.5 ? "danger" : "warning",
      estimatedVramGB,
      vramTotalGB,
      recommendedProfile: "eco",
      label: `${vramFreeGB.toFixed(1)} GB free · GPU busy`,
      detail: hardware.externalVramWarning,
    };
  }
  if (hardware.vramFreeMB > 0 && estimatedVramGB > vramFreeGB + 1.0) {
    return {
      level: vramFreeGB < 3.5 ? "insufficient" : "offload",
      tone: vramFreeGB < 3.5 ? "danger" : "warning",
      estimatedVramGB,
      vramTotalGB,
      recommendedProfile: "eco",
      label: `~${estimatedVramGB.toFixed(1)} GB est. · ${vramFreeGB.toFixed(1)} GB free`,
      detail: `Only ${vramFreeGB.toFixed(1)} GB VRAM is currently free of ${vramTotalGB.toFixed(1)} GB; expect offloading or OOM.`,
    };
  }
  if (estimatedVramGB <= vramTotalGB * 0.78) {
    const recommendedProfile: ResourceProfile =
      vramTotalGB >= 15.5 && estimatedVramGB <= 11.0 ? "performance" : "adaptive";
    return {
      level: "optimal",
      tone: "success",
      estimatedVramGB,
      vramTotalGB,
      recommendedProfile,
      label: `~${estimatedVramGB.toFixed(1)} GB · Optimal`,
      detail: `Fits comfortably within ${vramTotalGB.toFixed(1)} GB VRAM.`,
    };
  }
  if (estimatedVramGB <= vramTotalGB * 0.96) {
    return {
      level: "tight",
      tone: "warning",
      estimatedVramGB,
      vramTotalGB,
      recommendedProfile: "adaptive",
      label: `~${estimatedVramGB.toFixed(1)} GB · Tight`,
      detail: `Near ${vramTotalGB.toFixed(1)} GB VRAM ceiling; Adaptive keeps reserve safely.`,
    };
  }
  if (estimatedVramGB <= vramTotalGB * 1.45) {
    return {
      level: "offload",
      tone: "warning",
      estimatedVramGB,
      vramTotalGB,
      recommendedProfile: "eco",
      label: `~${estimatedVramGB.toFixed(1)} GB · Offload`,
      detail: `Exceeds ${vramTotalGB.toFixed(1)} GB VRAM; Eco or Adaptive offloading recommended.`,
    };
  }
  return {
    level: "insufficient",
    tone: "danger",
    estimatedVramGB,
    vramTotalGB,
    recommendedProfile: "eco",
    label: `~${estimatedVramGB.toFixed(1)} GB · Heavy`,
    detail: `Substantially above ${vramTotalGB.toFixed(1)} GB VRAM; expect heavy system RAM offload.`,
  };
}

export interface CompatibilityCounts {
  exact: number;
  crossPaired: number;
  total: number;
}

export function countCompatibleLorasForModel(
  model: Pick<ModelRecord, "architecture" | "metadata">,
  allModels: ModelRecord[]
): CompatibilityCounts {
  const baseArch = getEffectiveArchitecture(model as ModelRecord);
  let exact = 0;
  let crossPaired = 0;
  for (const candidate of allModels) {
    if (!candidate.installed || candidate.category !== "lora") continue;
    const result = evaluateLoraCompatibility(getEffectiveArchitecture(candidate), baseArch);
    if (result.level === "compatible") exact += 1;
    else if (result.level === "cross-paired") crossPaired += 1;
  }
  return { exact, crossPaired, total: exact + crossPaired };
}

export function countCompatibleBaseModelsForLora(
  lora: Pick<ModelRecord, "architecture" | "metadata"> | ModelArchitecture,
  allModels: ModelRecord[]
): CompatibilityCounts {
  const loraArch =
    typeof lora === "string"
      ? lora
      : getEffectiveArchitecture(lora as ModelRecord);
  let exact = 0;
  let crossPaired = 0;
  for (const candidate of allModels) {
    if (!canUseModelInCreate(candidate)) continue;
    if (candidate.category === "upscale") continue;
    const result = evaluateLoraCompatibility(loraArch, getEffectiveArchitecture(candidate));
    if (result.level === "compatible") exact += 1;
    else if (result.level === "cross-paired") crossPaired += 1;
  }
  return { exact, crossPaired, total: exact + crossPaired };
}

export function summarizeModelPreset(
  model: Pick<ModelRecord, "relativePath" | "name" | "category" | "architecture" | "metadata">
): { label: string; presetName: string | null; hasPromptHints: boolean } | null {
  if (model.category !== "checkpoint" && model.category !== "diffusion_model") {
    return null;
  }
  const arch = model.metadata?.architectureOverride ?? model.architecture;
  if (!isGenerationSupportedArchitecture(arch)) return null;
  const profile = resolveModelSamplingProfile({
    modelPath: `${model.relativePath} ${model.name}`,
    family: arch,
    variant: detectModelVariant(model.relativePath),
    task: "txt2img",
  });
  const s = profile.sampling;
  const samplerShort = s.sampler.replace("_ancestral", " a").replace("_", " ");
  const shiftPart = s.modelShift != null ? ` · shift ${s.modelShift}` : "";
  const lower = `${model.relativePath} ${model.name}`.toLowerCase();
  const variantTag =
    arch === "anima"
      ? lower.includes("turbo")
        ? "Turbo · "
        : lower.includes("3.8b") || lower.includes("deltamix")
          ? "3.8B · "
          : lower.includes("2.9") || lower.includes("29b") || lower.includes("kaleido") || lower.includes("novacartoonam") || lower.includes("iroka")
            ? "2.9B · "
            : ""
      : "";
  return {
    label: `${variantTag}${samplerShort} · ${s.steps}s · CFG ${s.cfg}${shiftPart}`,
    presetName: profile.modelPreset?.name ?? null,
    hasPromptHints: Boolean(
      profile.modelPreset?.positivePrefix || profile.modelPreset?.negativePrompt
    ),
  };
}
