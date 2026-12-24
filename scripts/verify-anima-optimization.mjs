// Controlled Anima root-cause & visual comparison harness against local ComfyUI 0.45.2.
// Generates deterministic PNGs using identical prompts & seed (420420) without touching
// %APPDATA%\ai-image-studio-desktop\kirea-studio.db or %USERPROFILE%\Pictures\Kirea Studio.
// Usage: node scripts/verify-anima-optimization.mjs
import { spawn, execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";

const REPO = path.resolve(import.meta.dirname, "..");
const OUT_DIR = path.join(REPO, "docs", "migration", "benchmarks", "2026-12-24-anima-optimization");
const IMG_DIR = path.join(OUT_DIR, "images");
const COMFY_DIR = "C:\\Users\\Harris\\Documents\\ComfyUI\\TES\\ComfyUI";
const COMFY_PY = path.join(COMFY_DIR, ".venv", "Scripts", "python.exe");
const PORT = 8199;
const API = `http://127.0.0.1:${PORT}`;
const SEED = 420420;

const PROMPT_A =
  "masterpiece, best quality, score_7, year 2025, newest, highres, absurdres, 1girl, solo, silver hair, amber eyes, soft smile, wearing a tailored dark navy wool coat with brass buttons and a crimson scarf, holding a porcelain teacup with both hands, detailed fingers, warm cafe window lighting, shallow depth of field, rich anime illustration, crisp clean linework";

const PROMPT_B =
  "masterpiece, best quality, score_7, year 2025, newest, highres, absurdres, 1girl, solo, full body, dynamic walking pose, long flowing auburn hair, emerald eyes, white pleated skirt, brown leather boots, cropped olive jacket, cobblestone Kyoto alleyway at golden hour, glowing paper lanterns, cherry blossom petals drifting in the wind, cinematic wide framing, detailed background architecture, crisp anime illustration";

const ANIMA_NEG =
  "worst quality, low quality, score_1, score_2, score_3, artist name, blurry, jpeg artifacts, chromatic aberration";

const SDXL_GENERIC_NEG = "blurry, lowres, watermark, artifacts, distorted anatomy";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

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
  seed = SEED,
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
  // 1. Graph parity (official template vs KIREA t2i_anima_base)
  { id: "parity_official", variant: "official", unet: "anima\\anima-aesthetic-v1.1.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 1024, height: 1024, steps: 30, cfg: 4.0, sampler: "er_sde", scheduler: "simple" },
  { id: "parity_kirea", variant: "kirea", unet: "anima\\anima-aesthetic-v1.1.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 1024, height: 1024, steps: 30, cfg: 4.0, sampler: "er_sde", scheduler: "simple" },

  // 2. BEFORE — reproduce exact broken recent KIREA runs
  { id: "before_aesthetic_bad", unet: "anima\\anima-aesthetic-v1.1.safetensors", prompt: PROMPT_A, negative: SDXL_GENERIC_NEG, width: 896, height: 1344, steps: 28, cfg: 6.5, sampler: "dpmpp_2m_sde", scheduler: "karras" },
  { id: "before_29v8_bad", unet: "anima\\2.9V8.safetensors", prompt: PROMPT_A, negative: SDXL_GENERIC_NEG, width: 896, height: 1344, steps: 28, cfg: 6.5, sampler: "dpmpp_2m_sde", scheduler: "karras" },
  { id: "before_29v8_cfg1", unet: "anima\\2.9V8.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 896, height: 1344, steps: 28, cfg: 1.0, sampler: "euler", scheduler: "simple" },
  { id: "before_kaleido_bad", unet: "anima\\Kaleido.safetensors", prompt: PROMPT_A, negative: SDXL_GENERIC_NEG, width: 896, height: 1344, steps: 28, cfg: 6.5, sampler: "dpmpp_2m_sde", scheduler: "karras" },

  // 3. AFTER — optimal workflow sweep across key Anima models
  { id: "after_aesthetic_ersde", unet: "anima\\anima-aesthetic-v1.1.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 4.0, sampler: "er_sde", scheduler: "simple" },
  { id: "after_aesthetic_euler", unet: "anima\\anima-aesthetic-v1.1.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 3.5, sampler: "euler", scheduler: "simple" },

  { id: "after_29v8_eulera_simple", unet: "anima\\2.9V8.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 32, cfg: 4.5, sampler: "euler_ancestral", scheduler: "simple" },
  { id: "after_29v8_ersde_sgm", unet: "anima\\2.9V8.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 32, cfg: 4.5, sampler: "er_sde", scheduler: "sgm_uniform" },
  { id: "after_29v8_shift4", unet: "anima\\2.9V8.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 32, cfg: 4.5, sampler: "er_sde", scheduler: "sgm_uniform", shift: 4.0 },
  { id: "after_29v8_896x1344", unet: "anima\\2.9V8.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 896, height: 1344, steps: 32, cfg: 4.5, sampler: "er_sde", scheduler: "sgm_uniform" },

  { id: "after_kaleido_ersde_sgm", unet: "anima\\Kaleido.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 4.8, sampler: "er_sde", scheduler: "sgm_uniform" },
  { id: "after_kaleido_eulera_norm", unet: "anima\\Kaleido.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 4.5, sampler: "euler_ancestral", scheduler: "normal" },
  { id: "after_kaleido_896x1344", unet: "anima\\Kaleido.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 896, height: 1344, steps: 30, cfg: 4.8, sampler: "er_sde", scheduler: "sgm_uniform" },

  { id: "after_oneobs29b_eulera", unet: "anima\\One obsession_anima29B_v2.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 4.5, sampler: "euler_ancestral", scheduler: "normal" },
  { id: "after_oneobs29b_ersde", unet: "anima\\One obsession_anima29B_v2.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 4.5, sampler: "er_sde", scheduler: "simple" },

  // 4. Newly installed One obsession_animaV5turbo (plus CFG 4.5 negative control)
  { id: "after_turbo_euler_8s_cfg1", unet: "anima\\One obsession_animaV5turbo.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 8, cfg: 1.0, sampler: "euler", scheduler: "simple" },
  { id: "after_turbo_ersde_10s_cfg1", unet: "anima\\One obsession_animaV5turbo.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 10, cfg: 1.0, sampler: "er_sde", scheduler: "simple" },
  { id: "before_turbo_cfg45", unet: "anima\\One obsession_animaV5turbo.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 20, cfg: 4.5, sampler: "euler", scheduler: "simple" },

  // 5. Special architecture checks (52-block 3.8B, baked-VAE, INT8 ConvRot models)
  { id: "after_deltamix38b", unet: "anima\\DeltaMix 3.8B V8.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 32, cfg: 4.5, sampler: "euler_ancestral", scheduler: "sgm_uniform" },
  { id: "after_beretmix", unet: "anima\\beretMix_Anima_MangaColor_v20.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 32, cfg: 4.0, sampler: "er_sde", scheduler: "beta" },
  { id: "after_iroka_int8", unet: "anima\\IrokaAnima-int8_convrot.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 25, cfg: 5.5, sampler: "euler_ancestral", scheduler: "simple" },
  { id: "after_preview29b_int8", unet: "anima\\Anima-2.9B-preview-v1_int8_convrot.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 28, cfg: 4.5, sampler: "euler", scheduler: "sgm_uniform" },

  // 6. Full-body + environment composition check (Before vs After)
  { id: "before_kaleido_promptB", unet: "anima\\Kaleido.safetensors", prompt: PROMPT_B, negative: SDXL_GENERIC_NEG, width: 896, height: 1344, steps: 28, cfg: 6.5, sampler: "dpmpp_2m_sde", scheduler: "karras" },
  { id: "after_kaleido_promptB", unet: "anima\\Kaleido.safetensors", prompt: PROMPT_B, negative: ANIMA_NEG, width: 832, height: 1216, steps: 30, cfg: 4.8, sampler: "er_sde", scheduler: "sgm_uniform" },
  { id: "after_29v8_promptB", unet: "anima\\2.9V8.safetensors", prompt: PROMPT_B, negative: ANIMA_NEG, width: 832, height: 1216, steps: 32, cfg: 4.5, sampler: "er_sde", scheduler: "sgm_uniform" },

  // 7. Rimixoa vs rimixao5050.safetensors LoRA test
  { id: "check_rimixao_lora", unet: "anima\\anima-aesthetic-v1.1.safetensors", prompt: PROMPT_A, negative: ANIMA_NEG, width: 832, height: 1216, steps: 20, cfg: 3.5, sampler: "er_sde", scheduler: "simple", lora: { name: "anima\\rimixao5050.safetensors", strength: 0.65 } },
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
        if (logLines.length > 400) logLines.shift();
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
  const deadline = Date.now() + 240000;
  while (Date.now() < deadline) {
    await sleep(800);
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
  console.log("Starting isolated ComfyUI on port", PORT);
  const { proc, logLines, tmpOut } = await startComfy();
  const results = [];
  let prevUnet = null;
  try {
    for (let i = 0; i < CASES.length; i++) {
      const c = CASES[i];
      if (prevUnet && prevUnet !== c.unet) {
        await freeMemory();
      }
      prevUnet = c.unet;
      console.log(`[${i + 1}/${CASES.length}] ${c.id} (${path.basename(c.unet)}, ${c.width}x${c.height}, ${c.steps}s, cfg=${c.cfg}, ${c.sampler}/${c.scheduler}${c.shift != null ? `, shift=${c.shift}` : ""})...`);
      const beforeLogLen = logLines.length;
      const res = await runCase(c);
      // Capture any warning/error/lora-key-not-loaded log lines for this case
      const caseLogs = logLines.slice(beforeLogLen).filter((l) => /warn|error|not loaded|missing|unexpected|quant|convrot|mismatch/i.test(l));
      if (caseLogs.length) res.warnings = caseLogs.slice(0, 12);
      results.push(res);
      console.log(`   -> ${res.status} ${res.elapsedMs}ms ${res.bytes ? `(${(res.bytes / 1024).toFixed(0)} KiB)` : ""} ${res.error ? JSON.stringify(res.error) : ""}${res.warnings ? ` [warns=${res.warnings.length}]` : ""}`);
    }
  } finally {
    stopComfy(proc);
    await sleep(1500);
    if (fs.existsSync(tmpOut)) fs.rmSync(tmpOut, { recursive: true, force: true });
  }

  const report = {
    measuredAt: new Date().toISOString(),
    seed: SEED,
    promptA: PROMPT_A,
    promptB: PROMPT_B,
    animaNeg: ANIMA_NEG,
    sdxlGenericNeg: SDXL_GENERIC_NEG,
    results,
  };
  const outJson = path.join(OUT_DIR, "comparison-results.json");
  fs.writeFileSync(outJson, JSON.stringify(report, null, 2));
  console.log("Wrote", outJson);
}

main().catch((err) => {
  console.error("FAILED:", err);
  process.exit(1);
});
