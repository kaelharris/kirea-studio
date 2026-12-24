// Live verification for the Tauri NSIS bundle: installs the v1.1.1 preview
// installer silently (per-user), checks the Electron-parity layout (install
// dir, HKCU uninstall entry, Start Menu + desktop shortcuts, untouched
// Electron install), launches the installed exe over CDP, replays the exact
// updater spawn ("/UPDATE /S") with the v1.1.2 test installer to prove the
// upgrade cycle (version bump, shortcuts kept pointing at the same exe —
// the template's migration branch rewrites the same target, so mtime changes),
// preference file preserved), then uninstalls and asserts the legacy
// %APPDATA%\ai-image-studio-desktop profile survives.
// The script leaves the machine exactly as it found it: no preview install,
// no shortcuts, no registry keys. It ABORTS if a preview install pre-exists.
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import process from "node:process";

const ROOT = path.resolve(import.meta.dirname, "..");
const NSIS_DIR = path.join(ROOT, "src-tauri", "target", "release", "bundle", "nsis");
const PORT = 9470;
const PRODUCT = "Kirea Studio Preview";
const INSTALL_DIR = path.join(process.env.LOCALAPPDATA ?? "", PRODUCT);
const PREFS = path.join(process.env.APPDATA ?? "", "ai-image-studio-desktop", "update-preferences.json");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function findInstaller(version) {
  if (!existsSync(NSIS_DIR)) return null;
  const hit = readdirSync(NSIS_DIR).find(
    (f) => f.endsWith("-setup.exe") && f.includes(`_${version}_`)
  );
  return hit ? path.join(NSIS_DIR, hit) : null;
}

const checks = [];
const expect = (label, condition, detail) => {
  checks.push({ label, pass: !!condition, detail: condition ? undefined : detail });
};

// PowerShell helper: returns stdout trimmed; never throws ({} on failure).
function ps(script, timeoutMs = 120000) {
  const res = spawnSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", script], {
    encoding: "utf8",
    timeout: timeoutMs,
  });
  return (res.stdout ?? "").trim();
}

function runInstaller(exe, args, timeoutMs = 300000) {
  const script =
    `$ErrorActionPreference = 'Stop';` +
    `$p = Start-Process -FilePath '${exe.replace(/'/g, "''")}' -ArgumentList @(${args
      .map((a) => `'${a}'`)
      .join(",")}) -PassThru -WindowStyle Hidden;` +
    `$p.WaitForExit();` +
    `Write-Output $p.ExitCode`;
  return Number.parseInt(ps(script, timeoutMs) || "-1", 10);
}

const lnkTarget = (lnkPath) =>
  ps(
    `$s = (New-Object -ComObject WScript.Shell).CreateShortcut('${lnkPath.replace(/'/g, "''")}'); Write-Output $s.TargetPath`
  );

async function connectCdp() {
  const deadline = Date.now() + 60000;
  let target = null;
  while (Date.now() < deadline && !target) {
    try {
      const res = await fetch(`http://127.0.0.1:${PORT}/json/list`);
      const targets = await res.json();
      target = targets.find((t) => t.type === "page" && String(t.url).includes("tauri.localhost"));
    } catch {}
    if (!target) await sleep(250);
  }
  if (!target) throw new Error("CDP page target not found for installed exe");
  const ws = new WebSocket(target.webSocketDebuggerUrl);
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
      timeout: 60000,
    });
    if (result.exceptionDetails) {
      throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
    }
    return result.result?.value;
  };
  await new Promise((resolve, reject) => {
    ws.addEventListener("open", resolve, { once: true });
    ws.addEventListener("error", reject, { once: true });
  });
  return { ws, evaluate };
}

async function main() {
  const installer111 = findInstaller("1.1.1");
  const installer112 = findInstaller("1.1.2");
  if (!installer111 || !installer112) {
    throw new Error("need both *_1.1.1_* and *_1.1.2_* setup.exe under target/release/bundle/nsis");
  }

  // Template evidence: `!define UNINSTKEY "${WINDOWSUNINSTKEY}\${PRODUCTNAME}"` —
  // the entry is keyed by productName, NOT the bundle identifier.
  const uninstallKey = `HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${PRODUCT}`;
  const preExisting = ps(`Test-Path '${uninstallKey}'`) === "True";
  expect("no preview install pre-exists (clean canvas required)", !preExisting, preExisting);
  if (preExisting) throw new Error("preview install already present — uninstall it first");

  // Snapshot the Electron install's surfaces so we can prove they were untouched.
  // Reality on this machine: the packaged Electron v1.1.1 install DOES exist, and
  // its uninstall entry is keyed by an electron-builder GUID, not the appId —
  // enumerate by DisplayName so this assertion is not a vacuous ABSENT-match.
  const desktop = ps(`[Environment]::GetFolderPath('Desktop')`);
  const startMenu = path.join(process.env.APPDATA ?? "", "Microsoft", "Windows", "Start Menu", "Programs");
  const electronStateProbe =
    `Get-ChildItem 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall' | ForEach-Object {` +
    ` $p = Get-ItemProperty $_.PSPath;` +
    ` if ($p.DisplayName -eq 'Kirea Studio') { Write-Output ($_.PSChildName + '|' + $p.DisplayVersion + '|' + $p.UninstallString) } }`;
  const electronStateBefore = ps(electronStateProbe) || "ABSENT";
  const electronLnkBefore = existsSync(path.join(desktop, "Kirea Studio.lnk"))
    ? lnkTarget(path.join(desktop, "Kirea Studio.lnk"))
    : "NO-LNK";
  const prefsBefore = existsSync(PREFS) ? readFileSync(PREFS, "utf8") : null;

  console.log("installing v1.1.1 silently (fresh, default location)");
  const code = runInstaller(installer111, ["/S"]);
  expect("v1.1.1 /S installer exits 0", code === 0, code);

  expect(
    "installs under %LOCALAPPDATA%\\Kirea Studio Preview with the preview exe",
    existsSync(path.join(INSTALL_DIR, "kirea-studio-tauri-preview.exe")),
    INSTALL_DIR
  );
  const reg = ps(
    `$p = Get-ItemProperty '${uninstallKey}' -ErrorAction SilentlyContinue; if ($p) { Write-Output ($p.DisplayName + '|' + $p.DisplayVersion) } else { Write-Output 'MISSING' }`
  );
  expect("HKCU uninstall entry has Electron-style display name/version", reg === `${PRODUCT}|1.1.1`, reg);
  const startMenuLnk = path.join(startMenu, `${PRODUCT}.lnk`);
  const desktopLnk = path.join(desktop, `${PRODUCT}.lnk`);
  expect("start menu shortcut targets the installed exe",
    existsSync(startMenuLnk) && lnkTarget(startMenuLnk) === path.join(INSTALL_DIR, "kirea-studio-tauri-preview.exe"),
    { startMenuLnk, exists: existsSync(startMenuLnk) });
  expect("desktop shortcut targets the installed exe",
    existsSync(desktopLnk) && lnkTarget(desktopLnk) === path.join(INSTALL_DIR, "kirea-studio-tauri-preview.exe"),
    { desktopLnk, exists: existsSync(desktopLnk) });
  expect("training adapter ships as a bundled resource",
    ps(`Get-ChildItem -Path '${INSTALL_DIR.replace(/'/g, "''")}' -Recurse -Filter sd_scripts_adapter.py -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty FullName`)
      .endsWith(path.join("training", "sd_scripts_adapter.py")),
    INSTALL_DIR);
  expect("7za.exe ships as a bundled resource",
    ps(`Get-ChildItem -Path '${INSTALL_DIR.replace(/'/g, "''")}' -Recurse -Filter 7za.exe -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty FullName`)
      .endsWith(path.join("bin", "7za.exe")),
    INSTALL_DIR);

  console.log("launching the installed exe over CDP");
  const { spawn } = await import("node:child_process");
  const child = spawn(path.join(INSTALL_DIR, "kirea-studio-tauri-preview.exe"), [], {
    cwd: INSTALL_DIR,
    env: {
      ...process.env,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`,
      KIREA_UPDATE_STARTUP_DELAY_MS: "100000000",
    },
    stdio: "ignore",
  });
  let conn = null;
  try {
    conn = await connectCdp();
    const readyDeadline = Date.now() + 60000;
    let state = null;
    while (Date.now() < readyDeadline && !state) {
      try {
        state = await conn.evaluate(
          `(async () => { try { return await window.kirea.getUpdateState(); } catch { return null; } })()`
        );
      } catch {}
      if (!state) await sleep(500);
    }
    expect("installed bundle starts with a working updater bridge",
      state?.phase === "idle" && state?.canCheck === true && state?.currentVersion === "1.1.1",
      state);
  } finally {
    spawnSync("powershell.exe", [
      "-NoProfile", "-NonInteractive", "-Command",
      `$p = Get-Process -Id ${child.pid} -ErrorAction SilentlyContinue; if ($p) { $null = $p.CloseMainWindow() }`,
    ], { timeout: 15000 });
    await sleep(4000);
    try { process.kill(child.pid, 0); try { process.kill(child.pid); } catch {} } catch {}
    try { conn?.ws.close(); } catch {}
  }

  console.log("replaying the updater spawn ('/UPDATE /S') with v1.1.2");
  // Template evidence: CreateOrUpdate{Desktop,StartMenu}Shortcut first runs its
  // migration branch — IsShortcutTarget matches the existing .lnk against the
  // registry's MainBinaryName target and rewrites the SAME target via
  // SetShortcutTarget, then Returns before the update-mode creation skip. So
  // LastWriteTime legitimately changes on every update; the invariant the
  // template guarantees is that the shortcut is neither created nor retargeted.
  const EXE_TARGET = path.join(INSTALL_DIR, "kirea-studio-tauri-preview.exe");
  const desktopLnkTargetBefore = lnkTarget(desktopLnk);
  const startMenuLnkTargetBefore = lnkTarget(startMenuLnk);
  const code2 = runInstaller(installer112, ["/UPDATE", "/S"]);
  expect("v1.1.2 /UPDATE /S installer exits 0", code2 === 0, code2);
  const reg2 = ps(
    `$p = Get-ItemProperty '${uninstallKey}' -ErrorAction SilentlyContinue; if ($p) { Write-Output ($p.DisplayName + '|' + $p.DisplayVersion + '|' + $p.InstallLocation) } else { Write-Output 'MISSING' }`
  );
  const [name2, version2, location2] = reg2.split("|");
  // The template writes InstallLocation wrapped in quotes (observed on this
  // machine's real install), unlike the bare path the harness compares against.
  expect("upgrade cycle bumps the registry version in place",
    name2 === PRODUCT && version2 === "1.1.2" && location2.replace(/^"|"$/g, "") === INSTALL_DIR,
    reg2);
  const desktopLnkTargetAfter = lnkTarget(desktopLnk);
  const startMenuLnkTargetAfter = lnkTarget(startMenuLnk);
  expect("update mode keeps both shortcuts installed and pointing at the same exe (template touches the .lnk files via its SetShortcutTarget migration branch, so mtime is not an invariant)",
    existsSync(desktopLnk) && existsSync(startMenuLnk) &&
      desktopLnkTargetBefore === EXE_TARGET && desktopLnkTargetAfter === EXE_TARGET &&
      startMenuLnkTargetBefore === EXE_TARGET && startMenuLnkTargetAfter === EXE_TARGET,
    { desktopLnkTargetBefore, desktopLnkTargetAfter, startMenuLnkTargetBefore, startMenuLnkTargetAfter });
  expect("preference file survives the upgrade byte-identical",
    (existsSync(PREFS) ? readFileSync(PREFS, "utf8") : null) === prefsBefore,
    PREFS);
  expect("Electron install registry entry untouched (GUID-keyed, found by DisplayName)",
    (ps(electronStateProbe) || "ABSENT") === electronStateBefore,
    electronStateBefore);
  expect("Electron install directory still holds its exe",
    existsSync(path.join(process.env.LOCALAPPDATA ?? "", "Programs", "Kirea Studio", "Kirea Studio.exe")),
    "Kirea Studio.exe missing");
  expect("Electron desktop shortcut still points at the Electron exe",
    (existsSync(path.join(desktop, "Kirea Studio.lnk"))
      ? lnkTarget(path.join(desktop, "Kirea Studio.lnk"))
      : "NO-LNK") === electronLnkBefore,
    electronLnkBefore);

  console.log("uninstalling (silent) and checking app-data retention");
  const uninstaller = ps(
    `$p = Get-ItemProperty '${uninstallKey}' -ErrorAction SilentlyContinue; Write-Output $p.UninstallString`
  );
  expect("uninstall string is discoverable from HKCU", uninstaller.toLowerCase().includes("uninstall"), uninstaller);
  const code3 = runInstaller(uninstaller.replace(/"/g, ""), ["/S"]);
  expect("uninstaller /S exits 0", code3 === 0, code3);
  // Observed live: the uninstaller can return while its temp-side deletion of
  // the WebView2 (EBWebView) profile tree created by the launched app is still
  // finishing, so poll for the directory to actually disappear.
  const dirGoneDeadline = Date.now() + 60000;
  while (Date.now() < dirGoneDeadline && existsSync(INSTALL_DIR)) await sleep(500);
  expect("install directory removed", !existsSync(INSTALL_DIR), INSTALL_DIR);
  expect("uninstall registry entry removed", ps(`Test-Path '${uninstallKey}'`) === "False", "still present");
  expect("preview shortcuts removed", !existsSync(desktopLnk) && !existsSync(startMenuLnk), {
    desktop: existsSync(desktopLnk),
    startMenu: existsSync(startMenuLnk),
  });
  expect("legacy Electron profile survives uninstall (deleteAppDataOnUninstall: false parity)",
    existsSync(path.join(process.env.APPDATA ?? "", "ai-image-studio-desktop")), "profile directory gone");
  expect("preference file still byte-identical after the full cycle",
    (existsSync(PREFS) ? readFileSync(PREFS, "utf8") : null) === prefsBefore,
    PREFS);
}

main()
  .then(() => {
    console.log("=== assertions ===");
    for (const c of checks) {
      console.log(`${c.pass ? "PASS" : "FAIL"} ${c.label}${c.pass ? "" : " :: " + JSON.stringify(c.detail)}`);
    }
    const failed = checks.filter((c) => !c.pass);
    if (failed.length) {
      console.error(`INSTALLER NATIVE: ${failed.length}/${checks.length} checks failed`);
      process.exit(1);
    }
    console.log(`INSTALLER NATIVE OK: ${checks.length} checks passed on the real NSIS cycle`);
  })
  .catch((error) => {
    console.error("FAILED:", error);
    console.log("=== assertions (partial) ===");
    for (const c of checks) {
      console.log(`${c.pass ? "PASS" : "FAIL"} ${c.label}${c.pass ? "" : " :: " + JSON.stringify(c.detail)}`);
    }
    process.exit(1);
  });
