// Differential gate for the managed runtime lifecycle milestone: transpiles the
// TypeScript source of truth (src/main/comfy/runtime-manager.ts, stubbed adapter/ws/
// security deps) and runs ComfyRuntimeManager.checkLatestOfficialRelease() over a
// fixture corpus of GitHub release payloads with a stubbed fetch, then deep-compares
// every verdict against the Rust mirror (dump_runtime_differential_cases #[ignore]
// test in src-tauri/src/runtime_lifecycle.rs).
//
// Documented JS/Rust quirks the corpus avoids instead of arguing about:
//  - Missing/undefined `assets` throws a TypeError in TS but maps to the standard
//    "did not include" error in Rust; only array (or absent-with-empty) payloads run.
//  - A non-string truthy `digest` throws in TS (.match is not a function); Rust
//    treats it as no match. Only string/missing digests are exercised.
//  - A missing `tag_name` interpolates "undefined" in the TS error text vs "" in
//    Rust; every payload carries a string tag_name.
//  - Float `size` values survive in JS but truncate through the Rust u64 field.
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";

const require = createRequire(import.meta.url);
const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const ts = require("typescript");

const TMP = fs.mkdtempSync(path.join(os.tmpdir(), "kirea-runtime-diff-"));

function transpile(rel) {
  const outPath = path.join(TMP, rel.replace(/\.ts$/, ".js"));
  fs.mkdirSync(path.dirname(outPath), { recursive: true });
  const source = fs.readFileSync(path.join(repoRoot, rel), "utf8");
  const output = ts.transpileModule(source, {
    compilerOptions: {
      module: ts.ModuleKind.CommonJS,
      target: ts.ScriptTarget.ES2022,
      esModuleInterop: true,
    },
    fileName: rel,
  }).outputText;
  fs.writeFileSync(outPath, output);
  return outPath;
}

transpile("src/main/comfy/runtime-manager.ts");
fs.mkdirSync(path.join(TMP, "src/main/comfy"), { recursive: true });
fs.writeFileSync(
  path.join(TMP, "src/main/comfy/comfy-adapter.js"),
  '"use strict";exports.ComfyApiClient=class{constructor(u){this.u=u;}setBaseUrl(){}getBaseUrl(){return this.u;}getWsUrl(){return "ws://x";}getSystemStats(){throw new Error("offline");}getAllObjectInfo(){throw new Error("offline");}};\n'
);
fs.writeFileSync(
  path.join(TMP, "src/main/comfy/comfy-ws.js"),
  '"use strict";exports.ComfyWsClient=class{on(){}connect(){}disconnect(){}isConnected(){return false;}};\n'
);
fs.mkdirSync(path.join(TMP, "src/main"), { recursive: true });
fs.writeFileSync(
  path.join(TMP, "src/main/security.js"),
  '"use strict";exports.isAllowedLoopbackHost=()=>true;exports.assertSafeWorkflowUrl=(u)=>u;\n'
);

const runtimeModule = require(path.join(TMP, "src/main/comfy/runtime-manager.js"));
const { ComfyRuntimeManager } = runtimeModule;

const manager = new ComfyRuntimeManager(
  {
    userDataDir: TMP,
    logsDir: TMP,
    tempDir: TMP,
    cacheDir: TMP,
    dbPath: path.join(TMP, "db.sqlite"),
    defaultDownloadsDir: path.join(TMP, "downloads"),
    defaultManagedRuntimeDir: path.join(TMP, "runtime", "comfyui-managed"),
    defaultManagedModelsDir: path.join(TMP, "models"),
    defaultOutputDir: path.join(TMP, "outputs"),
    inputUploadCacheDir: path.join(TMP, "cache", "inputs"),
  },
  {
    comfyHost: "127.0.0.1",
    comfyPort: 8188,
    runtimeMode: "external",
    managedComfyPath: "",
    externalComfyPath: "",
    performanceProfile: "balanced",
  },
  { info() {}, warn() {}, error() {} }
);

// ---------------------------------------------------------------------------
// Fixture corpus (payload -> expected release mapping)
// ---------------------------------------------------------------------------
const releasePayload = (overrides = {}) => ({
  tag_name: "v0.3.40",
  html_url: "https://github.com/Comfy-Org/ComfyUI/releases/tag/v0.3.40",
  published_at: "2026-11-01T00:00:00Z",
  assets: [
    {
      name: "ComfyUI_windows_portable_nvidia.7z",
      size: 2700000000,
      browser_download_url:
        "https://github.com/Comfy-Org/ComfyUI/releases/download/v0.3.40/ComfyUI_windows_portable_nvidia.7z",
      digest: "sha256:a1b2c3d4e5f60718293a4b5c6d7e8f90123456789012345678901234567890ab",
    },
  ],
  ...overrides,
});

const cases = [
  {
    id: "primary-nvidia",
    payload: releasePayload(),
  },
  {
    id: "primary-upper-ext-later",
    payload: releasePayload({
      assets: [
        { name: "ComfyUI.7z", size: 10, browser_download_url: "https://x/ComfyUI.7z" },
        {
          name: "ComfyUI_windows_portable_nvidia_cu128.7Z",
          size: 3100000000,
          browser_download_url: "https://x/nv.7Z",
          digest: "sha256:DEADBEEF00112233445566778899AABBCCDDEEFF00112233445566778899AABB",
        },
      ],
    }),
  },
  {
    id: "fallback-windows-nvidia",
    payload: releasePayload({
      assets: [
        { name: "ComfyUI_macos_arm64.7z", size: 5, browser_download_url: "https://x/m.7z" },
        { name: "CUDA_windows_portable_nvidia.7z", size: 10, browser_download_url: "https://x/w.7z" },
      ],
    }),
  },
  {
    id: "no-asset",
    payload: releasePayload({
      assets: [{ name: "ComfyUI.zip", size: 1, browser_download_url: "https://x/c.zip" }],
    }),
  },
  {
    id: "empty-assets",
    payload: releasePayload({ assets: [] }),
  },
  {
    id: "digest-missing",
    payload: releasePayload({
      assets: [
        {
          name: "ComfyUI_windows_portable_nvidia.7z",
          size: 1,
          browser_download_url: "https://x/a.7z",
        },
      ],
    }),
  },
  {
    id: "digest-malformed",
    payload: releasePayload({
      assets: [
        {
          name: "ComfyUI_windows_portable_nvidia.7z",
          size: 2,
          browser_download_url: "https://x/a.7z",
          digest: "sha256:xyz",
        },
      ],
    }),
  },
  {
    id: "digest-null",
    payload: releasePayload({
      assets: [
        {
          name: "ComfyUI_windows_portable_nvidia.7z",
          size: 3,
          browser_download_url: "https://x/a.7z",
          digest: null,
        },
      ],
    }),
  },
  {
    id: "size-zero-no-digest",
    payload: releasePayload({
      assets: [
        { name: "COMFYUI_WINDOWS_PORTABLE_NVIDIA.7z", size: 0, browser_download_url: "" },
      ],
    }),
  },
  {
    id: "both-candidates-primary-wins",
    payload: releasePayload({
      assets: [
        { name: "windows_nvidia_legacy.7z", size: 100, browser_download_url: "https://x/legacy.7z" },
        {
          name: "ComfyUI_windows_portable_nvidia.7z",
          size: 200,
          browser_download_url: "https://x/primary.7z",
          digest: "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        },
      ],
    }),
  },
];

// ---------------------------------------------------------------------------
// Rust dump
// ---------------------------------------------------------------------------
const tauriDir = path.join(repoRoot, "src-tauri");
const fixturePath = path.join(TMP, "runtime-fixtures.json");
const dumpPath = path.join(TMP, "runtime-dump.jsonl");
fs.writeFileSync(fixturePath, JSON.stringify(cases));
const cargo = spawnSync(
  "cargo",
  ["test", "--lib", "dump_runtime_differential_cases", "--", "--ignored", "--quiet"],
  {
    cwd: tauriDir,
    encoding: "utf8",
    env: { ...process.env, KIREA_RUNTIME_FIXTURES: fixturePath, KIREA_RUNTIME_DUMP: dumpPath },
    shell: process.platform === "win32",
    maxBuffer: 64 * 1024 * 1024,
  }
);
if (cargo.status !== 0) {
  console.error("cargo dump test failed:\n" + (cargo.stdout ?? "") + "\n" + (cargo.stderr ?? ""));
  process.exit(1);
}
const dump = new Map();
for (const line of fs.readFileSync(dumpPath, "utf8").split("\n")) {
  if (!line.trim()) continue;
  const entry = JSON.parse(line);
  dump.set(entry.id, { ok: entry.ok, out: entry.out ?? null, err: entry.err ?? null });
}

// ---------------------------------------------------------------------------
// TypeScript oracle runs
// ---------------------------------------------------------------------------
const failures = [];
const requestLog = [];
function jsonSafe(value) {
  return value === undefined ? null : JSON.parse(JSON.stringify(value));
}
function describe(value) {
  const text = JSON.stringify(value);
  return text === undefined ? String(value) : text.length > 400 ? text.slice(0, 400) + "…" : text;
}
function compare(caseId, at, expected, actual) {
  if (Array.isArray(expected) || Array.isArray(actual)) {
    if (!Array.isArray(expected) || !Array.isArray(actual)) {
      failures.push(`${caseId} @${at}: array kind mismatch ${describe(expected)} vs ${describe(actual)}`);
      return;
    }
    if (expected.length !== actual.length) {
      failures.push(`${caseId} @${at}: array length ${expected.length} vs ${actual.length}`);
      return;
    }
    expected.forEach((item, index) => compare(caseId, `${at}[${index}]`, item, actual[index]));
    return;
  }
  if (expected && actual && typeof expected === "object" && typeof actual === "object") {
    const keys = new Set([...Object.keys(expected), ...Object.keys(actual)]);
    for (const key of keys) {
      compare(caseId, `${at}.${key}`, expected[key], actual[key]);
    }
    return;
  }
  if (expected === null && (actual === null || actual === undefined)) return;
  if (actual === null && (expected === null || expected === undefined)) return;
  if (expected === actual) return;
  failures.push(`${caseId} @${at}: ${describe(expected)} vs ${describe(actual)}`);
}

const realFetch = globalThis.fetch;
for (const caseObj of cases) {
  requestLog.length = 0;
  globalThis.fetch = async (url, init) => {
    requestLog.push({ url, headers: { ...(init?.headers ?? {}) } });
    return {
      ok: true,
      status: 200,
      json: async () => jsonSafe(caseObj.payload),
    };
  };
  let expected;
  try {
    const result = await manager.checkLatestOfficialRelease();
    expected = { ok: true, out: jsonSafe(result), err: null };
  } catch (error) {
    expected = { ok: false, out: null, err: error instanceof Error ? error.message : String(error) };
  }
  if (!dump.has(caseObj.id)) {
    failures.push(`${caseObj.id}: missing from Rust dump`);
    continue;
  }
  compare(caseObj.id, "$", expected, dump.get(caseObj.id));
  if (requestLog.length !== 1 || !requestLog[0].url.startsWith("https://api.github.com/")) {
    failures.push(`${caseObj.id}: unexpected request shape ${describe(requestLog)}`);
  }
  if (requestLog[0] && requestLog[0].headers.Accept !== "application/vnd.github+json") {
    failures.push(`${caseObj.id}: missing GitHub Accept header`);
  }
}
globalThis.fetch = realFetch;

fs.rmSync(TMP, { recursive: true, force: true });

console.log(`runtime differential: ${cases.length} GitHub-release payload cases`);
if (failures.length > 0) {
  console.error(`FAILURES (${failures.length}):`);
  for (const failure of failures) console.error("  - " + failure);
  process.exit(1);
}
console.log("runtime differential gate PASS: Rust mirrors match the TypeScript source of truth.");
