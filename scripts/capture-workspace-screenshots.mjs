// Captures consistent 1440x900 PNG screenshots of all 7 Kirea Studio workspaces
// (plus a Light-theme Create spot check) over WebView2 CDP against the release binary.
// Usage: node scripts/capture-workspace-screenshots.mjs <outDir>
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const outDir = process.argv[2] || "docs/migration/benchmarks/2026-12-24-m09/screenshots/before";
const repo = path.resolve(import.meta.dirname, "..");
const exe = path.join(repo, "src-tauri", "target", "release", "kirea-studio.exe");
const absOut = path.resolve(repo, outDir);
const port = 9494;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const WORKSPACES = [
  { file: "01-create.png", label: "Create", waitMs: 900 },
  { file: "02-canvas.png", label: "Canvas", waitMs: 1100 },
  { file: "03-motion.png", label: "Motion", waitMs: 800 },
  { file: "04-library.png", label: "Library", waitMs: 1200 },
  { file: "05-models.png", label: "Model Hub", waitMs: 1100 },
  { file: "06-training.png", label: "Training", waitMs: 800 },
  { file: "07-system.png", label: "System", waitMs: 800 },
];

fs.mkdirSync(absOut, { recursive: true });

let child = null;
let ws = null;

try {
  child = spawn(exe, [], {
    cwd: repo,
    env: {
      ...process.env,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port} --window-size=1440,900`,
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
    const r = await call("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true, timeout: 60000 });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text);
    return r.result.value;
  };

  await call("Runtime.enable");
  await call("Page.enable");
  await call("Emulation.setDeviceMetricsOverride", {
    width: 1440,
    height: 900,
    deviceScaleFactor: 1,
    mobile: false,
  });

  for (let i = 0; i < 80; i++) {
    const ok = await evaluate(`document.title === 'Kirea Studio' && !!window.kirea && document.querySelectorAll('aside button').length >= 7 && !document.body.innerText.includes('No NVIDIA GPU detected')`).catch(() => false);
    if (ok) break;
    await sleep(200);
  }
  await sleep(1200);

  // Capture initial theme and ensure dark mode for primary set without persisting to settings DB
  const originalTheme = await evaluate(`document.documentElement.getAttribute('data-theme') || 'dark'`);
  await evaluate(`document.documentElement.setAttribute('data-theme', 'dark')`);
  await sleep(300);

  for (const item of WORKSPACES) {
    await evaluate(`(() => {
      const btn = Array.from(document.querySelectorAll('aside button')).find((b) => (b.textContent || '').trim() === ${JSON.stringify(item.label)});
      if (!btn) throw new Error('Nav button not found: ' + ${JSON.stringify(item.label)});
      btn.click();
    })()`);
    // Wait until the workspace lazy chunk renders its heading (matching label)
    for (let i = 0; i < 40; i++) {
      const h1 = await evaluate(`(document.querySelector('main h1')?.textContent || '').trim()`).catch(() => "");
      if (h1.toLowerCase() === item.label.toLowerCase()) break;
      await sleep(150);
    }
    await sleep(item.waitMs);
    // Wait for any images currently loading
    await evaluate(`Promise.all(Array.from(document.images).slice(0, 40).map((img) => img.complete ? null : new Promise((res) => { img.onload = res; img.onerror = res; setTimeout(res, 1500); })))`);
    const shot = await call("Page.captureScreenshot", { format: "png" });
    const outPath = path.join(absOut, item.file);
    fs.writeFileSync(outPath, Buffer.from(shot.data, "base64"));
    console.log(`Captured ${item.file} (${Math.round(Buffer.from(shot.data, "base64").length / 1024)} KB)`);
  }

  // Light-theme spot check on Create
  await evaluate(`(() => {
    const btn = Array.from(document.querySelectorAll('aside button')).find((b) => (b.textContent || '').trim() === 'Create');
    if (btn) btn.click();
    document.documentElement.setAttribute('data-theme', 'light');
  })()`);
  await sleep(600);
  const lightShot = await call("Page.captureScreenshot", { format: "png" });
  fs.writeFileSync(path.join(absOut, "01-create-light.png"), Buffer.from(lightShot.data, "base64"));
  console.log(`Captured 01-create-light.png (${Math.round(Buffer.from(lightShot.data, "base64").length / 1024)} KB)`);

  // Restore theme attribute cleanly
  await evaluate(`document.documentElement.setAttribute('data-theme', ${JSON.stringify(originalTheme)})`);
} finally {
  if (ws) { try { ws.close(); } catch {} }
  if (child) {
    try {
      execFileSync("powershell.exe", [
        "-NoProfile", "-NonInteractive", "-Command",
        `$p = Get-Process -Id ${child.pid} -ErrorAction SilentlyContinue; if ($p) { $null = $p.CloseMainWindow() }`,
      ], { timeout: 15000 });
    } catch {}
    const deadline = Date.now() + 8000;
    while (Date.now() < deadline) {
      try { process.kill(child.pid, 0); } catch { break; }
      await sleep(200);
    }
    try { process.kill(child.pid); } catch {}
  }
}
