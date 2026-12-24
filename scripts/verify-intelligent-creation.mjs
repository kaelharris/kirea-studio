// Reproducible M03 + M04 Intelligent Creation live qualification harness.
// Drives the standalone release kirea-studio.exe over CDP against local ComfyUI:
//   1. Create 2.0 UI: Model Intelligence strip, LoRA picker modal, Models handoff button
//   2. Model Hub 2.0 UI: "Use Model" on Anima & MOSS-Image diffusion models, readiness & VRAM fit pills
//   3. Live validateJob() matrix: Illustrious compatible, SDXL cross-pair warning, Pony/Anima blocking error, Anima compatible
//   4. Real RTX 4070 Ti SUPER generations & model switching across all 4 installed image architectures:
//        - illustrious (flanime_v50f + compatible Illustrious LoRA)
//        - anima (2.9V8 Split DiT + qwen_3_06b_base + qwen_image_vae)
//        - krea2 (lustify-v10-krea-turbo-fp8 + qwen3vl_4b_fp8_scaled + ae)
//        - moss_image (PornMaster_Moss_MIX_V2_int8_convrot + qwen3.5_9b_w4a8_gptq + flux2-vae_small)
//   5. Download stack health (curated catalog, generic/Civitai lists, Civitai/HF connection checks)
//   6. Reclaims GPU, stops owned ComfyUI, cleans up all benchmark jobs/images, restores settings, asserts residual=0.
// Usage: node scripts/verify-intelligent-creation.mjs <out.json>
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const outFile = process.argv[2] || "docs/migration/benchmarks/2026-12-24-m03-m04/multi-arch-qualification.json";
const repo = path.resolve(import.meta.dirname, "..");
const exe = path.join(repo, "src-tauri", "target", "release", "kirea-studio.exe");
const port = 9484;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const IL_MODEL = "illustrious\\flanime_v50f.fp16.safetensors";
const IL_LORA = "illustrious\\Body Type Slider - Illustrious_alpha1.0_rank4_noxattn_last.safetensors";
const SDXL_LORA = "smoke_test_animixy_lora.safetensors";
const PONY_LORA = "pony\\multiple_insertions_v0.2-pony.safetensors";
const ANIMA_MODEL = "anima\\2.9V8.safetensors";
const ANIMA_LORA = "anima\\anima-highres-aesthetic-boost.safetensors";
const KREA2_MODEL = "krea2\\lustify-v10-krea-turbo-fp8.safetensors";
const MOSS_MODEL = "moss_image\\PornMaster_Moss_MIX_V2_int8_convrot.safetensors";

const child = spawn(exe, [], {
  cwd: repo,
  env: {
    ...process.env,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    KIREA_UPDATE_STARTUP_DELAY_MS: "100000000",
  },
  stdio: "ignore",
  windowsHide: false,
});

function psTree(rootPid) {
  const script = `
$all = Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId
$ids = New-Object System.Collections.Generic.HashSet[int]
$null = $ids.Add(${rootPid})
$changed = $true
while ($changed) {
  $changed = $false
  foreach ($p in $all) {
    if ($ids.Contains([int]$p.ParentProcessId) -and -not $ids.Contains([int]$p.ProcessId)) {
      $null = $ids.Add([int]$p.ProcessId); $changed = $true
    }
  }
}
@($ids) | ConvertTo-Json -Compress`;
  const raw = execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", script], { encoding: "utf8" }).trim();
  if (!raw) return [];
  const parsed = JSON.parse(raw);
  return Array.isArray(parsed) ? parsed : [parsed];
}

let ws;
const errors = [];
try {
  let target = null;
  const deadline = Date.now() + 30000;
  while (Date.now() < deadline) {
    try {
      const res = await fetch(`http://127.0.0.1:${port}/json`, { signal: AbortSignal.timeout(800) });
      const list = await res.json();
      target = list.find((t) => t.type === "page" && String(t.url).includes("tauri.localhost"));
      if (target) break;
    } catch {}
    await sleep(100);
  }
  if (!target) throw new Error("CDP target not found");

  ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    ws.addEventListener("open", resolve, { once: true });
    ws.addEventListener("error", reject, { once: true });
  });

  let nextId = 1;
  const pending = new Map();
  ws.addEventListener("message", (evt) => {
    const msg = JSON.parse(String(evt.data));
    if (msg.method === "Runtime.exceptionThrown") {
      errors.push({ kind: "exception", text: msg.params?.exceptionDetails?.exception?.description || msg.params?.exceptionDetails?.text });
    } else if (msg.method === "Runtime.consoleAPICalled" && msg.params?.type === "error") {
      errors.push({ kind: "console.error", text: (msg.params?.args || []).map((a) => a.value ?? a.description ?? "").join(" ") });
    }
    if (msg.id && pending.has(msg.id)) {
      const { resolve, reject } = pending.get(msg.id);
      pending.delete(msg.id);
      if (msg.error) reject(new Error(JSON.stringify(msg.error)));
      else resolve(msg.result);
    }
  });
  const call = (method, params = {}) => new Promise((resolve, reject) => {
    const id = nextId++;
    pending.set(id, { resolve, reject });
    ws.send(JSON.stringify({ id, method, params }));
  });
  const evaluate = async (expression) => {
    const r = await call("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true, timeout: 600000 });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text);
    return r.result.value;
  };

  await call("Runtime.enable");
  await call("Page.enable");

  for (let i = 0; i < 60; i++) {
    const ok = await evaluate(`document.title === 'Kirea Studio' && !!window.kirea && !!window.kirea.validateJob && document.querySelector('h1')?.textContent?.trim() === 'Create'`).catch(() => false);
    if (ok) break;
    await sleep(150);
  }
  await sleep(400);

  const report = await evaluate(`(async () => {
    const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
    const report = { startedAt: new Date().toISOString() };

    const makeReq = ({ workflowId, checkpoint, steps, cfg, sampler, scheduler, seed, prompt, loras = [] }) => ({
      workflowId,
      mode: "txt2img",
      prompt,
      negativePrompt: "blurry, lowres, watermark",
      checkpoint,
      vae: null,
      loras,
      aspectRatio: "1:1",
      width: 1024,
      height: 1024,
      steps,
      cfg,
      sampler,
      scheduler,
      seed,
      randomSeed: false,
      batchCount: 1,
      batchSize: 1,
      outputFormat: "png",
      inputImagePath: null,
      denoise: 1.0,
      layoutJson: null,
      hiresFix: { enabled: false, upscaler: "latent_bislerp", scale: 1.5, steps: 10, denoise: 0.4 },
      upscale: { upscaler: "", scale: 4 },
    });

    // 1. Create 2.0 UI checks
    const createHasLoraBtn = Array.from(document.querySelectorAll('button')).some((b) => (b.textContent || '').trim().startsWith('LoRAs'));
    const createHasModelsBtn = Array.from(document.querySelectorAll('button')).some((b) => (b.textContent || '').trim() === 'Models');
    const createHasReadyOrMissing = document.body.innerText.includes('Ready') || document.body.innerText.includes('Missing:');
    const createHasVramFit = document.body.innerText.includes('GB · Optimal') || document.body.innerText.includes('GB · Tight') || document.body.innerText.includes('GB · Offload') || document.body.innerText.includes('GB · Heavy');
    report.createUi = { createHasLoraBtn, createHasModelsBtn, createHasReadyOrMissing, createHasVramFit };

    // Open LoRA picker from Creative Mode and close
    const loraBtn = Array.from(document.querySelectorAll('button')).find((b) => (b.textContent || '').trim().startsWith('LoRAs'));
    let loraModalOpened = false;
    if (loraBtn) {
      loraBtn.click();
      await sleep(300);
      loraModalOpened = !!document.querySelector('[role="dialog"]');
      const closeBtn = document.querySelector('[role="dialog"] button[aria-label="Close dialog"]');
      if (closeBtn) closeBtn.click();
      await sleep(200);
    }
    report.createUi.loraModalOpened = loraModalOpened;

    // 2. Model Hub 2.0 UI checks (navigate, wait for lazy chunk, filter diffusion models / anima & moss)
    const navModels = Array.from(document.querySelectorAll('aside nav button')).find((b) => (b.textContent || '').trim() === 'Model Hub');
    if (navModels) {
      navModels.click();
      for (let i = 0; i < 60; i++) {
        if (document.querySelector('input[aria-label="Search installed models"]')) break;
        await sleep(100);
      }
      await sleep(350);
    }
    const searchInput = document.querySelector('input[aria-label="Search installed models"]');
    const setSearch = (v) => {
      if (!searchInput) return;
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
      setter.call(searchInput, v);
      searchInput.dispatchEvent(new Event('input', { bubbles: true }));
    };
    setSearch('2.9V8');
    await sleep(350);
    const animaUseBtn = Array.from(document.querySelectorAll('button')).some((b) => (b.textContent || '').trim() === 'Use Model');
    const animaReadyPill = document.body.innerText.includes('Ready');
    setSearch('PornMaster_Moss');
    await sleep(350);
    const mossUseBtn = Array.from(document.querySelectorAll('button')).some((b) => (b.textContent || '').trim() === 'Use Model');
    const mossReadyPill = document.body.innerText.includes('Ready');
    setSearch('');
    await sleep(200);
    report.modelHubUi = { animaUseBtn, animaReadyPill, mossUseBtn, mossReadyPill };

    // 3. Live validateJob() LoRA compatibility matrix
    report.validationMatrix = {
      illustriousCompatibleLora: await window.kirea.validateJob(makeReq({
        workflowId: "t2i_illustrious_base", checkpoint: ${JSON.stringify(IL_MODEL)},
        steps: 8, cfg: 6.0, sampler: "euler_ancestral", scheduler: "normal", seed: 1, prompt: "portrait",
        loras: [{ name: ${JSON.stringify(IL_LORA)}, strengthModel: 0.4, strengthClip: 0.4 }],
      })),
      sdxlCrossPairOnIllustrious: await window.kirea.validateJob(makeReq({
        workflowId: "t2i_illustrious_base", checkpoint: ${JSON.stringify(IL_MODEL)},
        steps: 8, cfg: 6.0, sampler: "euler_ancestral", scheduler: "normal", seed: 2, prompt: "portrait",
        loras: [{ name: ${JSON.stringify(SDXL_LORA)}, strengthModel: 0.5, strengthClip: 0.5 }],
      })),
      ponyIncompatibleOnIllustrious: await window.kirea.validateJob(makeReq({
        workflowId: "t2i_illustrious_base", checkpoint: ${JSON.stringify(IL_MODEL)},
        steps: 8, cfg: 6.0, sampler: "euler_ancestral", scheduler: "normal", seed: 3, prompt: "portrait",
        loras: [{ name: ${JSON.stringify(PONY_LORA)}, strengthModel: 0.5, strengthClip: 0.5 }],
      })),
      animaIncompatibleOnIllustrious: await window.kirea.validateJob(makeReq({
        workflowId: "t2i_illustrious_base", checkpoint: ${JSON.stringify(IL_MODEL)},
        steps: 8, cfg: 6.0, sampler: "euler_ancestral", scheduler: "normal", seed: 4, prompt: "portrait",
        loras: [{ name: ${JSON.stringify(ANIMA_LORA)}, strengthModel: 0.5, strengthClip: 0.5 }],
      })),
      animaCompatibleLora: await window.kirea.validateJob(makeReq({
        workflowId: "t2i_anima_base", checkpoint: ${JSON.stringify(ANIMA_MODEL)},
        steps: 8, cfg: 4.5, sampler: "euler_ancestral", scheduler: "simple", seed: 5, prompt: "portrait",
        loras: [{ name: ${JSON.stringify(ANIMA_LORA)}, strengthModel: 0.5, strengthClip: 0.5 }],
      })),
      krea2Dependencies: await window.kirea.validateJob(makeReq({
        workflowId: "t2i_krea2_base", checkpoint: ${JSON.stringify(KREA2_MODEL)},
        steps: 6, cfg: 1.0, sampler: "euler", scheduler: "simple", seed: 6, prompt: "portrait",
      })),
      mossDependencies: await window.kirea.validateJob(makeReq({
        workflowId: "t2i_moss_image", checkpoint: ${JSON.stringify(MOSS_MODEL)},
        steps: 6, cfg: 2.5, sampler: "er_sde", scheduler: "simple", seed: 7, prompt: "portrait",
      })),
    };

    // 4. Download stack health
    const catalog = await window.kirea.getCuratedCatalog();
    const downloads = await window.kirea.listDownloads();
    const civitaiDownloads = await window.kirea.listCivitaiDownloads();
    const civitaiTest = await window.kirea.testCivitaiConnection().catch((e) => ({ ok: false, error: String(e) }));
    const hfTest = await window.kirea.testHuggingFaceConnection().catch((e) => ({ ok: false, error: String(e) }));
    report.downloadsHealth = {
      catalogCount: catalog.length,
      genericDownloadsCount: downloads.length,
      civitaiDownloadsCount: civitaiDownloads.length,
      civitaiTest,
      hfTest,
    };

    // 5. Real multi-architecture GPU generation & model switching
    const origSettings = await window.kirea.getSettings();
    const createdJobIds = [];
    const createdImageIds = [];
    const beforeImgIds = new Set((await window.kirea.listImages({ limit: 2000 })).map((i) => i.id));
    report.generations = {};

    const waitJob = async (jobId) => {
      let peakVramUsedMB = 0;
      const dl = Date.now() + 300000;
      while (Date.now() < dl) {
        const jobs = await window.kirea.listJobs();
        const j = jobs.find((x) => x.id === jobId);
        if (!j) throw new Error("Job disappeared: " + jobId);
        if (["COMPLETED", "FAILED", "CANCELLED"].includes(j.status)) {
          return { status: j.status, errorKind: j.errorKind, errorMessage: j.errorMessage, progressStep: j.progressStep, progressMax: j.progressMax, outputCount: (j.outputPaths || []).length, peakVramUsedMB };
        }
        const hw = await window.kirea.getHardwareStats();
        if (hw.vramUsedMB > peakVramUsedMB) peakVramUsedMB = hw.vramUsedMB;
        await sleep(500);
      }
      throw new Error("Job timeout: " + jobId);
    };

    try {
      await window.kirea.updateSettings({ resourceProfile: "adaptive", performanceProfile: "balanced" });
      await window.kirea.startRuntime();

      const cases = [
        {
          key: "illustrious_with_lora",
          req: makeReq({
            workflowId: "t2i_illustrious_base", checkpoint: ${JSON.stringify(IL_MODEL)},
            steps: 8, cfg: 6.0, sampler: "euler_ancestral", scheduler: "normal", seed: 20301,
            prompt: "1girl, silver hair, studio lighting, crisp lineart",
            loras: [{ name: ${JSON.stringify(IL_LORA)}, strengthModel: 0.3, strengthClip: 0.3 }],
          }),
        },
        {
          key: "anima_split_dit",
          req: makeReq({
            workflowId: "t2i_anima_base", checkpoint: ${JSON.stringify(ANIMA_MODEL)},
            steps: 8, cfg: 4.5, sampler: "euler_ancestral", scheduler: "simple", seed: 20302,
            prompt: "masterpiece, 1girl, lantern light, courtyard night",
          }),
        },
        {
          key: "krea2_turbo",
          req: makeReq({
            workflowId: "t2i_krea2_base", checkpoint: ${JSON.stringify(KREA2_MODEL)},
            steps: 6, cfg: 1.0, sampler: "euler", scheduler: "simple", seed: 20303,
            prompt: "editorial studio portrait of a sculptor, warm key light, film grain",
          }),
        },
        {
          key: "moss_image_split",
          req: makeReq({
            workflowId: "t2i_moss_image", checkpoint: ${JSON.stringify(MOSS_MODEL)},
            steps: 6, cfg: 2.5, sampler: "er_sde", scheduler: "simple", seed: 20304,
            prompt: "minimalist ceramic vase on oak table, morning window light, photography",
          }),
        },
      ];

      for (const tc of cases) {
        const t0 = performance.now();
        try {
          const [job] = await window.kirea.submitJob(tc.req);
          createdJobIds.push(job.id);
          const res = await waitJob(job.id);
          const wallMs = Math.round(performance.now() - t0);
          report.generations[tc.key] = { workflowId: tc.req.workflowId, model: tc.req.checkpoint, wallMs, ...res };
        } catch (err) {
          report.generations[tc.key] = { workflowId: tc.req.workflowId, model: tc.req.checkpoint, status: "SUBMIT_ERROR", errorMessage: String(err), wallMs: Math.round(performance.now() - t0) };
        }
      }

      report.reclaimStop = await window.kirea.reclaimResources(true);
    } finally {
      await window.kirea.updateSettings({
        performanceProfile: origSettings.performanceProfile,
        ...(origSettings.resourceProfile ? { resourceProfile: origSettings.resourceProfile } : {}),
      }).catch(() => undefined);

      const afterImgs = await window.kirea.listImages({ limit: 2000 });
      for (const img of afterImgs) {
        if (!beforeImgIds.has(img.id)) {
          createdImageIds.push(img.id);
          await window.kirea.deleteImage(img.id).catch(() => undefined);
        }
      }
      if (createdJobIds.length > 0) {
        await window.kirea.deleteJobs(createdJobIds).catch(() => undefined);
      }
      report.cleanedUp = { jobs: createdJobIds.length, images: createdImageIds.length };
    }

    return report;
  })()`);

  fs.mkdirSync(path.dirname(path.resolve(repo, outFile)), { recursive: true });
  fs.writeFileSync(path.resolve(repo, outFile), JSON.stringify({ ...report, errors }, null, 2));
  console.log(JSON.stringify({ ...report, errors }, null, 2));

  const knownPids = psTree(child.pid);
  ws.close();
  execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", `$p = Get-Process -Id ${child.pid} -ErrorAction SilentlyContinue; if ($p) { $null = $p.CloseMainWindow() }`]);
  let exited = false;
  for (let i = 0; i < 40; i++) {
    try { process.kill(child.pid, 0); } catch { exited = true; break; }
    await sleep(200);
  }
  await sleep(1000);
  const residual = knownPids.filter((pid) => {
    try { process.kill(pid, 0); return true; } catch { return false; }
  });
  console.log(`Close check: exited=${exited} knownPids=${knownPids.length} residual=${residual.length}`);
  if (errors.length > 0 || !exited || residual.length > 0) process.exitCode = 1;
} finally {
  try { ws?.close(); } catch {}
  try { process.kill(child.pid); } catch {}
}
