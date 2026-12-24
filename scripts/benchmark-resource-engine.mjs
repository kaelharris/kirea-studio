// Reproducible Milestone 01 RTX 4070 Ti SUPER Resource Engine benchmark harness.
// Drives the standalone release kirea-studio.exe over CDP against the local ComfyUI install:
//   1. Idle shell snapshot (ComfyUI lazy / not running)
//   2. Lazy ComfyUI startup + dynamic launch plan verification
//   3. Cold generation (1024x1024, 12 steps, Model A)
//   4. Repeated warm generation (same model, Model A)
//   5. Model switch (Model A -> Model B under Eco auto-unload & Adaptive)
//   6. Mid-generation cancellation + CUDA cache cleanup
//   7. Idle recovery (/free unload) + full stop reclamation (RAM & VRAM delta)
//   8. Cleans up benchmark jobs/images and restores original profile settings (zero residue).
// Usage: node scripts/benchmark-resource-engine.mjs <out.json>
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const outFile = process.argv[2] || "docs/migration/benchmarks/2026-12-24-m01/gpu-workloads.json";
const repo = path.resolve(import.meta.dirname, "..");
const exe = path.join(repo, "src-tauri", "target", "release", "kirea-studio.exe");
const port = 9480;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const MODEL_A = "illustrious\\flanime_v50f.fp16.safetensors";
const MODEL_B = "illustrious\\prefect_illustrious_v8.fp16.safetensors";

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
$all = Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,Name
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
    const r = await call("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true, timeout: 240000 });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text);
    return r.result.value;
  };

  for (let i = 0; i < 60; i++) {
    const ok = await evaluate(`document.title === 'Kirea Studio' && !!window.kirea && !!window.kirea.getResourceSnapshot`).catch(() => false);
    if (ok) break;
    await sleep(150);
  }

  const runBench = async () => {
    return evaluate(`(async () => {
      const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
      const snap = async () => {
        const s = await window.kirea.getResourceSnapshot();
        return {
          profile: s.profile,
          pressure: s.pressure,
          vramTotalMB: s.hardware.vramTotalMB,
          vramUsedMB: s.hardware.vramUsedMB,
          vramFreeMB: s.hardware.vramFreeMB,
          vramUsedPct: s.hardware.vramUsedPct,
          ramFreeMB: s.hardware.systemRamFreeMB,
          ramTotalMB: s.hardware.systemRamTotalMB,
          ramUsedPct: s.hardware.systemRamUsedPct,
          cpuUsagePct: s.hardware.cpuUsagePct,
          gpuUtilPct: s.hardware.gpuUtilizationPct,
          gpuTempC: s.hardware.gpuTempC,
          gpuPowerW: s.hardware.gpuPowerW,
          kireaWsMB: s.kireaProcess.workingSetMb,
          kireaPrivMB: s.kireaProcess.privateMb,
          comfyWsMB: s.comfyProcess ? s.comfyProcess.workingSetMb : 0,
          comfyPrivMB: s.comfyProcess ? s.comfyProcess.privateMb : 0,
          activeModel: s.activeModel,
          modelResidency: s.modelResidency,
          reclaimCount: s.reclaimCount,
          oomRecoveryCount: s.oomRecoveryCount,
          lastLaunchPlan: s.lastLaunchPlan,
        };
      };

      const makeReq = (checkpoint, steps, seed, prompt) => ({
        workflowId: "t2i_illustrious_base",
        mode: "txt2img",
        prompt,
        negativePrompt: "blurry, lowres, watermark",
        checkpoint,
        vae: null,
        loras: [],
        aspectRatio: "1:1",
        width: 1024,
        height: 1024,
        steps,
        cfg: 6.0,
        sampler: "euler_ancestral",
        scheduler: "normal",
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

      const waitJob = async (jobId, cancelAtStep = null) => {
        let peakVramUsedMB = 0;
        let cancelled = false;
        const deadline = Date.now() + 180000;
        while (Date.now() < deadline) {
          const jobs = await window.kirea.listJobs();
          const j = jobs.find((x) => x.id === jobId);
          if (!j) throw new Error("Job disappeared: " + jobId);
          if (cancelAtStep !== null && !cancelled && j.status === "RUNNING" && (j.progressStep || 0) >= cancelAtStep) {
            await window.kirea.cancelJob(jobId);
            cancelled = true;
          }
          if (["COMPLETED", "FAILED", "CANCELLED"].includes(j.status)) {
            return { status: j.status, errorKind: j.errorKind, errorMessage: j.errorMessage, progressStep: j.progressStep, progressMax: j.progressMax, peakVramUsedMB };
          }
          const hw = await window.kirea.getHardwareStats();
          if (hw.vramUsedMB > peakVramUsedMB) peakVramUsedMB = hw.vramUsedMB;
          await sleep(400);
        }
        throw new Error("Job timeout: " + jobId);
      };

      const origSettings = await window.kirea.getSettings();
      const createdJobIds = [];
      const createdImageIds = [];
      const beforeImgIds = new Set((await window.kirea.listImages()).map((i) => i.id));
      const report = { startedAt: new Date().toISOString() };

      try {
        // 0. Measure Library API speedup (uncapped 721 vs paginated 60)
        const libTimes = {};
        for (const [label, q] of [
          ["allUncapped", { mediaType: "image" }],
          ["page60", { mediaType: "image", limit: 60, offset: 0 }],
          ["search", { mediaType: "image", search: "lifecycle test card" }],
          ["favorite", { mediaType: "image", favoriteOnly: true }],
        ]) {
          // Warm once then sample 5
          await window.kirea.listLibraryMedia(q);
          const samples = [];
          let count = 0;
          let total = 0;
          for (let i = 0; i < 5; i++) {
            const t = performance.now();
            const r = await window.kirea.listLibraryMedia(q);
            samples.push(performance.now() - t);
            count = (r.items || []).length;
            total = r.total ?? count;
          }
          samples.sort((a, b) => a - b);
          libTimes[label] = { medianMs: Number(samples[2].toFixed(2)), count, total };
        }
        report.libraryApi = libTimes;

        // 1. Idle before ComfyUI start
        report.idleBeforeStart = await snap();

        // Set Adaptive profile for main test
        await window.kirea.updateSettings({ resourceProfile: "adaptive", performanceProfile: "balanced" });
        const planAdaptive = await window.kirea.getResourceProfilePlan("adaptive");
        const planEco = await window.kirea.getResourceProfilePlan("eco");
        const planPerf = await window.kirea.getResourceProfilePlan("performance");
        report.launchPlans = { eco: planEco, adaptive: planAdaptive, performance: planPerf };

        // 2. Lazy ComfyUI start
        const tStart = performance.now();
        await window.kirea.startRuntime();
        const startMs = Math.round(performance.now() - tStart);
        await sleep(1000);
        report.afterLazyStart = { startMs, snapshot: await snap() };

        // 3. Cold generation (Model A, 1024x1024, 12 steps)
        const tCold = performance.now();
        const [coldJob] = await window.kirea.submitJob(makeReq(${JSON.stringify(MODEL_A)}, 12, 10101, "1girl, silver hair, studio lighting, crisp lineart"));
        createdJobIds.push(coldJob.id);
        const coldRes = await waitJob(coldJob.id);
        const coldMs = Math.round(performance.now() - tCold);
        report.coldGen = { model: ${JSON.stringify(MODEL_A)}, wallMs: coldMs, result: coldRes, snapshot: await snap() };

        // 4. Repeated warm generation (Model A, same model resident)
        const tWarm = performance.now();
        const [warmJob] = await window.kirea.submitJob(makeReq(${JSON.stringify(MODEL_A)}, 12, 10102, "1girl, silver hair, sunset portrait, studio lighting"));
        createdJobIds.push(warmJob.id);
        const warmRes = await waitJob(warmJob.id);
        const warmMs = Math.round(performance.now() - tWarm);
        report.warmGen = { model: ${JSON.stringify(MODEL_A)}, wallMs: warmMs, result: warmRes, snapshot: await snap() };

        // 5. Model switch under Eco auto-unload (Model A -> Model B)
        await window.kirea.updateSettings({ resourceProfile: "eco", performanceProfile: "memory_saver" });
        const tSwitch = performance.now();
        const [switchJob] = await window.kirea.submitJob(makeReq(${JSON.stringify(MODEL_B)}, 12, 10103, "scenic mountain lake at dawn, golden light"));
        createdJobIds.push(switchJob.id);
        const switchRes = await waitJob(switchJob.id);
        const switchMs = Math.round(performance.now() - tSwitch);
        report.modelSwitchEco = { model: ${JSON.stringify(MODEL_B)}, wallMs: switchMs, result: switchRes, snapshot: await snap() };

        // 6. Mid-generation cancellation (30 steps, cancel at step >= 2)
        const tCancel = performance.now();
        const [cancelJob] = await window.kirea.submitJob(makeReq(${JSON.stringify(MODEL_B)}, 30, 10104, "detailed cyberpunk alley at night, neon reflections"));
        createdJobIds.push(cancelJob.id);
        const cancelRes = await waitJob(cancelJob.id, 2);
        const cancelMs = Math.round(performance.now() - tCancel);
        report.cancellation = { wallMs: cancelMs, result: cancelRes, snapshot: await snap() };

        // 7. Manual /free reclaim (model unload while ComfyUI stays up)
        const unloadRes = await window.kirea.reclaimResources(false);
        await sleep(600);
        report.reclaimUnload = { result: unloadRes, snapshot: await snap() };

        // 8. Full stop reclaim (owned ComfyUI terminated)
        const stopRes = await window.kirea.reclaimResources(true);
        await sleep(600);
        report.reclaimStop = { result: stopRes, snapshot: await snap() };

        // Capture startup phase timings and resource engine log events
        report.runtimeStartupLogs = (await window.kirea.getRuntimeLogs()).filter(
          (l) => l.includes("[startup]") || l.includes("[resource]")
        );
      } finally {
        // Restore original settings & clean up benchmark-generated records
        await window.kirea.updateSettings({
          performanceProfile: origSettings.performanceProfile,
          ...(origSettings.resourceProfile ? { resourceProfile: origSettings.resourceProfile } : {}),
        }).catch(() => undefined);

        const afterImgs = await window.kirea.listImages();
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
  };

  const report = await runBench();
  fs.mkdirSync(path.dirname(path.resolve(repo, outFile)), { recursive: true });
  fs.writeFileSync(path.resolve(repo, outFile), JSON.stringify(report, null, 2));
  console.log(JSON.stringify(report, null, 2));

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
  if (!exited || residual.length > 0) process.exitCode = 1;
} finally {
  try { ws?.close(); } catch {}
  try { process.kill(child.pid); } catch {}
}
