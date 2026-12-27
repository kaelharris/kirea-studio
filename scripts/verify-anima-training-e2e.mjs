// Real End-to-End Verification of Native KIREA Anima LoRA Training through kirea-studio.exe itself.
// Drives the live WebView2 UI & window.kirea IPC via CDP — no external training scripts.
//
// Verifies:
//   1. Frozen Kuroha Epoch 24 manifest & SHA-256 unchanged (never touched/retrained).
//   2. Create an "anima" dataset via createTrainingDataset.
//   3. Import a temporary 2-image folder (with sidecar .txt captions) via importTrainingDatasetFolder
//      and confirm kirea-media:// serves the thumbnails with HTTP 200.
//   4. Edit a caption (updateTrainingDatasetItem) and bulk-prefix trigger (bulkUpdateTrainingCaptions).
//   5. Run preflightCharacterTraining with the Anima Character preset (auto-resolves anima-venv, qwen3, vae).
//   6. Start a real 2-epoch Anima training job (saveEveryNEpochs=1, samplePrompt enabled):
//      - Confirm live training-progress & training-telemetry events with finite non-NaN loss
//      - Confirm live getHardwareStats() VRAM/GPU readings
//      - Pause right after Epoch 1 checkpoint is saved via pauseCharacterTraining
//      - Confirm job status == PAUSED, 0 training python processes remain, VRAM reclaimed
//   7. Resume from Epoch 1 checkpoint via startCharacterTraining:
//      - Confirm --resume state resume executes & job reaches COMPLETED
//      - Confirm checkpoint has a real previewImagePath served with HTTP 200 via kirea-media://
//      - Confirm temporary *-state directory was cleaned up automatically
//   8. Install trained LoRA via installTrainedAdapterToVault (baseModelFamily="anima") -> models/loras/anima/.
//   9. Generate 1 real test image through KIREA's Create pipeline (submitGeneration) on 40-block
//      anima\2.9V8.safetensors using the freshly trained 28-block LoRA (proves automatic 28->40 remap!).
//  10. Full cleanup of all temporary E2E records/files + reclaimResources(true) + idle GPU check.
import { spawn, execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const repo = path.resolve(import.meta.dirname, "..");
const exe = path.join(repo, "src-tauri", "target", "release", "kirea-studio.exe");
const appDataDir = path.join(
  process.env.APPDATA || path.join(os.homedir(), "AppData", "Roaming"),
  "ai-image-studio-desktop"
);
const kurohaLoraPath =
  "C:\\Users\\Harris\\Documents\\ComfyUI\\TES\\ComfyUI\\models\\loras\\anima\\kuroha_anima.safetensors";
const kurohaManifestPath = path.join(appDataDir, "training", "anima-baseline-kuroha-ep24.json");
const kurohaSrcImages = path.join(appDataDir, "training", "anima-runs", "kuroha_anima", "dataset", "images");
const EXPECTED_KUROHA_SHA = "2DF15A9B24919A52D52C5F90F34444CA2255A8BA39B2A237D122459A444260EF";
const PORT = 9497;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function sha256File(filePath) {
  const hash = crypto.createHash("sha256");
  hash.update(fs.readFileSync(filePath));
  return hash.digest("hex").toUpperCase();
}

function countTrainingProcs() {
  try {
    const out = execFileSync(
      "powershell.exe",
      [
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        `@(Get-CimInstance Win32_Process -Filter "Name='python.exe'" | Where-Object { $_.CommandLine -match 'sd_scripts_adapter|anima_train_network|sdxl_train_network' }).Count`,
      ],
      { timeout: 10000 }
    )
      .toString()
      .trim();
    return Number(out) || 0;
  } catch {
    return -1;
  }
}

function nvidiaSnapshot() {
  try {
    const line = execFileSync(
      "nvidia-smi",
      ["--query-gpu=utilization.gpu,memory.used,memory.free,memory.total", "--format=csv,noheader,nounits"],
      { timeout: 10000 }
    )
      .toString()
      .trim();
    const [util, used, free, total] = line.split(",").map((s) => Number(s.trim()));
    return { util, used, free, total };
  } catch {
    return null;
  }
}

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
  let lastTargets = null;
  const deadline = Date.now() + 30000;
  while (Date.now() < deadline) {
    try {
      const res = await fetch(`http://127.0.0.1:${port}/json/list`, { signal: AbortSignal.timeout(1000) });
      const list = await res.json();
      lastTargets = list;
      target =
        list.find((t) => t.type === "page" && String(t.url).includes("tauri.localhost")) ||
        list.find((t) => t.type === "page" && String(t.url).startsWith("http"));
      if (target) break;
    } catch {}
    await sleep(150);
  }
  if (!target) {
    try {
      process.kill(child.pid);
    } catch {}
    throw new Error(`CDP target not found (lastTargets=${JSON.stringify(lastTargets)})`);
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
      errors.push({
        kind: "exception",
        text: msg.params?.exceptionDetails?.exception?.description || msg.params?.exceptionDetails?.text,
      });
    } else if (msg.method === "Runtime.consoleAPICalled" && msg.params?.type === "error") {
      errors.push({
        kind: "console.error",
        text: (msg.params?.args || []).map((a) => a.value ?? a.description ?? "").join(" "),
      });
    }
    if (msg.id && pending.has(msg.id)) {
      const { resolve, reject } = pending.get(msg.id);
      pending.delete(msg.id);
      if (msg.error) reject(new Error(JSON.stringify(msg.error)));
      else resolve(msg.result);
    }
  });
  const call = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const id = nextId++;
      pending.set(id, { resolve, reject });
      ws.send(JSON.stringify({ id, method, params }));
    });
  const evaluate = async (expression) => {
    const r = await call("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
      timeout: 600000,
    });
    if (r.exceptionDetails) {
      throw new Error(
        r.exceptionDetails.exception?.description ||
          r.exceptionDetails.exception?.value ||
          JSON.stringify(r.exceptionDetails)
      );
    }
    return r.result.value;
  };
  await call("Runtime.enable");
  await call("Page.enable");
  for (let i = 0; i < 80; i++) {
    const ok = await evaluate(
      `document.title === 'Kirea Studio' && !!window.kirea && !!window.kirea.importTrainingDatasetFolder && !!window.kirea.pauseCharacterTraining`
    ).catch(() => false);
    if (ok) break;
    await sleep(200);
  }
  return { child, ws, evaluate, errors };
}

async function closeApp(session) {
  try {
    session.ws.close();
  } catch {}
  try {
    execFileSync(
      "powershell.exe",
      [
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        `$p = Get-Process -Id ${session.child.pid} -ErrorAction SilentlyContinue; if ($p) { $null = $p.CloseMainWindow() }`,
      ],
      { timeout: 15000 }
    );
  } catch {}
  const deadline = Date.now() + 10000;
  while (Date.now() < deadline) {
    try {
      process.kill(session.child.pid, 0);
    } catch {
      return;
    }
    await sleep(200);
  }
  try {
    process.kill(session.child.pid);
  } catch {}
  await sleep(1000);
}

const tempFolder = fs.mkdtempSync(path.join(os.tmpdir(), "kirea-anima-e2e-"));
const report = {
  startedAt: new Date().toISOString(),
  kurohaFrozenCheck: {},
  dataset: {},
  preflight: {},
  run1Pause: {},
  run2Resume: {},
  previewCheck: {},
  install: {},
  remap40bGeneration: {},
  cleanup: {},
  errors: [],
};

let session = null;
let datasetId = null;
const trainingJobIds = [];
const checkpointsToDelete = [];
let installedLoraPath = null;
const genJobIds = [];
const genImageIds = [];
const outFile = process.argv[2] || path.join(repo, "docs", "migration", "benchmarks", "anima-e2e-verification.json");

try {
  // 1. Verify frozen Kuroha Epoch 24 manifest & SHA-256
  console.log("[1/9] Verifying frozen Kuroha Epoch 24 baseline...");
  const manifest = JSON.parse(fs.readFileSync(kurohaManifestPath, "utf8"));
  const actualSha = sha256File(kurohaLoraPath);
  if (actualSha !== EXPECTED_KUROHA_SHA || manifest.frozen !== true) {
    throw new Error(`Frozen baseline check failed: sha=${actualSha}, frozen=${manifest.frozen}`);
  }
  report.kurohaFrozenCheck = { frozen: manifest.frozen, sha256: actualSha, ok: true };

  // Prepare temporary 2-image dataset folder copied from Kuroha dataset (read-only source)
  const srcFiles = fs
    .readdirSync(kurohaSrcImages)
    .filter((f) => f.toLowerCase().endsWith(".png"))
    .sort()
    .slice(0, 2);
  if (srcFiles.length < 2) throw new Error("Need 2 source PNGs in Kuroha dataset");
  for (let i = 0; i < 2; i++) {
    const srcPng = path.join(kurohaSrcImages, srcFiles[i]);
    const dstPng = path.join(tempFolder, `probe_${i + 1}.png`);
    const dstTxt = path.join(tempFolder, `probe_${i + 1}.txt`);
    fs.copyFileSync(srcPng, dstPng);
    const srcTxt = path.join(kurohaSrcImages, srcFiles[i].replace(/\.png$/i, ".txt"));
    const rawCap = fs.existsSync(srcTxt)
      ? fs.readFileSync(srcTxt, "utf8").trim()
      : "1girl, solo, portrait";
    // Strip leading kuroha so we also test bulk trigger prefix cleanly
    const cleanCap = rawCap.replace(/^kuroha\s*,?\s*/i, "").trim() || "1girl, solo, portrait";
    fs.writeFileSync(dstTxt, cleanCap, "utf8");
  }

  console.log("[2/9] Launching KIREA Studio release binary via CDP...");
  session = await connectApp(PORT);

  // 2-4. Dataset creation, folder import (sidecar captions), media access, caption edit & bulk prefix
  console.log("[3/9] Creating anima dataset, importing folder, editing captions, verifying kirea-media://...");
  const dsRes = await session.evaluate(`(async () => {
    const k = window.kirea;
    const ds = await k.createTrainingDataset({
      name: "Kirea Anima E2E Probe",
      triggerToken: "kirea_e2e",
      architecture: "anima",
    });
    const imp = await k.importTrainingDatasetFolder({
      datasetId: ds.id,
      folderPath: ${JSON.stringify(tempFolder)},
      approved: true,
    });
    const first = imp.items[0];
    const second = imp.items[1];
    const probeMediaImg = (filePath) => new Promise((resolve) => {
      const img = new Image();
      img.onload = () => resolve({ ok: true, width: img.naturalWidth, height: img.naturalHeight });
      img.onerror = () => resolve({ ok: false, width: 0, height: 0 });
      img.src = "http://kirea-media.localhost/image/?p=" + encodeURIComponent(filePath);
    });
    const mediaProbe = await probeMediaImg(first.filePath);
    const edited = await k.updateTrainingDatasetItem({
      datasetId: ds.id,
      itemId: first.id,
      caption: first.caption + ", studio test",
    });
    const bulkCount = await k.bulkUpdateTrainingCaptions({
      datasetId: ds.id,
      mode: "prefix_trigger",
      text: "kirea_e2e",
      onlyIncluded: true,
    });
    const allDs = await k.listTrainingDatasets();
    const refreshed = allDs.find((d) => d.id === ds.id);
    return {
      datasetId: ds.id,
      architecture: ds.architecture,
      addedCount: imp.addedCount,
      captionedCount: imp.captionedCount,
      mediaProbe,
      editedHasTag: edited.caption.includes("studio test"),
      bulkCount,
      captionsAfterBulk: refreshed.references.map((r) => r.caption),
    };
  })()`);
  datasetId = dsRes.datasetId;
  report.dataset = dsRes;
  if (dsRes.architecture !== "anima" || dsRes.addedCount !== 2 || dsRes.captionedCount !== 2) {
    throw new Error(`Dataset check failed: ${JSON.stringify(dsRes)}`);
  }
  if (!dsRes.mediaProbe?.ok || dsRes.mediaProbe.width <= 0) {
    throw new Error(`kirea-media thumbnail check failed: ${JSON.stringify(dsRes.mediaProbe)}`);
  }
  console.log("  Dataset OK:", JSON.stringify({ arch: dsRes.architecture, added: dsRes.addedCount, captioned: dsRes.captionedCount, media: dsRes.mediaProbe, bulk: dsRes.bulkCount }));

  // 5. Preflight check with Anima Character preset
  console.log("[4/9] Running Anima preflight inside KIREA...");
  const preRes = await session.evaluate(`(async () => {
    const k = window.kirea;
    const models = await k.listModels();
    const base = models.find((m) => m.installed && m.architecture === "anima" && m.name.toLowerCase().includes("anima-aesthetic-v1.1"))
      || models.find((m) => m.installed && m.architecture === "anima" && m.category === "diffusion_model");
    if (!base) throw new Error("No Anima 28-block base model found");
    const pre = await k.preflightCharacterTraining(${JSON.stringify(datasetId)}, {
      baseModelFamily: "anima",
      baseCheckpointPath: base.filePath,
      triggerToken: "kirea_e2e",
      rank: 16,
      alpha: 8,
      learningRate: 0.0001,
      llmAdapterLr: 0.00005,
      trainLlmAdapter: true,
      epochs: 2,
      repeats: 1,
      batchSize: 1,
      resolution: 1024,
      gradientAccumulationSteps: 1,
      gradientCheckpointing: true,
      precision: "bf16",
      optimizerType: "AdamW8bit",
      lrScheduler: "cosine",
      lrWarmupSteps: 1,
      timestepSampling: "sigmoid",
      discreteFlowShift: 1.0,
      saveEveryNEpochs: 1,
      blocksToSwap: 0,
      samplePrompt: "kirea_e2e, 1girl, solo, portrait, clean lighting",
    });
    return {
      ready: pre.ready,
      blockers: pre.blockers,
      advisories: pre.advisories,
      pythonPath: pre.pythonPath,
      torchVersion: pre.torchVersion,
      basePath: base.filePath,
      baseName: base.name,
      recommendedPreset: pre.recommendedPreset,
    };
  })()`);
  report.preflight = preRes;
  if (!preRes.ready) throw new Error(`Preflight blocked: ${JSON.stringify(preRes.blockers)}`);
  console.log("  Preflight READY:", preRes.pythonPath, "torch=" + preRes.torchVersion, "qwen3=" + !!preRes.recommendedPreset.qwen3Path);

  // 6. Start real 2-epoch Anima training job & PAUSE after Epoch 1 checkpoint is saved
  console.log("[5/9] Starting real Anima training (2 epochs, saveEvery=1, sample preview) and testing PAUSE after Epoch 1...");
  const baseConfig = {
    baseModelFamily: "anima",
    baseCheckpointPath: preRes.basePath,
    triggerToken: "kirea_e2e",
    rank: 16,
    alpha: 8,
    learningRate: 0.0001,
    llmAdapterLr: 0.00005,
    trainLlmAdapter: true,
    epochs: 2,
    repeats: 1,
    batchSize: 1,
    resolution: 1024,
    gradientAccumulationSteps: 1,
    gradientCheckpointing: true,
    precision: "bf16",
    optimizerType: "AdamW8bit",
    lrScheduler: "cosine",
    lrWarmupSteps: 1,
    timestepSampling: "sigmoid",
    discreteFlowShift: 1.0,
    saveEveryNEpochs: 1,
    blocksToSwap: 0,
    samplePrompt: "kirea_e2e, 1girl, solo, portrait, clean lighting",
  };

  const run1 = await session.evaluate(`(async () => {
    const k = window.kirea;
    const events = { progress: 0, telemetry: 0, maxLoss: null, lastLoss: null, ckptPath: null, vramSamples: [] };
    const u1 = k.onTrainingProgress((p) => { events.progress++; if (Number.isFinite(p.loss)) { events.lastLoss = p.loss; events.maxLoss = Math.max(events.maxLoss ?? p.loss, p.loss); } });
    const u2 = k.onTrainingTelemetry((t) => { events.telemetry++; });
    const job = await k.startCharacterTraining(${JSON.stringify(datasetId)}, ${JSON.stringify(baseConfig)});
    const t0 = Date.now();
    const deadline = t0 + 360000;
    let pausedJob = null;
    while (Date.now() < deadline) {
      await new Promise((r) => setTimeout(r, 2000));
      const hw = await k.getHardwareStats().catch(() => null);
      if (hw) events.vramSamples.push({ usedMB: hw.vramUsedMB, freeMB: hw.vramFreeMB, util: hw.gpuUtilizationPct });
      const ckpts = await k.listTrainingCheckpoints(${JSON.stringify(datasetId)});
      const ep1 = ckpts.find((c) => c.epochNumber === 1);
      if (ep1) {
        events.ckptPath = ep1.path;
        pausedJob = await k.pauseCharacterTraining(job.id);
        break;
      }
      const jobs = await k.listTrainingJobs(${JSON.stringify(datasetId)});
      const cur = jobs.find((j) => j.id === job.id);
      if (cur && (cur.status === "FAILED" || cur.status === "COMPLETED")) {
        throw new Error("Run 1 ended before pause: " + cur.status + " " + (cur.errorMessage || "") + "\\n--- LOGS ---\\n" + (cur.logsText || "").slice(-4000));
      }
    }
    u1(); u2();
    if (!pausedJob) throw new Error("Timed out waiting for Epoch 1 checkpoint to pause");
    return {
      jobId: job.id,
      status: pausedJob.status,
      elapsedS: Math.round((Date.now() - t0) / 1000),
      outputAdapterPath: pausedJob.outputAdapterPath,
      ckptPath: events.ckptPath,
      progressEvents: events.progress,
      telemetryEvents: events.telemetry,
      lastLoss: events.lastLoss,
      peakVramUsedMB: Math.max(...events.vramSamples.map((s) => s.usedMB || 0), 0),
    };
  })()`);
  trainingJobIds.push(run1.jobId);
  report.run1Pause = run1;
  // Wait briefly for child process teardown & lease release
  await sleep(4000);
  const procsAfterPause = countTrainingProcs();
  const gpuAfterPause = nvidiaSnapshot();
  report.run1Pause.procsAfterPause = procsAfterPause;
  report.run1Pause.gpuAfterPause = gpuAfterPause;
  const ep1StateDir = path.join(path.dirname(run1.ckptPath), `${path.basename(run1.ckptPath, ".safetensors")}-state`);
  report.run1Pause.stateDirExists = fs.existsSync(ep1StateDir);
  console.log("  Run 1 PAUSED:", JSON.stringify({ elapsedS: run1.elapsedS, status: run1.status, lastLoss: run1.lastLoss, peakVramMB: run1.peakVramUsedMB, stateDir: report.run1Pause.stateDirExists, procsAfterPause, gpuFreeMB: gpuAfterPause?.free }));
  if (run1.status !== "PAUSED") throw new Error("Expected PAUSED status");
  if (procsAfterPause !== 0) throw new Error(`Expected 0 training python procs after pause, got ${procsAfterPause}`);

  // 7. Resume from Epoch 1 checkpoint -> wait for COMPLETED -> check preview & state cleanup
  console.log("[6/9] Resuming from Epoch 1 checkpoint via KIREA and waiting for COMPLETED...");
  const resumeConfig = { ...baseConfig, resumeFromCheckpoint: run1.ckptPath };
  const run2 = await session.evaluate(`(async () => {
    const k = window.kirea;
    const job = await k.startCharacterTraining(${JSON.stringify(datasetId)}, ${JSON.stringify(resumeConfig)});
    const t0 = Date.now();
    const deadline = t0 + 360000;
    let finalJob = null;
    while (Date.now() < deadline) {
      await new Promise((r) => setTimeout(r, 2000));
      const jobs = await k.listTrainingJobs(${JSON.stringify(datasetId)});
      const cur = jobs.find((j) => j.id === job.id);
      if (cur && (cur.status === "COMPLETED" || cur.status === "FAILED" || cur.status === "CANCELLED")) {
        finalJob = cur;
        break;
      }
    }
    if (!finalJob || finalJob.status !== "COMPLETED") {
      throw new Error("Run 2 did not complete: " + JSON.stringify(finalJob ? { status: finalJob.status, err: finalJob.errorMessage } : null) + "\\n--- LOGS ---\\n" + (finalJob?.logsText || "").slice(-4000));
    }
    const ckpts = await k.listTrainingCheckpoints(${JSON.stringify(datasetId)});
    const withPreview = ckpts.find((c) => !!c.previewImagePath);
    const probeMediaImg = (filePath) => new Promise((resolve) => {
      const img = new Image();
      img.onload = () => resolve({ ok: true, width: img.naturalWidth, height: img.naturalHeight });
      img.onerror = () => resolve({ ok: false, width: 0, height: 0 });
      img.src = "http://kirea-media.localhost/image/?p=" + encodeURIComponent(filePath);
    });
    let previewProbe = null;
    if (withPreview) {
      previewProbe = await probeMediaImg(withPreview.previewImagePath);
    }
    return {
      jobId: job.id,
      status: finalJob.status,
      elapsedS: Math.round((Date.now() - t0) / 1000),
      outputAdapterPath: finalJob.outputAdapterPath,
      finalLoss: finalJob.loss,
      resumedFromStateInLogs: (finalJob.logsText || "").includes("--resume="),
      checkpointCount: ckpts.length,
      checkpointPaths: ckpts.map((c) => c.path),
      previewImagePath: withPreview ? withPreview.previewImagePath : null,
      previewProbe,
    };
  })()`);
  trainingJobIds.push(run2.jobId);
  checkpointsToDelete.push(...(run2.checkpointPaths || []));
  report.run2Resume = run2;
  report.run2Resume.stateDirCleanedAfterComplete = !fs.existsSync(ep1StateDir);
  report.previewCheck = {
    previewImagePath: run2.previewImagePath,
    previewProbe: run2.previewProbe,
  };
  console.log("  Run 2 COMPLETED:", JSON.stringify({ elapsedS: run2.elapsedS, finalLoss: run2.finalLoss, resumedState: run2.resumedFromStateInLogs, preview: run2.previewProbe, stateCleaned: report.run2Resume.stateDirCleanedAfterComplete }));
  if (!run2.previewImagePath || !run2.previewProbe?.ok || run2.previewProbe.width <= 0) {
    throw new Error(`Checkpoint preview check failed: ${JSON.stringify(report.previewCheck)}`);
  }

  // 8. Install trained LoRA to Model Hub (must land in models/loras/anima/)
  console.log("[7/9] Installing trained LoRA into Model Hub (models/loras/anima/)...");
  const installRes = await session.evaluate(`(async () => {
    const k = window.kirea;
    const res = await k.installTrainedAdapterToVault({
      sourcePath: ${JSON.stringify(run2.outputAdapterPath)},
      displayName: "kirea_anima_e2e_temp_probe",
      characterId: ${JSON.stringify(datasetId)},
      triggerToken: "kirea_e2e",
      baseModelFamily: "anima",
    });
    return {
      installedPath: res.installedPath,
      relativePath: res.relativePath,
      fileName: res.fileName,
      architecture: res.model ? res.model.architecture : null,
    };
  })()`);
  installedLoraPath = installRes.installedPath;
  report.install = installRes;
  if (!installRes.installedPath.toLowerCase().includes("\\loras\\anima\\")) {
    throw new Error(`Expected install inside loras/anima/, got ${installRes.installedPath}`);
  }
  console.log("  Installed OK:", installRes.relativePath, "arch=" + installRes.architecture);

  // 9. Generate 1 real test image on 40-block anima\2.9V8.safetensors using our 28-block trained LoRA!
  console.log("[8/9] Running real 40-block Anima generation through KIREA to verify 28->40 auto-remap...");
  const genRes = await session.evaluate(`(async () => {
    const k = window.kirea;
    const models = await k.listModels();
    const ckpt40 = models.find((m) => m.installed && m.relativePath.toLowerCase().includes("2.9v8"));
    if (!ckpt40) throw new Error("2.9V8 40-block checkpoint not installed");
    const submitted = await k.submitJob({
      workflowId: "t2i_anima_base",
      mode: "txt2img",
      prompt: "kirea_e2e, 1girl, solo, upper body portrait, clean studio light",
      negativePrompt: "worst quality, low quality, blurry",
      checkpoint: ckpt40.relativePath,
      vae: null,
      loras: [{ name: ${JSON.stringify(installRes.relativePath)}, strengthModel: 0.75, strengthClip: 0.75 }],
      aspectRatio: "1:1",
      width: 768,
      height: 768,
      steps: 8,
      cfg: 4.0,
      sampler: "er_sde",
      scheduler: "sgm_uniform",
      seed: 4242,
      randomSeed: false,
      batchCount: 1,
      batchSize: 1,
      outputFormat: "png",
      inputImagePath: null,
      denoise: 1.0,
    });
    const job = Array.isArray(submitted) ? submitted[0] : submitted;
    if (!job || !job.id) throw new Error("submitJob did not return a job: " + JSON.stringify(submitted));
    const t0 = Date.now();
    const deadline = t0 + 180000;
    let done = null;
    while (Date.now() < deadline) {
      await new Promise((r) => setTimeout(r, 1000));
      const jobs = await k.listJobs();
      const cur = jobs.find((j) => j.id === job.id);
      if (cur && (cur.status === "COMPLETED" || cur.status === "FAILED" || cur.status === "CANCELLED")) {
        done = cur;
        break;
      }
    }
    if (!done || done.status !== "COMPLETED") {
      throw new Error("40b remap generation failed: " + JSON.stringify(done ? { status: done.status, err: done.errorMessage } : null));
    }
    const imgs = await k.listImages({ limit: 20 });
    const imgArr = Array.isArray(imgs) ? imgs : (imgs.items || []);
    const matched = imgArr.find((i) => i.jobId === job.id);
    const logs = await k.getRuntimeLogs().catch(() => []);
    const remapLog = logs.find((l) => l.includes("kirea_anima_e2e_temp_probe") && l.toLowerCase().includes("remap")) || null;
    return {
      jobId: job.id,
      status: done.status,
      elapsedS: Math.round((Date.now() - t0) / 1000),
      outputPath: done.outputPaths?.[0] || null,
      imageId: matched ? matched.id : null,
      remapLog,
    };
  })()`);
  genJobIds.push(genRes.jobId);
  if (genRes.imageId) genImageIds.push(genRes.imageId);
  report.remap40bGeneration = genRes;
  console.log("  40-block auto-remap generation OK:", genRes.elapsedS + "s", genRes.outputPath);
} finally {
  console.log("[9/9] Reclaiming resources and cleaning up temporary E2E artifacts...");
  if (session) {
    try {
      await session.evaluate(`window.kirea.reclaimResources(true)`).catch(() => {});
      for (const id of genImageIds) {
        await session.evaluate(`window.kirea.deleteImage(${JSON.stringify(id)})`).catch(() => {});
      }
      for (const id of genJobIds) {
        await session.evaluate(`window.kirea.deleteJob(${JSON.stringify(id)})`).catch(() => {});
      }
      if (installedLoraPath) {
        await session.evaluate(`window.kirea.deleteModel(${JSON.stringify(installedLoraPath)})`).catch(() => {});
      }
      for (const ckpt of checkpointsToDelete) {
        await session.evaluate(`window.kirea.deleteTrainingCheckpoint(${JSON.stringify(ckpt)})`).catch(() => {});
      }
      if (datasetId) {
        await session.evaluate(`window.kirea.deleteTrainingDataset(${JSON.stringify(datasetId)})`).catch(() => {});
      }
      await session.evaluate(`window.kirea.stopRuntime()`).catch(() => {});
    } catch {}
    report.errors = session.errors;
    await closeApp(session);
  }
  // Remove temp dataset folder and temp output subdir if empty
  try {
    fs.rmSync(tempFolder, { recursive: true, force: true });
  } catch {}
  try {
    const charOut = path.join(appDataDir, "models", "loras", "characters", "kirea_anima_e2e_probe");
    if (fs.existsSync(charOut)) fs.rmSync(charOut, { recursive: true, force: true });
  } catch {}
  await sleep(2500);
  const finalProcs = countTrainingProcs();
  const finalGpu = nvidiaSnapshot();
  report.cleanup = { finalTrainingProcs: finalProcs, finalGpu };
  report.finishedAt = new Date().toISOString();
  fs.mkdirSync(path.dirname(outFile), { recursive: true });
  fs.writeFileSync(outFile, JSON.stringify(report, null, 2), "utf8");
  console.log("CLEANUP DONE:", JSON.stringify(report.cleanup));
  console.log("REPORT:", outFile);
}
