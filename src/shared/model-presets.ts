import type { GenerationMode, ModelArchitecture } from "./types";
import {
  findSamplingProfile,
  type ModelSamplingProfile,
  type SamplingProfileProvenance,
} from "./sampling-profiles";

export interface ModelPresetTaskSettings {
  steps: number;
  sampler: string;
  scheduler: string;
  cfg: number;
  /** Used only for img2img tasks. */
  denoise?: number;
  /** Optional ModelSamplingAuraFlow shift override (undefined uses model native default). */
  modelShift?: number;
}

export interface ModelPresetPromptHints {
  positivePrefix?: string;
  negativePrompt?: string;
  triggerWords?: string[];
  resolution?: string;
  clipSkip?: number;
  notes?: string;
}

export interface ModelPreset {
  id: string;
  /** Human-readable model name shown in Create. */
  modelName: string;
  /** Lowercase substrings matched against "<relativePath> <name>" (forward slashes). */
  match: string[];
  family: ModelArchitecture;
  variant: string;
  workflowId: { txt2img?: string; img2img?: string };
  txt2img: ModelPresetTaskSettings;
  img2img: ModelPresetTaskSettings;
  lockedParameters?: string[];
  recommendedRanges?: Record<string, { min: number; max: number }>;
  prompt?: ModelPresetPromptHints;
  description: string;
  provenance: SamplingProfileProvenance & { url?: string };
}

const ANIMA_NEGATIVE =
  "worst quality, low quality, score_1, score_2, score_3, artist name, blurry, jpeg artifacts, chromatic aberration";

/**
 * Per-checkpoint recipes audited from official model docs, ComfyUI templates and
 * Civitai creator notes. Ordered from most specific to most general; family
 * profiles in sampling-profiles.ts remain the fallback for unknown checkpoints.
 */
export const MODEL_PRESETS: ModelPreset[] = [
  // ==================== ANIMA ====================
  {
    id: "anima_one_obsession_v5_turbo",
    modelName: "One Obsession Anima V5 Turbo",
    match: ["one obsession_animav5turbo", "animav5turbo"],
    family: "anima",
    variant: "turbo",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 8, sampler: "euler", scheduler: "simple", cfg: 1.0 },
    img2img: { steps: 10, sampler: "euler", scheduler: "simple", cfg: 1.0, denoise: 0.6 },
    lockedParameters: ["cfg"],
    recommendedRanges: {
      steps: { min: 6, max: 12 },
      cfg: { min: 1.0, max: 1.5 },
      denoise: { min: 0.25, max: 0.85 },
    },
    prompt: {
      positivePrefix: "masterpiece, best quality, score_7, year 2025, newest, highres, absurdres",
      negativePrompt: ANIMA_NEGATIVE,
      resolution: "832×1216, 1024×1024 (1 MP class)",
      notes:
        "28-block FP16 Anima 2B Turbo checkpoint: use 8–10 steps, Euler / Simple, and CFG strictly at 1.0 (2.4x faster than 20s CFG 4.5 with cleaner, softer highlights). Raising CFG above 1.5–2.0 burns distilled turbo weights; note subtle prompt-color drift can occur on complex prompts vs full-CFG models.",
    },
    description:
      "One Obsession Anima V5 Turbo (28-block FP16): distilled 8-step Euler / Simple at CFG 1.0.",
    provenance: {
      source: "CircleStone Labs Anima-Turbo official distilled recipe + safetensors header audit",
      sourceRevision: "anima-oneobs-v5turbo-2026",
      confidence: "official",
    },
  },
  {
    id: "anima_aesthetic_v11",
    modelName: "Anima Aesthetic v1.1",
    match: ["anima-aesthetic-v1.1", "anima-aesthetic"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 30, sampler: "er_sde", scheduler: "simple", cfg: 4.0 },
    img2img: { steps: 28, sampler: "er_sde", scheduler: "simple", cfg: 4.0, denoise: 0.6 },
    recommendedRanges: {
      steps: { min: 25, max: 50 },
      cfg: { min: 3.0, max: 5.5 },
      denoise: { min: 0.25, max: 0.85 },
    },
    prompt: {
      positivePrefix: "masterpiece, best quality, score_7, safe",
      negativePrompt: ANIMA_NEGATIVE,
      resolution: "832×1216, 1024×1024 up to 1536px",
      notes:
        "Official CircleStone Labs Aesthetic v1.1 (28-block BF16): er_sde / simple at CFG 4.0 gives crisp lines; euler / simple at CFG 3.5 gives softer cinematic shading. Bit-exact verified against image_anima_base_v1.json.",
    },
    description:
      "Anima Aesthetic v1.1 (28-block BF16): official 30-step ER SDE / Simple, CFG 4.0.",
    provenance: {
      source: "CircleStone Labs / Comfy-Org official template (image_anima_base_v1.json)",
      sourceRevision: "anima-aesthetic-v1.1-2026",
      confidence: "official",
      url: "https://civitai.com/models/2458426",
    },
  },
  {
    id: "anima_kaleido",
    modelName: "Kaleido (Anima 2.9B)",
    match: ["kaleido.safetensors", "/kaleido", "kaleido"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 30, sampler: "er_sde", scheduler: "sgm_uniform", cfg: 4.8 },
    img2img: { steps: 28, sampler: "er_sde", scheduler: "sgm_uniform", cfg: 4.5, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 26, max: 40 },
      cfg: { min: 4.0, max: 5.2 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      positivePrefix: "masterpiece, best quality, highres, absurdres, newest, score_7, very aesthetic",
      negativePrompt: ANIMA_NEGATIVE,
      resolution: "1024×1024, 896×1152, or 1152×896",
      notes:
        "40-block BF16 Anima 2.9B merge (embedded metadata: er_sde + sgm_uniform, 30 steps, CFG 4.5–5.0). Drop CFG to 4.0–4.5 when stacking LoRAs; KIREA automatically remaps 28-block Anima LoRAs to match 40-block models.",
    },
    description:
      "Kaleido 2.9B hybrid anime/anthro merge: author-recommended 30-step ER SDE / SGM Uniform, CFG 4.8.",
    provenance: {
      source: "Kaleido embedded safetensors metadata + creator notes (Civitai)",
      sourceRevision: "kaleido-v1-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/3087573",
    },
  },
  {
    id: "anima_one_obsession_29b_v2",
    modelName: "One Obsession Anima 2.9B v2",
    match: ["one obsession_anima29b_v2", "one obsession_anima29b", "anima29b_v2"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 30, sampler: "er_sde", scheduler: "simple", cfg: 4.5 },
    img2img: { steps: 28, sampler: "er_sde", scheduler: "simple", cfg: 4.5, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 25, max: 35 },
      cfg: { min: 3.0, max: 5.5 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      positivePrefix: "masterpiece, best quality, aesthetic, depth of field, highres",
      negativePrompt: ANIMA_NEGATIVE,
      resolution: "832×1216, 896×1152, 768×1344, 1024×1536",
      notes:
        "40-block BF16 Anima 2.9B merge: visual sweeps promote ER SDE / Simple (30 steps, CFG 4.5) for crisper eyes, hair strands, hand anatomy, and lighting; Euler a / Normal gives softer painterly portraits. KIREA automatically remaps 28-block Anima LoRAs to match 40-block models.",
    },
    description:
      "One Obsession Anima 2.9B v2 (40-block BF16): verified 30-step ER SDE / Simple, CFG 4.5.",
    provenance: {
      source: "One Obsession Anima 2.9B v2 creator notes + KIREA visual comparison sweep",
      sourceRevision: "oneobs-anima29b-v2-2026-r2",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/1318945",
    },
  },
  {
    id: "anima_29v8",
    modelName: "Anima 2.9V8",
    match: ["2.9v8.safetensors", "/2.9v8"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 32, sampler: "er_sde", scheduler: "sgm_uniform", cfg: 4.5 },
    img2img: { steps: 30, sampler: "er_sde", scheduler: "sgm_uniform", cfg: 4.5, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 28, max: 44 },
      cfg: { min: 3.5, max: 5.5 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      positivePrefix:
        "anime, masterpiece, best quality, ultra detailed, absurdres, sharp focus, intricate details, cinematic dramatic lighting, strong chiaroscuro",
      negativePrompt: ANIMA_NEGATIVE,
      resolution: "832×1216, 1024×1024 up to 1536px (1 MP class)",
      notes:
        "40-block BF16 Anima-2.9B merge: visual sweeps promote ER SDE / SGM Uniform (32 steps, CFG 4.5, native shift) for sharper eyes, filigree, and faster renders (~23s vs ~26s Euler a); Euler a / Simple is a strong alternative. Avoid CFG 6.5 or dpmpp_2m_sde/karras (causes severe orange/contrast burn).",
    },
    description:
      "Anima 2.9B anime merge (40-block BF16): verified 32-step ER SDE / SGM Uniform, CFG 4.5 with dramatic-lighting prefix.",
    provenance: {
      source: "Anima 2.9V8 creator notes (Civitai) + KIREA multi-prompt visual comparison sweep",
      sourceRevision: "anima-2.9v8-2026-r2",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/2898169",
    },
  },
  {
    id: "anima_deltamix_v8",
    modelName: "Anima DeltaMix 3.8B V8",
    match: ["deltamix 3.8b v8", "deltamix38b"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 32, sampler: "euler_ancestral", scheduler: "sgm_uniform", cfg: 4.5 },
    img2img: { steps: 30, sampler: "euler_ancestral", scheduler: "sgm_uniform", cfg: 4.5, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 28, max: 40 },
      cfg: { min: 4.0, max: 5.5 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      positivePrefix: "masterpiece, best quality, score_7, safe",
      negativePrompt: ANIMA_NEGATIVE,
      resolution: "1024-class and up, as VRAM allows",
      notes:
        "52-block BF16 DiT: requires native qwen_3_06b_base text encoder + qwen_image_vae (do not use Qwen3.5-4B or expanded adapter). KIREA automatically remaps 28-block Anima LoRAs to match 52-block models.",
    },
    description:
      "Anima 3.8B DeltaMix V8 (52-block BF16): 32-step Euler a / SGM Uniform, CFG 4.5.",
    provenance: {
      source: "Anima DeltaMix 3.8B V8 creator notes (Civitai)",
      sourceRevision: "anima-deltamix-v8-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/2896329",
    },
  },
  {
    id: "anima_preview_29b_v1_int8",
    modelName: "Anima 2.9B Preview v1 (INT8)",
    match: ["anima-2.9b-preview-v1_int8_convrot", "anima-2.9b-preview"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 28, sampler: "euler", scheduler: "sgm_uniform", cfg: 4.5 },
    img2img: { steps: 28, sampler: "euler", scheduler: "sgm_uniform", cfg: 4.5, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 28, max: 50 },
      cfg: { min: 3.5, max: 5.0 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      positivePrefix: "masterpiece, best quality, highres, absurdres, year 2025, newest",
      negativePrompt: ANIMA_NEGATIVE,
      resolution: "832×1216, 1152×1536, 1536×1536",
      notes:
        "Early v0.1 40-block INT8 ConvRot preview for low-VRAM GPUs. On 16 GB VRAM prefer full BF16 2.9B merges (2.9V8, Kaleido, One Obsession 2.9B v2). Creator recommends Euler + SGM Uniform, 28–50 steps, CFG 3.5–5.",
    },
    description:
      "Anima 2.9B Preview v1 (INT8 ConvRot): 28-step Euler / SGM Uniform, CFG 4.5.",
    provenance: {
      source: "Anima 2.9B Preview v1 creator notes (Civitai)",
      sourceRevision: "anima-29b-preview-v1-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/2855007",
    },
  },
  {
    id: "anima_iroka_int8",
    modelName: "Iroka Anima v1.0 (INT8)",
    match: ["irokaanima-int8_convrot", "irokaanima"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 25, sampler: "euler_ancestral", scheduler: "simple", cfg: 5.5 },
    img2img: { steps: 25, sampler: "euler_ancestral", scheduler: "simple", cfg: 5.5, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 20, max: 35 },
      cfg: { min: 4.0, max: 6.0 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      negativePrompt: ANIMA_NEGATIVE,
      resolution: "832×1216, 1024×1024",
      notes:
        "40-block INT8 ConvRot variant (for <6 GB GPUs; slight quality reduction vs BF16). Creator notes: 25 steps, CFG 6 (or 12 steps / CFG 1.5 with Turbo LoRA). Non-turbo.",
    },
    description:
      "Iroka Anima v1.0 (INT8 ConvRot): 25-step Euler a / Simple, CFG 5.5.",
    provenance: {
      source: "Iroka Anima v1.0 creator notes + embedded workflow (Civitai)",
      sourceRevision: "iroka-anima-v1-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/3060193",
    },
  },
  {
    id: "anima_novacartoon_amv30",
    modelName: "NovaCartoon AM V3.0",
    match: ["novacartoonamv30"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 25, sampler: "euler_ancestral", scheduler: "normal", cfg: 5.0 },
    img2img: { steps: 24, sampler: "euler_ancestral", scheduler: "normal", cfg: 5.0, denoise: 0.6 },
    recommendedRanges: {
      steps: { min: 20, max: 30 },
      cfg: { min: 4.0, max: 6.0 },
      denoise: { min: 0.3, max: 0.8 },
    },
    prompt: {
      positivePrefix:
        "masterpiece, best quality, score_9, score_8, score_7, year 2025, newest, highres, absurdres, very aesthetic, cartoon, toon",
      negativePrompt:
        "worst quality, low quality, early, old, score_1, score_2, score_3, graphic, painting, anime, graphite, abstract, glitch, deformed, mutated, ugly, disfigured, long body, bad anatomy, bad hands, missing fingers, extra fingers, extra digits, fewer digits, cropped, very displeasing, artist name, blurry, jpeg artifacts, lowres, censor",
      resolution: "1024×1024 class",
      notes:
        "40-block BF16 cartoon Anima checkpoint: Euler a Normal, 20–30 steps, CFG 4–6. Use 'cartoon, toon' tags to steer style.",
    },
    description:
      "NovaCartoon AM V3.0 (40-block BF16): 25-step Euler a / Normal, CFG 5.0 with score_9 tag prefix.",
    provenance: {
      source: "NovaCartoon AM V3.0 creator notes (Civitai)",
      sourceRevision: "novacartoon-amv30-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/2725804",
    },
  },
  {
    id: "anima_novaanime_amv802b",
    modelName: "NovaAnime AM V8.0 (2B)",
    match: ["novaanimeamv802b", "novaanimeam"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 28, sampler: "euler_ancestral", scheduler: "normal", cfg: 5.0 },
    img2img: { steps: 26, sampler: "euler_ancestral", scheduler: "normal", cfg: 5.0, denoise: 0.7 },
    recommendedRanges: {
      steps: { min: 20, max: 30 },
      cfg: { min: 4.0, max: 6.0 },
      denoise: { min: 0.65, max: 0.8 },
    },
    prompt: {
      positivePrefix:
        "masterpiece, best quality, score_9, score_8, score_7, year 2025, newest, highres, absurdres, very aesthetic",
      negativePrompt:
        "worst quality, low quality, early, old, score_1, score_2, score_3, cartoon, graphic, painting, crayon, graphite, abstract, glitch, deformed, mutated, ugly, disfigured, long body, bad anatomy, bad hands, missing fingers, extra fingers, extra digits, fewer digits, cropped, very displeasing, artist name, blurry, jpeg artifacts, lowres, censor",
      resolution: "832×1216, 1024×1024",
      notes: "28-block BF16 Anima 2B checkpoint: creator recommends Euler a Normal, 20–30 steps, CFG 4–6, img2img denoise 0.65–0.8.",
    },
    description:
      "NovaAnime AM V8.0 (28-block BF16): 28-step Euler a / Normal, CFG 5.0 with creator score tags.",
    provenance: {
      source: "NovaAnime AM V8.0 creator notes (Civitai)",
      sourceRevision: "novaanime-amv802b-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/2604424",
    },
  },
  {
    id: "anima_blackberry_pie",
    modelName: "Blackberry Pie (Anima)",
    match: ["blackberrypieanima", "blackberrypie"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 30, sampler: "er_sde", scheduler: "normal", cfg: 4.5 },
    img2img: { steps: 28, sampler: "er_sde", scheduler: "normal", cfg: 4.5, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 20, max: 40 },
      cfg: { min: 4.0, max: 6.0 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      positivePrefix: "masterpiece, best quality, score_9, score_8, score_7, highres, absurdres",
      negativePrompt:
        "worst quality, low quality, score_1, score_2, score_3, score_4, blurry, deformed, extra limbs, bad hands, missing fingers, extra fingers, artist name",
      resolution: "832×1216, 1216×832, 1024×1024",
      notes: "28-block BF16 Pie series model: creator recommends Euler a or ER SDE, Normal scheduler, 20–40 steps, CFG 4–6.",
    },
    description:
      "Blackberry Pie Anima (28-block BF16): 30-step ER SDE / Normal, CFG 4.5.",
    provenance: {
      source: "Pie Models — Blackberry creator notes (Civitai)",
      sourceRevision: "blackberrypie-anima-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/2757117",
    },
  },
  {
    id: "anima_atomix_v2",
    modelName: "Atomix Anima V2",
    match: ["atomix_anima_v2", "atomix_anima"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 28, sampler: "er_sde", scheduler: "simple", cfg: 4.5 },
    img2img: { steps: 26, sampler: "er_sde", scheduler: "simple", cfg: 4.5, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 20, max: 35 },
      cfg: { min: 4.0, max: 5.5 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      negativePrompt: ANIMA_NEGATIVE,
      resolution: "832×1216, 1024×1024",
      notes: "28-block BF16 Anima merge; no published sampler overrides, uses official Anima er_sde / simple baseline at CFG 4.5.",
    },
    description:
      "Atomix Anima V2 (28-block BF16): 28-step ER SDE / Simple, CFG 4.5.",
    provenance: {
      source: "Anima official ComfyUI baseline (creator page lists no sampler overrides)",
      sourceRevision: "atomix-anima-v2-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/2843728",
    },
  },
  {
    id: "anima_darkbubble_hyperb",
    modelName: "DarkBubble HyperB A2.1",
    match: ["darkbubble_hyperb"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 30, sampler: "euler_ancestral", scheduler: "normal", cfg: 5.0 },
    img2img: { steps: 28, sampler: "euler_ancestral", scheduler: "normal", cfg: 5.0, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 30, max: 40 },
      cfg: { min: 5.0, max: 6.0 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      positivePrefix: "masterwork, masterpiece, best quality, detailed, very aesthetic, clean lines, cel shading",
      negativePrompt: ANIMA_NEGATIVE,
      resolution: "832×1216, 1024×1024",
      notes: "28-block BF16 GrimCel × Bubbly Pin-Up merge: creator recommends Euler a / Normal, 30–40 steps (rec 30), CFG 5–6.",
    },
    description:
      "DarkBubble HyperB A2.1 (28-block BF16): 30-step Euler a / Normal, CFG 5.0.",
    provenance: {
      source: "DarkBubble HyperB A2.1 creator notes (Civitai)",
      sourceRevision: "darkbubble-hyperb-a21-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/2914991",
    },
  },
  {
    id: "anima_diving_v9",
    modelName: "Diving Anima v9.0",
    match: ["diving-anima_v9", "diving-anima"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 24, sampler: "euler_ancestral", scheduler: "simple", cfg: 4.0 },
    img2img: { steps: 24, sampler: "euler_ancestral", scheduler: "simple", cfg: 4.0, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 20, max: 32 },
      cfg: { min: 3.0, max: 5.0 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      positivePrefix: "masterpiece, best quality, ultra detailed, anime coloring, anime screenshot",
      negativePrompt: "worst quality, lowres, low quality, score_1, score_2, score_3, bad anatomy, sepia",
      resolution: "864×1152, 832×1216, 1024×1024",
      notes: "28-block BF16 Diving v9.0: embedded creator workflow uses Euler a / Simple, CFG 4.0, 864×1152 (20+ steps; 24 for cleaner linework).",
    },
    description:
      "Diving Anima v9.0 (28-block BF16): 24-step Euler a / Simple, CFG 4.0.",
    provenance: {
      source: "Diving Anima v9.0 creator notes + embedded ComfyUI graph (Civitai)",
      sourceRevision: "diving-anima-v9-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/2723760",
    },
  },
  {
    id: "anima_hoseki_lustrous",
    modelName: "Hoseki LustrousMix (Anima v1)",
    match: ["hoseki_lustrousmix"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 28, sampler: "er_sde", scheduler: "simple", cfg: 4.5 },
    img2img: { steps: 26, sampler: "er_sde", scheduler: "simple", cfg: 4.5, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 24, max: 36 },
      cfg: { min: 4.0, max: 5.0 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      positivePrefix: "masterpiece, best quality",
      negativePrompt:
        "worst quality, low quality, jpeg artifacts, signature, sepia, fewer digits, extra digits, bad hands, bad anatomy, watermark, censored, score_1, score_2, score_3",
      resolution: "832×1216, 1024×1024",
      notes: "28-block BF16 Anima Base v1 merge: creator recommends ER SDE or Euler a (24+ steps, CFG 4–5).",
    },
    description:
      "Hoseki LustrousMix Anima v1 (28-block BF16): 28-step ER SDE / Simple, CFG 4.5.",
    provenance: {
      source: "Hoseki LustrousMix Anima v1 creator notes (Civitai)",
      sourceRevision: "hoseki-lustrous-anima-v1-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/941345",
    },
  },
  {
    id: "anima_quality_learning_matura",
    modelName: "Sublime / Matura Anima V1.0",
    match: ["qualitylearningmaturaanima"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 28, sampler: "er_sde", scheduler: "simple", cfg: 5.0 },
    img2img: { steps: 26, sampler: "er_sde", scheduler: "simple", cfg: 5.0, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 24, max: 36 },
      cfg: { min: 4.0, max: 5.5 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      positivePrefix: "masterpiece, best quality, score_7",
      negativePrompt: "worst quality, low quality, score_1, score_2, score_3, blurry, jpeg artifacts, sepia",
      resolution: "832×1216 (portrait), 1216×832 (landscape)",
      notes: "28-block FP16 graphic-novel Anima merge by OGMustard: ER SDE / Simple, 28 steps, CFG 5 (alt: Euler a / Normal).",
    },
    description:
      "Sublime / QualityLearning Matura Anima V1.0 (28-block FP16): 28-step ER SDE / Simple, CFG 5.0.",
    provenance: {
      source: "Sublime Anima V1.0 creator notes (Civitai)",
      sourceRevision: "sublime-matura-anima-v1-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/3091583",
    },
  },
  {
    id: "anima_beretmix_mangacolor",
    modelName: "beretMix Anima MangaColor v2.0",
    match: ["beretmix_anima_mangacolor", "beretmix_anima"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 32, sampler: "er_sde", scheduler: "beta", cfg: 4.0 },
    img2img: { steps: 28, sampler: "er_sde", scheduler: "beta", cfg: 4.0, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 26, max: 40 },
      cfg: { min: 3.5, max: 5.0 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      negativePrompt: ANIMA_NEGATIVE,
      resolution: "832×1216, 1024×1024",
      notes: "28-block FP16 merge (contains baked Qwen-Image VAE, runs cleanly via UNETLoader + qwen_image_vae). Creator recommends ER SDE + Beta, ~32 steps, CFG ~4.",
    },
    description:
      "beretMix Anima MangaColor v2.0 (28-block FP16): 32-step ER SDE / Beta, CFG 4.0.",
    provenance: {
      source: "beretMix Anima MangaColor v2.0 creator notes (Civitai)",
      sourceRevision: "beretmix-mangacolor-v20-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/2898075",
    },
  },
  {
    id: "anima_rimixoa",
    modelName: "Ri-mix Ri-mixoa (Anima)",
    match: ["rimixoa"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 32, sampler: "er_sde", scheduler: "simple", cfg: 3.0 },
    img2img: { steps: 30, sampler: "er_sde", scheduler: "simple", cfg: 3.0, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 30, max: 40 },
      cfg: { min: 2.5, max: 4.0 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      negativePrompt: ANIMA_NEGATIVE,
      resolution: "1024×1024 class",
      notes: "28-block BF16 merge with rimixao5050 baked at 1.0 (do not stack the rimixao5050 LoRA on top).",
    },
    description:
      "Ri-mixoa Anima variant (28-block BF16): 32-step ER SDE / Simple at CFG 3.0 exactly as creator specifies.",
    provenance: {
      source: "Ri-mix creator settings (Civitai)",
      sourceRevision: "rimixoa-anima-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/996495",
    },
  },
  {
    id: "anima_hentai_studio_quality",
    modelName: "Hentai Studio Quality (Anima)",
    match: ["hentai_studio_quality"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 30, sampler: "er_sde", scheduler: "simple", cfg: 5.0 },
    img2img: { steps: 28, sampler: "er_sde", scheduler: "simple", cfg: 5.0, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 24, max: 36 },
      cfg: { min: 4.5, max: 6.0 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      negativePrompt: ANIMA_NEGATIVE,
      triggerWords: ["hentai_studio_quality", "shiny skin"],
      resolution: "1024×1024 class",
      notes: "28-block BF16 checkpoint. Trigger words are optional but improve the glossy-skinned house style. Note: CFG 5.0 can run slightly bright on porcelain/white highlights; try CFG 4.0–4.5 if highlights clip.",
    },
    description:
      "Hentai Quality Studio Anima checkpoint: 30-step ER SDE / Simple, CFG 5.0 (creator-specified).",
    provenance: {
      source: "Hentai Quality Studio creator notes (Civitai)",
      sourceRevision: "hentai-studio-v8-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/3037030",
    },
  },

  // ==================== ILLUSTRIOUS ====================
  {
    id: "illustrious_stein_v17",
    modelName: "SteinIllustrious V17-2",
    match: ["steinillustrious-v17", "steinillustrious"],
    family: "illustrious",
    variant: "base",
    workflowId: { txt2img: "t2i_illustrious_base", img2img: "i2i_illustrious_base" },
    txt2img: { steps: 32, sampler: "dpmpp_2m", scheduler: "karras", cfg: 4.5 },
    img2img: { steps: 28, sampler: "dpmpp_2m", scheduler: "karras", cfg: 4.5, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 25, max: 40 },
      cfg: { min: 3.5, max: 6.0 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      positivePrefix: "masterpiece, best quality, amazing quality",
      negativePrompt: "worst quality, low quality, bad anatomy, bad hands, blurry, jpeg artifacts",
      resolution: "1024×1024 class (832×1216, 896×1152)",
      notes: "Illustrious-XL fine-tune copied from Downloads: DPM++ 2M Karras, 30–40 steps, CFG 4–5.",
    },
    description:
      "SteinIllustrious V17-2 (Illustrious-XL FP16): 32-step DPM++ 2M / Karras, CFG 4.5.",
    provenance: {
      source: "SteinIllustrious V17 community/creator notes (Civitai)",
      sourceRevision: "steinillustrious-v17-2026",
      confidence: "kirea-verified",
    },
  },
  {
    id: "illustrious_animixy",
    modelName: "Animixy² (Illustrious)",
    match: ["animixy"],
    family: "illustrious",
    variant: "base",
    workflowId: { txt2img: "t2i_illustrious_base", img2img: "i2i_illustrious_base" },
    txt2img: { steps: 28, sampler: "euler_ancestral", scheduler: "normal", cfg: 6.0 },
    img2img: { steps: 26, sampler: "euler_ancestral", scheduler: "normal", cfg: 6.0, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 20, max: 35 },
      cfg: { min: 4.5, max: 7.5 },
      denoise: { min: 0.25, max: 0.85 },
    },
    prompt: {
      positivePrefix: "masterpiece, best quality, amazing quality",
      negativePrompt: "worst quality, low quality, bad anatomy, blurry, jpeg artifacts",
      resolution: "1024×1024 class (e.g. 832×1216, 896×1152)",
    },
    description:
      "Animixy² has no published creator recipe, so this applies the standard Illustrious merge baseline: 28-step Euler a / Normal, CFG 6.0.",
    provenance: {
      source: "Illustrious-XL standard merge baseline (model page lists no sampler overrides)",
      sourceRevision: "illustrious-baseline-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/3014705",
    },
  },
  {
    id: "illustrious_novacartoon_ilv6",
    modelName: "NovaCartoon IL V6",
    match: ["novacartoonilv6"],
    family: "illustrious",
    variant: "base",
    workflowId: { txt2img: "t2i_illustrious_base", img2img: "i2i_illustrious_base" },
    txt2img: { steps: 25, sampler: "euler_ancestral", scheduler: "normal", cfg: 4.0 },
    img2img: { steps: 25, sampler: "euler_ancestral", scheduler: "normal", cfg: 4.0, denoise: 0.7 },
    recommendedRanges: {
      steps: { min: 20, max: 30 },
      cfg: { min: 3.0, max: 5.0 },
      denoise: { min: 0.55, max: 0.85 },
    },
    prompt: {
      positivePrefix:
        "masterpiece, best quality, amazing quality, very aesthetic, high resolution, ultra-detailed, absurdres, newest, scenery, cartoon, toon",
      negativePrompt:
        "modern, recent, old, oldest, anime, graphic, text, painting, crayon, graphite, abstract, glitch, deformed, mutated, ugly, disfigured, long body, lowres, bad anatomy, bad hands, missing fingers, extra digits, fewer digits, cropped, very displeasing, (worst quality, bad quality:1.2), bad anatomy, sketch, jpeg artifacts, signature, watermark, username, simple background, conjoined, bad ai-generated",
      clipSkip: 2,
      resolution: "1024×1024 class",
      notes: "Creator: Clip Skip 1–2, CFG 3–5, denoise 0.65–0.8 for img2img.",
    },
    description:
      "NovaCartoon XL V6 toon Illustrious merge: 25-step Euler a / Normal, CFG 4.0 (creator range 3–5).",
    provenance: {
      source: "NovaCartoon XL V6 creator notes (Civitai)",
      sourceRevision: "novacartoon-ilv6-2025",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/1570391",
    },
  },
  {
    id: "illustrious_one_obsession_3d",
    modelName: "One Obsession 3D V2",
    match: ["one obsession_3d", "one obsession 3d"],
    family: "illustrious",
    variant: "base",
    workflowId: { txt2img: "t2i_illustrious_base", img2img: "i2i_illustrious_base" },
    txt2img: { steps: 30, sampler: "euler_ancestral", scheduler: "normal", cfg: 4.5 },
    img2img: { steps: 28, sampler: "euler_ancestral", scheduler: "normal", cfg: 4.5, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 25, max: 35 },
      cfg: { min: 3.0, max: 6.0 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      resolution: "768×1344, 832×1216, 768×1280, 704×1408, 1024×1536",
      notes: "Creator: 25–35 steps, CFG 3–6, Euler a or Euler.",
    },
    description:
      "One Obsession 3D V2 semi-real Illustrious checkpoint: 30-step Euler a / Normal, CFG 4.5.",
    provenance: {
      source: "One Obsession 3D V2 creator notes (Civitai)",
      sourceRevision: "one-obsession-3d-v2-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/2772290",
    },
  },
  {
    id: "illustrious_platinumxxx",
    modelName: "PlatinumXXX (Chlorine V2)",
    match: ["platinumxxx"],
    family: "illustrious",
    variant: "base",
    workflowId: { txt2img: "t2i_illustrious_base", img2img: "i2i_illustrious_base" },
    txt2img: { steps: 14, sampler: "lcm", scheduler: "karras", cfg: 2.0 },
    img2img: { steps: 12, sampler: "lcm", scheduler: "karras", cfg: 2.0, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 10, max: 25 },
      cfg: { min: 1.5, max: 3.0 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      positivePrefix: "best quality, masterpiece, crisp lineart, sharp outlines",
      negativePrompt:
        "low quality, blurry, extra limbs, distorted face, washed out, overexposed highlights, grain, muddled lines, deformed hands",
      triggerWords: ["western comics (style)"],
      resolution: "1024×1024 class",
      notes:
        "Creator optimized the model for LCM + Karras (10–25 steps, CFG 1.5–3); a manual non-LCM recipe uses 3.5 CFG, 25–38 steps.",
    },
    description:
      "PlatinumXXX Chlorine V2: fast 14-step LCM / Karras at CFG 2.0 (creator-tuned for LCM + Karras).",
    provenance: {
      source: "PlatinumXXX Chlorine V2 creator notes (Civitai)",
      sourceRevision: "platinumxxx-v2-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/2048528",
    },
  },
  {
    id: "illustrious_semirealmm_v5",
    modelName: "SemiRealMM v5",
    match: ["semirealmm"],
    family: "illustrious",
    variant: "base",
    workflowId: { txt2img: "t2i_illustrious_base", img2img: "i2i_illustrious_base" },
    txt2img: { steps: 30, sampler: "dpmpp_2m", scheduler: "karras", cfg: 5.0 },
    img2img: { steps: 28, sampler: "dpmpp_2m", scheduler: "karras", cfg: 5.0, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 25, max: 35 },
      cfg: { min: 4.0, max: 6.0 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      positivePrefix:
        "masterpiece, newest, absurdres, incredibly absurdres, best quality, amazing quality, very aesthetic",
      negativePrompt:
        "lowres, bad anatomy, worst quality, low quality, normal quality, bad hands, mutated, extra fingers, artifacts, disfigured",
      resolution: "1024×1024 class",
      notes: "Creator: DPM++ 2M Karras, 30 steps, CFG 5, Hi-Res Fix on every image.",
    },
    description:
      "SemiRealMM v5: 30-step DPM++ 2M / Karras at CFG 5.0 with the creator's positive/negative prompt blocks.",
    provenance: {
      source: "SemiRealMM v5 creator notes (Civitai)",
      sourceRevision: "semirealmm-v5-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/1945811",
    },
  },
  {
    id: "illustrious_wai_nsfw_17",
    modelName: "WAI-NSFW-Illustrious 17",
    match: ["wai-nsfw-illustrious-17", "wainsfw"],
    family: "illustrious",
    variant: "base",
    workflowId: { txt2img: "t2i_illustrious_base", img2img: "i2i_illustrious_base" },
    txt2img: { steps: 28, sampler: "euler_ancestral", scheduler: "normal", cfg: 6.0 },
    img2img: { steps: 26, sampler: "euler_ancestral", scheduler: "normal", cfg: 6.0, denoise: 0.5 },
    recommendedRanges: {
      steps: { min: 15, max: 40 },
      cfg: { min: 5.0, max: 7.0 },
      denoise: { min: 0.3, max: 0.6 },
    },
    prompt: {
      positivePrefix: "masterpiece, best quality, amazing quality",
      negativePrompt: "bad quality, worst quality, worst detail, sketch, censor",
      resolution:
        "1024×1344 (above 1024×1024); Hi-Res 1.5× with R-ESRGAN 4x+ Anime6B, 20 hires steps, denoise 0.35–0.5",
      notes: "Creator: Euler a, CFG 5–7, 15–40 steps. Safety rating tags: general, sensitive, nsfw, explicit.",
    },
    description:
      "WAI-NSFW-Illustrious 17: 28-step Euler a / Normal, CFG 6.0 with WAI quality prompts and hi-res settings.",
    provenance: {
      source: "WAI-NSFW-Illustrious creator notes (Civitai)",
      sourceRevision: "wai-nsfw-il-17-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/827184",
    },
  },
  {
    id: "illustrious_waisnackmix_ilxl_1_1",
    modelName: "WaiSnackMix ILXL 1.1",
    match: ["waisnackmix_ilxl"],
    family: "illustrious",
    variant: "base",
    workflowId: { txt2img: "t2i_illustrious_base", img2img: "i2i_illustrious_base" },
    txt2img: { steps: 28, sampler: "euler_ancestral", scheduler: "simple", cfg: 5.0 },
    img2img: { steps: 26, sampler: "euler_ancestral", scheduler: "simple", cfg: 5.0, denoise: 0.5 },
    recommendedRanges: {
      steps: { min: 25, max: 35 },
      cfg: { min: 4.5, max: 6.0 },
      denoise: { min: 0.25, max: 0.75 },
    },
    prompt: {
      resolution: "1024×1024 class",
      notes:
        "v1.1 is the Illustrious merge: Euler a with Simple or Karras, CFG 5, 25–35 steps (DPM++ SDE Karras at CFG 2–6 also works). The 8-step CFG 1 recipe on the model page belongs to its Krea v2.0 version.",
    },
    description:
      "WaiSnackMix ILXL 1.1 Illustrious merge: 28-step Euler a / Simple at CFG 5.0.",
    provenance: {
      source: "WaiSnackMix generator guide (Illustrious section, Civitai)",
      sourceRevision: "waisnackmix-ilxl-1.1-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/2430439",
    },
  },
  {
    id: "illustrious_flanime_v50f",
    modelName: "Flanime v50f",
    match: ["flanime"],
    family: "illustrious",
    variant: "base",
    workflowId: { txt2img: "t2i_illustrious_base", img2img: "i2i_illustrious_base" },
    txt2img: { steps: 30, sampler: "euler", scheduler: "normal", cfg: 5.5 },
    img2img: { steps: 28, sampler: "euler", scheduler: "normal", cfg: 5.5, denoise: 0.5 },
    recommendedRanges: {
      steps: { min: 20, max: 40 },
      cfg: { min: 3.0, max: 7.0 },
      denoise: { min: 0.2, max: 0.6 },
    },
    prompt: {
      positivePrefix: "masterpiece, best quality",
      negativePrompt: "lowres, bad quality, worst quality, worst detail, username, signature",
      triggerWords: ["flat color"],
      clipSkip: 2,
      resolution:
        "1024×1024, 832×1152, 864×1152, 896×1152, 1152×832, 1152×864, 1152×896, 1024×1360; Hi-Res 1.5× Remacri or R-ESRGAN, denoise 0.2–0.4",
      notes: "Creator: Clip Skip 2; Euler, Euler a or DPM++ 2M; add the 'flat color' tag to enhance the flat style.",
    },
    description:
      "Flanime v50f flat-anime Illustrious checkpoint: 30-step Euler / Normal, CFG 5.5 with 'flat color' tag.",
    provenance: {
      source: "Flanime v50f creator notes (Civitai)",
      sourceRevision: "flanime-v50f-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/1544647",
    },
  },
  {
    id: "illustrious_hyphoria_v0_02",
    modelName: "Hyphoria v0.02",
    match: ["hyphoria"],
    family: "illustrious",
    variant: "base",
    workflowId: { txt2img: "t2i_illustrious_base", img2img: "i2i_illustrious_base" },
    txt2img: { steps: 28, sampler: "euler_ancestral", scheduler: "normal", cfg: 3.0 },
    img2img: { steps: 26, sampler: "euler_ancestral", scheduler: "normal", cfg: 3.0, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 20, max: 35 },
      cfg: { min: 2.5, max: 6.0 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      positivePrefix: "masterpiece, best quality, absurdres",
      negativePrompt: "worst quality, low quality",
      resolution: "1–1.5 MP (1024×1024 to ~1280×1280); portrait aspect ratios are the most stable",
      notes:
        "Creator: Euler a or DPM++ 2M, CFG 3 (2.5–6), 20–35 steps. Keep prompts focused — heavy quality tags make results glossier.",
    },
    description:
      "Hyphoria v0.02: 28-step Euler a / Normal at CFG 3.0 with minimal quality tags.",
    provenance: {
      source: "Hyphoria v0.02 creator notes (Civitai)",
      sourceRevision: "hyphoria-v002-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/1595884",
    },
  },
  {
    id: "illustrious_pdav53h",
    modelName: "PerfectDeliberate Anime (pdav53h)",
    match: ["pdav53h"],
    family: "illustrious",
    variant: "base",
    workflowId: { txt2img: "t2i_illustrious_base", img2img: "i2i_illustrious_base" },
    txt2img: { steps: 30, sampler: "euler_ancestral", scheduler: "normal", cfg: 6.5 },
    img2img: { steps: 28, sampler: "euler_ancestral", scheduler: "normal", cfg: 6.5, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 20, max: 50 },
      cfg: { min: 5.0, max: 8.0 },
      denoise: { min: 0.25, max: 0.85 },
    },
    prompt: {
      resolution: "832×1216, 960×1440, 1024×1024, 1024×1536",
      notes: "Creator: Euler a or DPM++ 2M Karras, CFG 5–8, 20–50 steps.",
    },
    description:
      "PerfectDeliberate Anime (pdav53h): 30-step Euler a / Normal, CFG 6.5.",
    provenance: {
      source: "PerfectDeliberate Anime creator notes (Civitai)",
      sourceRevision: "pdav53h-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/111274",
    },
  },

  // ==================== KREA 2 ====================
  {
    id: "krea2_cocoamix_004",
    modelName: "Krea2 Cocoamix v0.04beta",
    match: ["krea2cocoamix", "cocoamix"],
    family: "krea2",
    variant: "turbo",
    workflowId: { txt2img: "t2i_krea2_base", img2img: "i2i_krea2_base" },
    txt2img: { steps: 8, sampler: "euler", scheduler: "simple", cfg: 1.0 },
    img2img: { steps: 8, sampler: "euler", scheduler: "simple", cfg: 1.0, denoise: 0.6 },
    lockedParameters: ["cfg"],
    recommendedRanges: {
      steps: { min: 4, max: 12 },
      cfg: { min: 1.0, max: 1.5 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      resolution: "1024–2048px per side",
      notes:
        "Built on Krea 2 Turbo: official 8-step Euler/Simple at CFG 1.0 (4 steps with the Krea 2 Turbo 2-Step Distillation LoRA). Cocoamix style omits pupils and animal-girl human ears by default — add 'dark_circle pupils' / 'dark_circle red pupils with highlights' and ear tags to restore them. Photo prompts: 'photorealistic style has realistic background, realistic hair, realistic face, realistic body, realistic clothes.'",
    },
    description:
      "Krea2 Cocoamix (Krea 2 Turbo merge): 8-step Euler / Simple, CFG locked at 1.0.",
    provenance: {
      source: "Krea2 Cocoamix creator notes (Krea 2 Turbo merge) + Krea 2 Turbo official settings (ComfyUI docs)",
      sourceRevision: "krea2-cocoamix-004-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/2819595",
    },
  },
  {
    id: "krea2_lustify_v10_turbo",
    modelName: "LUSTIFY! v10 Krea 2 Turbo",
    match: ["lustify-v10-krea-turbo", "lustify-v10-krea"],
    family: "krea2",
    variant: "turbo",
    workflowId: { txt2img: "t2i_krea2_base", img2img: "i2i_krea2_base" },
    txt2img: { steps: 8, sampler: "euler", scheduler: "simple", cfg: 1.0 },
    img2img: { steps: 8, sampler: "euler", scheduler: "simple", cfg: 1.0, denoise: 0.6 },
    lockedParameters: ["cfg"],
    recommendedRanges: {
      steps: { min: 6, max: 12 },
      cfg: { min: 1.0, max: 1.5 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      resolution: "1024–1536px",
      notes:
        "v10 Krea 2 Turbo fp8 uses the official Krea 2 Turbo recipe (8 steps, CFG 1, Euler/Simple). The creator recommends Turbo files for inference and Raw files for fine-tuning.",
    },
    description:
      "LUSTIFY! v10 Krea 2 Turbo fp8: 8-step Euler / Simple, CFG locked at 1.0.",
    provenance: {
      source: "Krea 2 Turbo official settings (ComfyUI docs) + LUSTIFY v10 version notes (Civitai)",
      sourceRevision: "lustify-v10-krea2-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/573152",
    },
  },

  // ==================== MOSS IMAGE ====================
  {
    id: "moss_pornmaster_mix_v2",
    modelName: "PornMaster Moss MIX V2",
    match: ["pornmaster_moss_mix_v2", "pornmaster"],
    family: "moss_image",
    variant: "sft",
    workflowId: { txt2img: "t2i_moss_image", img2img: "i2i_moss_image_edit" },
    txt2img: { steps: 20, sampler: "euler", scheduler: "simple", cfg: 2.5 },
    img2img: { steps: 24, sampler: "euler", scheduler: "simple", cfg: 2.5, denoise: 1.0 },
    recommendedRanges: {
      steps: { min: 16, max: 30 },
      cfg: { min: 2.0, max: 3.5 },
      denoise: { min: 1.0, max: 1.0 },
    },
    prompt: {
      resolution: "1024×1024 class (multiples of 16)",
      notes:
        "MIX_V2 is a BASE+SFT hybrid (non-Turbo): use the standard MOSS SFT recipe (Euler/Simple, CFG 2.5 unlocks negative prompts). The creator's 8-step Euler/Simple CFG 1 shift-5 recipe targets the separate *_Turbo variants; 12 steps at CFG 2.5 is their Turbo preset. MOSS responds strongly to negative prompts — describe pose and hand/foot placement explicitly.",
    },
    description:
      "PornMaster Moss MIX V2 (BASE+SFT hybrid): 20-step Euler / Simple, CFG 2.5 with negative prompts enabled. MOSS image editing executes at fixed denoise 1.0.",
    provenance: {
      source: "PornMaster Moss creator notes (Civitai) + MOSS-Image official/community workflow",
      sourceRevision: "pornmaster-moss-mix-v2-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/3008033",
    },
  },
  {
    id: "moss_yogi_realism_v2",
    modelName: "Realism by Stable Yogi Moss V2.0",
    match: ["realism by stable yogi moss", "stable yogi"],
    family: "moss_image",
    variant: "turbo",
    workflowId: { txt2img: "t2i_moss_image", img2img: "i2i_moss_image_edit" },
    txt2img: { steps: 8, sampler: "er_sde", scheduler: "beta", cfg: 1.0 },
    img2img: { steps: 8, sampler: "er_sde", scheduler: "beta", cfg: 1.0, denoise: 1.0 },
    lockedParameters: ["cfg"],
    recommendedRanges: {
      steps: { min: 6, max: 12 },
      cfg: { min: 1.0, max: 1.5 },
      denoise: { min: 1.0, max: 1.0 },
    },
    prompt: {
      resolution: "1024×1536 (or 1024×1024)",
      notes:
        "Creator: 8 steps · CFG 1 (keep it at 1) · ER SDE · Beta scheduler · 1024×1024 or 1024×1536. Load the MOSS text encoder (qwen3.5_9b) and flux2-vae alongside. A 10-step CFG 1.5 variant is also documented for extra detail.",
    },
    description:
      "Realism by Stable Yogi Moss V2.0: 8-step ER SDE / Beta, CFG locked at 1.0 for photoreal output. MOSS image editing executes at fixed denoise 1.0.",
    provenance: {
      source: "Realism by Stable Yogi Moss V2.0 version notes (Civitai)",
      sourceRevision: "yogi-moss-v2.0-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/3014108",
    },
  },
];

export const CLIP_SKIP_SUPPORTED_ARCHITECTURES: readonly ModelArchitecture[] = [
  "sd15",
  "sdxl",
  "illustrious",
  "pony",
];

export function supportsClipSkipArchitecture(
  family: ModelArchitecture | string | null | undefined
): boolean {
  if (!family) return false;
  return (CLIP_SKIP_SUPPORTED_ARCHITECTURES as readonly string[]).includes(
    family.toLowerCase()
  );
}

function normalizeClipSkipValue(value: unknown): number | null {
  if (typeof value !== "number" || !Number.isFinite(value)) return null;
  const rounded = Math.round(value);
  return rounded >= 1 && rounded <= 12 ? rounded : null;
}

/**
 * Applies creator-recommended Clip Skip only when the active architecture supports
 * CLIPSetLastLayer and the matched model preset explicitly recommends a value.
 */
export function resolveAppliedClipSkip(
  profile: ModelSamplingProfile | null | undefined,
  family: ModelArchitecture | string | null | undefined
): number | null {
  const recommended = normalizeClipSkipValue(profile?.modelPreset?.clipSkip);
  if (recommended == null) return null;
  if (!supportsClipSkipArchitecture(family)) return null;
  if (!supportsClipSkipArchitecture(profile?.modelFamily)) return null;
  return recommended;
}

/** Validates an explicit request Clip Skip against the target architecture. */
export function normalizeRequestedClipSkip(
  value: unknown,
  family: ModelArchitecture | string | null | undefined
): number | null {
  const normalized = normalizeClipSkipValue(value);
  if (normalized == null || !supportsClipSkipArchitecture(family)) return null;
  return normalized;
}

function normalizeHaystack(value: string): string {
  return value.toLowerCase().replace(/\\/g, "/");
}

/**
 * Finds the per-checkpoint preset matching a model file path/name. When a known
 * architecture is supplied, presets from other families are ignored.
 */
export function findModelPreset(
  modelPathOrName: string | null | undefined,
  family?: ModelArchitecture | string
): ModelPreset | null {
  const haystack = normalizeHaystack(modelPathOrName ?? "");
  if (!haystack) return null;
  const normFamily = (family ?? "").toLowerCase();
  const matchesFamily = (preset: ModelPreset): boolean =>
    !normFamily || normFamily === "unknown" || preset.family === normFamily;
  for (const preset of MODEL_PRESETS) {
    if (!matchesFamily(preset)) continue;
    if (preset.match.some((fragment) => haystack.includes(fragment))) {
      return preset;
    }
  }
  return null;
}

function isImageEditTask(task: string): boolean {
  return ["img2img", "inpaint", "outpaint", "variation", "upscale", "i2v"].includes(task);
}

/**
 * Resolves the sampling profile for a concrete checkpoint. Uses a researched
 * per-model preset when one matches, otherwise falls back to the family profile.
 */
export function resolveModelSamplingProfile(params: {
  modelPath?: string | null;
  family: ModelArchitecture | string;
  variant?: string;
  task?: GenerationMode | string;
}): ModelSamplingProfile {
  const task = params.task || "txt2img";
  const familyProfile = findSamplingProfile(params.family, params.variant, task);
  const isGenerateOrEdit = task === "txt2img" || task === "img2img";
  const preset = isGenerateOrEdit
    ? findModelPreset(params.modelPath, params.family)
    : null;
  if (!preset) return familyProfile;

  const taskKey = task === "img2img" ? "img2img" : "txt2img";
  const settings = preset[taskKey];
  const isEdit = isImageEditTask(task);
  const workflowId = preset.workflowId[taskKey] ?? familyProfile.workflowId;

  return {
    id: `preset_${preset.id}_${taskKey}`,
    modelFamily: preset.family,
    modelVariant: preset.variant,
    workflowId,
    task: isEdit ? "img2img" : "txt2img",
    provenance: preset.provenance,
    sampling: {
      steps: settings.steps,
      sampler: settings.sampler,
      scheduler: settings.scheduler,
      cfg: settings.cfg,
      denoise: isEdit ? settings.denoise ?? 0.6 : 1.0,
      modelShift: settings.modelShift,
    },
    lockedParameters: preset.lockedParameters,
    recommendedRanges: preset.recommendedRanges,
    description: preset.description,
    modelPreset: {
      id: preset.id,
      name: preset.modelName,
      triggerWords: preset.prompt?.triggerWords ?? [],
      positivePrefix: preset.prompt?.positivePrefix,
      negativePrompt: preset.prompt?.negativePrompt,
      resolution: preset.prompt?.resolution,
      clipSkip: preset.prompt?.clipSkip,
      notes: preset.prompt?.notes,
      sourceUrl: preset.provenance.url,
    },
  };
}
