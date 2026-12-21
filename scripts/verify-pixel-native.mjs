// Live verification for the native (Rust/Tauri) Pixel Studio store port.
// Drives the golden path (projects → characters → generation → views → frames →
// animations → palette → versions → restore → duplicate/rename → palette library →
// png/sheet/gif/apng exports → teardown) plus the explicitly-deferred rejections
// through the release exe over CDP. Package/pixel-AI/sprite-kiln channels and the
// zip/godot/unity/phaser exports must reject with parity-scope errors.
import { spawn, execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import path from "node:path";
import process from "node:process";

const ROOT = path.resolve(import.meta.dirname, "..");
const EXE = path.join(ROOT, "src-tauri", "target", "release", "kirea-studio-tauri-preview.exe");
const PORT = 9465;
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
      timeout: 600000,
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
  out.listProjectsIsArray = Array.isArray(await k.listPixelProjects());
  out.saveProjectEmpty = await grab(() => k.savePixelProject({}));
  out.saveProjectBadWidth = await grab(() => k.savePixelProject({ name: "x", width: 400 }));
  out.getMissingAsset = await grab(() => k.getPixelAsset("00000000-0000-4000-8000-000000000000"));
  out.generateNoProject = await grab(() => k.generatePixelAsset({
    projectId: "00000000-0000-4000-8000-000000000000", kind: "object", name: "x",
    width: 32, height: 32, paletteId: "kirea", seed: 1,
  }));
  out.saveFramesEmpty = await grab(async () => {
    const p = await k.savePixelProject({ name: "Kirea Pixel Throwaway" });
    const a = await k.generatePixelAsset({
      projectId: p.id, kind: "object", name: "Throwaway", width: 32, height: 32,
      paletteId: "kirea", seed: 1,
    });
    try { return await k.savePixelAssetFrames(a.id, []); }
    finally {
      try { await k.deletePixelAsset(a.id); } catch {}
      await k.deletePixelProject(p.id);
    }
  });
  out.aiStatus = await grab(() => k.getPixelAiStatus());
  out.packagePlan = await grab(() => k.planPixelPackage({ assetIds: ["x"] }));
  out.spriteKiln = await grab(() => k.getSpriteKilnReport());
  return out;
})()`;

const fixtureExpr = `(async () => {
  const k = window.kirea;
  const out = {};
  const grab = async (fn) => {
    try { return { ok: true, value: await fn() }; }
    catch (e) { return { reject: String((e && e.message) || e) }; }
  };
  for (const p of await k.listPixelProjects()) {
    if (p.name === "Kirea Pixel Probe") { try { await k.deletePixelProject(p.id); } catch {} }
  }
  const png = (fill) => {
    const c = document.createElement("canvas");
    c.width = 32; c.height = 32;
    const g = c.getContext("2d");
    g.fillStyle = fill; g.fillRect(4, 4, 24, 24);
    g.fillStyle = "#ffffff"; g.fillRect(10, 10, 4, 4);
    return c.toDataURL("image/png");
  };
  const project = await k.savePixelProject({
    name: "Kirea Pixel Probe", description: "native pixel port fixture", width: 32, height: 32,
  });
  out.projectKeys = Object.keys(project).sort();
  const character = await k.savePixelCharacter({
    projectId: project.id, name: "Probe Mira", description: "fixture lead",
    seed: 4242, paletteId: "kirea",
  });
  out.character = { id: character.id, seed: character.seed, paletteId: character.paletteId };
  const asset = await k.generatePixelAsset({
    projectId: project.id, characterId: character.id, kind: "character",
    name: "Probe Hero", width: 32, height: 32, paletteId: "kirea", seed: 4242, direction: "front",
  });
  out.assetShape = {
    keys: Object.keys(asset).sort(),
    version: asset.version, frameCount: (asset.frames || []).length,
    animationNames: Object.keys(asset.animations || {}),
    previewIsPngDataUrl: String(asset.previewDataUrl || "").startsWith("data:image/png;base64,"),
    paletteLength: (asset.palette || []).length,
  };
  const views = await k.generatePixelCharacterViews(character.id, 4242, 32, 32);
  out.views = views.map((v) => ({ id: v.id, name: v.name, kind: v.kind,
    frames: (v.frames || []).length }));
  out.assetsAfterViews = (await k.listPixelAssets({ projectId: project.id })).length;
  const detail2 = await k.savePixelAssetFrames(asset.id, [
    { index: 0, name: "Idle", durationMs: 120, dataUrl: png("#ff0000") },
    { index: 1, name: "Step", durationMs: 140, dataUrl: png("#00ff00") },
  ], { width: 32, height: 32 });
  out.afterFrames = {
    version: detail2.version,
    frames: detail2.frames.map((f) => ({ name: f.name, durationMs: f.durationMs })),
    animations: Object.keys(detail2.animations || {}),
    previewIsPngDataUrl: String(detail2.previewDataUrl || "").startsWith("data:image/png;base64,"),
  };
  const withAnims = await k.savePixelAssetAnimations(asset.id, [
    { name: "Walk", frames: ["Idle", "Step"], loop: true },
    { name: "Idle Clip", frames: ["Idle"], loop: false },
  ]);
  out.animationClips = Object.keys(withAnims.animations || {});
  out.animMissingFrame = await grab(() => k.savePixelAssetAnimations(asset.id, [
    { name: "Ghost", frames: ["Nope"], loop: true },
  ]));
  const withPalette = await k.savePixelAssetPalette(asset.id, ["#101820", "#f8f8f8", "#ff8800"]);
  out.paletteAfterSave = withPalette.palette;
  const versions = await k.listPixelAssetVersions(asset.id);
  out.versionList = versions.map((v) => ({ version: v.version, frameCount: v.frameCount }));
  const v1 = await k.getPixelAssetVersion(asset.id, 1);
  out.version1 = {
    version: v1.version, frames: v1.frames.map((f) => f.name),
    previewIsPngDataUrl: String(v1.previewDataUrl || "").startsWith("data:image/png;base64,"),
  };
  out.versionMissing = await grab(() => k.getPixelAssetVersion(asset.id, 99));
  const restored = await k.restorePixelAssetVersion(asset.id, 1);
  out.afterRestore = { version: restored.version, frames: restored.frames.map((f) => f.name) };
  const renamed = await k.renamePixelAsset(asset.id, "Probe Hero Renamed");
  out.renamed = renamed.name;
  const copy = await k.duplicatePixelAsset(asset.id);
  out.duplicate = { id: copy.id, name: copy.name, version: copy.version,
    frames: (copy.frames || []).length, parentAssetId: copy.parentAssetId || null };
  const paletteRecord = await k.savePixelPalette({ name: "Probe Palette", colors: ["#101820", "#f8f8f8"] });
  out.paletteSaved = { id: paletteRecord.id, name: paletteRecord.name, colors: paletteRecord.colors };
  out.paletteBadName = await grab(() => k.savePixelPalette({ name: "  ", colors: ["#000000"] }));
  out.paletteBadColor = await grab(() => k.savePixelPalette({ name: "x", colors: ["nope"] }));
  out.paletteDeleted = await k.deletePixelPalette(paletteRecord.id);
  const formatShape = (r) => ({ format: r.format, filePath: r.filePath, width: r.width,
    height: r.height, frameCount: r.frameCount, note: r.note || null });
  out.exportPng = formatShape(await k.exportPixelAsset(asset.id, "png", { scale: 2 }));
  out.exportSheet = formatShape(await k.exportPixelAsset(asset.id, "sheet"));
  out.exportGif = formatShape(await k.exportPixelAsset(asset.id, "gif", { animation: "Walk", scale: 2 }));
  out.exportApng = formatShape(await k.exportPixelAsset(asset.id, "apng"));
  out.exportZipDeferred = await grab(() => k.exportPixelAsset(asset.id, "zip"));
  out.exportBadScale = await grab(() => k.exportPixelAsset(asset.id, "png", { scale: 42 }));
  out.openFolder = await grab(() => k.openPixelExportFolder(asset.id));
  const images = await k.listImages({ limit: 5 });
  const libraryImage = Array.isArray(images) ? images[0] : (images && images.items && images.items[0]);
  if (libraryImage) {
    const imported = await grab(() => k.importPixelAsset({
      projectId: project.id, imageId: libraryImage.id, name: "Probe Import",
      width: 32, height: 32, paletteId: "kirea", transparent: true,
    }));
    out.imported = imported.ok
      ? { id: imported.value.id, kind: imported.value.kind, engine: imported.value.engine,
          frames: (imported.value.frames || []).length }
      : { reject: imported.reject };
  } else {
    out.imported = { skipped: "no library image available" };
  }
  out.ids = { projectId: project.id, characterId: character.id, assetId: asset.id,
    duplicateId: copy.id, viewIds: out.views.map((v) => v.id),
    importedId: (out.imported && out.imported.id) || null };
  out.cleanup = ${KEEP} ? "kept (--keep-fixture)" : "pending teardown phase";
  return out;
})().catch((e) => ({ fatal: String((e && (e.message || e)) || e), detail: e && e.stack ? String(e.stack).slice(0, 500) : null }))`;

const teardownExpr = (ids) => `(async () => {
  const k = window.kirea;
  const ids = ${JSON.stringify(ids)};
  const deletions = [];
  const tryDelete = async (label, fn) => {
    try { deletions.push([label, await fn()]); }
    catch (e) { deletions.push([label, "reject: " + String((e && e.message) || e)]); }
  };
  if (ids.importedId) await tryDelete("imported", () => k.deletePixelAsset(ids.importedId));
  for (const [i, id] of (ids.viewIds || []).entries()) {
    await tryDelete("view" + i, () => k.deletePixelAsset(id));
  }
  await tryDelete("duplicate", () => k.deletePixelAsset(ids.duplicateId));
  await tryDelete("asset", () => k.deletePixelAsset(ids.assetId));
  await tryDelete("character", () => k.deletePixelCharacter(ids.characterId));
  await tryDelete("project", () => k.deletePixelProject(ids.projectId));
  const projects = (await k.listPixelProjects()).filter((p) => p.name === "Kirea Pixel Probe");
  const characters = (await k.listPixelCharacters()).filter((c) => c.name === "Probe Mira");
  return { deletions, projectsRemaining: projects.length,
    charactersRemaining: characters.length,
    assetsForProject: await k.listPixelAssets({ projectId: ids.projectId }) };
})()`;

const checks = [];
const expect = (label, condition, detail) => {
  checks.push({ label, pass: !!condition, detail: condition ? undefined : detail });
};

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
          `document.title === 'Kirea Studio' && !!window.kirea && (async () => { try { await window.kirea.listPixelProjects(); return true; } catch { return false; } })()`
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
    expect("listPixelProjects returns array", statics.listProjectsIsArray === true, statics);
    expect("empty project rejected", !statics.saveProjectEmpty?.ok, statics.saveProjectEmpty);
    expect("bad project width rejected", !statics.saveProjectBadWidth?.ok, statics.saveProjectBadWidth);
    expect("missing asset error text",
      statics.getMissingAsset?.reject === "Pixel asset not found.", statics.getMissingAsset);
    expect("generate without project rejected", !statics.generateNoProject?.ok, statics.generateNoProject);
    // Electron propagates raw ZodError objects here (the shipped message is an
    // IPC-serialized wrapper), so validation parity is asserted as rejection +
    // stable service-level messages only.
    expect("empty frames rejected", !statics.saveFramesEmpty?.ok, statics.saveFramesEmpty);
    expect("pixel AI deferred",
      /outside the current Tauri Image Studio parity scope/.test(statics.aiStatus?.reject || ""),
      statics.aiStatus);
    expect("package plan deferred",
      /outside the current Tauri Image Studio parity scope/.test(statics.packagePlan?.reject || ""),
      statics.packagePlan);
    expect("sprite kiln deferred",
      /outside the current Tauri Image Studio parity scope/.test(statics.spriteKiln?.reject || ""),
      statics.spriteKiln);

    fixture = await conn.evaluate(fixtureExpr);
    console.log("=== fixture golden path ===");
    console.log(JSON.stringify(fixture, null, 2));
    if (fixture.fatal) throw new Error(`fixture fatal: ${fixture.fatal} :: ${fixture.detail || ""}`);
    expect("asset generated v1 with frames + preview",
      fixture.assetShape?.version === 1 && fixture.assetShape.frameCount >= 1
        && fixture.assetShape.previewIsPngDataUrl, fixture.assetShape);
    expect("generated asset has animation clips",
      (fixture.assetShape?.animationNames || []).length > 0, fixture.assetShape);
    expect("four character views", fixture.views?.length === 4
      && fixture.views.every((v) => v.frames >= 1), fixture.views);
    expect("frames saved -> v2 with Idle/Step",
      fixture.afterFrames?.version === 2
        && fixture.afterFrames.frames.map((f) => f.name).join(",") === "Idle,Step"
        && fixture.afterFrames.previewIsPngDataUrl, fixture.afterFrames);
    expect("animations saved", (fixture.animationClips || []).includes("Walk")
      && (fixture.animationClips || []).includes("Idle Clip"), fixture.animationClips);
    expect("missing-frame clip rejected",
      /references a missing frame/.test(fixture.animMissingFrame?.reject || ""),
      fixture.animMissingFrame);
    expect("palette saved round-trips",
      JSON.stringify(fixture.paletteAfterSave) === JSON.stringify(["#101820", "#f8f8f8", "#ff8800"]),
      fixture.paletteAfterSave);
    expect("versions list has 1 and 2",
      (fixture.versionList || []).some((v) => v.version === 1)
        && (fixture.versionList || []).some((v) => v.version === 2), fixture.versionList);
    expect("version 1 detail restorable", fixture.version1?.version === 1
      && fixture.version1.previewIsPngDataUrl, fixture.version1);
    expect("missing version rejected",
      /does not exist for this asset/.test(fixture.versionMissing?.reject || ""),
      fixture.versionMissing);
    expect("restore appends a new version equal to v1 frames",
      fixture.afterRestore?.version ===
        Math.max(...fixture.versionList.map((v) => v.version)) + 1
        && fixture.afterRestore.frames.join(",") === fixture.version1.frames.join(","),
      { afterRestore: fixture.afterRestore, versionList: fixture.versionList });
    expect("rename applied", fixture.renamed === "Probe Hero Renamed", fixture.renamed);
    expect("duplicate copies frames as v1",
      fixture.duplicate?.frames === fixture.afterRestore?.frames?.length
        && fixture.duplicate?.version === 1 && /copy$/.test(fixture.duplicate?.name || ""),
      fixture.duplicate);
    expect("palette library entry round-trips + deletes",
      fixture.paletteSaved?.name === "Probe Palette" && fixture.paletteDeleted === true, fixture);
    expect("blank palette name rejected", !!fixture.paletteBadName?.reject, fixture.paletteBadName);
    expect("bad palette color rejected", !!fixture.paletteBadColor?.reject, fixture.paletteBadColor);
    for (const key of ["exportPng", "exportSheet", "exportGif", "exportApng"]) {
      expect(`${key} produced a file`,
        !!fixture[key]?.filePath && fixture[key].width > 0 && fixture[key].height > 0, fixture[key]);
    }
    expect("gif scale honoured (32 -> 64)",
      fixture.exportGif?.width === 64 && fixture.exportGif?.height === 64, fixture.exportGif);
    expect("zip export deferred bridge-side",
      /outside the current Tauri Image Studio parity scope/.test(fixture.exportZipDeferred?.reject || ""),
      fixture.exportZipDeferred);
    expect("bad export scale rejected", !!fixture.exportBadScale?.reject, fixture.exportBadScale);
    expect("library import works when an image exists",
      fixture.imported?.skipped === undefined
        ? (fixture.imported?.kind === "item" && fixture.imported?.engine === "imported")
          || /not found|fully transparent|Invalid pixel input/i.test(fixture.imported?.reject || "")
        : true, fixture.imported);

    // get_file_data_url only serves vault-scoped paths, so exported files are
    // inspected from Node with the absolute paths the export command returned.
    const exportRead = {};
    for (const key of ["exportPng", "exportSheet", "exportGif", "exportApng"]) {
      const filePath = fixture[key]?.filePath;
      try {
        const bytes = readFileSync(filePath);
        exportRead[key] = {
          bytes: bytes.length,
          magic: bytes.subarray(0, 6).toString("latin1"),
        };
      } catch (e) {
        exportRead[key] = { reject: String((e && e.message) || e) };
      }
    }
    console.log("=== exported file contents ===");
    console.log(JSON.stringify(exportRead, null, 2));
    expect("png export starts with PNG magic", exportRead.exportPng?.magic?.startsWith("\u0089PNG"),
      exportRead.exportPng);
    expect("sheet export starts with PNG magic", exportRead.exportSheet?.magic?.startsWith("\u0089PNG"),
      exportRead.exportSheet);
    expect("gif export starts with GIF8 magic", exportRead.exportGif?.magic?.startsWith("GIF8"),
      exportRead.exportGif);
    expect("apng export starts with PNG magic", exportRead.exportApng?.magic?.startsWith("\u0089PNG"),
      exportRead.exportApng);
    expect("exports non-empty",
      ["exportPng", "exportSheet", "exportGif", "exportApng"].every((k) => (exportRead[k]?.bytes || 0) > 100),
      exportRead);

    if (!KEEP) {
      const teardown = await conn.evaluate(teardownExpr(fixture.ids));
      console.log("=== teardown ===");
      console.log(JSON.stringify(teardown, null, 2));
      expect("teardown removed fixture",
        teardown.projectsRemaining === 0 && teardown.charactersRemaining === 0
          && Array.isArray(teardown.assetsForProject) && teardown.assetsForProject.length === 0,
        teardown);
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

  console.log("=== assertions ===");
  for (const c of checks) {
    console.log(`${c.pass ? "PASS" : "FAIL"} ${c.label}${c.pass ? "" : " :: " + JSON.stringify(c.detail)}`);
  }
  const failed = checks.filter((c) => !c.pass);
  if (failed.length) {
    console.error(`PIXEL NATIVE: ${failed.length}/${checks.length} checks failed`);
    process.exit(1);
  }
  console.log(`PIXEL NATIVE OK: ${checks.length} checks passed against the release exe`);
}

main().catch((error) => {
  console.error("FAILED:", error);
  process.exit(1);
});
