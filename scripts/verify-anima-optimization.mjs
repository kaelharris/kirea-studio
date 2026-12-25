// Controlled multi-prompt, multi-seed Anima optimization & visual comparison harness
// against local ComfyUI 0.45.2.
//
// Features:
//  - Checks GPU VRAM & system RAM before starting ComfyUI (aborts cleanly with exit 2
//    and names external GPU processes if VRAM < 6,500 MiB or RAM < 5,000 MiB free).
//  - Resumes cleanly by default: skips already-captured valid PNGs unless --fresh is passed.
//  - Tests ALL 19 installed Anima diffusion models + rimixao5050.safetensors LoRA compatibility
//    across 3 diverse SFW prompts and 2 seeds (420420, 777888).
//  - Never modifies %APPDATA%\ai-image-studio-desktop\kirea-studio.db or %USERPROFILE%\Pictures\Kirea Studio.
//
// Usage: node scripts/verify-anima-optimization.mjs [--fresh]
import { spawn, execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const FRESH = process.argv.includes("--fresh");
const REPO = path.resolve(import.meta.dirname, "..");
const OUT_DIR = path.join(REPO, "docs", "migration", "benchmarks", "2026-12-24-anima-optimization");
const IMG_DIR = path.join(OUT_DIR, "images");
const COMFY_DIR = "C:\\Users\\Harris\\Documents\\ComfyUI\\TES\\ComfyUI";
const COMFY_PY = path.join(COMFY_DIR, ".venv", "Scripts", "python.exe");
const PORT = 8199;
const API = `http://127.0.0.1:${PORT}`;
const SEED_A = 420420;
const SEED_B = 777888;
const MIN_FREE_VRAM_MIB = 6500;
const MIN_FREE_RAM_MIB = 5000;

const PROMPT_A =
  "masterpiece, best quality, score_7, year 2025, newest, highres, absurdres, 1girl, solo, silver hair, amber eyes, soft smile, wearing a tailored dark navy wool coat with brass buttons and a crimson scarf, holding a porcelain teacup with both hands, detailed fingers, warm cafe window lighting, shallow depth of field, rich anime illustration, crisp clean linework";

const PROMPT_B =
  "masterpiece, best quality, score_7, year 2025, newest, highres, absurdres, 1girl, solo, full body, dynamic walking pose, long flowing auburn hair, emerald eyes, white pleated skirt, brown leather boots, cropped olive jacket, cobblestone Kyoto alleyway at golden hour, glowing paper lanterns, cherry blossom petals drifting in the wind, cinematic wide framing, detailed background architecture, crisp anime illustration";

const PROMPT_C =
  "masterpiece, best quality, score_7, year 2025, newest, highres, absurdres, 1girl, solo, fantasy knight, short cobalt hair, sapphire eyes, determined expression, polished steel pauldrons with gold trim, navy cloak billowing in the wind, gripping ornate sword hilt with gloved hands, dramatic rim lighting, stormy castle ramparts at dusk, flying embers, dynamic low-angle portrait, detailed anime illustration";

const ANIMA_NEG =
  "worst quality, low quality, score_1, score_2, score_3, artist name, blurry, jpeg artifacts, chromatic aberration";

const SDXL_GENERIC_NEG = "blurry, lowres, watermark, artifacts, distorted anatomy";

const IGNORED_APPS = new Set([
  "explorer.exe", "dwm.exe", "searchhost.exe", "startmenuexperiencehost.exe",
  "shellhost.exe", "shellexperiencehost.exe", "textinputhost.exe",
  "crossdeviceresume.exe", "chxsmartscreen.exe", "nvidia overlay.exe",
  "nvcontainer.exe", "msedgewebview2.exe", "kirea-studio.exe", "brave.exe",
  "chrome.exe", "msedge.exe", "firefox.exe", "antigravity ide.exe",
  "cefviewwing.exe", "code.exe", "electron.exe", "hermes.exe", "chatgpt.exe",
  "codex-computer-use-swift.exe",
]);

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function checkResources() {
  let vramUsedMB = 0;
  let vramFreeMB = 0;
  let vramTotalMB = 0;
  let externalApps = [];
  try {
    const gpuCsv = execFileSync(
      "nvidia-smi",
      ["--query-gpu=memory.used,memory.free,memory.total", "--format=csv,noheader,nounits"],
      { encoding: "utf8", timeout: 8000 }
    ).trim();
    const [used, free, total] = gpuCsv.split("\n")[0].split(",").map((s) => Number(s.trim()));
    vramUsedMB = used || 0;
    vramFreeMB = free || 0;
    vramTotalMB = total || 0;
  } catch (e) {
    throw new Error(`nvidia-smi failed: ${e.message}`);
  }
  try {
    const appsCsv = execFileSync(
      "nvidia-smi",
      ["--query-compute-apps=pid,process_name", "--format=csv,noheader"],
      { encoding: "utf8", timeout: 8000 }
    ).trim();
    const seen = new Set();
    for (const line of appsCsv.split(/\r?\n/)) {
      const idx = line.indexOf(",");
      if (idx === -1) continue;
      const pid = line.slice(0, idx).trim();
      const exe = line.slice(idx + 1).trim();
      const base = path.basename(exe);
      const lower = base.toLowerCase();
      if (!lower || IGNORED_APPS.has(lower) || seen.has(lower)) continue;
      seen.add(lower);
      externalApps.push(`${base} (PID ${pid})`);
    }
  } catch {}
  const ramFreeMB = Math.round(os.freemem() / (1024 * 1024));
  const ramTotalMB = Math.round(os.totalmem() / (1024 * 1024));
  return { vramUsedMB, vramFreeMB, vramTotalMB, ramFreeMB, ramTotalMB, externalApps };
}

function buildGraph({
  unet,
  prompt,
  negative,
  width,
  height,
  steps,
  cfg,
  sampler,
  scheduler,
  seed = SEED_A,
  shift = null,
  prefix = "anima_opt",
  lora = null,
  variant = "kirea",
}) {
  if (variant === "official") {
    return {
      "78": { class_type: "UNETLoader", inputs: { unet_name: unet, weight_dtype: "default" } },
      "71": { class_type: "CLIPLoader", inputs: { clip_name: "qwen_3_06b_base.safetensors", type: "stable_diffusion", device: "default" } },
      "72": { class_type: "VAELoader", inputs: { vae_name: "qwen_image_vae.safetensors" } },
      "74": { class_type: "EmptyLatentImage", inputs: { width, height, batch_size: 1 } },
      "77": { class_type: "CLIPTextEncode", inputs: { clip: ["71", 0], text: prompt } },
      "75": { class_type: "CLIPTextEncode", inputs: { clip: ["71", 0], text: negative } },
      "76": {
        class_type: "KSampler",
        inputs: {
          model: ["78", 0],
          positive: ["77", 0],
          negative: ["75", 0],
          latent_image: ["74", 0],
          seed,
          steps,
          cfg,
          sampler_name: sampler,
          scheduler,
          denoise: 1.0,
        },
      },
      "73": { class_type: "VAEDecode", inputs: { samples: ["76", 0], vae: ["72", 0] } },
      "46": { class_type: "SaveImage", inputs: { images: ["73", 0], filename_prefix: prefix } },
    };
  }

  const g = {
    "28": { class_type: "UNETLoader", inputs: { unet_name: unet, weight_dtype: "default" } },
    "30": { class_type: "CLIPLoader", inputs: { clip_name: "qwen_3_06b_base.safetensors", type: "stable_diffusion", device: "default" } },
    "29": { class_type: "VAELoader", inputs: { vae_name: "qwen_image_vae.safetensors" } },
    "5": { class_type: "EmptyLatentImage", inputs: { width, height, batch_size: 1 } },
    "6": { class_type: "CLIPTextEncode", inputs: { text: prompt, clip: ["30", 0] } },
    "7": { class_type: "CLIPTextEncode", inputs: { text: negative, clip: ["30", 0] } },
  };
  let modelRef = ["28", 0];
  if (lora) {
    g["40"] = {
      class_type: "LoraLoaderModelOnly",
      inputs: { lora_name: lora.name, strength_model: lora.strength, model: modelRef },
    };
    modelRef = ["40", 0];
  }
  if (shift !== null && shift !== undefined) {
    g["31"] = {
      class_type: "ModelSamplingAuraFlow",
      inputs: { model: modelRef, shift },
    };
    modelRef = ["31", 0];
  }
  g["3"] = {
    class_type: "KSampler",
    inputs: {
      seed,
      steps,
      cfg,
      sampler_name: sampler,
      scheduler,
      denoise: 1.0,
      model: modelRef,
      positive: ["6", 0],
      negative: ["7", 0],
      latent_image: ["5", 0],
    },
  };
  g["8"] = { class_type: "VAEDecode", inputs: { samples: ["3", 0], vae: ["29", 0] } };
  g["9"] = { class_type: "SaveImage", inputs: { filename_prefix: prefix, images: ["8", 0] } };
  return g;
}

const CASES = [
  // 1. Graph parity (already verified MSE=0.0)
  { id: "parity_official", variant: "official", unet: "anima\\anima-aesthetic-v1.1.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 1024, height: 1024, steps: 30, cfg: 4.0, sampler: "er_sde", scheduler: "simple", seed: SEED_A },
  { id: "parity_kirea", variant: "kirea", unet: "anima\\anima-aesthetic-v1.1.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 1024, height: 1024, steps: 30, cfg: 4.0, sampler: "er_sde", scheduler: "simple", seed: SEED_A },

  // 2. BEFORE baselines (reproduce exact broken recent KIREA runs)
  { id: "before_aesthetic_bad", unet: "anima\\anima-aesthetic-v1.1.safetensors", prompt: PROMPT_A, negative: SDXL_GENERIC_NEG, width: 896, height: 1344, steps: 28, cfg: 6.5, sampler: "dpmpp_2m_sde", scheduler: "karras", seed: SEED_A },
  { id: "before_29v8_bad", unet: "anima\\2.9V8.safetensors", prompt: PROMPT_A, negative: SDXL_GENERIC_NEG, width: 896, height: 1344, steps: 28, cfg: 6.5, sampler: "dpmpp_2m_sde", scheduler: "karras", seed: SEED_A },
  { id: "before_29v8_cfg1", unet: "anima\\2.9V8.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 896, height: 1344, steps: 28, cfg: 1.0, sampler: "euler", scheduler: "simple", seed: SEED_A },
  { id: "before_kaleido_bad", unet: "anima\\Kaleido.safetensors", prompt: PROMPT_A, negative: SDXL_GENERIC_NEG, width: 896, height: 1344, steps: 28, cfg: 6.5, sampler: "dpmpp_2m_sde", scheduler: "karras", seed: SEED_A },

  // 3. Aesthetic v1.1 (Prompt A seed A/B + Prompt C)
  { id: "after_aesthetic_ersde", unet: "anima\\anima-aesthetic-v1.1.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 4.0, sampler: "er_sde", scheduler: "simple", seed: SEED_A },
  { id: "after_aesthetic_euler", unet: "anima\\anima-aesthetic-v1.1.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 3.5, sampler: "euler", scheduler: "simple", seed: SEED_A },
  { id: "after_aesthetic_promptC", unet: "anima\\anima-aesthetic-v1.1.safetensors", prompt: PROMPT_C, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 4.0, sampler: "er_sde", scheduler: "simple", seed: SEED_B },

  // 4. 2.9V8 (sampler/scheduler/shift/resolution/multi-prompt/multi-seed)
  { id: "after_29v8_eulera_simple", unet: "anima\\2.9V8.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 32, cfg: 4.5, sampler: "euler_ancestral", scheduler: "simple", seed: SEED_A },
  { id: "after_29v8_ersde_sgm", unet: "anima\\2.9V8.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 32, cfg: 4.5, sampler: "er_sde", scheduler: "sgm_uniform", seed: SEED_A },
  { id: "after_29v8_shift4", unet: "anima\\2.9V8.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 32, cfg: 4.5, sampler: "er_sde", scheduler: "sgm_uniform", shift: 4.0, seed: SEED_A },
  { id: "after_29v8_896x1344", unet: "anima\\2.9V8.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 896, height: 1344, steps: 32, cfg: 4.5, sampler: "euler_ancestral", scheduler: "simple", seed: SEED_A },
  { id: "after_29v8_promptB", unet: "anima\\2.9V8.safetensors", prompt: PROMPT_B, negative: ANIMA_NEG, width: 832, height: 1216, steps: 32, cfg: 4.5, sampler: "er_sde", scheduler: "sgm_uniform", seed: SEED_A },
  { id: "after_29v8_promptC", unet: "anima\\2.9V8.safetensors", prompt: PROMPT_C, negative: ANIMA_NEG, width: 832, height: 1216, steps: 32, cfg: 4.5, sampler: "euler_ancestral", scheduler: "simple", seed: SEED_B },

  // 5. Kaleido (sampler/res/multi-prompt/multi-seed)
  { id: "after_kaleido_ersde_sgm", unet: "anima\\Kaleido.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 4.8, sampler: "er_sde", scheduler: "sgm_uniform", seed: SEED_A },
  { id: "after_kaleido_eulera_norm", unet: "anima\\Kaleido.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 4.5, sampler: "euler_ancestral", scheduler: "normal", seed: SEED_A },
  { id: "after_kaleido_896x1344", unet: "anima\\Kaleido.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 896, height: 1344, steps: 30, cfg: 4.8, sampler: "er_sde", scheduler: "sgm_uniform", seed: SEED_A },
  { id: "before_kaleido_promptB", unet: "anima\\Kaleido.safetensors", prompt: PROMPT_B, negative: SDXL_GENERIC_NEG, width: 896, height: 1344, steps: 28, cfg: 6.5, sampler: "dpmpp_2m_sde", scheduler: "karras", seed: SEED_A },
  { id: "after_kaleido_promptB", unet: "anima\\Kaleido.safetensors", prompt: PROMPT_B, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 4.8, sampler: "er_sde", scheduler: "sgm_uniform", seed: SEED_A },
  { id: "after_kaleido_promptC", unet: "anima\\Kaleido.safetensors", prompt: PROMPT_C, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 4.8, sampler: "er_sde", scheduler: "sgm_uniform", seed: SEED_B },

  // 6. One obsession_anima29B_v2
  { id: "after_oneobs29b_eulera", unet: "anima\\One obsession_anima29B_v2.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 4.5, sampler: "euler_ancestral", scheduler: "normal", seed: SEED_A },
  { id: "after_oneobs29b_ersde", unet: "anima\\One obsession_anima29B_v2.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 4.5, sampler: "er_sde", scheduler: "simple", seed: SEED_A },
  { id: "after_oneobs29b_promptC", unet: "anima\\One obsession_anima29B_v2.safetensors", prompt: PROMPT_C, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 4.5, sampler: "euler_ancestral", scheduler: "normal", seed: SEED_B },

  // 7. One obsession_animaV5turbo (plus CFG 4.5 negative control)
  { id: "after_turbo_euler_8s_cfg1", unet: "anima\\One obsession_animaV5turbo.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 8, cfg: 1.0, sampler: "euler", scheduler: "simple", seed: SEED_A },
  { id: "after_turbo_ersde_10s_cfg1", unet: "anima\\One obsession_animaV5turbo.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 10, cfg: 1.0, sampler: "er_sde", scheduler: "simple", seed: SEED_A },
  { id: "before_turbo_cfg45", unet: "anima\\One obsession_animaV5turbo.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 20, cfg: 4.5, sampler: "euler", scheduler: "simple", seed: SEED_A },
  { id: "after_turbo_promptC", unet: "anima\\One obsession_animaV5turbo.safetensors", prompt: PROMPT_C, negative: ANIMA_NEG, width: 832, height: 1216, steps: 8, cfg: 1.0, sampler: "euler", scheduler: "simple", seed: SEED_B },

  // 8. Remaining 14 installed Anima models (each with creator-recommended workflow)
  { id: "after_deltamix38b", unet: "anima\\DeltaMix 3.8B V8.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 32, cfg: 4.5, sampler: "euler_ancestral", scheduler: "sgm_uniform", seed: SEED_A },
  { id: "after_deltamix38b_promptC", unet: "anima\\DeltaMix 3.8B V8.safetensors", prompt: PROMPT_C, negative: ANIMA_NEG, width: 832, height: 1216, steps: 32, cfg: 4.5, sampler: "euler_ancestral", scheduler: "sgm_uniform", seed: SEED_B },
  { id: "after_beretmix", unet: "anima\\beretMix_Anima_MangaColor_v20.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 32, cfg: 4.0, sampler: "er_sde", scheduler: "beta", seed: SEED_A },
  { id: "after_novacartoon_amv30", unet: "anima\\NovaCartoonAMV30.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 25, cfg: 5.0, sampler: "euler_ancestral", scheduler: "normal", seed: SEED_A },
  { id: "after_novaanime_amv802b", unet: "anima\\NovaAnimeAMV802B.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 28, cfg: 5.0, sampler: "euler_ancestral", scheduler: "normal", seed: SEED_A },
  { id: "after_blackberry_pie", unet: "anima\\BlackberryPieAnima.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 4.5, sampler: "er_sde", scheduler: "normal", seed: SEED_A },
  { id: "after_atomix_v2", unet: "anima\\Atomix_Anima_V2.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 28, cfg: 4.5, sampler: "er_sde", scheduler: "simple", seed: SEED_A },
  { id: "after_darkbubble_hyperb", unet: "anima\\DarkBubble_HyperB_A2.1.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 5.0, sampler: "euler_ancestral", scheduler: "normal", seed: SEED_A },
  { id: "after_diving_v9", unet: "anima\\Diving-Anima_v9.0.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 864, height: 1152, steps: 24, cfg: 4.0, sampler: "euler_ancestral", scheduler: "simple", seed: SEED_A },
  { id: "after_hoseki_lustrous", unet: "anima\\Hoseki_LustrousMix_animaBaseV1_v1.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 28, cfg: 4.5, sampler: "er_sde", scheduler: "simple", seed: SEED_A },
  { id: "after_quality_matura", unet: "anima\\QualityLearningMaturaAnimaV10.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 28, cfg: 5.0, sampler: "er_sde", scheduler: "simple", seed: SEED_A },
  { id: "after_rimixoa", unet: "anima\\Rimixoa.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 32, cfg: 3.0, sampler: "er_sde", scheduler: "simple", seed: SEED_A },
  { id: "after_hentai_studio", unet: "anima\\hentai_studio_quality-000008.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 5.0, sampler: "er_sde", scheduler: "simple", seed: SEED_A },
  { id: "after_iroka_int8", unet: "anima\\IrokaAnima-int8_convrot.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 25, cfg: 5.5, sampler: "euler_ancestral", scheduler: "simple", seed: SEED_A },
  { id: "after_preview29b_int8", unet: "anima\\Anima-2.9B-preview-v1_int8_convrot.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 28, cfg: 4.5, sampler: "euler", scheduler: "sgm_uniform", seed: SEED_A },

  // 9. rimixao5050.safetensors LoRA compatibility test
  { id: "check_rimixao_lora", unet: "anima\\anima-aesthetic-v1.1.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 20, cfg: 3.5, sampler: "er_sde", scheduler: "simple", seed: SEED_A, lora: { name: "anima\\rimixao5050.safetensors", strength: 0.65 } },
];

async function startComfy() {
  const tmpOut = path.join(OUT_DIR, "_comfy_tmp_out");
  fs.mkdirSync(tmpOut, { recursive: true });
  const proc = spawn(
    COMFY_PY,
    [
      "main.py",
      "--listen", "127.0.0.1",
      "--port", String(PORT),
      "--disable-manager-ui",
      "--reserve-vram", "1.5",
      "--output-directory", tmpOut,
    ],
    {
      cwd: COMFY_DIR,
      stdio: ["ignore", "pipe", "pipe"],
      windowsHide: true,
    }
  );
  const logLines = [];
  const onData = (chunk) => {
    for (const line of String(chunk).split(/\r?\n/)) {
      if (line.trim()) {
        logLines.push(line);
        if (logLines.length > 600) logLines.shift();
      }
    }
  };
  proc.stdout.on("data", onData);
  proc.stderr.on("data", onData);

  const deadline = Date.now() + 120000;
  while (Date.now() < deadline) {
    try {
      const r = await fetch(`${API}/system_stats`, { signal: AbortSignal.timeout(1500) });
      if (r.ok) return { proc, logLines, tmpOut };
    } catch {}
    if (proc.exitCode !== null) {
      throw new Error(`ComfyUI exited early with code ${proc.exitCode}\n${logLines.slice(-40).join("\n")}`);
    }
    await sleep(400);
  }
  throw new Error(`ComfyUI did not become ready on port ${PORT}\n${logLines.slice(-40).join("\n")}`);
}

function stopComfy(proc) {
  if (!proc?.pid) return;
  try {
    execFileSync("taskkill", ["/PID", String(proc.pid), "/T", "/F"], { stdio: "ignore", timeout: 15000 });
  } catch {}
}

async function runCase(c) {
  const t0 = Date.now();
  const prompt = buildGraph({ ...c, prefix: `anima_${c.id}` });
  const submit = await fetch(`${API}/prompt`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ prompt, client_id: "kirea_anima_opt" }),
  });
  const submitJson = await submit.json();
  if (!submit.ok || submitJson.error) {
    return { id: c.id, status: "SUBMIT_ERROR", error: submitJson.error || submitJson.node_errors || submit.status, elapsedMs: Date.now() - t0 };
  }
  const pid = submitJson.prompt_id;
  const deadline = Date.now() + 180000;
  while (Date.now() < deadline) {
    await sleep(700);
    const hr = await fetch(`${API}/history/${pid}`);
    const hist = await hr.json();
    const entry = hist[pid];
    if (!entry) continue;
    if (entry.status?.status_str === "error") {
      return { id: c.id, status: "EXEC_ERROR", messages: entry.status?.messages, elapsedMs: Date.now() - t0 };
    }
    const outputs = entry.outputs || {};
    const outNode = c.variant === "official" ? outputs["46"] : outputs["9"];
    const imgInfo = outNode?.images?.[0];
    if (imgInfo) {
      const qs = new URLSearchParams({ filename: imgInfo.filename, subfolder: imgInfo.subfolder || "", type: imgInfo.type || "output" });
      const vr = await fetch(`${API}/view?${qs}`);
      const buf = Buffer.from(await vr.arrayBuffer());
      const outPath = path.join(IMG_DIR, `${c.id}.png`);
      fs.writeFileSync(outPath, buf);
      const sha256 = crypto.createHash("sha256").update(buf).digest("hex");
      return {
        id: c.id,
        status: "OK",
        unet: c.unet,
        seed: c.seed,
        width: c.width,
        height: c.height,
        steps: c.steps,
        cfg: c.cfg,
        sampler: c.sampler,
        scheduler: c.scheduler,
        shift: c.shift ?? null,
        lora: c.lora ?? null,
        elapsedMs: Date.now() - t0,
        bytes: buf.length,
        sha256,
        file: `images/${c.id}.png`,
      };
    }
  }
  return { id: c.id, status: "TIMEOUT", elapsedMs: Date.now() - t0 };
}

async function freeMemory() {
  try {
    await fetch(`${API}/free`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ unload_models: true, free_memory: true }),
    });
  } catch {}
}

async function main() {
  fs.mkdirSync(IMG_DIR, { recursive: true });
  const res = checkResources();
  console.log(`Pre-flight GPU: ${res.vramUsedMB} MiB used, ${res.vramFreeMB} MiB free / ${res.vramTotalMB} MiB total | RAM free: ${res.ramFreeMB}/${res.ramTotalMB} MiB`);
  if (res.externalApps.length) {
    console.log(`External GPU apps detected: ${res.externalApps.join(", ")}`);
  }
  if (res.vramFreeMB < MIN_FREE_VRAM_MIB || res.ramFreeMB < MIN_FREE_RAM_MIB) {
    const blocked = {
      checkedAt: new Date().toISOString(),
      status: "BLOCKED_INSUFFICIENT_RESOURCES",
      minRequiredVramMiB: MIN_FREE_VRAM_MIB,
      minRequiredRamMiB: MIN_FREE_RAM_MIB,
      ...res,
    };
    const outBlocked = path.join(OUT_DIR, "vram-blocked-status.json");
    fs.writeFileSync(outBlocked, JSON.stringify(blocked, null, 2));
    console.error(`ABORTING: insufficient free VRAM (${res.vramFreeMB} MiB < ${MIN_FREE_VRAM_MIB}) or RAM (${res.ramFreeMB} MiB < ${MIN_FREE_RAM_MIB}).`);
    if (res.externalApps.length) {
      console.error(`Close/pause external GPU apps first: ${res.externalApps.join(", ")}`);
    }
    process.exit(2);
  }

  const outJson = path.join(OUT_DIR, "comparison-results.json");
  let prevMap = new Map();
  if (!FRESH && fs.existsSync(outJson)) {
    try {
      const prev = JSON.parse(fs.readFileSync(outJson, "utf8"));
      for (const r of prev.results || []) {
        if (r.status === "OK") prevMap.set(r.id, r);
      }
    } catch {}
  }

  const toRun = CASES.filter((c) => {
    if (FRESH) return true;
    const p = path.join(IMG_DIR, `${c.id}.png`);
    return !(fs.existsSync(p) && fs.statSync(p).size > 10_000);
  });

  const results = [];
  for (const c of CASES) {
    const p = path.join(IMG_DIR, `${c.id}.png`);
    if (!FRESH && fs.existsSync(p) && fs.statSync(p).size > 10_000) {
      const existing = prevMap.get(c.id);
      if (existing) {
        results.push(existing);
      } else {
        const buf = fs.readFileSync(p);
        results.push({
          id: c.id,
          status: "OK",
          resumedFromDisk: true,
          unet: c.unet,
          seed: c.seed,
          width: c.width,
          height: c.height,
          steps: c.steps,
          cfg: c.cfg,
          sampler: c.sampler,
          scheduler: c.scheduler,
          shift: c.shift ?? null,
          lora: c.lora ?? null,
          bytes: buf.length,
          sha256: crypto.createHash("sha256").update(buf).digest("hex"),
          file: `images/${c.id}.png`,
        });
      }
    }
  }

  console.log(`Total cases: ${CASES.length} | Resumed: ${results.length} | To run: ${toRun.length}`);
  if (toRun.length > 0) {
    const { proc, logLines, tmpOut } = await startComfy();
    let prevUnet = null;
    try {
      for (let i = 0; i < toRun.length; i++) {
        const c = toRun[i];
        if (prevUnet && prevUnet !== c.unet) {
          await freeMemory();
        }
        prevUnet = c.unet;
        console.log(`[${i + 1}/${toRun.length}] ${c.id} (${path.basename(c.unet)}, seed=${c.seed}, ${c.width}x${c.height}, ${c.steps}s, cfg=${c.cfg}, ${c.sampler}/${c.scheduler}${c.shift != null ? `, shift=${c.shift}` : ""}${c.lora ? `, lora=${path.basename(c.lora.name)}` : ""})...`);
        const beforeLogLen = logLines.length;
        const r = await runCase(c);
        const caseLogs = logLines.slice(beforeLogLen).filter((l) => /warn|error|not loaded|missing|unexpected|quant|convrot|mismatch|lora key/i.test(l));
        if (caseLogs.length) r.warnings = caseLogs.slice(0, 15);
        results.push(r);
        console.log(`   -> ${r.status} ${r.elapsedMs}ms ${r.bytes ? `(${(r.bytes / 1024).toFixed(0)} KiB)` : ""} ${r.error ? JSON.stringify(r.error) : ""}${r.warnings ? ` [warns=${r.warnings.length}]` : ""}`);
      }
    } finally {
      stopComfy(proc);
      await sleep(1500);
      if (fs.existsSync(tmpOut)) fs.rmSync(tmpOut, { recursive: true, force: true });
    }
  }

  const order = new Map(CASES.map((c, idx) => [c.id, idx]));
  results.sort((a, b) => (order.get(a.id) ?? 999) - (order.get(b.id) ?? 999));

  const report = {
    measuredAt: new Date().toISOString(),
    preflight: res,
    seeds: { SEED_A, SEED_B },
    promptA: PROMPT_A,
    promptB: PROMPT_B,
    promptC: PROMPT_C,
    animaNeg: ANIMA_NEG,
    sdxlGenericNeg: SDXL_GENERIC_NEG,
    results,
  };
  fs.writeFileSync(outJson, JSON.stringify(report, null, 2));
  console.log(`Wrote ${outJson} (${results.filter((r) => r.status === "OK").length}/${CASES.length} OK)`);
}

main().catch((err) => {
  console.error("FAILED:", err);
  process.exit(1);
});
