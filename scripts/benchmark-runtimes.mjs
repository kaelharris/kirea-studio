// Reproducible Kirea Studio Electron vs Tauri benchmark harness.
// Usage: node bench-runtimes.mjs <electron|tauri> <runs> <out.json>
import fs from "node:fs";
import path from "node:path";
import { spawn, execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const [runtime, runsArg, outFile] = process.argv.slice(2);
if (!runtime || !["electron", "tauri"].includes(runtime)) throw new Error("runtime must be electron or tauri");
const runs = Number(runsArg || 5);
const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const appData = path.join(process.env.APPDATA, "ai-image-studio-desktop");
const tauriExe = path.join(repo, "src-tauri", "target", "release", "kirea-studio-tauri-preview.exe");
const electronExe = path.join(repo, "node_modules", "electron", "dist", "electron.exe");
const port = runtime === "tauri" ? 9229 : 9230;
const match = runtime === "tauri" ? "tauri.localhost" : "dist/index.html";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function psTree(rootPid) {
  const script = `
$ErrorActionPreference = 'Stop'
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
$out = @()
foreach ($id in $ids) {
  $gp = Get-Process -Id $id -ErrorAction SilentlyContinue
  if ($gp) {
    $out += [pscustomobject]@{
      Id = $gp.Id
      Name = $gp.ProcessName
      WorkingSet = [int64]$gp.WorkingSet64
      PrivateBytes = [int64]$gp.PrivateMemorySize64
      CpuSeconds = [double]$gp.TotalProcessorTime.TotalSeconds
    }
  }
}
$out | ConvertTo-Json -Compress`;
  const raw = execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", script], { encoding: "utf8", timeout: 20000 }).trim();
  if (!raw) return [];
  const parsed = JSON.parse(raw);
  return Array.isArray(parsed) ? parsed : [parsed];
}

async function getTargets() {
  try {
    const res = await fetch(`http://127.0.0.1:${port}/json`, { signal: AbortSignal.timeout(800) });
    if (!res.ok) return [];
    return await res.json();
  } catch { return []; }
}

async function connect(wsUrl) {
  const ws = new WebSocket(wsUrl);
  await new Promise((resolve, reject) => { ws.addEventListener("open", resolve, { once: true }); ws.addEventListener("error", reject, { once: true }); });
  let nextId = 1;
  const pending = new Map();
  ws.addEventListener("message", (evt) => {
    const msg = JSON.parse(String(evt.data));
    if (msg.id && pending.has(msg.id)) {
      const { resolve, reject } = pending.get(msg.id);
      pending.delete(msg.id);
      if (msg.error) reject(new Error(JSON.stringify(msg.error))); else resolve(msg.result);
    }
  });
  const call = (method, params = {}) => new Promise((resolve, reject) => {
    const id = nextId++;
    pending.set(id, { resolve, reject });
    ws.send(JSON.stringify({ id, method, params }));
  });
  const evaluate = async (expression) => {
    const r = await call("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text);
    return r.result.value;
  };
  return { ws, call, evaluate };
}

function launch() {
  const t0 = performance.now();
  let child;
  if (runtime === "tauri") {
    child = spawn(tauriExe, [], {
      cwd: repo,
      env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}` },
      stdio: "ignore",
      windowsHide: false,
    });
  } else {
    child = spawn(electronExe, [`--remote-debugging-port=${port}`, "."], { cwd: repo, stdio: "ignore", windowsHide: false });
  }
  return { child, t0 };
}

async function waitReady(t0) {
  let target = null;
  const deadline = Date.now() + 40000;
  while (Date.now() < deadline) {
    const targets = await getTargets();
    target = targets.find((t) => t.type === "page" && String(t.url).includes(match));
    if (target) break;
    await sleep(15);
  }
  if (!target) throw new Error("CDP target not found");
  let conn = null;
  while (Date.now() < deadline) {
    try {
      if (!conn) conn = await connect(target.webSocketDebuggerUrl);
      const ok = await conn.evaluate(`(() => { const root = document.querySelector('#root'); return document.title === 'Kirea Studio' && !!root && (root.innerText.includes('Motion') || root.innerText.includes('Video Studio')); })()`);
      if (ok) return { conn, readyMs: performance.now() - t0 };
    } catch { conn = null; }
    await sleep(15);
  }
  throw new Error("Renderer not ready in time");
}

async function closeApp(child, knownPids) {
  try { execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", `$p = Get-Process -Id ${child.pid} -ErrorAction SilentlyContinue; if ($p) { $null = $p.CloseMainWindow() }`], { timeout: 15000 }); } catch {}
  const deadline = Date.now() + 12000;
  while (Date.now() < deadline) {
    try { process.kill(child.pid, 0); } catch { break; }
    await sleep(200);
  }
  let rootAlive = true;
  try { process.kill(child.pid, 0); } catch { rootAlive = false; }
  if (rootAlive) {
    try { process.kill(child.pid); } catch {}
    await sleep(1000);
  }
  // Allow owned WebView2/Electron helper processes to finish exiting after the root window closes.
  let residual = [];
  const exitDeadline = Date.now() + 5000;
  while (Date.now() < exitDeadline) {
    residual = [];
    for (const pid of knownPids) {
      if (pid === child.pid && rootAlive) { residual.push(pid); continue; }
      try { process.kill(pid, 0); residual.push(pid); } catch {}
    }
    if (residual.length === 0) break;
    await sleep(200);
  }
  return { rootAliveAfterClose: rootAlive, residualPids: residual };
}

const benchExpr = `(async () => {
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const nav = (label) => { const el = document.querySelector('button[aria-label="' + label + '"]') || Array.from(document.querySelectorAll('button')).find((b) => (b.textContent || '').trim() === label); if (el) el.click(); return !!el; };
  const timeApi = async (fn) => { const t = performance.now(); const r = await fn(); return { ms: performance.now() - t, count: Array.isArray(r) ? r.length : (r.items ? r.items.length : (r.total ?? null)) }; };
  const api = {};
  api.all = []; for (let i = 0; i < 5; i++) api.all.push(await timeApi(() => window.kirea.listLibraryMedia({ mediaType: 'image' })));
  api.search = []; for (let i = 0; i < 5; i++) api.search.push(await timeApi(() => window.kirea.listLibraryMedia({ mediaType: 'image', search: 'lifecycle test card' })));
  api.favorite = []; for (let i = 0; i < 5; i++) api.favorite.push(await timeApi(() => window.kirea.listLibraryMedia({ mediaType: 'image', favoriteOnly: true })));
  const tNav = performance.now();
  nav('Library');
  let firstCardMs = null;
  while (performance.now() - tNav < 20000) {
    if (document.querySelectorAll('[data-library-card-id]').length > 0) { firstCardMs = performance.now() - tNav; break; }
    await wait(20);
  }
  while (performance.now() - tNav < 20000 && document.body.innerText.includes('Loading media.')) await wait(25);
  const settledMs = performance.now() - tNav;
  await wait(400);
  const cards = document.querySelectorAll('[data-library-card-id]').length;
  const input = document.querySelector('input[aria-label="Search media library"]');
  let filterMs = null, filterSettledMs = null, filterCards = null;
  if (input) {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
    const tFilter = performance.now();
    setter.call(input, 'lifecycle test card');
    input.dispatchEvent(new Event('input', { bubbles: true }));
    let changedMs = null;
    while (performance.now() - tFilter < 10000) {
      const n = document.querySelectorAll('[data-library-card-id]').length;
      if (n === 1 && !document.body.innerText.includes('Loading media.')) { changedMs = performance.now() - tFilter; break; }
      await wait(15);
    }
    filterMs = changedMs;
    await wait(100);
    filterCards = document.querySelectorAll('[data-library-card-id]').length;
    filterSettledMs = performance.now() - tFilter;
  }
  return { api, ui: { libraryFirstCardMs: firstCardMs, librarySettledMs: settledMs, cards, filterMs, filterSettledMs, filterCards } };
})()`;

const results = [];
for (let run = 1; run <= runs; run++) {
  console.log(`[${runtime}] run ${run}/${runs}`);
  // pre-run cleanup check
  const { child, t0 } = launch();
  let conn = null;
  try {
    const ready = await waitReady(t0);
    conn = ready.conn;
    const readyMs = ready.readyMs;
    console.log(`  ready ${Math.round(readyMs)}ms`);
    await sleep(15000);
    const tree1 = psTree(child.pid);
    const cpuStart = tree1.reduce((a, p) => a + p.CpuSeconds, 0);
    const tCpu = performance.now();
    await sleep(10000);
    const cpuElapsed = (performance.now() - tCpu) / 1000;
    const tree2 = psTree(child.pid);
    const cpuEnd = tree2.reduce((a, p) => a + p.CpuSeconds, 0);
    const mem = tree2.length ? tree2 : tree1;
    const workingSetMiB = mem.reduce((a, p) => a + p.WorkingSet, 0) / 1048576;
    const privateMiB = mem.reduce((a, p) => a + p.PrivateBytes, 0) / 1048576;
    const cpuDeltaSeconds = cpuEnd - cpuStart;
    const idleCpuPct = (cpuDeltaSeconds / (cpuElapsed * 16)) * 100;
    const procNames = {};
    for (const p of mem) procNames[p.Name] = (procNames[p.Name] || 0) + 1;
    const uiApi = await conn.evaluate(benchExpr);
    const knownPids = mem.map((p) => p.Id);
    const closeInfo = await closeApp(child, knownPids);
    const sample = { run, readyMs, workingSetMiB, privateMiB, idleCpuPct, cpuDeltaSeconds, cpuElapsed, processCount: mem.length, processNames: procNames, ...uiApi, ...closeInfo };
    console.log(`  ws=${workingSetMiB.toFixed(1)}MiB priv=${privateMiB.toFixed(1)}MiB cpu=${idleCpuPct.toFixed(2)}% procs=${mem.length} apiAll=${Math.round(uiApi.api.all.sort((a,b)=>a.ms-b.ms)[2].ms)}ms lib=${Math.round(uiApi.ui.librarySettledMs)}ms filter=${Math.round(uiApi.ui.filterMs ?? -1)}ms cards=${uiApi.ui.cards} closeRootAlive=${closeInfo.rootAliveAfterClose} residual=${closeInfo.residualPids.length}`);
    results.push(sample);
    try { conn.ws.close(); } catch {}
    await sleep(2500);
  } catch (err) {
    console.error(`  FAILED: ${err.message}`);
    try { conn?.ws.close(); } catch {}
    try { process.kill(child.pid); } catch {}
    await sleep(2000);
    throw err;
  }
}

const out = {
  runtime,
  measuredAt: new Date().toISOString(),
  machine: { os: "Windows 11 Pro 10.0.26200", cpuLogical: 16, appData },
  methodology: {
    startup: "spawn to CDP Runtime.evaluate confirming document.title=Kirea Studio and #root innerText includes Video Studio; warm OS file cache; remote debugging enabled",
    memory: "process tree (root + recursive children) sampled after 15s settle; WorkingSet64 and PrivateMemorySize64 summed",
    cpu: "summed TotalProcessorTime delta over 10s divided by 16 logical CPUs",
    library: "renderer performance.now around window.kirea.listLibraryMedia and Library UI navigation/search-summary",
  },
  samples: results,
};
fs.writeFileSync(outFile, JSON.stringify(out, null, 2));
console.log(`Wrote ${outFile}`);

