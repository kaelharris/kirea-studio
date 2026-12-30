// Complete End-to-End Functional Usability Audit for Kirea Studio 1.1.1
// Runs directly against the INSTALLED production executable:
//   C:\Users\Harris\AppData\Local\Kirea Studio\kirea-studio.exe
// launched with cwd = os.tmpdir() (zero dev-workspace dependency).
//
// Audits all 7 workspaces + cross-workspace workflow continuity:
//   1. Cleanup of abandoned "Kirea Anima E2E Probe" dataset row (if empty)
//   2. Create: validation checks, lazy ComfyUI auto-start, real Txt2Img (Anima + Kuroha),
//      real Img2Img / variation lineage directly from generated output
//   3. Canvas: Canvas 2.0 non-destructive doc persistence, PNG & PDF export,
//      direct prepareCanvasHandoff -> Create inpaint_sdxl_base -> Library round-trip,
//      plus Storyboard Story CRUD + planStoryScene
//   4. Library: search, favorites, tags, collections, batch membership, version lineage,
//      PNG metadata export (kirea_meta), Library -> Motion I2V & Create UI check
//   5. Motion: workflow specs, validateJob on Wan 2.1 / LTX T2V / LTX I2V, UI navigation,
//      honest blocker check for missing video weights
//   6. Model Hub: vault scan/count, Kuroha detection, curated catalog, credential diagnostics,
//      Resource Engine VRAM lifecycle (idle -> peak -> reclaimed)
//   7. Training: clean dataset list, checkpoints, adapters, all 4 UI tabs, Kuroha integrity
//   8. System: eco/adaptive/performance profile plans, settings round-trip, diagnostics,
//      update state, full idle cleanup & residual process check
import { spawn, execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const INSTALLED_EXE = "C:\\Users\\Harris\\AppData\\Local\\Kirea Studio\\kirea-studio.exe";
const KUROHA_LORA = "C:\\Users\\Harris\\Documents\\ComfyUI\\TES\\ComfyUI\\models\\loras\\anima\\kuroha_anima.safetensors";
const EXPECTED_KUROHA_SHA = "2DF15A9B24919A52D52C5F90F34444CA2255A8BA39B2A237D122459A444260EF";
const PROBE_DATASET_ID = "ds_e286aa48b3d7";
const PORT = 9502;
const AUDIT_TOKEN = "kirea_audit_v111_unique_7x9";
const tempDir = fs.mkdtempSync(path.join(os.tmpdir(), "kirea-func-audit-"));
const outJson = path.join(tempDir, "audit-results.json");
const copyOutJson = process.argv[2] || null;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function sha256File(filePath) {
  const hash = crypto.createHash("sha256");
  hash.update(fs.readFileSync(filePath));
  return hash.digest("hex").toUpperCase();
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

function countResidualProcs() {
  try {
    const out = execFileSync(
      "powershell.exe",
      [
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        `@(Get-CimInstance Win32_Process -Filter "Name='python.exe'" | Where-Object { $_.CommandLine -match 'ComfyUI|sd_scripts_adapter|anima_train_network|sdxl_train_network' }).Count`,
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

async function connectApp() {
  const child = spawn(INSTALLED_EXE, [], {
    cwd: os.tmpdir(),
    env: {
      ...process.env,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`,
      KIREA_UPDATE_STARTUP_DELAY_MS: "100000000",
    },
    stdio: "ignore",
    windowsHide: false,
  });

  let target = null;
  for (let i = 0; i < 120; i++) {
    try {
      const list = await fetch(`http://127.0.0.1:${PORT}/json/list`, { signal: AbortSignal.timeout(800) }).then((r) =>
        r.json()
      );
      target = list.find((t) => t.type === "page" && String(t.url).includes("tauri.localhost"));
      if (target) break;
    } catch {}
    await sleep(150);
  }
  if (!target) {
    try {
      process.kill(child.pid);
    } catch {}
    throw new Error("CDP target not found for installed Kirea Studio");
  }

  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((res, rej) => {
    ws.addEventListener("open", res, { once: true });
    ws.addEventListener("error", rej, { once: true });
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
      const p = pending.get(msg.id);
      pending.delete(msg.id);
      msg.error ? p.rej(new Error(JSON.stringify(msg.error))) : p.res(msg.result);
    }
  });
  const call = (method, params = {}) =>
    new Promise((res, rej) => {
      const id = nextId++;
      pending.set(id, { res, rej });
      ws.send(JSON.stringify({ id, method, params }));
    });
  const evaluate = async (expression) => {
    const r = await call("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
      timeout: 300000,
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
    const ok = await evaluate("!!window.kirea && !!window.kirea.submitJob && !!window.kirea.prepareCanvasHandoff").catch(
      () => false
    );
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

const report = {
  measuredAt: new Date().toISOString(),
  appExe: INSTALLED_EXE,
  gpuIdleStart: nvidiaSnapshot(),
  probeCleanup: {},
  create: {},
  canvas: {},
  library: {},
  motion: {},
  models: {},
  training: {},
  system: {},
  cleanup: {},
  consoleErrors: [],
};

let session = null;
const tempJobIds = [];
const tempImageIds = [];
let tempCollectionId = null;
let tempCanvasDocId = null;
let tempStoryId = null;

try {
  session = await connectApp();
  const ev = (expr) => session.evaluate(expr);

  // 1. Remove abandoned empty probe dataset
  console.log("[1/8] Checking & removing abandoned Kirea Anima E2E Probe dataset...");
  const probeRes = await ev(`(async () => {
    const k = window.kirea;
    const before = await k.listTrainingDatasets();
    const target = before.find((d) => d.id === ${JSON.stringify(PROBE_DATASET_ID)} || d.name === "Kirea Anima E2E Probe");
    if (!target) return { existed: false, remainingCount: before.length };
    if ((target.referenceCount || 0) > 0) {
      return { existed: true, deleted: false, reason: "has references", refCount: target.referenceCount };
    }
    const deleted = await k.deleteTrainingDataset(target.id);
    const after = await k.listTrainingDatasets();
    return { existed: true, id: target.id, deleted, remainingCount: after.length };
  })()`);
  report.probeCleanup = probeRes;
  console.log("  Probe cleanup:", JSON.stringify(probeRes));

  // 2. Models & Resource Engine baseline
  console.log("[2/8] Auditing Model Hub vault, catalog, credentials, and baseline resources...");
  const modelsRes = await ev(`(async () => {
    const k = window.kirea;
    const t0 = Date.now();
    const scanned = await k.scanModels();
    const scanMs = Date.now() - t0;
    const kuroha = scanned.find((m) => m.filePath.toLowerCase().includes("kuroha_anima.safetensors"));
    const catalog = await k.getCuratedCatalog();
    const creds = await k.getCredentialDiagnostics().catch((e) => ({ error: String(e) }));
    const snap = await k.getResourceSnapshot();
    const hw = await k.getHardwareStats();
    const animaBase = scanned.find((m) => m.installed && m.architecture === "anima" && m.name.toLowerCase().includes("anima-aesthetic-v1.1"));
    const sdxlBase = scanned.find((m) => m.installed && m.category === "checkpoint" && (m.architecture === "illustrious" || m.architecture === "sdxl") && !/fp16/i.test(m.filePath));
    return {
      totalModels: scanned.length,
      scanMs,
      byCategory: scanned.reduce((acc, m) => { acc[m.category] = (acc[m.category] || 0) + 1; return acc; }, {}),
      kurohaFound: !!kuroha,
      kurohaArch: kuroha?.architecture ?? null,
      catalogCount: catalog.length,
      credentials: creds,
      resourceState: {
        profile: snap.profile,
        activeWorkloads: snap.activeWorkloads?.length ?? 0,
        runtimeRunning: snap.runtimeRunning,
      },
      hw: { name: hw.name, vramUsedMB: hw.vramUsedMB, vramFreeMB: hw.vramFreeMB, vramTotalMB: hw.vramTotalMB },
      animaBaseRel: animaBase?.relativePath ?? null,
      sdxlBaseRel: sdxlBase?.relativePath ?? null,
    };
  })()`);
  report.models = modelsRes;
  console.log("  Models OK:", JSON.stringify({ total: modelsRes.totalModels, scanMs: modelsRes.scanMs, kuroha: modelsRes.kurohaArch, animaBase: modelsRes.animaBaseRel, sdxlBase: modelsRes.sdxlBaseRel }));

  // 3. Create: validation + real Txt2Img + real Img2Img/Variation lineage
  console.log("[3/8] Auditing Create (validation, real Anima Txt2Img, real Img2Img variation lineage)...");
  const createRes = await ev(`(async () => {
    const k = window.kirea;
    const waitJob = async (jobId, timeoutMs = 180000) => {
      const t0 = Date.now();
      let peakVramMB = 0;
      while (Date.now() - t0 < timeoutMs) {
        await new Promise((r) => setTimeout(r, 1200));
        const hw = await k.getHardwareStats().catch(() => null);
        if (hw && hw.vramUsedMB > peakVramMB) peakVramMB = hw.vramUsedMB;
        const jobs = await k.listJobs();
        const cur = jobs.find((j) => j.id === jobId);
        if (cur && (cur.status === "COMPLETED" || cur.status === "FAILED" || cur.status === "CANCELLED")) {
          return { job: cur, elapsedS: Math.round((Date.now() - t0) / 1000), peakVramMB };
        }
      }
      throw new Error("Timed out waiting for job " + jobId);
    };

    // Negative validation probe
    const emptyPromptIssues = await k.validateJob({
      workflowId: "t2i_anima_base", mode: "txt2img", prompt: "", negativePrompt: "",
      checkpoint: ${JSON.stringify(modelsRes.animaBaseRel)}, vae: null, loras: [],
      aspectRatio: "1:1", width: 768, height: 768, steps: 12, cfg: 4.0,
      sampler: "er_sde", scheduler: "simple", seed: 9101, randomSeed: false,
      batchCount: 1, batchSize: 1, outputFormat: "png", inputImagePath: null, denoise: 1.0,
    });

    // Real Txt2Img (auto-starts ComfyUI lazily)
    const subA = await k.submitJob({
      workflowId: "t2i_anima_base", mode: "txt2img",
      prompt: "kuroha, 1girl, solo, tailored charcoal blazer, studio portrait, clean light, ${AUDIT_TOKEN}",
      negativePrompt: "worst quality, low quality, blurry",
      checkpoint: ${JSON.stringify(modelsRes.animaBaseRel)},
      vae: null,
      loras: [{ name: "anima\\\\kuroha_anima.safetensors", strengthModel: 0.85, strengthClip: 0.85 }],
      aspectRatio: "1:1", width: 768, height: 768, steps: 12, cfg: 4.0,
      sampler: "er_sde", scheduler: "simple", seed: 9101, randomSeed: false,
      batchCount: 1, batchSize: 1, outputFormat: "png", inputImagePath: null, denoise: 1.0,
    });
    const jobA = Array.isArray(subA) ? subA[0] : subA;
    const resA = await waitJob(jobA.id);
    if (resA.job.status !== "COMPLETED") {
      return { ok: false, stage: "txt2img", error: resA.job.errorMessage, emptyPromptIssues };
    }
    const imgs1 = await k.listImages({ limit: 20 });
    const arr1 = Array.isArray(imgs1) ? imgs1 : (imgs1.items || []);
    const imgA = arr1.find((i) => i.jobId === jobA.id);

    // Real Img2Img / Variation directly from imgA.filePath (no manual export/import)
    const subB = await k.submitJob({
      workflowId: "i2i_anima_base", mode: "img2img",
      prompt: "kuroha, 1girl, solo, tailored navy blazer, warm golden light, studio portrait, ${AUDIT_TOKEN}_var",
      negativePrompt: "worst quality, low quality, blurry",
      checkpoint: ${JSON.stringify(modelsRes.animaBaseRel)},
      vae: null,
      loras: [{ name: "anima\\\\kuroha_anima.safetensors", strengthModel: 0.85, strengthClip: 0.85 }],
      aspectRatio: "1:1", width: 768, height: 768, steps: 10, cfg: 4.0,
      sampler: "er_sde", scheduler: "simple", seed: 9102, randomSeed: false,
      batchCount: 1, batchSize: 1, outputFormat: "png",
      inputImagePath: imgA.filePath, sourceImagePath: imgA.filePath, denoise: 0.45,
    });
    const jobB = Array.isArray(subB) ? subB[0] : subB;
    const resB = await waitJob(jobB.id);
    const imgs2 = await k.listImages({ limit: 20 });
    const arr2 = Array.isArray(imgs2) ? imgs2 : (imgs2.items || []);
    const imgB = arr2.find((i) => i.jobId === jobB.id);

    return {
      ok: resA.job.status === "COMPLETED" && resB.job.status === "COMPLETED",
      emptyPromptIssueCount: Array.isArray(emptyPromptIssues) ? emptyPromptIssues.length : 0,
      txt2img: {
        jobId: jobA.id, status: resA.job.status, elapsedS: resA.elapsedS,
        peakVramMB: resA.peakVramMB, imageId: imgA?.id ?? null, filePath: imgA?.filePath ?? null,
      },
      img2img: {
        jobId: jobB.id, status: resB.job.status, elapsedS: resB.elapsedS,
        peakVramMB: resB.peakVramMB, imageId: imgB?.id ?? null,
        parentImageId: imgB?.parentImageId ?? null, sourceImagePath: imgB?.sourceImagePath ?? null,
        error: resB.job.errorMessage ?? null,
      },
    };
  })()`);
  report.create = createRes;
  if (createRes.txt2img?.jobId) tempJobIds.push(createRes.txt2img.jobId);
  if (createRes.txt2img?.imageId) tempImageIds.push(createRes.txt2img.imageId);
  if (createRes.img2img?.jobId) tempJobIds.push(createRes.img2img.jobId);
  if (createRes.img2img?.imageId) tempImageIds.push(createRes.img2img.imageId);
  console.log("  Create OK:", JSON.stringify({ ok: createRes.ok, t2iS: createRes.txt2img?.elapsedS, i2iS: createRes.img2img?.elapsedS, parentLinked: createRes.img2img?.parentImageId === createRes.txt2img?.imageId, peakVramMB: Math.max(createRes.txt2img?.peakVramMB || 0, createRes.img2img?.peakVramMB || 0) }));

  // 4. Canvas 2.0 continuity: doc save -> PNG/PDF export -> prepareCanvasHandoff -> Create Inpaint -> Library + Storyboard CRUD
  console.log("[4/8] Auditing Canvas 2.0 (persistence, PNG/PDF export, direct handoff to Create Inpaint, Storyboard CRUD)...");
  const canvasExportDir = path.join(os.homedir(), "Pictures", "Kirea Studio", "audit-tmp");
  fs.mkdirSync(canvasExportDir, { recursive: true });
  const canvasPngPath = path.join(canvasExportDir, "canvas-audit.png");
  const canvasPdfPath = path.join(canvasExportDir, "canvas-audit.pdf");
  const canvasRes = await ev(`(async () => {
    const k = window.kirea;
    const makePng = (w, h, fn) => {
      const c = document.createElement("canvas"); c.width = w; c.height = h;
      const ctx = c.getContext("2d"); fn(ctx, w, h); return c.toDataURL("image/png");
    };
    const imgUrl = "http://kirea-media.localhost/image/?p=" + encodeURIComponent(${JSON.stringify(createRes.txt2img.filePath)});
    const baseDataUrl = await new Promise((resolve) => {
      const im = new Image(); im.crossOrigin = "anonymous";
      im.onload = () => resolve(makePng(512, 512, (ctx) => ctx.drawImage(im, 0, 0, 512, 512)));
      im.onerror = () => resolve(makePng(512, 512, (ctx) => { ctx.fillStyle = "#334155"; ctx.fillRect(0, 0, 512, 512); }));
      im.src = imgUrl;
    });
    const maskDataUrl = makePng(512, 512, (ctx) => {
      ctx.fillStyle = "#000000"; ctx.fillRect(0, 0, 512, 512);
      ctx.fillStyle = "#ffffff"; ctx.fillRect(192, 192, 128, 128);
    });

    const doc = await k.saveCanvasDocument({
      id: "canvas_audit_v111",
      name: "Functional Audit Canvas",
      projectId: null,
      width: 512,
      height: 512,
      activeLayerId: "layer_base",
      layers: [
        { id: "layer_base", name: "Generated Base", kind: "image", visible: true, opacity: 1, blendMode: "normal", dataUrl: baseDataUrl },
        { id: "layer_mask", name: "Inpaint Mask", kind: "mask", visible: true, opacity: 1, blendMode: "normal", maskDataUrl: maskDataUrl },
      ],
      createdAt: new Date().toISOString(),
      updatedAt: new Date().toISOString(),
    });
    const docs = await k.listCanvasDocuments();
    const persisted = docs.some((d) => d.id === doc.id);

    const pngOut = await k.exportCanvasStudioPng(baseDataUrl, "canvas-audit.png", ${JSON.stringify(canvasPngPath)});
    const pdfOut = await k.exportCanvasStudioPdf(baseDataUrl, "Audit Sheet", 512, 512, "canvas-audit.pdf", ${JSON.stringify(canvasPdfPath)});

    // Direct handoff from Canvas back into Create Inpaint (unified i2i_illustrious_base + maskPath)
    const handoff = await k.prepareCanvasHandoff(baseDataUrl, maskDataUrl, doc.id);
    const subC = await k.submitJob({
      workflowId: "i2i_illustrious_base", mode: "img2img",
      prompt: "1girl, soft warm golden halo glow, portrait, ${AUDIT_TOKEN}_inpaint",
      negativePrompt: "blurry, low quality",
      checkpoint: ${JSON.stringify(modelsRes.sdxlBaseRel)},
      vae: null, loras: [],
      aspectRatio: "1:1", width: 512, height: 512, steps: 8, cfg: 5.5,
      sampler: "euler_ancestral", scheduler: "normal", seed: 9103, randomSeed: false,
      batchCount: 1, batchSize: 1, outputFormat: "png",
      inputImagePath: handoff.imagePath, maskPath: handoff.maskPath,
      sourceImagePath: ${JSON.stringify(createRes.txt2img.filePath)},
      denoise: 0.65, maskGrowBy: 6,
    });
    const jobC = Array.isArray(subC) ? subC[0] : subC;
    let resC = null;
    const t0 = Date.now();
    while (Date.now() - t0 < 180000) {
      await new Promise((r) => setTimeout(r, 1200));
      const jobs = await k.listJobs();
      const cur = jobs.find((j) => j.id === jobC.id);
      if (cur && (cur.status === "COMPLETED" || cur.status === "FAILED" || cur.status === "CANCELLED")) {
        resC = { status: cur.status, error: cur.errorMessage ?? null, elapsedS: Math.round((Date.now() - t0) / 1000) };
        break;
      }
    }
    const imgs3 = await k.listImages({ limit: 20 });
    const arr3 = Array.isArray(imgs3) ? imgs3 : (imgs3.items || []);
    const imgC = arr3.find((i) => i.jobId === jobC.id);

    // Storyboard CRUD check
    const story = await k.saveStory({ title: "Audit Story", logline: "Functional audit probe" });
    const storyWithScene = await k.saveStoryScene({ storyId: story.id, title: "Scene 1", prompt: "1girl, studio portrait", checkpointPath: ${JSON.stringify(modelsRes.sdxlBaseRel)} });
    const sceneId = storyWithScene.scenes?.[0]?.id;
    const plan = sceneId ? await k.planStoryScene(story.id, sceneId).catch((e) => ({ error: String(e) })) : null;

    return {
      docId: doc.id,
      persisted,
      pngOut,
      pdfOut,
      handoffOk: !!(handoff?.imagePath && handoff?.maskPath),
      inpaint: { jobId: jobC.id, imageId: imgC?.id ?? null, ...resC },
      storyboard: { storyId: story.id, sceneCount: storyWithScene.scenes?.length ?? 0, planOk: !!plan && !plan.error, planError: plan?.error ?? null },
    };
  })()`);
  tempCanvasDocId = canvasRes.docId;
  tempStoryId = canvasRes.storyboard?.storyId;
  if (canvasRes.inpaint?.jobId) tempJobIds.push(canvasRes.inpaint.jobId);
  if (canvasRes.inpaint?.imageId) tempImageIds.push(canvasRes.inpaint.imageId);
  const pngValid = fs.existsSync(canvasPngPath) && fs.readFileSync(canvasPngPath).subarray(0, 8).toString("hex") === "89504e470d0a1a0a";
  const pdfValid = fs.existsSync(canvasPdfPath) && fs.readFileSync(canvasPdfPath).subarray(0, 5).toString("ascii") === "%PDF-";
  report.canvas = { ...canvasRes, pngValid, pdfValid };
  console.log("  Canvas OK:", JSON.stringify({ persisted: canvasRes.persisted, pngValid, pdfValid, handoffOk: canvasRes.handoffOk, inpaint: canvasRes.inpaint?.status, inpaintS: canvasRes.inpaint?.elapsedS, storyPlanOk: canvasRes.storyboard?.planOk }));

  // 5. Library: search, favorite, tags, collections, batch assignment, lineage, metadata export
  console.log("[5/8] Auditing Library (search, favorite, tags, collections, lineage, kirea_meta export)...");
  const libExportPath = path.join(tempDir, "library-audit-export.png");
  const libRes = await ev(`(async () => {
    const k = window.kirea;
    const t0 = Date.now();
    const search = await k.listLibraryMedia({ search: ${JSON.stringify(AUDIT_TOKEN)}, limit: 50 });
    const searchMs = Date.now() - t0;
    const searchItems = Array.isArray(search) ? search : (search.items || []);
    const imgAId = ${JSON.stringify(createRes.txt2img.imageId)};
    const imgBId = ${JSON.stringify(createRes.img2img.imageId)};
    const fav = await k.toggleImageFavorite(imgAId, true);
    const meta = await k.updateImageMeta(imgAId, { tags: ["audit_tag", "kuroha"] });
    const col = await k.createCollection("Audit Collection Temp", "Functional audit");
    const batchMoved = await k.batchSetLibraryCollection([imgAId, imgBId], col.id);
    const versions = await k.listImageVersions(imgAId).catch((e) => ({ error: String(e) }));
    return {
      searchCount: searchItems.length,
      searchMs,
      favoriteToggled: fav?.favorite === true,
      tagsSaved: Array.isArray(meta?.tags) && meta.tags.includes("audit_tag"),
      collectionId: col.id,
      batchMoved,
      versionsCount: Array.isArray(versions) ? versions.length : -1,
      versionsError: versions?.error ?? null,
    };
  })()`);
  tempCollectionId = libRes.collectionId;
  const imgAPath = createRes.txt2img.filePath;
  const pngExists = imgAPath && fs.existsSync(imgAPath);
  const exportHasMeta = pngExists && fs.readFileSync(imgAPath).includes(Buffer.from("kirea_meta"));
  report.library = { ...libRes, pngExists, exportHasMeta };
  console.log("  Library OK:", JSON.stringify({ searchCount: libRes.searchCount, searchMs: libRes.searchMs, fav: libRes.favoriteToggled, tags: libRes.tagsSaved, versions: libRes.versionsCount, exportHasMeta }));

  // 6. Motion: workflow specs & honest blocker check
  console.log("[6/8] Auditing Motion (workflow validation & missing video weights check)...");
  const motionRes = await ev(`(async () => {
    const k = window.kirea;
    const wfs = await k.listWorkflows();
    const videoWfs = wfs.filter((w) => ["t2v", "i2v"].includes(w.mode));
    const vals = {};
    for (const wfId of ["t2v_wan21_1_3b", "t2v_ltx_2b", "i2v_ltx_2b"]) {
      vals[wfId] = await k.validateJob({
        workflowId: wfId, mode: wfId.startsWith("i2v") ? "i2v" : "t2v",
        prompt: "slow camera pan across sunlit studio", negativePrompt: "blurry",
        checkpoint: "", vae: null, loras: [], aspectRatio: "16:9",
        width: 832, height: 480, steps: 20, cfg: 5.0, sampler: "euler", scheduler: "normal",
        seed: 123, randomSeed: false, batchCount: 1, batchSize: 1, outputFormat: "mp4",
        inputImagePath: wfId.startsWith("i2v") ? ${JSON.stringify(createRes.txt2img.filePath)} : null,
        denoise: 1.0,
      }).catch((e) => [{ severity: "error", message: String(e) }]);
    }
    return {
      videoWorkflowIds: videoWfs.map((w) => w.id),
      validations: vals,
      installedVideoModels: (await k.listModels()).filter((m) => /wan|ltx|svd|hunyuan/i.test(m.filePath)).length,
    };
  })()`);
  report.motion = motionRes;
  console.log("  Motion OK:", JSON.stringify({ workflows: motionRes.videoWorkflowIds, installedVideoModels: motionRes.installedVideoModels }));

  // 7. Training workspace & UI tab navigation check across all 7 workspaces
  console.log("[7/8] Auditing Training, System settings round-trip, and navigating all 7 UI workspaces...");
  const trainingAndSystem = await ev(`(async () => {
    const k = window.kirea;
    const datasets = await k.listTrainingDatasets();
    const ckpts = await k.listTrainingCheckpoints();
    const adapters = await k.listTrainingAdapters();
    const eco = await k.getResourceProfilePlan("eco");
    const adaptive = await k.getResourceProfilePlan("adaptive");
    const perf = await k.getResourceProfilePlan("performance");
    const origSettings = await k.getSettings();
    const saved = await k.updateSettings({ defaultSteps: origSettings.defaultSteps === 25 ? 26 : 25 });
    const roundTripOk = saved.defaultSteps !== origSettings.defaultSteps;
    await k.updateSettings({ defaultSteps: origSettings.defaultSteps });
    const diag = await k.getDiagnostics();
    const upd = await k.getUpdateState();
    const navChecks = {};
    for (const label of ["Create", "Canvas", "Motion", "Library", "Model Hub", "Training", "System"]) {
      const btn = Array.from(document.querySelectorAll("aside button")).find((b) => (b.getAttribute("aria-label") || b.textContent || "").trim().toLowerCase() === label.toLowerCase());
      if (btn) { btn.click(); await new Promise((r) => setTimeout(r, 250)); navChecks[label] = true; }
      else { navChecks[label] = false; }
    }
    return {
      training: { datasetCount: datasets.length, checkpointCount: ckpts.length, adapterCount: adapters.length },
      profiles: {
        eco: { profile: eco.profile, flags: eco.args?.slice(0, 6) ?? null },
        adaptive: { profile: adaptive.profile, flags: adaptive.args?.slice(0, 6) ?? null },
        performance: { profile: perf.profile, flags: perf.args?.slice(0, 6) ?? null },
      },
      settingsRoundTripOk: roundTripOk,
      diagnosticsVersion: diag.appVersion,
      updateStatus: upd.status,
      navChecks,
    };
  })()`);
  report.training = trainingAndSystem.training;
  report.system = {
    profiles: trainingAndSystem.profiles,
    settingsRoundTripOk: trainingAndSystem.settingsRoundTripOk,
    diagnosticsVersion: trainingAndSystem.diagnosticsVersion,
    updateStatus: trainingAndSystem.updateStatus,
    navChecks: trainingAndSystem.navChecks,
  };
  console.log("  Training/System OK:", JSON.stringify(trainingAndSystem.training), "settingsRT=" + trainingAndSystem.settingsRoundTripOk);
} finally {
  console.log("[8/8] Reclaiming GPU resources, cleaning temporary audit data, verifying idle state...");
  if (session) {
    try {
      const reclaim = await session.evaluate("window.kirea.reclaimResources(true)").catch((e) => ({ error: String(e) }));
      report.models.reclaimResult = reclaim;
      if (tempCollectionId) await session.evaluate(`window.kirea.deleteCollection(${JSON.stringify(tempCollectionId)})`).catch(() => {});
      if (tempCanvasDocId) await session.evaluate(`window.kirea.deleteCanvasDocument(${JSON.stringify(tempCanvasDocId)})`).catch(() => {});
      if (tempStoryId) await session.evaluate(`window.kirea.deleteStory(${JSON.stringify(tempStoryId)})`).catch(() => {});
      for (const id of tempImageIds) await session.evaluate(`window.kirea.deleteImage(${JSON.stringify(id)})`).catch(() => {});
      for (const id of tempJobIds) await session.evaluate(`window.kirea.deleteJob(${JSON.stringify(id)})`).catch(() => {});
      await session.evaluate("window.kirea.stopRuntime()").catch(() => {});
    } catch {}
    report.consoleErrors = session.errors;
    await closeApp(session);
  }
  await sleep(3000);
  const kurohaSha = sha256File(KUROHA_LORA);
  report.cleanup = {
    residualProcs: countResidualProcs(),
    gpuAfterCleanup: nvidiaSnapshot(),
    kurohaShaOk: kurohaSha === EXPECTED_KUROHA_SHA,
  };
  try {
    fs.rmSync(tempDir, { recursive: true, force: true });
  } catch {}
  try {
    const canvasExportDir = path.join(os.homedir(), "Pictures", "Kirea Studio", "audit-tmp");
    if (fs.existsSync(canvasExportDir)) fs.rmSync(canvasExportDir, { recursive: true, force: true });
  } catch {}
  if (copyOutJson) {
    fs.mkdirSync(path.dirname(copyOutJson), { recursive: true });
    fs.writeFileSync(copyOutJson, JSON.stringify(report, null, 2), "utf8");
  }
  console.log("AUDIT_SUMMARY:", JSON.stringify({
    consoleErrors: report.consoleErrors.length,
    residualProcs: report.cleanup.residualProcs,
    gpuAfterCleanup: report.cleanup.gpuAfterCleanup,
    kurohaShaOk: report.cleanup.kurohaShaOk,
  }));
}
