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
    id: "anima_29v8",
    modelName: "Anima 2.9V8",
    match: ["2.9v8.safetensors", "/2.9v8"],
    family: "anima",
    variant: "base",
    workflowId: { txt2img: "t2i_anima_base", img2img: "i2i_anima_base" },
    txt2img: { steps: 32, sampler: "euler_ancestral", scheduler: "simple", cfg: 4.5 },
    img2img: { steps: 30, sampler: "euler_ancestral", scheduler: "simple", cfg: 4.5, denoise: 0.55 },
    recommendedRanges: {
      steps: { min: 24, max: 44 },
      cfg: { min: 3.5, max: 5.5 },
      denoise: { min: 0.25, max: 0.8 },
    },
    prompt: {
      positivePrefix:
        "anime, masterpiece, best quality, ultra detailed, absurdres, sharp focus, intricate details, cinematic dramatic lighting, strong chiaroscuro",
      negativePrompt: ANIMA_NEGATIVE,
      resolution: "1024×1024 up to 1536px (1 MP class)",
      notes:
        "Creator: 30–40 steps, CFG 4–5, Euler a or DPM++ 2M with simple/sgm_uniform. Official Anima default er_sde also works well; optional AuraFlow shift ~3–4.5.",
    },
    description:
      "Anima 2.9B anime merge: 32-step Euler a / Simple, CFG 4.5 with the creator's dramatic-lighting prompt prefix.",
    provenance: {
      source: "Anima 2.9V8 creator notes (Civitai) + Anima official settings (ComfyUI Wiki)",
      sourceRevision: "anima-2.9v8-2026",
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
    txt2img: { steps: 32, sampler: "euler_ancestral", scheduler: "normal", cfg: 5.0 },
    img2img: { steps: 30, sampler: "euler_ancestral", scheduler: "normal", cfg: 5.0, denoise: 0.55 },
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
        "52-block DiT: requires native qwen_3_06b_base text encoder + qwen_image VAE (do not use Qwen3.5-4B or the expanded adapter).",
    },
    description:
      "Anima 3.8B DeltaMix V8: 32-step Euler a / Normal, CFG 5.0 per creator recommendation.",
    provenance: {
      source: "Anima DeltaMix 3.8B V8 creator notes (Civitai)",
      sourceRevision: "anima-deltamix-v8-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/2896329",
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
      notes: "Creator: Euler a Normal, 20–30 steps, CFG 4–6. Use the 'cartoon, toon' tags to steer the style.",
    },
    description:
      "NovaCartoon AM V3.0 cartoon Anima checkpoint: 25-step Euler a / Normal, CFG 5.0 with score_9 tag prefix.",
    provenance: {
      source: "NovaCartoon AM V3.0 creator notes (Civitai)",
      sourceRevision: "novacartoon-amv30-2026",
      confidence: "kirea-verified",
      url: "https://civitai.com/models/2725804",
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
    prompt: { negativePrompt: ANIMA_NEGATIVE, resolution: "1024×1024 class" },
    description:
      "Ri-mixoa Anima variant: 32-step ER SDE / Simple at CFG 3.0 exactly as the creator specifies.",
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
      notes: "Trigger words are optional but improve the glossy-skinned house style.",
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
