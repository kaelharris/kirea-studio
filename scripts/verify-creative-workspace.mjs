// Reproducible M05 + M06 Creative Workspace live qualification harness.
// Verifies against the built release kirea-studio.exe over CDP:
//   1. Canvas 2.0: layered doc creation + mask PNG extraction + save + full restart persistence
//      + flattened PNG export (\x89PNG) + WebView2 PDF export (%PDF-) + Create handoff PNG/mask
//   2. Library & Projects 2.0: Smart Collections, custom Smart Collection CRUD, advanced search (seed/model/prompt),
//      listImageVersions, listRecoverableJobs (confirming 4 orphaned 2026-12-24 Anima jobs are visible),
//      and temporary synthetic tombstone archival check
//   3. Krea 2 long-running generation & Resource Engine (RTX 4070 Ti SUPER):
//      Illustrious generation -> switch to Krea 2 Turbo (6 steps, 832x1216) -> verify heavy_model_switch unload,
//      phase heartbeats, COMPLETED real PNG on disk, and clean /free reclaim + cleanup.
// Usage: node scripts/verify-creative-workspace.mjs <out.json>
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const outFile = process.argv[2] || "docs/migration/benchmarks/2026-12-24-m05-m06/creative-workspace-qualification.json";
const repo = path.resolve(import.meta.dirname, "..");
const exe = path.join(repo, "src-tauri", "target", "release", "kirea-studio.exe");
const appDataDir = path.join(process.env.APPDATA || path.join(os.homedir(), "AppData", "Roaming"), "ai-image-studio-desktop");
const verifyDir = path.join(os.homedir(), "Pictures", "Kirea Studio", "_m05_verify");
const IL_MODEL = "illustrious\\flanime_v50f.fp16.safetensors";
const KREA2_MODEL = "krea2\\lustify-v10-krea-turbo-fp8.safetensors";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const TINY_PNG_DATA_URL =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAYAAADED76LAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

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
    const ok = await evaluate(`document.title === 'Kirea Studio' && !!window.kirea && !!window.kirea.saveCanvasDocument`).catch(() => false);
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

const report = {
  measuredAt: new Date().toISOString(),
  canvas: {},
  library: {},
  krea2: {},
  errors: [],
};

fs.mkdirSync(verifyDir, { recursive: true });
const pngPath = path.join(verifyDir, "canvas_verify.png");
const pdfPath = path.join(verifyDir, "canvas_verify.pdf");
const docId = "cdoc_m05_verify";
const scId = "sc_m05_verify";
const tempCreatedJobIds = [];
const tempCreatedImageIds = [];
let session;

try {
  // === PASS 1: Canvas create + save + export + handoff, Library checks, Krea 2 live generation ===
  session = await connectApp(9488);
  console.log("[1/4] Canvas 2.0 create, save, export PNG/PDF, handoff...");
  const canvasRes = await session.evaluate(`(async () => {
    const libs = await window.kirea.listLibraryMedia({ mediaType: 'image', limit: 2 });
    const img0 = libs.items[0]?.image;
    const img1 = libs.items[1]?.image ?? img0;
    const doc = {
      id: ${JSON.stringify(docId)},
      name: "M05 Verify Canvas",
      width: 1024,
      height: 768,
      background: "#141418",
      projectId: null,
      outpaintPadding: { top: 0, right: 64, bottom: 0, left: 64 },
      layers: [
        { id: "lyr_base", kind: "image", name: "Base", visible: true, locked: false, opacity: 1, blendMode: "normal", fit: "cover", x: 0, y: 0, width: 1024, height: 768, imagePath: img0?.filePath ?? "", imageId: img0?.id ?? null },
        { id: "lyr_ref", kind: "reference", name: "Ref", visible: true, locked: false, opacity: 0.7, blendMode: "screen", fit: "contain", x: 64, y: 64, width: 320, height: 320, imagePath: img1?.filePath ?? "", imageId: img1?.id ?? null },
        { id: "lyr_mask", kind: "mask", name: "Mask", visible: true, locked: false, opacity: 0.72, blendMode: "normal", fit: "free", x: 0, y: 0, width: 1024, height: 768, maskDataUrl: ${JSON.stringify(TINY_PNG_DATA_URL)} },
        { id: "lyr_note", kind: "annotation", name: "Note", visible: true, locked: false, opacity: 1, blendMode: "normal", fit: "free", x: 40, y: 40, width: 280, height: 64, text: "Verify note", annotationKind: "note", fontSize: 20, color: "#f4f1ea" }
      ],
      createdAt: new Date().toISOString(),
      updatedAt: new Date().toISOString(),
    };
    const saved = await window.kirea.saveCanvasDocument(doc);
    const maskFilePath = saved.layers.find((l) => l.id === "lyr_mask")?.maskFilePath ?? null;
    const pngOut = await window.kirea.exportCanvasStudioPng(${JSON.stringify(TINY_PNG_DATA_URL)}, "verify.png", ${JSON.stringify(pngPath)});
    const pdfOut = await window.kirea.exportCanvasStudioPdf(${JSON.stringify(TINY_PNG_DATA_URL)}, "M05 Verify Canvas", 1024, 768, "verify.pdf", ${JSON.stringify(pdfPath)});
    const handoff = await window.kirea.prepareCanvasHandoff(${JSON.stringify(TINY_PNG_DATA_URL)}, ${JSON.stringify(TINY_PNG_DATA_URL)}, ${JSON.stringify(docId)});
    // Open Canvas UI tab to verify zero render exceptions
    const canvasNav = Array.from(document.querySelectorAll('aside nav button')).find((b) => (b.textContent || '').trim() === 'Canvas');
    if (canvasNav) canvasNav.click();
    await new Promise((r) => setTimeout(r, 800));
    const canvasUiTitle = document.querySelector('h1')?.textContent?.trim() ?? '';
    return { savedId: saved.id, layerCount: saved.layers.length, maskFilePath, pngOut, pdfOut, handoff, canvasUiTitle };
  })()`);

  const pngBytes = fs.existsSync(pngPath) ? fs.readFileSync(pngPath) : Buffer.alloc(0);
  const pdfBytes = fs.existsSync(pdfPath) ? fs.readFileSync(pdfPath) : Buffer.alloc(0);
  report.canvas = {
    ...canvasRes,
    pngValidSignature: pngBytes.subarray(0, 8).equals(Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])),
    pngSizeBytes: pngBytes.length,
    pdfValidHeader: pdfBytes.subarray(0, 5).toString("ascii") === "%PDF-",
    pdfSizeBytes: pdfBytes.length,
    maskFileExists: Boolean(canvasRes.maskFilePath && fs.existsSync(canvasRes.maskFilePath)),
    handoffCompExists: Boolean(canvasRes.handoff?.imagePath && fs.existsSync(canvasRes.handoff.imagePath)),
    handoffMaskExists: Boolean(canvasRes.handoff?.maskPath && fs.existsSync(canvasRes.handoff.maskPath)),
  };

  console.log("  canvas result:", JSON.stringify(report.canvas));
  console.log("[2/4] Library 2.0 Smart Collections, search, versioning, recovery...");
  report.library = await session.evaluate(`(async () => {
    try {
    const favorites = await window.kirea.listLibraryMedia({ mediaType: 'image', favoriteOnly: true, limit: 20 });
    const recent = await window.kirea.listLibraryMedia({ mediaType: 'image', createdAfter: new Date(Date.now() - 7 * 86400000).toISOString(), limit: 20 });
    const versioned = await window.kirea.listLibraryMedia({ mediaType: 'image', versionedOnly: true, limit: 20 });
    const hires = await window.kirea.listLibraryMedia({ mediaType: 'image', minDimension: 1920, limit: 20 });
    const missing = await window.kirea.listLibraryMedia({ mediaType: 'image', missingOnly: true, limit: 20 });
    const saved = await window.kirea.saveSmartCollection({ id: ${JSON.stringify(scId)}, name: "M05 Verify View", query: { favoriteOnly: true, minDimension: 1024 }, createdAt: new Date().toISOString() });
    const listedAfterSave = await window.kirea.listSmartCollections();
    await window.kirea.deleteSmartCollection(${JSON.stringify(scId)});
    const listedAfterDelete = await window.kirea.listSmartCollections();
    const recoverable = await window.kirea.listRecoverableJobs(100);
    const anima4 = recoverable.filter((j) =>
      ['job_0158d8bf-420','job_1e632b16-08e','job_16b4bd10-03a','job_9bcbd17a-e77'].includes(j.jobId)
    );
    const sampleId = versioned.items[0]?.sourceId ?? favorites.items[0]?.sourceId ?? recent.items[0]?.sourceId;
    const versions = sampleId ? await window.kirea.listImageVersions(sampleId) : [];
    const libNav = Array.from(document.querySelectorAll('aside nav button')).find((b) => (b.textContent || '').trim() === 'Library');
    if (libNav) libNav.click();
    await new Promise((r) => setTimeout(r, 800));
    const hasRecoveryBanner = document.body.innerText.includes('Asset recovery available');
    return {
      counts: {
        favorites: favorites.total ?? favorites.items.length,
        recent7d: recent.total ?? recent.items.length,
        versioned: versioned.total ?? versioned.items.length,
        highRes2K: hires.total ?? hires.items.length,
        missing: missing.total ?? missing.items.length,
      },
      smartCollectionRoundTripOk: listedAfterSave.some((c) => c.id === ${JSON.stringify(scId)}) && !listedAfterDelete.some((c) => c.id === ${JSON.stringify(scId)}),
      recoverableTotal: recoverable.length,
      foundAll4AnimaJobs: anima4.length === 4,
      sampleVersionsCount: versions.length,
      hasRecoveryBanner,
    };
    } catch (e) {
      return { error: String(e), stack: e?.stack ?? null };
    }
  })()`);
  console.log("  library result:", JSON.stringify(report.library));

  console.log("[3/4] Krea 2 long-running generation & ResourceEngine heavy_model_switch...");
  const kreaRes = await session.evaluate(`(async () => {
    const startRuntime = await window.kirea.startRuntime();
    const makeReq = (wf, ckpt, steps, cfg, sampler, scheduler, seed, prompt) => ({
      workflowId: wf,
      mode: "txt2img",
      prompt,
      negativePrompt: "low quality, blurry",
      checkpoint: ckpt,
      vae: null,
      loras: [],
      aspectRatio: "2:3",
      width: 832,
      height: 1216,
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
    const waitJob = async (jobId, timeoutMs) => {
      const t0 = performance.now();
      const phases = new Set();
      while (performance.now() - t0 < timeoutMs) {
        const jobs = await window.kirea.listJobs();
        const j = jobs.find((x) => x.id === jobId);
        if (j?.currentNode) phases.add(j.currentNode);
        if (j && ['COMPLETED', 'FAILED', 'CANCELLED'].includes(j.status)) {
          return { job: j, elapsedMs: Math.round(performance.now() - t0), phases: Array.from(phases).slice(0, 12) };
        }
        await new Promise((r) => setTimeout(r, 1500));
      }
      return { timedOut: true, elapsedMs: Math.round(performance.now() - t0), phases: Array.from(phases).slice(0, 12) };
    };

    // 1. Warm up with Illustrious so a model is resident
    const [ilJob] = await window.kirea.submitJob(makeReq(
      "t2i_illustrious_base", ${JSON.stringify(IL_MODEL)}, 6, 5.5, "euler_ancestral", "normal", 101, "1girl, studio portrait, clean background"
    ));
    const ilRes = await waitJob(ilJob.id, 180000);

    // 2. Switch to heavy Krea 2 Turbo (~17.1 GB combined > 16 GB VRAM)
    const [kJob] = await window.kirea.submitJob(makeReq(
      "t2i_krea2_base", ${JSON.stringify(KREA2_MODEL)}, 6, 1.0, "euler", "simple", 202, "editorial studio portrait, soft natural light, clean background"
    ));
    const kRes = await waitJob(kJob.id, 300000);
    const snap = await window.kirea.getResourceSnapshot();

    // 3. Reclaim + stop ComfyUI
    const reclaim = await window.kirea.reclaimResources(true);

    // Collect IDs for cleanup
    const allImages = await window.kirea.listImages({ limit: 50 });
    const createdImgs = allImages.filter((i) => i.jobId === ilJob.id || i.jobId === kJob.id).map((i) => i.id);
    return {
      runtimeStatus: startRuntime.status,
      illustrious: { status: ilRes.job?.status, elapsedMs: ilRes.elapsedMs, error: ilRes.job?.errorMessage ?? null },
      krea2: {
        status: kRes.job?.status ?? (kRes.timedOut ? 'TIMEOUT' : 'UNKNOWN'),
        elapsedMs: kRes.elapsedMs,
        error: kRes.job?.errorMessage ?? null,
        outputPaths: kRes.job?.outputPaths ?? [],
        phases: kRes.phases,
      },
      resourceSnapshot: {
        lastReclaimReason: snap.lastReclaimReason,
        unloadCount: snap.unloadCount,
        reclaimCount: snap.reclaimCount,
        activeModel: snap.activeModel,
      },
      reclaim,
      cleanup: { jobIds: [ilJob.id, kJob.id], imageIds: createdImgs },
    };
  })()`);

  report.krea2 = kreaRes;
  if (kreaRes.cleanup?.imageIds) tempCreatedImageIds.push(...kreaRes.cleanup.imageIds);
  if (kreaRes.cleanup?.jobIds) tempCreatedJobIds.push(...kreaRes.cleanup.jobIds);

  // Clean up test images (also verifies tombstone archival writes to deleted-metadata-archive.jsonl!)
  const archivePath = path.join(appDataDir, "logs", "deleted-metadata-archive.jsonl");
  const beforeArchiveSize = fs.existsSync(archivePath) ? fs.statSync(archivePath).size : 0;
  await session.evaluate(`(async () => {
    for (const id of ${JSON.stringify(tempCreatedImageIds)}) {
      await window.kirea.deleteImage(id).catch(() => undefined);
    }
    if (${JSON.stringify(tempCreatedJobIds)}.length > 0) {
      await window.kirea.deleteJobs(${JSON.stringify(tempCreatedJobIds)}).catch(() => undefined);
    }
  })()`);
  const afterArchiveSize = fs.existsSync(archivePath) ? fs.statSync(archivePath).size : 0;
  report.library.tombstoneArchiveAppended = afterArchiveSize > beforeArchiveSize;

  report.errors.push(...session.errors);
  await closeApp(session);
  session = null;

  // === PASS 2: Relaunch app and confirm Canvas 2.0 doc + external mask survived restart ===
  console.log("[4/4] Verifying Canvas 2.0 persistence across full restart...");
  await sleep(1500);
  session = await connectApp(9489);
  const persisted = await session.evaluate(`(async () => {
    const docs = await window.kirea.listCanvasDocuments();
    const match = docs.find((d) => d.id === ${JSON.stringify(docId)}) ?? null;
    await window.kirea.deleteCanvasDocument(${JSON.stringify(docId)});
    const docsAfter = await window.kirea.listCanvasDocuments();
    return {
      survivedRestart: Boolean(match),
      layerCount: match?.layers?.length ?? 0,
      hasMaskFilePath: Boolean(match?.layers?.find((l) => l.id === "lyr_mask")?.maskFilePath),
      deletedCleanly: !docsAfter.some((d) => d.id === ${JSON.stringify(docId)}),
    };
  })()`);
  report.canvas.persistence = persisted;
  report.errors.push(...session.errors);
} finally {
  if (session) await closeApp(session);
  try { fs.rmSync(verifyDir, { recursive: true, force: true }); } catch {}
}

fs.mkdirSync(path.dirname(path.join(repo, outFile)), { recursive: true });
fs.writeFileSync(path.join(repo, outFile), JSON.stringify(report, null, 2));
console.log(`Wrote ${outFile}`);
console.log(JSON.stringify(report, null, 2));
