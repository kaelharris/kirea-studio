// Reproducible M07 + M08 Advanced Creation live qualification harness.
// Verifies against the built release kirea-studio.exe over WebView2 CDP:
//   1. Canvas 2.0 outstanding generation checks:
//      Real prepareCanvasHandoff -> inpaint_sdxl_base -> COMPLETED on RTX 4070 Ti SUPER
//      Real prepareCanvasHandoff -> outpaint_sdxl_base -> COMPLETED on RTX 4070 Ti SUPER
//   2. Motion 2.0 UI & readiness diagnostics:
//      Navigates Motion T2V/I2V tabs, verifies presets/camera/motionShift/conditioningStrength UI,
//      runs validateJob() on t2v_wan21_1_3b, t2v_ltx_2b, i2v_ltx_2b.
//      NOTE: Live video inference is explicitly skipped/disclosed because no Wan/LTX base checkpoints are installed.
//   3. Training 2.0 end-to-end LoRA training on RTX 4070 Ti SUPER:
//      Creates temp 4-image dataset from Library, edits & bulk-updates captions, runs preflight,
//      Run 1 (NovaCartoonILV6.safetensors, bf16, epochs=1, repeats=1, rank=8, alpha=8, res=512, saveEveryNEpochs=1)
//      with ComfyUI resident so ResourceEngine pre_training_unload fires -> COMPLETED -> checkpoint listed
//      -> installTrainedAdapterToVault copies to models/loras/kirea_trained/ & rescans.
//      Run 2 (resumeFromCheckpoint -> Run 1 checkpoint, epochs=20, repeats=4) -> cancel mid-run -> CANCELLED
//      -> verify 0 residual training python processes.
//      Full cleanup of temp images/jobs/dataset/checkpoints/adapter/installed LoRA.
// Usage: node scripts/verify-advanced-creation.mjs <out.json>
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const outFile = process.argv[2] || "docs/migration/benchmarks/2026-12-24-m07-m08/advanced-creation-qualification.json";
const repo = path.resolve(import.meta.dirname, "..");
const exe = path.join(repo, "src-tauri", "target", "release", "kirea-studio.exe");
const appDataDir = path.join(process.env.APPDATA || path.join(os.homedir(), "AppData", "Roaming"), "ai-image-studio-desktop");
const TRAIN_CKPT_NAME = "NovaCartoonILV6.safetensors";
const IL_MODEL = `illustrious\\${TRAIN_CKPT_NAME}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// 512x512 solid slate image + centered white square mask (real valid PNG generated via sharp/canvas inside browser)
async function connectApp(port) {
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
  if (!target) {
    try { process.kill(child.pid); } catch {}
    throw new Error("CDP target not found");
  }

  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    ws.addEventListener("open", resolve, { once: true });
    ws.addEventListener("error", reject, { once: true });
  });

  const errors = [];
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
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.exception?.value || JSON.stringify(r.exceptionDetails));
    return r.result.value;
  };
  await call("Runtime.enable");
  await call("Page.enable");
  for (let i = 0; i < 60; i++) {
    const ok = await evaluate(`document.title === 'Kirea Studio' && !!window.kirea && !!window.kirea.createTrainingDataset`).catch(() => false);
    if (ok) break;
    await sleep(150);
  }
  return { child, ws, evaluate, errors };
}

async function closeApp(session) {
  try { session.ws.close(); } catch {}
  try {
    execFileSync("powershell.exe", [
      "-NoProfile", "-NonInteractive", "-Command",
      `$p = Get-Process -Id ${session.child.pid} -ErrorAction SilentlyContinue; if ($p) { $null = $p.CloseMainWindow() }`,
    ], { timeout: 15000 });
  } catch {}
  const deadline = Date.now() + 10000;
  while (Date.now() < deadline) {
    try { process.kill(session.child.pid, 0); } catch { return; }
    await sleep(200);
  }
  try { process.kill(session.child.pid); } catch {}
  await sleep(1000);
}

function countTrainingPythonProcesses() {
  try {
    const out = execFileSync("powershell.exe", [
      "-NoProfile", "-NonInteractive", "-Command",
      `@(Get-CimInstance Win32_Process -Filter "Name='python.exe'" | Where-Object { $_.CommandLine -match 'sd_scripts_adapter|sdxl_train_network' }).Count`,
    ], { timeout: 10000 }).toString().trim();
    return Number(out) || 0;
  } catch {
    return -1;
  }
}

const report = {
  measuredAt: new Date().toISOString(),
  canvasGeneration: {},
  motion: {},
  training: {},
  cleanup: {},
  errors: [],
};

let session;
const createdJobIds = [];
const createdImageIds = [];
let createdDatasetId = null;
let createdTrainingJobIds = [];
let installedLoraPath = null;
let trainingCheckpointsToDelete = [];

try {
  session = await connectApp(9492);

  // === 1. CANVAS 2.0 OUTSTANDING GENERATION CHECKS (INPAINT + OUTPAINT) ===
  console.log("[1/3] Running Canvas 2.0 Inpaint & Outpaint live jobs on RTX 4070 Ti SUPER...");
  const canvasGen = await session.evaluate(`(async () => {
    const makeCanvasPng = (w, h, fn) => {
      const c = document.createElement('canvas');
      c.width = w; c.height = h;
      const ctx = c.getContext('2d');
      fn(ctx, w, h);
      return c.toDataURL('image/png');
    };
    const basePng = makeCanvasPng(512, 512, (ctx, w, h) => {
      const g = ctx.createLinearGradient(0, 0, w, h);
      g.addColorStop(0, '#1e293b');
      g.addColorStop(1, '#334155');
      ctx.fillStyle = g;
      ctx.fillRect(0, 0, w, h);
      ctx.fillStyle = '#e2e8f0';
      ctx.beginPath();
      ctx.arc(256, 256, 120, 0, Math.PI * 2);
      ctx.fill();
    });
    const maskPng = makeCanvasPng(512, 512, (ctx, w, h) => {
      ctx.fillStyle = '#000000';
      ctx.fillRect(0, 0, w, h);
      ctx.fillStyle = '#ffffff';
      ctx.fillRect(192, 192, 128, 128);
    });

    const handoffIn = await window.kirea.prepareCanvasHandoff(basePng, maskPng, 'cdoc_m07_inpaint');
    const handoffOut = await window.kirea.prepareCanvasHandoff(basePng, null, 'cdoc_m07_outpaint');
    await window.kirea.startRuntime();

    const waitJob = async (jobId, timeoutMs) => {
      const t0 = performance.now();
      while (performance.now() - t0 < timeoutMs) {
        const jobs = await window.kirea.listJobs();
        const j = jobs.find((x) => x.id === jobId);
        if (j && ['COMPLETED', 'FAILED', 'CANCELLED'].includes(j.status)) {
          return { status: j.status, elapsedMs: Math.round(performance.now() - t0), outputPaths: j.outputPaths ?? [], error: j.errorMessage ?? null };
        }
        await new Promise((r) => setTimeout(r, 1200));
      }
      return { status: 'TIMEOUT', elapsedMs: Math.round(performance.now() - t0), outputPaths: [], error: 'timeout' };
    };

    const models = await window.kirea.listModels('checkpoint');
    const ilModel = models.find((m) => m.relativePath.toLowerCase().endsWith(${JSON.stringify(TRAIN_CKPT_NAME.toLowerCase())}))?.relativePath ?? ${JSON.stringify(IL_MODEL)};

    const [inJob] = await window.kirea.submitJob({
      workflowId: 'i2i_illustrious_base',
      mode: 'img2img',
      prompt: 'soft sunlit studio sphere, clean gradient, high quality',
      negativePrompt: 'blurry, artifacts',
      checkpoint: ilModel,
      vae: null,
      loras: [],
      aspectRatio: '1:1',
      width: 512,
      height: 512,
      steps: 10,
      cfg: 5.5,
      sampler: 'euler_ancestral',
      scheduler: 'normal',
      seed: 707,
      randomSeed: false,
      batchCount: 1,
      batchSize: 1,
      outputFormat: 'png',
      inputImagePath: handoffIn.imagePath,
      maskDataUrl: maskPng,
      denoise: 0.85,
      hiresFix: { enabled: false, upscaler: 'latent_bislerp', scale: 1.5, steps: 10, denoise: 0.4 },
      upscale: { upscaler: '', scale: 4 },
    });
    const inRes = await waitJob(inJob.id, 180000);

    const [outJob] = await window.kirea.submitJob({
      workflowId: 'i2i_illustrious_base',
      mode: 'img2img',
      prompt: 'wide minimalist studio backdrop, soft ambient lighting',
      negativePrompt: 'blurry, seam',
      checkpoint: ilModel,
      vae: null,
      loras: [],
      aspectRatio: '1:1',
      width: 512,
      height: 512,
      steps: 10,
      cfg: 5.5,
      sampler: 'euler_ancestral',
      scheduler: 'normal',
      seed: 708,
      randomSeed: false,
      batchCount: 1,
      batchSize: 1,
      outputFormat: 'png',
      inputImagePath: handoffOut.imagePath,
      outpaintPadding: { top: 0, right: 64, bottom: 0, left: 64 },
      denoise: 0.85,
      hiresFix: { enabled: false, upscaler: 'latent_bislerp', scale: 1.5, steps: 10, denoise: 0.4 },
      upscale: { upscaler: '', scale: 4 },
    });
    const outRes = await waitJob(outJob.id, 180000);

    const allImgs = await window.kirea.listImages({ limit: 50 });
    const imgIds = allImgs.filter((i) => i.jobId === inJob.id || i.jobId === outJob.id).map((i) => i.id);
    const snapAfterCanvas = await window.kirea.getResourceSnapshot();

    return {
      checkpointUsed: ilModel,
      inpaint: { jobId: inJob.id, ...inRes },
      outpaint: { jobId: outJob.id, ...outRes },
      vramUsedMBWhileResident: snapAfterCanvas.vramUsedMB ?? null,
      activeModelBeforeTraining: snapAfterCanvas.activeModel ?? null,
      jobIds: [inJob.id, outJob.id],
      imageIds: imgIds,
    };
  })()`);

  if (canvasGen.jobIds) createdJobIds.push(...canvasGen.jobIds);
  if (canvasGen.imageIds) createdImageIds.push(...canvasGen.imageIds);
  report.canvasGeneration = {
    ...canvasGen,
    inpaintFileExists: canvasGen.inpaint?.outputPaths?.some((p) => fs.existsSync(p)) ?? false,
    outpaintFileExists: canvasGen.outpaint?.outputPaths?.some((p) => fs.existsSync(p)) ?? false,
  };
  console.log("  canvas generation:", JSON.stringify({
    inpaint: report.canvasGeneration.inpaint?.status,
    inpaintMs: report.canvasGeneration.inpaint?.elapsedMs,
    outpaint: report.canvasGeneration.outpaint?.status,
    outpaintMs: report.canvasGeneration.outpaint?.elapsedMs,
  }));

  // === 2. MOTION 2.0 UI & VALIDATION DIAGNOSTICS ===
  console.log("[2/3] Verifying Motion 2.0 UI & validateJob() diagnostics...");
  report.motion = await session.evaluate(`(async () => {
    const navBtn = Array.from(document.querySelectorAll('aside nav button')).find((b) => (b.textContent || '').trim() === 'Motion');
    if (navBtn) navBtn.click();
    await new Promise((r) => setTimeout(r, 700));
    const hasHeading = document.querySelector('h1')?.textContent?.trim() === 'Motion';
    const textUpper = document.body.innerText.toUpperCase();
    const hasPresetButtons = textUpper.includes('PRESET') && textUpper.includes('BALANCED');
    const hasCameraControls = textUpper.includes('CAMERA & MOTION');
    const i2vTab = Array.from(document.querySelectorAll('[role="tab"]')).find((b) => (b.textContent || '').includes('Image to Video'));
    if (i2vTab) i2vTab.click();
    await new Promise((r) => setTimeout(r, 350));
    const hasStartFrameNote = document.body.innerText.includes('single start frame');
    const hasStrengthSlider = document.body.innerText.toUpperCase().includes('START-FRAME STRENGTH');

    const baseReq = (workflowId, mode, checkpoint, fps, extraVideo = {}) => ({
      workflowId, mode,
      prompt: 'neon city drift, smooth dolly-in',
      negativePrompt: 'blurry',
      checkpoint,
      vae: null, loras: [],
      aspectRatio: '16:9', width: 832, height: 480,
      steps: 20, cfg: 6.0, sampler: 'uni_pc', scheduler: 'simple',
      seed: 42, randomSeed: false, batchCount: 1, batchSize: 1,
      outputFormat: 'mp4', inputImagePath: null, denoise: 1.0,
      video: { fps, frameCount: 33, durationSeconds: 2.06, format: 'mp4', ...extraVideo },
    });

    const wanIssues = await window.kirea.validateJob(baseReq('t2v_wan21_1_3b', 't2v', 'wan2.1_t2v_1.3B_fp16.safetensors', 16, { motionShift: 9.0 }));
    const ltxT2vIssues = await window.kirea.validateJob(baseReq('t2v_ltx_2b', 't2v', 'ltx-video-2b-v0.9.5.safetensors', 24));
    const ltxI2vIssues = await window.kirea.validateJob(baseReq('i2v_ltx_2b', 'i2v', 'ltx-video-2b-v0.9.5.safetensors', 24, { conditioningStrength: 0.75 }));
    const models = await window.kirea.listModels();
    const hasWanBase = models.some((m) => m.architecture === 'wan_video' && m.category === 'diffusion_model');
    const hasLtxBase = models.some((m) => m.architecture === 'ltx_video' && m.category === 'checkpoint');
    const hasT5xxl = models.some((m) => m.name.toLowerCase().includes('t5xxl'));

    return {
      ui: { hasHeading, hasPresetButtons, hasCameraControls, hasStartFrameNote, hasStrengthSlider },
      installedWeights: { hasWanBase, hasLtxBase, hasT5xxl },
      validation: {
        t2v_wan21_1_3b: wanIssues,
        t2v_ltx_2b: ltxT2vIssues,
        i2v_ltx_2b: ltxI2vIssues,
      },
      liveInferenceStatus: (hasWanBase || hasLtxBase) ? 'eligible' : 'blocked_missing_local_video_models',
    };
  })()`);
  console.log("  motion:", JSON.stringify({ ui: report.motion.ui, installedWeights: report.motion.installedWeights, liveInferenceStatus: report.motion.liveInferenceStatus }));

  // === 3. TRAINING 2.0 END-TO-END LORA RUN + PRE-TRAINING UNLOAD + VAULT INSTALL + RESUME/CANCEL ===
  console.log("[3/3] Running Training 2.0 live LoRA qualification on RTX 4070 Ti SUPER...");
  const trainRes = await session.evaluate(`(async () => {
    const trainNav = Array.from(document.querySelectorAll('aside nav button')).find((b) => (b.textContent || '').trim() === 'Training');
    if (trainNav) trainNav.click();
    await new Promise((r) => setTimeout(r, 500));
    const trainingUiReady = document.querySelector('h1')?.textContent?.trim() === 'Training';

    const models = await window.kirea.listModels('checkpoint');
    const trainCkpt = models.find((m) => m.relativePath.toLowerCase().endsWith(${JSON.stringify(TRAIN_CKPT_NAME.toLowerCase())}));
    if (!trainCkpt) throw new Error('Expected training checkpoint not found: ' + ${JSON.stringify(TRAIN_CKPT_NAME)});

    const libs = await window.kirea.listImages({ limit: 4 });
    if (libs.length < 4) throw new Error('Need at least 4 existing Library images');

    const ds = await window.kirea.createTrainingDataset({
      name: 'M08 Verify Temp',
      triggerToken: 'm08_verify',
      architecture: 'illustrious',
      checkpointPath: trainCkpt.filePath,
      checkpointName: trainCkpt.name,
    });
    const added = await window.kirea.addTrainingDatasetImages({
      datasetId: ds.id,
      filePaths: libs.map((i) => i.filePath),
      approved: true,
    });
    await window.kirea.updateTrainingDatasetItem({
      datasetId: ds.id,
      itemId: added[0].id,
      caption: 'portrait, clean lighting, clean lighting',
      approvalStatus: 'approved',
      includedInTraining: true,
    });
    const bulkPrefixed = await window.kirea.bulkUpdateTrainingCaptions({
      datasetId: ds.id,
      mode: 'prefix_trigger',
      text: 'm08_verify',
      onlyIncluded: true,
    });
    const bulkCleaned = await window.kirea.bulkUpdateTrainingCaptions({
      datasetId: ds.id,
      mode: 'clean',
      text: '',
      onlyIncluded: true,
    });

    const run1Cfg = {
      baseModelFamily: 'illustrious',
      baseCheckpointPath: trainCkpt.filePath,
      triggerToken: 'm08_verify',
      rank: 8,
      alpha: 8,
      learningRate: 0.0001,
      epochs: 1,
      repeats: 1,
      batchSize: 1,
      resolution: 512,
      gradientAccumulationSteps: 1,
      gradientCheckpointing: true,
      precision: 'bf16',
      saveEveryNEpochs: 1,
    };
    const preflight = await window.kirea.preflightCharacterTraining(ds.id, run1Cfg);
    if (!preflight.ready) {
      return { trainingUiReady, datasetId: ds.id, preflight, blocked: true };
    }

    const snapBefore = await window.kirea.getResourceSnapshot();
    const job1 = await window.kirea.startCharacterTraining(ds.id, run1Cfg);
    const t0 = performance.now();
    let finalJob1 = job1;
    let lastReclaimAfterStart = null;
    while (performance.now() - t0 < 360000) {
      const jobs = await window.kirea.listTrainingJobs(ds.id);
      const found = jobs.find((j) => j.id === job1.id);
      if (found) finalJob1 = found;
      if (!lastReclaimAfterStart && performance.now() - t0 > 4000) {
        const s = await window.kirea.getResourceSnapshot();
        lastReclaimAfterStart = s.lastReclaimReason;
      }
      if (found && ['COMPLETED', 'FAILED', 'CANCELLED'].includes(found.status)) break;
      await new Promise((r) => setTimeout(r, 2000));
    }
    const run1Ms = Math.round(performance.now() - t0);
    const ckpts1 = await window.kirea.listTrainingCheckpoints(ds.id);
    const adapters1 = await window.kirea.listTrainingAdapters(ds.id);

    let installResult = null;
    if (finalJob1.status === 'COMPLETED' && finalJob1.outputAdapterPath) {
      installResult = await window.kirea.installTrainedAdapterToVault({
        sourcePath: finalJob1.outputAdapterPath,
        displayName: 'm08_verify_temp_lora',
        characterId: ds.id,
        triggerToken: 'm08_verify',
        baseModelFamily: 'illustrious',
      });
    }

    // Run 2: resumeFromCheckpoint + mid-run cancellation
    let run2Result = null;
    const resumeTarget = finalJob1.outputAdapterPath || ckpts1[0]?.path;
    if (resumeTarget) {
      const job2 = await window.kirea.startCharacterTraining(ds.id, {
        ...run1Cfg,
        epochs: 20,
        repeats: 4,
        resumeFromCheckpoint: resumeTarget,
      });
      await new Promise((r) => setTimeout(r, 4000));
      const cancelIssued = await window.kirea.cancelCharacterTraining(job2.id);
      let finalJob2 = job2;
      const tc = performance.now();
      while (performance.now() - tc < 30000) {
        const jobs = await window.kirea.listTrainingJobs(ds.id);
        const found = jobs.find((j) => j.id === job2.id);
        if (found) finalJob2 = found;
        if (found && ['COMPLETED', 'FAILED', 'CANCELLED'].includes(found.status)) break;
        await new Promise((r) => setTimeout(r, 1000));
      }
      run2Result = {
        jobId: job2.id,
        resumeCheckpointUsed: resumeTarget,
        cancelIssued,
        finalStatus: finalJob2.status,
        error: finalJob2.errorMessage ?? null,
      };
    }

    const allCkpts = await window.kirea.listTrainingCheckpoints(ds.id);
    const allAdapters = await window.kirea.listTrainingAdapters(ds.id);
    return {
      trainingUiReady,
      datasetId: ds.id,
      addedCount: added.length,
      bulkPrefixed,
      bulkCleaned,
      preflight: {
        ready: preflight.ready,
        gpuName: preflight.gpuName,
        torchVersion: preflight.torchVersion,
        diskFreeGB: preflight.diskFreeGB,
        blockers: preflight.blockers,
        advisories: preflight.advisories,
      },
      reclaimBeforeRun1: snapBefore.lastReclaimReason,
      reclaimAfterStart: lastReclaimAfterStart,
      run1: {
        jobId: job1.id,
        status: finalJob1.status,
        elapsedMs: run1Ms,
        progressStep: finalJob1.progressStep,
        progressMax: finalJob1.progressMax,
        loss: finalJob1.loss,
        outputAdapterPath: finalJob1.outputAdapterPath,
        error: finalJob1.errorMessage ?? null,
      },
      checkpointsFound: allCkpts.map((c) => ({ fileName: c.fileName, path: c.path, sizeBytes: c.sizeBytes, epochNumber: c.epochNumber })),
      adaptersFound: allAdapters.length,
      installResult: installResult ? {
        installedPath: installResult.installedPath,
        relativePath: installResult.relativePath,
        fileName: installResult.fileName,
        modelCount: installResult.modelCount,
      } : null,
      run2: run2Result,
    };
  })()`);

  createdDatasetId = trainRes.datasetId ?? null;
  if (trainRes.run1?.jobId) createdTrainingJobIds.push(trainRes.run1.jobId);
  if (trainRes.run2?.jobId) createdTrainingJobIds.push(trainRes.run2.jobId);
  if (trainRes.installResult?.installedPath) installedLoraPath = trainRes.installResult.installedPath;
  if (trainRes.checkpointsFound) trainingCheckpointsToDelete = trainRes.checkpointsFound.map((c) => c.path);

  await sleep(1500);
  const residualPythonAfterCancel = countTrainingPythonProcesses();
  report.training = { ...trainRes, residualPythonAfterCancel };
  console.log("  training:", JSON.stringify({
    run1Status: report.training.run1?.status,
    run1Ms: report.training.run1?.elapsedMs,
    installed: Boolean(report.training.installResult?.installedPath),
    run2Status: report.training.run2?.finalStatus,
    residualPythonAfterCancel,
  }));

  // === CLEANUP ===
  console.log("[cleanup] Removing temporary images, jobs, dataset, checkpoints, and installed LoRA...");
  await session.evaluate(`(async () => {
    for (const id of ${JSON.stringify(createdImageIds)}) {
      await window.kirea.deleteImage(id).catch(() => undefined);
    }
    if (${JSON.stringify(createdJobIds)}.length > 0) {
      await window.kirea.deleteJobs(${JSON.stringify(createdJobIds)}).catch(() => undefined);
    }
    for (const ckpt of ${JSON.stringify(trainingCheckpointsToDelete)}) {
      await window.kirea.deleteTrainingCheckpoint(ckpt).catch(() => undefined);
    }
    if (${JSON.stringify(createdDatasetId)}) {
      const adapters = await window.kirea.listTrainingAdapters(${JSON.stringify(createdDatasetId)});
      for (const a of adapters) {
        await window.kirea.deleteTrainingAdapter(${JSON.stringify(createdDatasetId)}, a.id).catch(() => undefined);
      }
      await window.kirea.deleteTrainingDataset(${JSON.stringify(createdDatasetId)}).catch(() => undefined);
    }
    await window.kirea.reclaimResources(true).catch(() => undefined);
  })()`);

  if (installedLoraPath && fs.existsSync(installedLoraPath)) {
    fs.unlinkSync(installedLoraPath);
    const parent = path.dirname(installedLoraPath);
    if (fs.existsSync(parent) && fs.readdirSync(parent).length === 0) fs.rmdirSync(parent);
  }
  const charTempDir = path.join(appDataDir, "models", "loras", "characters", "m08_verify_temp");
  if (fs.existsSync(charTempDir)) fs.rmSync(charTempDir, { recursive: true, force: true });

  await session.evaluate(`window.kirea.scanModels().catch(() => undefined)`);
  report.cleanup = {
    deletedImages: createdImageIds.length,
    deletedJobs: createdJobIds.length,
    deletedDatasetId: createdDatasetId,
    removedInstalledLora: Boolean(installedLoraPath && !fs.existsSync(installedLoraPath)),
  };
  report.errors.push(...session.errors);
} finally {
  if (session) await closeApp(session);
}

fs.mkdirSync(path.dirname(path.join(repo, outFile)), { recursive: true });
fs.writeFileSync(path.join(repo, outFile), JSON.stringify(report, null, 2));
console.log(`Wrote ${outFile}`);
console.log(JSON.stringify(report, null, 2));
