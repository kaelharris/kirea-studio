// Live verification for the native (Rust/Tauri) Stories/Canvas port.
// Static mode drives story/scene/canvas CRUD, planner chains, validation parity,
// and the deferred PNG/PDF rejections through the release exe.
// --live-generate additionally runs one real scene job end-to-end and checks
// scene-status sync, image selection, and canvas sync against the shared vault DB.
import { spawn, execFileSync } from "node:child_process";
import path from "node:path";
import process from "node:process";

const ROOT = path.resolve(import.meta.dirname, "..");
const EXE = path.join(ROOT, "src-tauri", "target", "release", "kirea-studio-tauri-preview.exe");
const PORT = 9464;
const LIVE = process.argv.includes("--live-generate");
const KEEP = process.argv.includes("--keep-fixture");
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
      timeout: 900000,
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

const staticExpr = `(async () => {
  const k = window.kirea;
  const out = {};
  const grab = async (fn) => {
    try { return { ok: true, value: await fn() }; }
    catch (e) { return { reject: String((e && e.message) || e) }; }
  };
  out.getStoryEmpty = await grab(() => k.getStory(""));
  out.saveStoryEmpty = await grab(() => k.saveStory({}));
  out.saveStoryBadStatus = await grab(() => k.saveStory({ title: "x", status: "archived" }));
  out.saveStoryUnknownKey = await grab(() => k.saveStory({ title: "x", nope: 1 }));
  out.saveSceneNoStory = await grab(() => k.saveStoryScene({ title: "t" }));
  out.saveCanvasBadBackground = await grab(async () => {
    const s = await k.saveStory({ title: "Kirea Throwaway" });
    try { return await k.saveCanvas({ storyId: s.id, name: "c", background: "not-a-hex" }); }
    finally { await k.deleteStory(s.id); }
  });
  out.setCastBadCharacter = await grab(async () => {
    const s = await k.saveStory({ title: "Kirea Throwaway 2" });
    const upd = await k.saveStoryScene({ storyId: s.id, title: "s", prompt: "p" });
    const sc = upd.scenes.find((x) => x.title === "s");
    try { return await k.setStorySceneCast(s.id, sc.id, [{ characterId: "" }]); }
    finally { await k.deleteStory(s.id); }
  });
  out.planMissingStory = await grab(() => k.planStoryScene("story_missing_zz", "scene_missing_zz"));
  out.generateMissingScene = await grab(() => k.generateStoryScene("story_missing_zz", "scene_missing_zz"));
  out.openFolderMissing = await grab(() => k.openCanvasExportFolder("story_missing_zz"));
  out.exportPng = await grab(() => k.exportCanvasPng("cv_probe"));
  out.exportPdf = await grab(() => k.exportCanvasPdf("cv_probe"));
  const [stories, canvases, exports] = await Promise.all([
    k.listStories(), k.listCanvases(), k.listStoryExports(),
  ]);
  out.listShapes = {
    stories: Array.isArray(stories),
    canvases: Array.isArray(canvases),
    exports: Array.isArray(exports),
  };
  return out;
})()`;

const fixtureExpr = `(async () => {
  const k = window.kirea;
  const out = {};
  const grab = async (fn) => {
    try { return { ok: true, value: await fn() }; }
    catch (e) { return { reject: String((e && e.message) || e) }; }
  };
  for (const s of await k.listStories()) {
    if (s.title === "Kirea Story Probe" || s.title === "Kirea Story NoCkpt") {
      try { await k.deleteStory(s.id); } catch {}
    }
  }
  for (const c of await k.listCanvases()) {
    if (c.name === "Kirea Canvas Probe") { try { await k.deleteCanvas(c.id); } catch {} }
  }
  const models = await k.listModels("checkpoint");
  const usable = models.filter((m) => m.installed && m.category === "checkpoint"
    && !/[^\\u0020-\\u007E]/.test(m.relativePath));
  const pick = usable[0] || null;
  out.checkpoint = pick ? { name: pick.name, architecture: pick.architecture, relativePath: pick.relativePath } : null;
  const characters = await k.listCharacters();
  const lead = characters[0] || null;
  out.leadCharacter = lead ? { id: lead.id, name: lead.name } : null;
  const story = await k.saveStory({
    title: "Kirea Story Probe",
    status: "in_progress",
    logline: "native stories port verification fixture",
    stylePrompt: "cinematic, night, moody",
    negativePrompt: "blurry, watermark",
    defaultCheckpointPath: pick ? pick.relativePath : null,
    cast: lead ? [{ characterId: lead.id, storyRole: "lead" }] : [],
  });
  out.storyId = story.id;
  out.storyKeys = Object.keys(story).sort();
  const s1 = await k.saveStoryScene({
    storyId: story.id, title: "Scene A",
    prompt: "a red fox lantern on snowy shrine steps",
    aspectRatio: "1:1", steps: 4, batchCount: 1,
  });
  const sceneA = s1.scenes.find((s) => s.title === "Scene A");
  const s2 = await k.saveStoryScene({ storyId: story.id, title: "Scene B", aspectRatio: "16:9" });
  const sceneB = s2.scenes.find((s) => s.title === "Scene B");
  const s3 = await k.saveStoryScene({
    storyId: story.id, title: "Scene C", prompt: "quiet test tube lab bench",
    width: 800, height: 800, seed: 12, referenceModeOverride: "ipadapter",
  });
  const sceneC = s3.scenes.find((s) => s.title === "Scene C");
  out.sceneIds = { a: sceneA.id, b: sceneB.id, c: sceneC.id };
  let fetched = await k.getStory(story.id);
  out.initialOrder = fetched.scenes.map((s) => s.title);
  await k.reorderStoryScenes(story.id, [sceneC.id, sceneB.id, sceneA.id]);
  fetched = await k.getStory(story.id);
  out.reorderedOrder = fetched.scenes.map((s) => s.title);
  await k.reorderStoryScenes(story.id, [sceneA.id, sceneB.id, sceneC.id]);
  if (lead) {
    const casted = await k.setStorySceneCast(story.id, sceneA.id, [{ characterId: lead.id, roleHint: "protagonist" }]);
    const row = ((casted && casted.scenes) || []).find((s) => s.id === sceneA.id) || {};
    out.sceneACast = row.cast;
    out.storyCastAfterSceneCast = (casted && casted.cast) || null;
  }
  const planA = await k.planStoryScene(story.id, sceneA.id);
  const planB = await k.planStoryScene(story.id, sceneB.id);
  const planC = await k.planStoryScene(story.id, sceneC.id);
  out.planA = {
    workflowId: planA.workflowId, mode: planA.mode, steps: planA.steps, cfg: planA.cfg,
    sampler: planA.sampler, scheduler: planA.scheduler,
    width: planA.width, height: planA.height, seed: planA.seed, randomSeed: planA.randomSeed,
    batchCount: planA.batchCount, checkpoint: planA.checkpoint, architecture: planA.architecture,
    referenceActive: planA.referenceActive, prompt: planA.prompt,
    issues: planA.issues, blockingIssues: planA.blockingIssues,
  };
  out.planB = { prompt: planB.prompt, issues: planB.issues, blockingIssues: planB.blockingIssues,
    width: planB.width, height: planB.height };
  out.planC = { mode: planC.mode, width: planC.width, height: planC.height, seed: planC.seed,
    randomSeed: planC.randomSeed, issues: planC.issues, blockingIssues: planC.blockingIssues };
  const story2 = await k.saveStory({ title: "Kirea Story NoCkpt", stylePrompt: "sketch" });
  const s4 = await k.saveStoryScene({ storyId: story2.id, title: "Scene D", prompt: "lone streetlamp in rain" });
  const sceneD = s4.scenes.find((s) => s.title === "Scene D");
  const planD = await k.planStoryScene(story2.id, sceneD.id);
  out.planDBlocking = planD.blockingIssues;
  out.generateNoCheckpoint = await grab(() => k.generateStoryScene(story2.id, sceneD.id));
  await k.deleteStory(story2.id);
  out.story2GoneAfterDelete = await k.getStory(story2.id);
  const canvas = await k.saveCanvas({
    storyId: story.id, name: "Kirea Canvas Probe", background: "#101418", pageSize: "a4_portrait",
  });
  out.canvasKeys = Object.keys(canvas).sort();
  out.canvas = { id: canvas.id, pageSize: canvas.pageSize, background: canvas.background,
    width: canvas.width, height: canvas.height, items: (canvas.items || []).length };
  const afterA = await k.saveCanvasItem({ canvasId: canvas.id, sceneId: sceneA.id });
  const itemA = (afterA.items || []).find((i) => i.sceneId === sceneA.id);
  const afterB = await k.saveCanvasItem({ canvasId: canvas.id, sceneId: sceneB.id });
  const itemB = (afterB.items || []).find((i) => i.sceneId === sceneB.id);
  out.itemKeys = Object.keys(itemA || {}).sort();
  await k.reorderCanvasItems(canvas.id, [itemB.id, itemA.id]);
  let canvases = await k.listCanvases(story.id);
  const before = canvases.find((c) => c.id === canvas.id);
  out.canvasOrderAfterReorder = ((before && before.items) || []).map((i) => ({ sceneId: i.sceneId, position: i.position }));
  const synced = await k.syncCanvas(canvas.id);
  out.syncedItems = ((synced && synced.items) || []).map((i) => ({ sceneId: i.sceneId || null, imageId: i.imageId || null }));
  out.storyExports = await k.listStoryExports(story.id);
  out.canvasId = canvas.id;
  if (!${LIVE} && !${KEEP}) {
    await k.deleteCanvas(canvas.id);
    await k.deleteStory(story.id);
    out.cleanup = "fixture removed (static-only run)";
  } else {
    out.cleanup = ${KEEP} ? "kept (--keep-fixture)" : "pending live teardown";
  }
  return out;
})().catch((e) => ({ fatal: String((e && (e.message || e)) || e), detail: e && e.stack ? String(e.stack).slice(0, 500) : null }))`;

const liveExpr = (ids) => `(async () => {
  const k = window.kirea;
  const out = {};
  const state = await k.getRuntimeState();
  out.runtime = { status: state.status, mode: state.mode, apiUrl: state.apiUrl, lastError: state.lastError };
  if (state.status !== "connected") {
    try { await k.startRuntime(null); } catch (e) { out.startRuntimeError = String((e && e.message) || e); }
    const deadline = Date.now() + 120000;
    while (Date.now() < deadline) {
      const next = await k.getRuntimeState();
      if (next.status === "connected") { out.runtimeAfterStart = next.status; break; }
      if (next.status === "error") { out.runtimeAfterStart = "error: " + next.lastError; break; }
      await new Promise((r) => setTimeout(r, 2000));
    }
    const again = await k.getRuntimeState();
    if (again.status !== "connected") { out.skipped = "runtime not connected (" + again.status + ")"; return out; }
  }
  const events = { jobs: [], images: [] };
  const unsub = [
    k.onJobUpdated((job) => events.jobs.push({ id: job.id, status: job.status, progress: job.progress })),
    k.onImageCreated((img) => events.images.push({ id: img.id, storyId: img.storyId || null, storySceneId: img.storySceneId || null })),
  ];
  const jobs = await k.generateStoryScene(${JSON.stringify(ids.storyId)}, ${JSON.stringify(ids.sceneA)});
  out.submittedJobs = jobs.map((j) => ({ id: j.id, status: j.status, storyId: j.storyId || null,
    storySceneId: j.storySceneId || null }));
  const jobId = jobs[0] && jobs[0].id;
  const deadline = Date.now() + 10 * 60 * 1000;
  let final = null;
  while (Date.now() < deadline) {
    await new Promise((r) => setTimeout(r, 3000));
    const all = await k.listJobs();
    final = all.find((j) => j.id === jobId) || final;
    if (final && ["COMPLETED", "FAILED", "CANCELLED"].includes(final.status)) break;
  }
  out.finalJob = final ? { id: final.id, status: final.status, error: final.error || null,
    imageIds: (final.imageIds || []).length } : null;
  out.eventCounts = { jobs: events.jobs.length, images: events.images.length };
  out.jobStatusTrail = events.jobs.filter((j) => j.id === jobId).map((j) => j.status);
  await new Promise((r) => setTimeout(r, 4000));
  let story = await k.getStory(${JSON.stringify(ids.storyId)});
  const sceneA = story.scenes.find((s) => s.id === ${JSON.stringify(ids.sceneA)});
  out.sceneAfterJob = { status: sceneA.status, lastJobId: sceneA.lastJobId || null,
    selectedImageId: sceneA.selectedImageId || null };
  out.storyStatusAfterJob = story.status;
  const images = await k.listImages({ limit: 60 });
  const list = Array.isArray(images) ? images : (images && images.items) || [];
  const sceneImages = list.filter((img) => img.storySceneId === ${JSON.stringify(ids.sceneA)});
  out.sceneImageIds = sceneImages.map((img) => img.id);
  if (sceneImages.length > 0) {
    const pickId = sceneImages[0].id;
    const selected = await k.selectStorySceneImage(${JSON.stringify(ids.storyId)}, ${JSON.stringify(ids.sceneA)}, pickId);
    const row = ((selected && selected.scenes) || []).find((s) => s.id === ${JSON.stringify(ids.sceneA)}) || {};
    out.selectedImageId = row.selectedImageId || null;
    const cleared = await k.selectStorySceneImage(${JSON.stringify(ids.storyId)}, ${JSON.stringify(ids.sceneA)}, null);
    const clearedRow = ((cleared && cleared.scenes) || []).find((s) => s.id === ${JSON.stringify(ids.sceneA)}) || {};
    out.clearedSelectedImageId = clearedRow.selectedImageId === undefined ? "absent" : clearedRow.selectedImageId;
    await k.selectStorySceneImage(${JSON.stringify(ids.storyId)}, ${JSON.stringify(ids.sceneA)}, pickId);
  }
  const synced = await k.syncCanvas(${JSON.stringify(ids.canvasId)});
  out.syncedItemsAfterGeneration = ((synced && synced.items) || []).map((i) => ({
    sceneId: i.sceneId || null, imageId: i.imageId || null }));
  unsub.forEach((u) => u && u());
  return out;
})().catch((e) => ({ fatal: String((e && (e.message || e)) || e) }))`;

const teardownExpr = (ids) => `(async () => {
  const k = window.kirea;
  try { await k.deleteCanvas(${JSON.stringify(ids.canvasId)}); } catch {}
  try { await k.deleteStory(${JSON.stringify(ids.storyId)}); } catch {}
  const stories = (await k.listStories()).filter((s) => s.title === "Kirea Story Probe");
  const canvases = (await k.listCanvases()).filter((c) => c.name === "Kirea Canvas Probe");
  return { storiesRemaining: stories.length, canvasesRemaining: canvases.length };
})()`;

async function main() {
  console.log(`launching ${EXE}`);
  const child = spawn(EXE, [], {
    cwd: ROOT,
    env: {
      ...process.env,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`,
    },
    stdio: "ignore",
  });
  let conn = null;
  let fixture = null;
  try {
    let target = null;
    const deadline = Date.now() + 60000;
    while (Date.now() < deadline && !target) {
      try {
        const targets = await getTargets();
        target = targets.find((t) => t.type === "page" && String(t.url).includes("tauri.localhost"));
      } catch {}
      if (!target) await sleep(250);
    }
    if (!target) throw new Error("CDP page target not found");
    const connectDeadline = Date.now() + 60000;
    while (!conn && Date.now() < connectDeadline) {
      try {
        conn = await connect(target.webSocketDebuggerUrl);
        const ready = await conn.evaluate(
          `document.title === 'Kirea Studio' && !!window.kirea && (async () => { try { await window.kirea.listStories(); return true; } catch { return false; } })()`
        );
        if (!ready) {
          conn.ws.close();
          conn = null;
          await sleep(500);
        }
      } catch {
        conn = null;
        await sleep(500);
      }
    }
    if (!conn) throw new Error("renderer bridge never became ready");
    console.log("renderer ready");

    const statics = await conn.evaluate(staticExpr);
    console.log("=== static checks ===");
    console.log(JSON.stringify(statics, null, 2));

    fixture = await conn.evaluate(fixtureExpr);
    console.log("=== fixture + planner checks ===");
    console.log(JSON.stringify(fixture, null, 2));

    if (!LIVE) return;

    const live = await conn.evaluate(
      liveExpr({ storyId: fixture.storyId, sceneA: fixture.sceneIds.a, canvasId: fixture.canvasId })
    );
    console.log("=== live generation + sync ===");
    console.log(JSON.stringify(live, null, 2));

    if (!KEEP) {
      const teardown = await conn.evaluate(
        teardownExpr({ storyId: fixture.storyId, canvasId: fixture.canvasId })
      );
      console.log("=== teardown ===");
      console.log(JSON.stringify(teardown, null, 2));
    }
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
      console.log("app exited gracefully");
    }
    if (conn) {
      try { conn.ws.close(); } catch {}
    }
  }
}

main().catch((error) => {
  console.error("FAILED:", error);
  process.exit(1);
});
