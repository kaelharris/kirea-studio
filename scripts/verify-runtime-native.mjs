// Live verification for the native (Rust/Tauri) managed-runtime lifecycle port.
// Drives the two bridged commands against the real GitHub Releases API:
// check_runtime_release (payload mapping + key order), install_managed_runtime
// (task registration metadata, installing-state slot override), then cancels the
// ~2.7GB download and asserts the disconnected/installation-stopped transition.
// The full download+7za-extract+finalize pipeline is deliberately not exercised
// live (multi-GB transfer); it is covered by the differential gate, the unit
// tests in runtime_lifecycle.rs, and the extraction block already proven in the
// download manager's own test suite.
import { spawn, execFileSync } from "node:child_process";
import { existsSync, readFileSync, rmSync, statSync } from "node:fs";
import path from "node:path";
import process from "node:process";

const ROOT = path.resolve(import.meta.dirname, "..");
const EXE = path.join(ROOT, "src-tauri", "target", "release", "kirea-studio-tauri-preview.exe");
const PORT = 9468;
const USER_DATA = path.join(process.env.APPDATA ?? "", "ai-image-studio-desktop");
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

const checks = [];
const expect = (label, condition, detail) => {
  checks.push({ label, pass: !!condition, detail: condition ? undefined : detail });
};

const releaseExpr = `(async () => {
  const k = window.kirea;
  const out = {};
  out.methods = {
    checkRuntimeRelease: typeof k.checkRuntimeRelease === "function",
    installManagedRuntime: typeof k.installManagedRuntime === "function",
  };
  const grab = async (fn) => {
    try { return { ok: true, value: await fn() }; }
    catch (e) { return { reject: String((e && e.message) || e) }; }
  };
  out.release = await grab(() => k.checkRuntimeRelease());
  if (!out.release.ok) return out;
  out.keys = Object.keys(out.release.value);
  const second = await grab(() => k.checkRuntimeRelease());
  out.secondRelease = second.ok ? { tagName: second.value.tagName } : second;
  return out;
})()`;

const installExpr = `(async () => {
  const k = window.kirea;
  const out = {};
  const grab = async (fn) => {
    try { return { ok: true, value: await fn() }; }
    catch (e) { return { reject: String((e && e.message) || e) }; }
  };
  out.install = await grab(() => k.installManagedRuntime());
  if (!out.install.ok) return out;
  const taskId = out.install.value.downloadTaskId;
  out.stateDuringInstall = await k.getRuntimeState();
  const tasks = await k.listDownloads();
  out.task = tasks.find((t) => t.id === taskId) ?? null;
  return out;
})()`;

const cancelExpr = `(async () => {
  const k = window.kirea;
  const taskId = ${JSON.stringify("TASK_ID")};
  const out = { cancel: await k.cancelDownload(taskId) };
  for (let i = 0; i < 60; i++) {
    const state = await k.getRuntimeState();
    const tasks = await k.listDownloads();
    const task = tasks.find((t) => t.id === taskId) ?? null;
    if (state.status === "disconnected" && typeof state.lastError === "string" && state.lastError.length > 0) {
      out.finalState = state;
      out.finalTask = task;
      return out;
    }
    await new Promise((r) => setTimeout(r, 500));
    out.lastState = state;
    out.lastTask = task;
  }
  out.timedOut = true;
  return out;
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
          `document.title === 'Kirea Studio' && !!window.kirea && (async () => { try { await window.kirea.getRuntimeState(); return true; } catch { return false; } })()`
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

    const s = await conn.evaluate(releaseExpr);
    console.log("=== release check ===");
    console.log(JSON.stringify(s, null, 2));
    expect("both runtime channels bridged", s.methods?.checkRuntimeRelease && s.methods?.installManagedRuntime, s.methods);
    expect("checkRuntimeRelease succeeds against live GitHub", s.release?.ok === true, s.release);
    const rel = s.release?.value ?? {};
    expect("release key order mirrors TS declaration",
      JSON.stringify(s.keys) ===
        JSON.stringify(["tagName", "assetName", "downloadUrl", "sizeBytes", "sha256", "releaseUrl", "publishedAt", "compatibilityNote"]),
      s.keys);
    expect("release fields populated",
      /^v/.test(String(rel.tagName)) && /\.7z$/i.test(String(rel.assetName)) &&
        String(rel.downloadUrl).startsWith("https://github.com/") &&
        String(rel.releaseUrl).startsWith("https://github.com/") &&
        Number.isFinite(rel.sizeBytes) && rel.sizeBytes > 0 &&
        /^\d{4}-/.test(String(rel.publishedAt)),
      rel);
    expect("sha256 is 64-hex or null",
      rel.sha256 === null || /^[0-9a-f]{64}$/.test(String(rel.sha256)), rel.sha256);
    expect("compatibility note exact",
      rel.compatibilityNote ===
        "Official Comfy-Org Windows 10/11 64-bit Portable NVIDIA CUDA build with embedded isolated Python runtime.",
      rel.compatibilityNote);

    if (s.release?.ok) {
      // This machine may already hold an Electron-era managed install; snapshot
      // the manifest so the residue check means "not rewritten by this run".
      const manifestPath = path.join(USER_DATA, "runtime", "comfyui-managed", "runtime-manifest.json");
      const preManifest = existsSync(manifestPath)
        ? { mtimeMs: statSync(manifestPath).mtimeMs, text: readFileSync(manifestPath, "utf8") }
        : null;
      const i = await conn.evaluate(installExpr);
      console.log("=== managed install start ===");
      console.log(JSON.stringify(i, null, 2));
      expect("installManagedRuntime returns task id + release",
        i.install?.ok === true && typeof i.install.value.downloadTaskId === "string" &&
          !!i.install.value.release,
        i.install);
      const taskId = i.install?.value?.downloadTaskId ?? "";
      const tag = i.install?.value?.release?.tagName ?? "";
      expect("task id is comfy_runtime_<tag>", taskId === `comfy_runtime_${tag}`, { taskId, tag });
      expect("install release matches checked release",
        i.install?.value?.release?.tagName === rel.tagName, i.install?.value?.release);
      expect("runtime state slot shows installing",
        i.stateDuringInstall?.status === "installing" && i.stateDuringInstall?.lastError == null,
        i.stateDuringInstall);
      const task = i.task ?? {};
      expect("download task registered with full metadata",
        task.kind === "comfy_runtime" &&
          task.title === `ComfyUI Windows Portable NVIDIA (${tag})` &&
          task.category === "runtime" &&
          task.sourceName === "GitHub Official Releases (Comfy-Org/ComfyUI)" &&
          task.licenseName === "GPL-3.0 (External Managed Subprocess)",
        task);
      expect("task expected sha/size mirror the release",
        (task.expectedSha256 ?? null) === (rel.sha256 ?? null) &&
          typeof task.totalBytes === "number" && task.totalBytes > 0 &&
          task.totalBytes === rel.sizeBytes,
        task);
      expect("task targets downloads dir archive",
        typeof task.targetPath === "string" &&
          task.targetPath.includes(path.join("downloads", `ComfyUI_windows_portable_nvidia_${tag}.7z`)),
        task);

      const cancelScript = cancelExpr.replace('"TASK_ID"', JSON.stringify(taskId));
      const c = await conn.evaluate(cancelScript);
      console.log("=== cancel ===");
      console.log(JSON.stringify(c, null, 2));
      expect("cancelDownload returns true", c.cancel === true, c);
      expect("state returns disconnected with lastError",
        c.finalState?.status === "disconnected" &&
          typeof c.finalState?.lastError === "string" &&
          c.finalState.lastError.length > 0,
        c.finalState ?? c);
      expect("task settles cancelled/failed",
        ["cancelled", "failed"].includes(c.finalTask?.status), c.finalTask);
      const postManifest = existsSync(manifestPath)
        ? { mtimeMs: statSync(manifestPath).mtimeMs, text: readFileSync(manifestPath, "utf8") }
        : null;
      expect("finalize never ran (manifest untouched this session)",
        (preManifest === null && postManifest === null) ||
          (preManifest !== null && postManifest !== null &&
            preManifest.mtimeMs === postManifest.mtimeMs && preManifest.text === postManifest.text),
        { preManifest, postManifest });
      // Downloads stream straight into the final archive path (Electron resume
      // design), so a cancelled transfer legitimately leaves a partial .7z —
      // assert it is incomplete, then remove it for zero test residue.
      const partialArchive = path.join(USER_DATA, "downloads", `ComfyUI_windows_portable_nvidia_${tag}.7z`);
      const partialStat = existsSync(partialArchive) ? statSync(partialArchive) : null;
      expect("cancel leaves only a resumable partial (never a complete archive)",
        partialStat === null || partialStat.size < rel.sizeBytes,
        { size: partialStat?.size, expected: rel.sizeBytes });
      if (partialStat && partialStat.size < rel.sizeBytes) rmSync(partialArchive, { force: true });
      expect("test residue cleaned", !existsSync(partialArchive), partialArchive);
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
    console.error(`RUNTIME NATIVE: ${failed.length}/${checks.length} checks failed`);
    process.exit(1);
  }
  console.log(`RUNTIME NATIVE OK: ${checks.length} checks passed against the release exe`);
}

main().catch((error) => {
  console.error("FAILED:", error);
  process.exit(1);
});
