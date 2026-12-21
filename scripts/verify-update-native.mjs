// Live verification for the native (Rust/Tauri) updater port.
// Pass A drives all seven bridged commands + the update-changed event against
// the REAL GitHub Releases feed of kaelharris/kirea-studio. Because published
// releases ship no latest.yml, the production-accurate outcome is the
// feed-unavailable bucket — the same user-visible text Electron shows today.
// Pass B relaunches with KIREA_DISABLE_UPDATES=1 to prove the disabled gate.
// Pass C relaunches with a short startup delay (harness seam) to prove the
// automatic check timer actually fires.
// Pass D proves the success path against a loopback feed seam
// (KIREA_UPDATE_FEED_BASE_URL): parse latest.yml → available → download →
// sha512 verify → downloaded, using the real v1.1.2 test installer, then
// swaps the feed to a tampered-hash arm to prove the integrity bucket.
// The installer file (src-tauri/target/release/bundle/nsis/*_1.1.2_*) comes
// from the second build documented in docs/migration/INSTALLER_PACKAGING.md.
// Preference file changes are snapshotted
// before and restored after → zero residue.
import { spawn, execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { createServer } from "node:http";
import { existsSync, readFileSync, readdirSync, rmSync, unlinkSync, writeFileSync } from "node:fs";
import path from "node:path";
import process from "node:process";
import { buildLatestYml } from "./make-update-feed.mjs";

const ROOT = path.resolve(import.meta.dirname, "..");
const EXE = path.join(ROOT, "src-tauri", "target", "release", "kirea-studio-tauri-preview.exe");
const NSIS_DIR = path.join(ROOT, "src-tauri", "target", "release", "bundle", "nsis");
const UPDATES_DIR = path.join(process.env.APPDATA ?? "", "ai-image-studio-desktop", "updates");
const PORT = 9469;
const PREFS = path.join(process.env.APPDATA ?? "", "ai-image-studio-desktop", "update-preferences.json");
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

async function launchAndConnect(extraEnv) {
  const child = spawn(EXE, [], {
    cwd: ROOT,
    env: {
      ...process.env,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`,
      ...extraEnv,
    },
    stdio: "ignore",
  });
  let conn = null;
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
        `document.title === 'Kirea Studio' && !!window.kirea && (async () => { try { await window.kirea.getUpdateState(); return true; } catch { return false; } })()`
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
  return { child, conn };
}

async function shutdown(child, conn) {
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
    // exited gracefully
  }
  if (conn) {
    try { conn.ws.close(); } catch {}
  }
}

const checks = [];
const expect = (label, condition, detail) => {
  checks.push({ label, pass: !!condition, detail: condition ? undefined : detail });
};

const bridgeExpr = `(async () => {
  const k = window.kirea;
  const names = ["getUpdateState","checkForUpdates","downloadUpdate","cancelUpdateDownload","dismissUpdate","setUpdateChannel","installUpdate","onUpdateStateChanged"];
  const state = await k.getUpdateState();
  return {
    methods: names.map((n) => [n, typeof k[n]]),
    keys: Object.keys(state),
    initial: state,
  };
})()`;

const mainExpr = `(async () => {
  const k = window.kirea;
  const grab = async (fn) => {
    try { return { ok: true, value: await fn() }; }
    catch (e) { return { reject: String((e && e.message) || e) }; }
  };
  const events = [];
  const unsub = k.onUpdateStateChanged((s) => events.push(s.phase));
  const out = { events };
  out.check = await grab(() => k.checkForUpdates());
  out.eventsAfterCheck = [...events];
  out.downloadGuard = await grab(() => k.downloadUpdate());
  out.dismissGuard = await grab(() => k.dismissUpdate());
  out.badChannel = await grab(() => k.setUpdateChannel("beta"));
  out.toPrerelease = await grab(() => k.setUpdateChannel("prerelease"));
  out.checkPrerelease = await grab(() => k.checkForUpdates());
  out.toStable = await grab(() => k.setUpdateChannel("stable"));
  out.cancelGuard = await grab(() => k.cancelUpdateDownload());
  out.install = await grab(() => k.installUpdate(false));
  out.eventsFinal = [...events];
  unsub();
  return out;
})()`;

const disabledExpr = `(async () => {
  const k = window.kirea;
  const s = await k.getUpdateState();
  const after = await k.checkForUpdates();
  return { phase: s.phase, canCheck: s.canCheck, afterPhase: after.phase };
})()`;

const autoExpr = `(async () => {
  const k = window.kirea;
  for (let i = 0; i < 40; i++) {
    const s = await k.getUpdateState();
    if (s.phase !== "idle") return { phase: s.phase, waitedMs: i * 400, error: s.error ?? null };
    await new Promise((r) => setTimeout(r, 400));
  }
  return { timedOut: true };
})()`;

function findInstaller(version) {
  if (!existsSync(NSIS_DIR)) return null;
  const hit = readdirSync(NSIS_DIR).find(
    (f) => f.endsWith("-setup.exe") && f.includes(`_${version}_`)
  );
  return hit ? path.join(NSIS_DIR, hit) : null;
}

// Loopback stand-in for the GitHub Releases feed: same /repos/... JSON and
// asset-download shapes fetch_feed consumes, so pass D exercises the real
// transport code end to end without publishing anything.
function startFeedServer() {
  const current = { release: null, yml: "", payload: Buffer.alloc(0), payloadName: "" };
  const server = createServer((req, res) => {
    const route = new URL(req.url, "http://127.0.0.1").pathname;
    if (route === "/repos/kaelharris/kirea-studio/releases/latest") {
      res.setHeader("content-type", "application/json");
      res.end(JSON.stringify(current.release));
      return;
    }
    if (route === "/repos/kaelharris/kirea-studio/releases") {
      res.setHeader("content-type", "application/json");
      res.end(JSON.stringify([current.release]));
      return;
    }
    if (route === "/latest.yml") {
      res.setHeader("content-type", "text/yaml");
      res.end(current.yml);
      return;
    }
    // pathname arrives percent-decoded; payloadName may contain spaces.
    if (decodeURIComponent(route) === `/payload/${current.payloadName}`) {
      res.setHeader("content-type", "application/octet-stream");
      res.setHeader("content-length", String(current.payload.length));
      res.end(current.payload);
      return;
    }
    res.statusCode = 404;
    res.end("not found");
  });
  let port = null;
  const ready = new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      port = server.address().port;
      resolve();
    });
  });
  const setArm = (arm) => {
    current.yml = arm.yml;
    current.payload = arm.bytes;
    current.payloadName = arm.name;
    current.release = {
      tag_name: `v${arm.version}`,
      name: `v${arm.version}`,
      body: arm.body,
      published_at: arm.publishedAt,
      prerelease: false,
      draft: false,
      assets: [{ name: "latest.yml", browser_download_url: `http://127.0.0.1:${port}/latest.yml` }],
    };
  };
  return { server, ready, setArm, getPort: () => port };
}

const feedStage1Expr = `(async () => {
  const k = window.kirea;
  const grab = async (fn) => { try { return { ok: true, value: await fn() }; } catch (e) { return { reject: String((e && e.message) || e) }; } };
  window.__feedEvents = [];
  window.__feedUnsub = k.onUpdateStateChanged((s) => window.__feedEvents.push(s.phase));
  const out = { events: [...window.__feedEvents] };
  out.available = await grab(() => k.checkForUpdates());
  out.eventsAfterCheck = [...window.__feedEvents];
  out.downloaded = await grab(() => k.downloadUpdate());
  out.eventsAfterDownload = [...window.__feedEvents];
  await k.setUpdateChannel("prerelease");
  await k.setUpdateChannel("stable");
  out.eventsAfterReset = [...window.__feedEvents];
  return out;
})()`;

const feedStage2Expr = `(async () => {
  const k = window.kirea;
  const grab = async (fn) => { try { return { ok: true, value: await fn() }; } catch (e) { return { reject: String((e && e.message) || e) }; } };
  const out = { events: [...window.__feedEvents] };
  out.badAvailable = await grab(() => k.checkForUpdates());
  out.badDownload = await grab(() => k.downloadUpdate());
  out.final = await grab(() => k.getUpdateState());
  out.eventsFinal = [...window.__feedEvents];
  window.__feedUnsub();
  return out;
})()`;

const tamperedYml = (port) => {
  const wrong = Buffer.alloc(64).toString("base64");
  return [
    "version: 9.9.9",
    "files:",
    `  - url: http://127.0.0.1:${port}/payload/kirea-tampered-payload.exe`,
    `    sha512: ${wrong}`,
    "    size: 3000000",
    `path: http://127.0.0.1:${port}/payload/kirea-tampered-payload.exe`,
    `sha512: ${wrong}`,
    "releaseDate: '2026-12-20T11:00:00.000Z'",
    "",
  ].join("\n");
};

const distinct = (items) => [...new Set(items)];

async function main() {
  const prePrefs = existsSync(PREFS) ? readFileSync(PREFS, "utf8") : null;
  let passA = null;
  let passAConn = null;
  let passAChild = null;
  let passB = null;
  let passC = null;
  let passD = null;
  let passDChild = null;
  let passDConn = null;
  let preUpdates = null;
  try {
    console.log("pass A: enabled updater against the real GitHub feed");
    const a = await launchAndConnect({ KIREA_UPDATE_STARTUP_DELAY_MS: "100000000" });
    passAChild = a.child;
    passAConn = a.conn;
    const s = await a.conn.evaluate(bridgeExpr);
    passA = { surface: s };
    passA.main = await a.conn.evaluate(mainExpr);
    await shutdown(passAChild, passAConn);
    passAConn = null;
    passA.prefsAfter = existsSync(PREFS) ? readFileSync(PREFS, "utf8") : null;

    console.log("pass B: KIREA_DISABLE_UPDATES=1");
    const b = await launchAndConnect({ KIREA_DISABLE_UPDATES: "1", KIREA_UPDATE_STARTUP_DELAY_MS: "100000000" });
    passB = await b.conn.evaluate(disabledExpr);
    await shutdown(b.child, b.conn);

    console.log("pass C: automatic check timer fires (1.5s delay seam)");
    const c = await launchAndConnect({ KIREA_UPDATE_STARTUP_DELAY_MS: "1500" });
    passC = await c.conn.evaluate(autoExpr);
    await shutdown(c.child, c.conn);

    console.log("pass D: loopback feed success path + integrity mismatch");
    const installer = findInstaller("1.1.2");
    if (!installer) {
      throw new Error(
        "missing *_1.1.2_*-setup.exe under src-tauri/target/release/bundle/nsis — build the v1.1.2 test installer first (docs/migration/INSTALLER_PACKAGING.md)"
      );
    }
    preUpdates = existsSync(UPDATES_DIR) ? new Set(readdirSync(UPDATES_DIR)) : new Set();
    const feed = startFeedServer();
    await feed.ready;
    feed.setArm({
      version: "1.1.2",
      body: "## Kirea Preview 1.1.2\r\n\r\n- loopback feed proves the updater success path",
      publishedAt: "2026-12-20T10:00:00Z",
      yml: buildLatestYml({
        filePath: installer,
        version: "1.1.2",
        baseUrl: `http://127.0.0.1:${feed.getPort()}/payload`,
      }),
      bytes: readFileSync(installer),
      name: path.basename(installer),
    });
    try {
      const d = await launchAndConnect({
        KIREA_UPDATE_FEED_BASE_URL: `http://127.0.0.1:${feed.getPort()}`,
        KIREA_UPDATE_STARTUP_DELAY_MS: "100000000",
      });
      passDChild = d.child;
      passDConn = d.conn;
      passD = { stage1: await d.conn.evaluate(feedStage1Expr) };
      // The absolute feed path keeps its percent-encoding; the dest file is
      // named from that trailing component (the app verified sha512 by
      // reaching `downloaded` — a mismatch deletes and errors).
      const cached = path.join(UPDATES_DIR, path.basename(installer).replace(/ /g, "%20"));
      passD.cachedExists = existsSync(cached);
      passD.cachedMatches =
        passD.cachedExists &&
        createHash("sha512").update(readFileSync(cached)).digest("base64") ===
          createHash("sha512").update(readFileSync(installer)).digest("base64");
      feed.setArm({
        version: "9.9.9",
        body: "tampered payload arm",
        publishedAt: "2026-12-20T11:00:00Z",
        yml: tamperedYml(feed.getPort()),
        bytes: Buffer.alloc(3_000_000, 7),
        name: "kirea-tampered-payload.exe",
      });
      passD.installerName = path.basename(installer);
      passD.stage2 = await d.conn.evaluate(feedStage2Expr);
      passD.tamperedAbsent = !existsSync(path.join(UPDATES_DIR, "kirea-tampered-payload.exe"));
      await shutdown(d.child, d.conn);
      passDChild = null;
      passDConn = null;
    } finally {
      feed.server.close();
    }
  } finally {
    if (passAConn) await shutdown(passAChild, passAConn);
    if (passDConn) await shutdown(passDChild, passDConn);
    // Restore the preference file to its exact pre-run state (zero residue).
    if (prePrefs === null) {
      if (existsSync(PREFS)) rmSync(PREFS, { force: true });
    } else {
      writeFileSync(PREFS, prePrefs);
    }
    // Remove only files this pass added to the shared updates cache.
    if (preUpdates && existsSync(UPDATES_DIR)) {
      for (const name of readdirSync(UPDATES_DIR)) {
        if (!preUpdates.has(name)) {
          try {
            unlinkSync(path.join(UPDATES_DIR, name));
          } catch {}
        }
      }
    }
  }

  console.log("=== pass A surface ===");
  console.log(JSON.stringify(passA?.surface, null, 2));
  console.log("=== pass A main ===");
  console.log(JSON.stringify(passA?.main, null, 2));
  console.log("=== pass B ===");
  console.log(JSON.stringify(passB, null, 2));
  console.log("=== pass C ===");
  console.log(JSON.stringify(passC, null, 2));
  console.log("=== pass D stage 1 ===");
  console.log(JSON.stringify(passD?.stage1, null, 2));
  console.log("=== pass D stage 2 ===");
  console.log(JSON.stringify(passD?.stage2, null, 2));

  const surface = passA?.surface ?? {};
  expect("all eight update channels bridged as functions",
    (surface.methods ?? []).every(([, type]) => type === "function") &&
      (surface.methods ?? []).length === 8,
    surface.methods);
  const pkgVersion = JSON.parse(readFileSync(path.join(ROOT, "package.json"), "utf8")).version;
  expect("state key order mirrors the TS interface",
    JSON.stringify(surface.keys) ===
      JSON.stringify(["phase", "currentVersion", "availableVersion", "releaseNotes", "releaseDate", "progress", "error", "lastCheckedAt", "channel", "canCheck", "dismissed"]),
    surface.keys);
  expect("enabled packaged build starts idle with canCheck",
    surface.initial?.phase === "idle" && surface.initial?.canCheck === true,
    surface.initial);
  expect("currentVersion matches the app version",
    surface.initial?.currentVersion === pkgVersion,
    { got: surface.initial?.currentVersion, pkgVersion });

  const m = passA?.main ?? {};
  expect("checkForUpdates settles to the feed-unavailable bucket",
    m.check?.ok === true &&
      m.check.value.phase === "error" &&
      m.check.value.error === "No update feed is available for this version yet.",
    m.check);
  expect("check emits checking, checking, error through update-changed (setState does not dedupe; electron-updater also emits checking-for-update — verified against the TS no-dedup setState)",
    JSON.stringify(m.eventsAfterCheck) === JSON.stringify(["checking", "checking", "error"]),
    m.eventsAfterCheck);
  expect("downloadUpdate guard no-ops without an available version",
    m.downloadGuard?.ok === true && m.downloadGuard.value.phase === "error",
    m.downloadGuard);
  expect("dismissUpdate guard leaves state untouched",
    m.dismissGuard?.ok === true && m.dismissGuard.value.phase === "error",
    m.dismissGuard);
  expect("invalid channel rejects with the zod-parity message",
    typeof m.badChannel?.reject === "string" &&
      m.badChannel.reject.includes('channel must be one of "stable", "prerelease"'),
    m.badChannel);
  expect("setUpdateChannel(prerelease) resets to idle and flips channel",
    m.toPrerelease?.ok === true && m.toPrerelease.value.channel === "prerelease" &&
      m.toPrerelease.value.phase === "idle",
    m.toPrerelease);
  expect("prerelease check also hits the feed bucket",
    m.checkPrerelease?.ok === true && m.checkPrerelease.value.phase === "error" &&
      m.checkPrerelease.value.error === "No update feed is available for this version yet.",
    m.checkPrerelease);
  expect("setUpdateChannel(stable) restores",
    m.toStable?.ok === true && m.toStable.value.channel === "stable" &&
      m.toStable.value.phase === "idle",
    m.toStable);
  expect("cancelDownload guard no-ops outside downloading",
    m.cancelGuard?.ok === true && m.cancelGuard.value.phase === "idle",
    m.cancelGuard);
  expect("installUpdate reports not-ready outside downloaded phase",
    m.install?.ok === true && m.install.value.started === false &&
      m.install.value.reason === "not-ready" && Number.isFinite(m.install.value.activeJobs),
    m.install);
  const phaseEvents = m.events ?? [];
  expect("event stream covers every state mutation in order",
    JSON.stringify(phaseEvents) ===
      JSON.stringify(["checking", "checking", "error", "idle", "checking", "checking", "error", "idle"]),
    phaseEvents);
  expect("on-disk preferences use the Electron file layout",
    passA?.prefsAfter === null ||
      /^\{\n {2}"channel": "stable",\n {2}"dismissedVersion": [^\n]+,\n {2}"lastCheckedAt": [^\n]+\n\}$/.test(passA.prefsAfter),
    passA?.prefsAfter?.slice(0, 120));
  expect("preference file restored to pre-run state (zero residue)",
    (passA?.prefsAfter ?? null) !== undefined &&
      (existsSync(PREFS) ? readFileSync(PREFS, "utf8") : null) === prePrefs,
    PREFS);

  expect("disabled build reports phase disabled",
    passB?.phase === "disabled" && passB?.canCheck === false,
    passB);
  expect("disabled checkForUpdates stays disabled",
    passB?.afterPhase === "disabled",
    passB);

  expect("automatic check fires from the startup timer",
    !passC?.timedOut && ["checking", "error", "up-to-date", "available"].includes(passC?.phase),
    passC);

  const d1 = passD?.stage1 ?? {};
  const d2 = passD?.stage2 ?? {};
  expect("loopback feed check settles available with feed metadata",
    d1.available?.ok === true &&
      d1.available.value.phase === "available" &&
      d1.available.value.availableVersion === "1.1.2" &&
      d1.available.value.error === null &&
      typeof d1.available.value.releaseNotes === "string" &&
      d1.available.value.releaseNotes.includes("loopback feed proves the updater success path") &&
      d1.available.value.releaseDate === "2026-12-20T10:00:00.000Z",
    d1.available);
  expect("available check emits checking, checking, available",
    JSON.stringify(d1.eventsAfterCheck) === JSON.stringify(["checking", "checking", "available"]),
    d1.eventsAfterCheck);
  expect("download settles downloaded with 100 percent progress",
    d1.downloaded?.ok === true &&
      d1.downloaded.value.phase === "downloaded" &&
      d1.downloaded.value.availableVersion === "1.1.2" &&
      d1.downloaded.value.progress?.percent === 100,
    d1.downloaded);
  expect("download stream passes through downloading then downloaded",
    JSON.stringify(distinct((d1.eventsAfterDownload ?? []).slice((d1.eventsAfterCheck ?? []).length))) ===
      JSON.stringify(["downloading", "downloaded"]),
    d1.eventsAfterDownload);
  expect("channel flips reset a downloaded state back to idle",
    JSON.stringify((d1.eventsAfterReset ?? []).slice(-2)) === JSON.stringify(["idle", "idle"]) &&
      d1.eventsAfterReset?.at(-3) === "downloaded",
    d1.eventsAfterReset);
  expect("real installer bytes were cached with a matching sha512",
    passD?.cachedExists === true && passD?.cachedMatches === true,
    { cachedExists: passD?.cachedExists, cachedMatches: passD?.cachedMatches });

  expect("re-check after reset sees the tampered arm as available",
    d2.badAvailable?.ok === true &&
      d2.badAvailable.value.phase === "available" &&
      d2.badAvailable.value.availableVersion === "9.9.9",
    d2.badAvailable);
  expect("tampered download lands in the integrity bucket",
    d2.badDownload?.ok === true &&
      d2.badDownload.value.phase === "error" &&
      d2.badDownload.value.error ===
        "The downloaded update failed its integrity check and was discarded." &&
      d2.badDownload.value.progress === null,
    d2.badDownload);
  expect("integrity-failed payload is discarded from disk",
    d2.tamperedAbsent !== false && passD?.tamperedAbsent === true,
    passD?.tamperedAbsent);
  const d2events = distinct((d2.eventsFinal ?? []).slice((d1.eventsAfterReset ?? []).length));
  expect("tampered stream ends checking → available → downloading → error",
    JSON.stringify(d2events) ===
      JSON.stringify(["checking", "available", "downloading", "error"]),
    d2events);

  const updatesResidue =
    preUpdates && existsSync(UPDATES_DIR)
      ? readdirSync(UPDATES_DIR).filter((name) => !preUpdates.has(name))
      : [];
  expect("updates cache restored to pre-run listing (zero residue)",
    updatesResidue.length === 0,
    updatesResidue);

  console.log("=== assertions ===");
  for (const c of checks) {
    console.log(`${c.pass ? "PASS" : "FAIL"} ${c.label}${c.pass ? "" : " :: " + JSON.stringify(c.detail)}`);
  }
  const failed = checks.filter((c) => !c.pass);
  if (failed.length) {
    console.error(`UPDATE NATIVE: ${failed.length}/${checks.length} checks failed`);
    process.exit(1);
  }
  console.log(`UPDATE NATIVE OK: ${checks.length} checks passed against the release exe`);
}

main().catch((error) => {
  console.error("FAILED:", error);
  process.exit(1);
});
