// Live verification for the native (Rust/Tauri) training execution port.
// Static mode drives preflight/validation/cancel wiring through the release exe.
// --live-run additionally trains a 1-image/1-epoch probe LoRA end-to-end and then
// cancels a second run mid-step, checking process cleanup.
import { spawn, execFileSync } from "node:child_process";
import path from "node:path";
import process from "node:process";

const ROOT = path.resolve(import.meta.dirname, "..");
const EXE = path.join(ROOT, "src-tauri", "target", "release", "kirea-studio-tauri-preview.exe");
const PORT = 9463;
const LIVE = process.argv.includes("--live-run");
const COMPLETE_ONLY = process.argv.includes("--complete-only");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function getTargets() {
  const res = await fetch(`http://127.0.0.1:${PORT}/json/list`);
  return res.json();
}

async function connect(wsUrl) {
  const ws = new WebSocket(wsUrl);
  let nextId = 1;
  const pending = new Map();
  ws.addEventListener("message", (event) => {
    const message = JSON.parse(String(event.data));
    if (!message.id) return;
    const entry = pending.get(message.id);
    if (!entry) return;
    pending.delete(message.id);
    if (message.error) entry.reject(new Error(message.error.message));
    else entry.resolve(message.result);
  });
  const call = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const id = nextId++;
      pending.set(id, { resolve, reject });
      ws.send(JSON.stringify({ id, method, params }));
    });
  const evaluate = async (expression) => {
    const result = await call("Runtime.evaluate", {
      expression,
      returnByValue: true,
      awaitPromise: true,
      timeout: 120000,
    });
    if (result.exceptionDetails) {
      throw new Error(
        result.exceptionDetails.exception?.description ??
          result.exceptionDetails.text ??
          "Evaluation failed"
      );
    }
    return result.result?.value;
  };
  await new Promise((resolve, reject) => {
    ws.addEventListener("open", resolve, { once: true });
    ws.addEventListener("error", reject, { once: true });
  });
  return { ws, call, evaluate };
}

const pythonProcs = () => {
  try {
    const out = execFileSync(
      "powershell.exe",
      [
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "Get-CimInstance Win32_Process -Filter \"name='python.exe'\" | ForEach-Object { \"$($_.ProcessId)`t$($_.CommandLine)\" }",
      ],
      { encoding: "utf8", timeout: 20000 }
    );
    return out
      .split(/\r?\n/)
      .filter((l) => l.trim())
      .map((l) => {
        const [pid, ...rest] = l.split("\t");
        return { pid: String(pid).trim(), cmd: rest.join("\t").slice(0, 220) };
      });
  } catch {
    return [{ pid: "?", cmd: "enumerate-failed" }];
  }
};

const staticExpr = `(async () => {
  const k = window.kirea;
  const out = {};
  const characters = await k.listCharacters();
  out.characters = characters.map((c) => ({ id: c.id, name: c.name, references: (c.references || []).length }));
  const grab = async (fn) => { try { return await fn(); } catch (e) { return "REJECT: " + String((e && e.message) || e); } };
  out.emptyIdPreflight = await grab(() => k.preflightCharacterTraining("", {}));
  out.emptyIdStart = await grab(() => k.startCharacterTraining("", {}));
  out.badFamilyStart = await grab(() => k.startCharacterTraining("probe-x", {
    baseModelFamily: "flux", baseCheckpointPath: "x", triggerToken: "t", rank: 16, alpha: 16,
    learningRate: 0.0001, epochs: 10, batchSize: 1, resolution: 1024,
  }));
  out.unknownKeyStart = await grab(() => k.startCharacterTraining("probe-x", {
    baseModelFamily: "sdxl", baseCheckpointPath: "x", triggerToken: "t", rank: 16, alpha: 16,
    learningRate: 0.0001, epochs: 10, batchSize: 1, resolution: 1024, nope: 1,
  }));
  out.cancelUnknown = await grab(() => k.cancelCharacterTraining("train_missing_9"));
  if (characters.length > 0) {
    const target = characters[0];
    out.preflightTarget = { id: target.id, name: target.name };
    const pre = await k.preflightCharacterTraining(target.id, {});
    out.preflightKeys = Object.keys(pre).sort();
    out.preflight = { ready: pre.ready, blockers: pre.blockers, advisories: pre.advisories,
      pythonPath: pre.pythonPath, torchVersion: pre.torchVersion, cudaAvailable: pre.cudaAvailable,
      vramTotalMB: pre.vramTotalMB, diskFreeGB: pre.diskFreeGB, recommendedPreset: pre.recommendedPreset };
    const jobs = await k.listCharacterTrainingJobs(target.id);
    out.jobs = jobs.map((j) => ({ id: j.id, status: j.status }));
  }
  return out;
})()`;

const fixtureExpr = `(async () => {
  const k = window.kirea;
  let characters = await k.listCharacters();
  let target = characters.find((c) => c.name === "Kirea Training Probe");
  let created = false;
  const refCount = () => ((target && target.references) || []).length;
  if (target) {
    await k.deleteCharacter(target.id);
    target = null;
  }
  if (!target) {
    target = await k.saveCharacter({ name: "Kirea Training Probe", description: "native training port verification fixture" });
    created = true;
    const images = await k.listImages({ limit: 80 });
    const list = Array.isArray(images) ? images : (images && images.items) || [];
    for (const idx of [2, 9, 18, 27, 36, 45]) {
      if (refCount() >= 4) break;
      const image = list[idx];
      if (!image) continue;
      try {
        const updated = await k.addCharacterReferenceFromImage(target.id, image.id, "secondary", "kirea probe, reference subject");
        if (updated) target = updated;
      } catch {
        // image file missing on disk; try the next row
      }
    }
  }
  const report = await k.validateCharacterDataset(target.id);
  const models = await k.listModels();
  const familyRank = ["illustrious", "pony", "sdxl"];
  const usable = models
    .filter((m) => m.installed && m.category === "checkpoint" && familyRank.includes(m.architecture))
    .sort((a, b) => familyRank.indexOf(a.architecture) - familyRank.indexOf(b.architecture));
  const ascii = usable.filter(
    (m) => !/[^\\u0020-\\u007E]/.test(m.filePath) && !/fp16|fp8/i.test(m.filePath)
  );
  const pick = ascii[0] || usable[0] || null;
  return {
    characterId: target.id, characterName: target.name, createdFixture: created, references: refCount(),
    dataset: { isValid: report.isValid, totalImages: report.totalImages, selectedImages: report.selectedImages, warnings: report.warnings },
    checkpoint: pick ? { filePath: pick.filePath, architecture: pick.architecture, name: pick.name } : null,
    asciiCheckpointAvailable: Boolean(ascii[0]),
  };
})()`;

const liveRunExpr = (config, mode) => `(async () => {
  const k = window.kirea;
  const ev = { progress: [], telemetry: [], completed: null, logCount: 0 };
  window.__trainingProbe = ev;
  const unsubs = [
    k.onTrainingProgress((p) => ev.progress.push(p)),
    k.onTrainingLog(() => { ev.logCount += 1; }),
    k.onTrainingCompleted((p) => { ev.completed = p; }),
    k.onTrainingTelemetry((t) => ev.telemetry.push(t)),
  ];
  const startedAt = Date.now();
  const job = await k.startCharacterTraining(${JSON.stringify(config.characterId)}, ${JSON.stringify(config.training)});
  const cancelMode = ${mode === "cancel"};
  const deadline = Date.now() + (cancelMode ? 6 * 60 * 1000 : 20 * 60 * 1000);
  let finalJob = job;
  let cancelSentAt = null;
  while (Date.now() < deadline) {
    await new Promise((r) => setTimeout(r, cancelMode ? 1000 : 5000));
    const jobs = await k.listCharacterTrainingJobs(${JSON.stringify(config.characterId)});
    finalJob = jobs.find((j) => j.id === job.id) || finalJob;
    if (cancelMode && !cancelSentAt && (ev.progress.length > 0 || Date.now() - startedAt > 25000)) {
      await k.cancelCharacterTraining(job.id);
      cancelSentAt = Date.now();
    }
    if (["COMPLETED", "FAILED", "CANCELLED"].includes(finalJob.status)) break;
  }
  unsubs.forEach((u) => u && u());
  await new Promise((r) => setTimeout(r, 4000));
  const jobsAfter = await k.listCharacterTrainingJobs(${JSON.stringify(config.characterId)});
  finalJob = jobsAfter.find((j) => j.id === job.id) || finalJob;
  const adapters = await k.listCharacterAdapters(${JSON.stringify(config.characterId)});
  return {
    jobId: job.id, initialStatus: job.status, finalStatus: finalJob.status,
    jobLoss: finalJob.loss, jobEpoch: finalJob.currentEpoch, progressMax: job.progressMax,
    outputAdapterPath: finalJob.outputAdapterPath, error: finalJob.error,
    cancelSentAt: cancelSentAt ? cancelSentAt - startedAt : null,
    firstProgress: ev.progress[0] || null, lastProgress: ev.progress[ev.progress.length - 1] || null,
    progressCount: ev.progress.length, logCount: ev.logCount,
    lastTelemetry: ev.telemetry[ev.telemetry.length - 1] || null,
    completedEvent: ev.completed,
    adapters: adapters.map((a) => ({ id: a.id, status: a.status, triggerToken: a.triggerToken, fileLocation: a.fileLocation })),
    logsTail: (finalJob.logsText || "").slice(-400),
  };
})()`;

async function main() {
  const baselinePython = pythonProcs();
  console.log(`baseline python processes: ${baselinePython.length}`);
  console.log(`launching ${EXE}`);
  const child = spawn(EXE, [], {
    cwd: ROOT,
    // Workaround for the pre-existing cp1252 crash in the shared Python chain
    // (affects Electron identically): PYTHONIOENCODING forces the sd-scripts
    // child to emit UTF-8, and PYTHONUTF8 puts the adapter interpreter itself
    // in UTF-8 mode so its subprocess stdout pipe decodes UTF-8 too.
    env: {
      ...process.env,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`,
      PYTHONIOENCODING: "utf-8",
      PYTHONUTF8: "1",
    },
    stdio: "ignore",
  });
  let conn = null;
  try {
    let target = null;
    const deadline = Date.now() + 60000;
    while (Date.now() < deadline && !target) {
      try {
        const targets = await getTargets();
        target = targets.find((t) => t.type === "page" && String(t.url).includes("tauri.localhost"));
      } catch {
        // dev server origin fallback
        try {
          const targets = await getTargets();
          target = targets.find((t) => t.type === "page");
        } catch {}
      }
      if (!target) await sleep(250);
    }
    if (!target) throw new Error("CDP page target not found");
    while (!conn) {
      try {
        conn = await connect(target.webSocketDebuggerUrl);
        const ready = await conn.evaluate(
          `document.title === 'Kirea Studio' && !!window.kirea && !!(window.kirea.preflightCharacterTraining)`
        );
        if (!ready) {
          conn = null;
          await sleep(300);
        }
      } catch {
        conn = null;
        await sleep(300);
      }
    }
    console.log("renderer ready");

    const statics = await conn.evaluate(staticExpr);
    console.log("=== static checks ===");
    console.log(JSON.stringify(statics, null, 2));

    if (!LIVE) return;

    const fixture = await conn.evaluate(fixtureExpr);
    console.log("=== fixture/dataset ===");
    console.log(JSON.stringify(fixture, null, 2));
    if (fixture.error || !fixture.checkpoint || !fixture.dataset.isValid) {
      console.log("live run skipped: " + (fixture.error || (fixture.checkpoint ? "dataset invalid" : "no family checkpoint installed")));
      return;
    }

    const base = {
      characterId: fixture.characterId,
      baseModelFamily: fixture.checkpoint.architecture === "sdxl" ? "illustrious" : fixture.checkpoint.architecture,
    };
    const mk = (extra) => ({
      characterId: base.characterId,
      training: {
        baseModelFamily: base.baseModelFamily,
        baseCheckpointPath: fixture.checkpoint.filePath,
        triggerToken: "kirea_probe",
        rank: 4,
        alpha: 4,
        learningRate: 0.0001,
        epochs: 1,
        batchSize: 1,
        resolution: 1024,
        gradientAccumulationSteps: 1,
        gradientCheckpointing: true,
        precision: "fp16",
        saveEveryNEpochs: 1,
        ...extra,
      },
    });

    console.log("=== live run A: complete (1 epoch) ===");
    const runA = await conn.evaluate(liveRunExpr(mk({}), "complete"));
    console.log(JSON.stringify(runA, null, 2));

    console.log("=== live run B: cancel mid-step ===");
    if (COMPLETE_ONLY) {
      console.log("skipped (--complete-only; cancel path proven in earlier pass)");
    } else {
      const runB = await conn.evaluate(liveRunExpr(mk({ epochs: 2, saveEveryNEpochs: 2 }), "cancel"));
      console.log(JSON.stringify(runB, null, 2));
    }

    await sleep(8000);
    const known = new Set(baselinePython.map((p) => p.pid));
    const fresh = pythonProcs().filter((p) => !known.has(p.pid));
    console.log("python processes spawned by this run still alive after cancel:", JSON.stringify(fresh));
  } finally {
    try {
      execFileSync("powershell.exe", [
        "-NoProfile", "-NonInteractive", "-Command",
        `$p = Get-Process -Id ${child.pid} -ErrorAction SilentlyContinue; if ($p) { $null = $p.CloseMainWindow() }`,
      ], { timeout: 15000 });
    } catch {}
    await sleep(4000);
    try {
      process.kill(child.pid, 0);
      try { process.kill(child.pid); } catch {}
    } catch {
      console.log("app exited gracefully (Destroyed dispose path exercised)");
    }
    if (conn) conn.ws.close();
  }
}

main().catch((error) => {
  console.error("FAILED:", error);
  process.exit(1);
});
