import type { ModelRecord, WorkflowTemplate } from "./types";

export interface MotionQualityPreset {
  id: string;
  label: string;
  description: string;
  durationSeconds: number;
  steps: number;
  cfg: number;
  fps?: number;
  motionShift?: number;
  conditioningStrength?: number;
}

export interface MotionCameraPreset {
  id: string;
  label: string;
  promptHint: string;
  subtleHint: string;
  strongHint: string;
}

export interface VideoModelReadiness {
  ready: boolean;
  family: "wan21_t2v" | "ltx_video" | "ltx25_distilled";
  baseModels: ModelRecord[];
  missingCompanions: Array<{
    category: string;
    fileName: string;
    label: string;
    approxSizeGB: number;
  }>;
  presentCompanions: Array<{
    category: string;
    fileName: string;
    label: string;
  }>;
  summary: string;
}

export const MOTION_QUALITY_PRESETS: Record<
  "wan21_t2v" | "ltx_video" | "ltx25_distilled",
  MotionQualityPreset[]
> = {
  wan21_t2v: [
    {
      id: "wan_draft",
      label: "Fast Draft",
      description: "Quick motion blocking at 20 steps and 16 FPS.",
      durationSeconds: 2.0,
      steps: 20,
      cfg: 5.5,
      fps: 16,
      motionShift: 7.0,
    },
    {
      id: "wan_balanced",
      label: "Balanced",
      description: "Default Wan 2.1 pacing with stable subject coherence.",
      durationSeconds: 3.0,
      steps: 30,
      cfg: 6.0,
      fps: 16,
      motionShift: 8.0,
    },
    {
      id: "wan_cinematic",
      label: "Cinematic Motion",
      description: "Higher sampling shift and 36 steps for expressive camera sweeps.",
      durationSeconds: 4.0,
      steps: 36,
      cfg: 6.5,
      fps: 16,
      motionShift: 10.5,
    },
  ],
  ltx_video: [
    {
      id: "ltx_draft",
      label: "Fast Preview",
      description: "Rapid LTX iteration at 18 steps.",
      durationSeconds: 2.0,
      steps: 18,
      cfg: 3.0,
      fps: 24,
      conditioningStrength: 0.9,
    },
    {
      id: "ltx_balanced",
      label: "Balanced",
      description: "Crisp 24 FPS motion with faithful start-frame anchoring.",
      durationSeconds: 3.0,
      steps: 30,
      cfg: 3.0,
      fps: 24,
      conditioningStrength: 0.95,
    },
    {
      id: "ltx_expressive",
      label: "Expressive",
      description: "Looser start-frame lock for larger subject movement.",
      durationSeconds: 4.0,
      steps: 36,
      cfg: 3.5,
      fps: 24,
      conditioningStrength: 0.72,
    },
  ],
  ltx25_distilled: [
    {
      id: "ltx25_quick_2s",
      label: "Quick 2s",
      description: "Lightest 16 GB VRAM smoke render (49f, 8 distilled steps, CFG 1.0).",
      durationSeconds: 2.04,
      steps: 8,
      cfg: 1.0,
      fps: 24,
      conditioningStrength: 0.7,
    },
    {
      id: "ltx25_balanced_3s",
      label: "Balanced 3s",
      description: "73 frames at 24 FPS with synchronized audio (8 distilled steps, CFG 1.0).",
      durationSeconds: 3.04,
      steps: 8,
      cfg: 1.0,
      fps: 24,
      conditioningStrength: 0.8,
    },
    {
      id: "ltx25_long_5s",
      label: "Cinematic 5s",
      description: "121 frames at 24 FPS; best with plenty of free system RAM.",
      durationSeconds: 5.04,
      steps: 8,
      cfg: 1.0,
      fps: 24,
      conditioningStrength: 0.85,
    },
  ],
};

export const MOTION_CAMERA_PRESETS: MotionCameraPreset[] = [
  {
    id: "none",
    label: "Free / Manual",
    promptHint: "",
    subtleHint: "",
    strongHint: "",
  },
  {
    id: "locked",
    label: "Locked Tripod",
    promptHint: "locked tripod shot, stable horizon, minimal camera shake",
    subtleHint: "gentle locked-off frame, subtle natural subject motion",
    strongHint: "completely static tripod framing with dramatic subject motion",
  },
  {
    id: "dolly_in",
    label: "Slow Dolly In",
    promptHint: "smooth slow dolly-in camera movement toward subject",
    subtleHint: "subtle gradual push-in toward the focal point",
    strongHint: "confident cinematic push-in with noticeable parallax depth",
  },
  {
    id: "dolly_out",
    label: "Dolly Pullback",
    promptHint: "smooth dolly-out pullback revealing the surrounding environment",
    subtleHint: "gentle pullback widening the framing slightly",
    strongHint: "sweeping pullback revealing wide environmental scale",
  },
  {
    id: "pan_lr",
    label: "Lateral Pan",
    promptHint: "smooth horizontal tracking pan across the scene",
    subtleHint: "soft lateral camera drift across foreground elements",
    strongHint: "dynamic sweeping horizontal tracking shot with strong parallax",
  },
  {
    id: "orbit",
    label: "Orbit Arc",
    promptHint: "gentle circular orbit arc around the central subject",
    subtleHint: "slight curved arc shifting perspective around the subject",
    strongHint: "dramatic 3D orbital camera sweep around the subject",
  },
  {
    id: "handheld",
    label: "Handheld Cinema",
    promptHint: "subtle organic handheld camera breathing and natural micro-motion",
    subtleHint: "soft natural handheld film presence",
    strongHint: "energetic documentary handheld movement following action",
  },
];

export type MotionIntensity = "subtle" | "balanced" | "strong";

export function composeMotionPrompt(
  basePrompt: string,
  cameraPresetId: string,
  intensity: MotionIntensity = "balanced"
): string {
  const cleanBase = basePrompt.trim();
  const preset = MOTION_CAMERA_PRESETS.find((item) => item.id === cameraPresetId);
  if (!preset || preset.id === "none") return cleanBase;
  const hint =
    intensity === "subtle"
      ? preset.subtleHint
      : intensity === "strong"
        ? preset.strongHint
        : preset.promptHint;
  if (!hint) return cleanBase;
  if (!cleanBase) return hint;
  if (cleanBase.toLowerCase().includes(hint.toLowerCase().slice(0, 18))) {
    return cleanBase;
  }
  return `${cleanBase.replace(/[,\s]+$/, "")}, ${hint}`;
}

export function evaluateVideoReadiness(
  workflow: WorkflowTemplate | undefined,
  models: ModelRecord[]
): VideoModelReadiness | null {
  const spec = workflow?.video;
  if (!workflow || !spec) return null;

  const baseCategory =
    spec.family === "wan21_t2v" || spec.family === "ltx25_distilled"
      ? "diffusion_model"
      : "checkpoint";
  const baseModels = models.filter(
    (m) =>
      m.installed &&
      !m.isIncomplete &&
      m.category === baseCategory &&
      workflow.supportedArchitectures.includes(m.architecture)
  );

  const presentCompanions: VideoModelReadiness["presentCompanions"] = [];
  const missingCompanions: VideoModelReadiness["missingCompanions"] = [];

  for (const req of spec.companionModels) {
    const token = req.fileName.replace(/\.safetensors$/i, "").toLowerCase();
    const stem = token.split(/[_-]/).slice(0, 2).join("");
    const found = models.some((m) => {
      if (!m.installed || m.isIncomplete || m.category !== req.category) return false;
      const name = `${m.name} ${m.relativePath}`.toLowerCase();
      if (req.label.toLowerCase().includes("umt5")) return name.includes("umt5");
      if (req.label.toLowerCase().includes("t5-xxl")) return name.includes("t5xxl") || name.includes("t5_xxl");
      if (req.label.toLowerCase().includes("wan")) return name.includes("wan") && name.includes("vae");
      if (token.includes("gemma4-12b-with-proj-ltx-2.5")) {
        return name.includes("gemma4") && name.includes("ltx-2.5");
      }
      if (token.includes("ltx-2.5-video-vae")) {
        return name.includes("ltx-2.5-video-vae");
      }
      if (token.includes("ltx-2.5-audio-vae")) {
        return name.includes("ltx-2.5-audio-vae");
      }
      return name.includes(token) || (stem.length >= 4 && name.replace(/[_-]/g, "").includes(stem));
    });
    if (found) {
      presentCompanions.push({
        category: req.category,
        fileName: req.fileName,
        label: req.label,
      });
    } else {
      missingCompanions.push({
        category: req.category,
        fileName: req.fileName,
        label: req.label,
        approxSizeGB: req.approxSizeGB,
      });
    }
  }

  const ready = baseModels.length > 0 && missingCompanions.length === 0;
  let summary = "";
  if (ready) {
    summary = `${workflow.name} is ready (${baseModels.length} base model${baseModels.length === 1 ? "" : "s"} installed).`;
  } else if (baseModels.length === 0 && missingCompanions.length > 0) {
    summary = `Missing ${workflow.name} base checkpoint and ${missingCompanions.length} companion file${missingCompanions.length === 1 ? "" : "s"}.`;
  } else if (baseModels.length === 0) {
    summary = `No compatible ${workflow.supportedArchitectures.join("/")} base model is installed yet.`;
  } else {
    summary = `Base model found, but missing ${missingCompanions.map((c) => c.label).join(", ")}.`;
  }

  return {
    ready,
    family: spec.family,
    baseModels,
    missingCompanions,
    presentCompanions,
    summary,
  };
}
