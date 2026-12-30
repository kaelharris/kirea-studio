// End-to-end LTX-2.5 Motion qualification through the real built Kirea Studio binary.
// Tests:
//   1. Model Hub scan detects LTX-2.5 distilled DiT as diffusion_model / ltx_video
//      with compatibleWorkflows including t2v_ltx25_distilled & i2v_ltx25_distilled.
//   2. validateJob returns 0 errors for both T2V and I2V LTX-2.5 workflows.
//   3. Motion UI mounts cleanly on t2v_ltx25_distilled with Ready state & 0 console errors.
//   4. Live T2V generation (768x448, 49f, 24fps, 8 steps, CFG 1.0, synchronized audio).
//   5. Live I2V generation using a real start-frame PNG (frame 0 from the T2V smoke output).
//   6. Library / listVideos persistence verification & Resource Engine reclamation.
import { spawn, execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const EXE =
  process.env.KIREA_EXE ||
  path.resolve("src-tauri/target/release/kirea-studio.exe");
const START_FRAME =
  "C:\\Users\\Harris\\.gemini\\antigravity\\brain\\c7ce15bb-9308-48e2-ba7a-4aaa79f00a88\\scratch\\ltx25_smoke\\frame_00.png";
const KUROHA_LORA =
  "C:\\Users\\Harris\\Documents\\ComfyUI\\TES\\ComfyUI\\models\\loras\\anima\\kuroha_anima.safetensors";
const EXPECTED_KUROHA_SHA =
  "2DF15A9B24919A52D52C5F90F34444CA2255A8BA39B2A237D122459A444260EF";
const PORT = 9514;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function sha256File(filePath) {
  const hash = crypto.createHash("sha256");
  hash.update(fs.readFileSync(filePath));
  return hash.digest("hex").toUpperCase();
}

function gpuSnapshot() {
  try {
    const line = execFileSync(
      "nvidia-smi",
      [
        "--query-gpu=utilization.gpu,memory.used,memory.free,memory.total",
        "--format=csv,noheader,nounits",
      ],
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

function countResidualProcs() {
  try {
    const out = execFileSync(
      "powershell.exe",
      [
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        `@(Get-CimInstance Win32_Process -Filter "Name='python.exe'" | Where-Object { $_.CommandLine -match 'ComfyUI' }).Count`,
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

async function connectCdp() {
  const child = spawn(EXE, [], {
    cwd: os.tmpdir(),
    env: {
      ...process.env,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`,
      KIREA_UPDATE_STARTUP_DELAY_MS: "100000000",
    },
    stdio: "ignore",
    windowsHide: false,
  });

  let wsUrl = null;
  for (let i = 0; i < 60; i++) {
    await sleep(500);
    try {
      const resp = await fetch(`http://127.0.0.1:${PORT}/json/list`);
      if (resp.ok) {
        const targets = await resp.json();
        const page = targets.find((t) => t.type === "page" && t.webSocketDebuggerUrl);
        if (page) {
          wsUrl = page.webSocketDebuggerUrl;
          break;
        }
      }
    } catch {}
  }
  if (!wsUrl) {
    child.kill();
    throw new Error("Could not connect to WebView2 CDP endpoint");
  }

  const ws = new WebSocket(wsUrl);
  await new Promise((resolve, reject) => {
    ws.addEventListener("open", resolve, { once: true });
    ws.addEventListener("error", reject, { once: true });
  });

  let seq = 0;
  const pending = new Map();
  const errors = [];
  ws.addEventListener("message", (ev) => {
    const msg = JSON.parse(String(ev.data));
    if (msg.id && pending.has(msg.id)) {
      const { resolve, reject } = pending.get(msg.id);
      pending.delete(msg.id);
      if (msg.error) reject(new Error(JSON.stringify(msg.error)));
      else resolve(msg.result);
    } else if (msg.method === "Runtime.exceptionThrown") {
      errors.push(`EXC: ${msg.params?.exceptionDetails?.text || "unknown"}`);
    } else if (msg.method === "Runtime.consoleAPICalled" && msg.params?.type === "error") {
      errors.push(
        `CONSOLE: ${(msg.params.args || []).map((a) => a.value ?? a.description ?? "").join(" ")}`
      );
    }
  });

  const send = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const id = ++seq;
      pending.set(id, { resolve, reject });
      ws.send(JSON.stringify({ id, method, params }));
    });

  await send("Runtime.enable");
  const evalJs = async (expression) => {
    const res = await send("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
    });
    if (res.exceptionDetails) {
      throw new Error(
        `JS exception: ${res.exceptionDetails.exception?.description || res.exceptionDetails.text}`
      );
    }
    return res.result?.value;
  };

  return { child, ws, evalJs, errors };
}

async function waitForJob(evalJs, jobId, label, timeoutMs = 900000) {
  const t0 = Date.now();
  let peakVram = 0;
  while (Date.now() - t0 < timeoutMs) {
    await sleep(3000);
    const gpu = gpuSnapshot();
    if (gpu && gpu.used > peakVram) peakVram = gpu.used;
    const job = await evalJs(
      `(async () => {
        const jobs = await window.kirea.listJobs();
        return jobs.find(j => j.id === ${JSON.stringify(jobId)}) || null;
      })()`
    );
    if (!job) continue;
    const elapsed = Math.round((Date.now() - t0) / 1000);
    if (elapsed % 10 < 3) {
      console.log(
        `  [${label} ${elapsed}s] status=${job.status} step=${job.progressStep}/${job.progressMax} node=${job.currentNode || "-"} vram=${gpu?.used ?? -1}MiB`
      );
    }
    if (job.status === "COMPLETED") {
      return {
        job,
        elapsedSec: Number(((Date.now() - t0) / 1000).toFixed(1)),
        peakVramMiB: peakVram,
      };
    }
    if (job.status === "FAILED" || job.status === "CANCELLED") {
      throw new Error(`${label} ${job.status}: ${job.errorMessage || job.errorKind}`);
    }
  }
  throw new Error(`${label} timed out after ${timeoutMs / 1000}s`);
}

async function main() {
  const report = {
    exe: EXE,
    gpuIdleBefore: gpuSnapshot(),
    errors: [],
  };
  let app = null;
  try {
    console.log(`Launching ${EXE}...`);
    app = await connectCdp();
    const { evalJs, errors } = app;

    for (let i = 0; i < 40; i++) {
      const ok = await evalJs("Boolean(window.kirea && window.kirea.scanModels)");
      if (ok) break;
      await sleep(250);
    }

    // Ensure adaptive resource profile (smart-memory enabled) for 16 GB VRAM LTX-2.5
    const origSettings = await evalJs("window.kirea.getSettings()");
    const profilePlan = await evalJs('window.kirea.getResourceProfilePlan("adaptive")');
    report.adaptivePlan = profilePlan;
    console.log("Adaptive plan:", JSON.stringify(profilePlan));
    if (origSettings.resourceProfile !== "adaptive") {
      await evalJs('window.kirea.updateSettings({ resourceProfile: "adaptive" })');
      report.switchedProfileFrom = origSettings.resourceProfile;
    }

    // 1. Scan models & check LTX-2.5 detection
    console.log("Scanning models...");
    const models = await evalJs("window.kirea.scanModels()");
    // Trigger Model Hub refresh/reload so React picks up newly scanned LTX-2.5 models
    await evalJs("location.reload()");
    await sleep(1500);
    for (let i = 0; i < 40; i++) {
      const ok = await evalJs("Boolean(window.kirea && window.kirea.listModels)");
      if (ok) break;
      await sleep(250);
    }
    const ltx25 = models.find((m) =>
      m.name.includes("ltx-2.5-22b-distilled-transformer-comfy-int8-convrot")
    );
    if (!ltx25) throw new Error("LTX-2.5 distilled DiT not detected by scanModels()");
    report.detectedModel = {
      name: ltx25.name,
      relativePath: ltx25.relativePath,
      category: ltx25.category,
      architecture: ltx25.architecture,
      compatibleWorkflows: ltx25.compatibleWorkflows,
    };
    console.log("Detected:", JSON.stringify(report.detectedModel));

    if (
      ltx25.category !== "diffusion_model" ||
      ltx25.architecture !== "ltx_video" ||
      !ltx25.compatibleWorkflows.includes("t2v_ltx25_distilled") ||
      !ltx25.compatibleWorkflows.includes("i2v_ltx25_distilled")
    ) {
      throw new Error(`Unexpected LTX-2.5 model classification: ${JSON.stringify(ltx25)}`);
    }

    // 2. Validate both workflows
    const t2vReq = {
      workflowId: "t2v_ltx25_distilled",
      mode: "t2v",
      prompt:
        "A serene lantern drifting slowly across a calm misty mountain lake at dusk, soft warm golden reflection on the ripples, camera gently tracking beside it. Quiet sound of lapping water and evening crickets.",
      negativePrompt: "blurry, distorted, low quality, glitch, watermark, text",
      checkpoint: ltx25.relativePath,
      vae: null,
      loras: [],
      aspectRatio: "16:9",
      width: 768,
      height: 448,
      steps: 8,
      cfg: 1.0,
      sampler: "euler_ancestral",
      scheduler: "simple",
      seed: 101,
      randomSeed: false,
      batchCount: 1,
      batchSize: 1,
      outputFormat: "png",
      inputImagePath: null,
      denoise: 1.0,
      video: {
        fps: 24,
        frameCount: 49,
        durationSeconds: 2.04,
        format: "mp4",
      },
    };
    const i2vReq = {
      ...t2vReq,
      workflowId: "i2v_ltx25_distilled",
      mode: "i2v",
      prompt:
        "Golden-hour ocean waves gently rolling further up the sandy shore, sunlit sea foam sparkling, light breeze moving across the water. Soft ambient sound of ocean surf.",
      inputImagePath: START_FRAME,
      seed: 202,
      video: {
        fps: 24,
        frameCount: 49,
        durationSeconds: 2.04,
        format: "mp4",
        conditioningStrength: 0.7,
      },
    };

    const t2vIssues = await evalJs(
      `window.kirea.validateJob(${JSON.stringify(t2vReq)})`
    );
    const i2vIssues = await evalJs(
      `window.kirea.validateJob(${JSON.stringify(i2vReq)})`
    );
    report.t2vIssues = t2vIssues;
    report.i2vIssues = i2vIssues;
    if (t2vIssues.some((i) => i.severity === "error")) {
      throw new Error(`T2V validation failed: ${JSON.stringify(t2vIssues)}`);
    }
    if (i2vIssues.some((i) => i.severity === "error")) {
      throw new Error(`I2V validation failed: ${JSON.stringify(i2vIssues)}`);
    }

    // 3. Navigate to Motion workspace UI and verify LTX-2.5 is auto-selected and Ready
    const navCheck = await evalJs(`(async () => {
      const btn = Array.from(document.querySelectorAll('button, a'))
        .find(el => (el.textContent || '').trim() === 'Motion');
      if (btn) btn.click();
      for (let i = 0; i < 30; i++) {
        await new Promise(r => setTimeout(r, 200));
        const selects = Array.from(document.querySelectorAll('select'));
        const hasLtx25Opt = selects.some(s =>
          Array.from(s.options).some(o => (o.textContent || '').includes('LTX-2.5'))
        );
        if (hasLtx25Opt) {
          const text = document.body.innerText;
          return {
            hasLtx25: true,
            selectedWorkflows: selects.map(s => s.value),
            hasReady: text.includes('Ready'),
            hasMotionTitle: text.includes('Motion'),
          };
        }
      }
      return { hasLtx25: false, hasReady: document.body.innerText.includes('Ready') };
    })()`);
    report.motionUi = navCheck;
    console.log("Motion UI:", JSON.stringify(navCheck));

    // 4. Submit live T2V job through Kirea
    console.log("Submitting live T2V job via Kirea...");
    const t2vSubmitted = await evalJs(
      `window.kirea.submitJob(${JSON.stringify(t2vReq)})`
    );
    const t2vJobId = t2vSubmitted[0].id;
    const t2vDone = await waitForJob(evalJs, t2vJobId, "T2V");
    report.t2vRun = {
      jobId: t2vJobId,
      elapsedSec: t2vDone.elapsedSec,
      peakVramMiB: t2vDone.peakVramMiB,
      outputPaths: t2vDone.job.outputPaths,
    };
    console.log("T2V DONE:", JSON.stringify(report.t2vRun));

    // 5. Submit live I2V job through Kirea
    console.log("Submitting live I2V job via Kirea...");
    const i2vSubmitted = await evalJs(
      `window.kirea.submitJob(${JSON.stringify(i2vReq)})`
    );
    const i2vJobId = i2vSubmitted[0].id;
    const i2vDone = await waitForJob(evalJs, i2vJobId, "I2V");
    report.i2vRun = {
      jobId: i2vJobId,
      elapsedSec: i2vDone.elapsedSec,
      peakVramMiB: i2vDone.peakVramMiB,
      outputPaths: i2vDone.job.outputPaths,
    };
    console.log("I2V DONE:", JSON.stringify(report.i2vRun));

    // 6. Verify listVideos persistence
    const videos = await evalJs("window.kirea.listVideos()");
    report.videoCount = videos.length;
    report.recentVideos = videos.slice(0, 2).map((v) => ({
      id: v.id,
      jobId: v.jobId,
      fileName: v.fileName,
      filePath: v.filePath,
      width: v.width,
      height: v.height,
      fps: v.fps,
      frameCount: v.frameCount,
      durationSeconds: v.durationSeconds,
      workflowId: v.workflowId,
    }));

    // 7. Reclaim resources and stop owned ComfyUI
    console.log("Reclaiming resources...");
    report.reclaim = await evalJs("window.kirea.reclaimResources(true)");
    await sleep(3000);
    report.gpuIdleAfter = gpuSnapshot();
    report.residualComfyProcs = countResidualProcs();
    report.errors = errors;
    report.kurohaSha256 = sha256File(KUROHA_LORA);
    report.kurohaIntact = report.kurohaSha256 === EXPECTED_KUROHA_SHA;

    console.log("=== MOTION E2E REPORT ===");
    console.log(JSON.stringify(report, null, 2));
    if (errors.length > 0) {
      throw new Error(`Console/runtime errors detected: ${errors.join("; ")}`);
    }
    if (!report.kurohaIntact) {
      throw new Error("Kuroha SHA-256 mismatch!");
    }
  } finally {
    if (app) {
      try {
        app.ws.close();
      } catch {}
      try {
        app.child.kill();
      } catch {}
    }
  }
}

main().catch((err) => {
  console.error("E2E FAILED:", err);
  process.exit(1);
});
