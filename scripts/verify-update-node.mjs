// Differential gate for the updater milestone: transpiles the TypeScript source
// of truth (src/main/updater/update-service.ts, update-preference-store.ts and
// src/shared/update-utils.ts) and drives UpdateService over a scripted fake
// adapter with the same per-case script queue the Rust mirror consumes
// (dump_update_differential_cases #[ignore] test in src-tauri/src/update_service.rs).
// Both sides capture every setState snapshot in order, the final state, install
// results and the on-disk update-preferences.json text, then deep-compare.
//
// Documented JS/Rust quirks the corpus avoids instead of arguing about:
//  - describeError() is module-private in TS; its buckets are exercised through
//    check/download rejection messages rather than called directly.
//  - TS new Date() parses more formats than the Rfc3339/date-only Rust mirror;
//    fixtures use the shapes GitHub and electron-builder actually emit.
//  - A getAdapter() construction failure (TS: setState error "The updater could
//    not start in this build.") has no scripted-side equivalent; not exercised.
//  - beforeInstall() throwing (TS cleanup failure path) cannot happen in the
//    Rust port's scripted branch; not exercised.
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { EventEmitter } from "node:events";
import { spawnSync } from "node:child_process";

const require = createRequire(import.meta.url);
const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const ts = require("typescript");

const TMP = fs.mkdtempSync(path.join(os.tmpdir(), "kirea-update-diff-"));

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

transpile("src/shared/update-utils.ts");
transpile("src/main/updater/update-preference-store.ts");
transpile("src/main/updater/update-service.ts");

const {
  compareVersions,
  isNewerVersion,
  normalizeReleaseNotes,
  toUpdateProgress,
  clampPercent,
} = require(path.join(TMP, "src/shared/update-utils.js"));
const { createFileUpdatePreferenceStore } = require(
  path.join(TMP, "src/main/updater/update-preference-store.js")
);
const { UpdateService } = require(path.join(TMP, "src/main/updater/update-service.js"));

const FIXED_NOW = new Date("1970-01-01T00:00:00.000Z");

// Fake adapter: consumes one script per checkForUpdates()/downloadUpdate() call,
// emitting its steps in order. A {call:"cancelDownload"} step invokes the
// service mid-script, mirroring the Rust dump's ScriptStep::Cancel.
function makeFakeAdapter(caseObj, serviceRef) {
  const scripts = [...(caseObj.scripts ?? [])];
  const emitter = new EventEmitter();
  const take = () => scripts.shift() ?? { events: [], settleOk: true };
  const run = async (script) => {
    for (const step of script.events ?? []) {
      if (step.call === "cancelDownload") {
        serviceRef.current.cancelDownload();
        continue;
      }
      emitter.emit(step.event, step.payload);
    }
    if (script.settleOk === false) {
      throw new Error(script.settleMessage ?? "");
    }
  };
  return {
    adapter: {
      on: (event, listener) => emitter.on(event, listener),
      configure: () => {},
      setAllowPrerelease: () => {},
      checkForUpdates: async () => run(take()),
      downloadUpdate: async () => run(take()),
      quitAndInstall: () => {},
    },
    createCancellationToken: () => ({ cancel: () => {} }),
  };
}

function jsonSafe(value) {
  return value === undefined ? null : JSON.parse(JSON.stringify(value));
}

async function runTsCaseWithInitial(caseObj) {
  const dir = path.join(TMP, `case-${caseObj.id}`);
  fs.mkdirSync(dir, { recursive: true });
  if (caseObj.initialPrefs !== undefined) {
    fs.writeFileSync(
      path.join(dir, "update-preferences.json"),
      JSON.stringify(caseObj.initialPrefs)
    );
  }
  const serviceRef = {};
  const service = new UpdateService({
    logger: { info() {}, warn() {}, error() {} },
    store: createFileUpdatePreferenceStore(dir),
    getCurrentVersion: () => caseObj.version ?? "1.0.0",
    isEnabled: () => true,
    getAutomaticChecksEnabled: () => caseObj.automaticChecksEnabled ?? true,
    getActiveJobCount: () => caseObj.activeJobs ?? 0,
    beforeInstall: async () => {},
    createAdapter: async () => makeFakeAdapter(caseObj, serviceRef),
    now: () => FIXED_NOW,
  });
  serviceRef.current = service;
  const initial = jsonSafe(service.getState());
  const snapshots = [];
  service.onStateChanged((state) => snapshots.push(jsonSafe(state)));
  const installs = [];
  for (const op of caseObj.ops ?? []) {
    switch (op.op) {
      case "check":
        await service.checkForUpdates(op.manual ?? true);
        break;
      case "download":
        await service.downloadUpdate();
        break;
      case "cancel":
        service.cancelDownload();
        break;
      case "dismiss":
        service.dismissUpdate();
        break;
      case "setChannel":
        service.setChannel(op.channel === "prerelease" ? "prerelease" : "stable");
        break;
      case "install":
        installs.push(jsonSafe(await service.installUpdate(op.force ?? false)));
        break;
      default:
        break;
    }
  }
  let store = null;
  try {
    store = fs.readFileSync(path.join(dir, "update-preferences.json"), "utf-8");
  } catch {
    store = null;
  }
  return { id: caseObj.id, initial, snapshots, final: jsonSafe(service.getState()), installs, store };
}

function runTsUtils(utils) {
  const out = {};
  if (utils.comparePairs) {
    out.comparePairs = utils.comparePairs.map(([a, b]) => compareVersions(a, b));
  }
  if (utils.newerPairs) {
    out.newerPairs = utils.newerPairs.map(([a, b]) => isNewerVersion(a, b));
  }
  if (utils.notes) {
    out.notes = utils.notes.map(({ raw, max }) => normalizeReleaseNotes(raw, max ?? 4000));
  }
  if (utils.progress) {
    out.progress = utils.progress.map((raw) => jsonSafe(toUpdateProgress(raw)));
  }
  if (utils.percents) {
    out.percents = utils.percents.map((value) => clampPercent(value));
  }
  // describeError is module-private in TS; covered through rejection messages.
  return out;
}

// ---------------------------------------------------------------------------
// Fixture corpus
// ---------------------------------------------------------------------------
const AVAILABLE = {
  event: "update-available",
  payload: {
    version: "1.1.0",
    releaseNotes: "<h2>Notes</h2><ul><li>fix a</li><li>fix b &amp; c</li></ul>",
    releaseDate: "2026-11-01T00:00:00Z",
  },
};

const cases = [
  {
    id: "check-available",
    scripts: [{ events: [{ event: "checking-for-update" }, AVAILABLE], settleOk: true }],
    ops: [{ op: "check" }],
  },
  {
    id: "check-not-newer",
    scripts: [
      {
        events: [
          { event: "checking-for-update" },
          { event: "update-available", payload: { version: "1.0.0", releaseNotes: "same" } },
        ],
        settleOk: true,
      },
    ],
    ops: [{ op: "check" }],
  },
  {
    id: "check-not-available-event",
    scripts: [[{ event: "checking-for-update" }, { event: "update-not-available" }]].map(
      (events) => ({ events, settleOk: true })
    ),
    ops: [{ op: "check" }],
  },
  {
    id: "check-silent-resolve",
    scripts: [{ events: [], settleOk: true }],
    ops: [{ op: "check" }],
  },
  {
    id: "check-error-network",
    scripts: [{ events: [], settleOk: false, settleMessage: "net::ERR_CONNECTION_FAILED" }],
    ops: [{ op: "check" }],
  },
  {
    id: "check-error-404",
    scripts: [
      { events: [], settleOk: false, settleMessage: "404 cannot find latest.yml of release" },
    ],
    ops: [{ op: "check" }],
  },
  {
    id: "check-error-empty",
    scripts: [{ events: [], settleOk: false, settleMessage: "   " }],
    ops: [{ op: "check" }],
  },
  {
    id: "check-error-passthrough",
    scripts: [{ events: [], settleOk: false, settleMessage: "  Odd failure text  " }],
    ops: [{ op: "check" }],
  },
  {
    id: "check-dismissed-matching",
    initialPrefs: { channel: "stable", dismissedVersion: "1.1.0", lastCheckedAt: null },
    scripts: [{ events: [{ event: "checking-for-update" }, AVAILABLE], settleOk: true }],
    ops: [{ op: "check" }],
  },
  {
    id: "check-auto-gated-off",
    automaticChecksEnabled: false,
    scripts: [{ events: [{ event: "checking-for-update" }, AVAILABLE], settleOk: true }],
    ops: [{ op: "check", manual: false }],
  },
  {
    id: "recheck-while-available",
    scripts: [
      { events: [{ event: "checking-for-update" }, AVAILABLE], settleOk: true },
      { events: [{ event: "checking-for-update" }, { event: "update-not-available" }], settleOk: true },
    ],
    ops: [{ op: "check" }, { op: "check" }],
  },
  {
    id: "download-progress-and-done",
    scripts: [
      { events: [{ event: "checking-for-update" }, AVAILABLE], settleOk: true },
      {
        events: [
          { event: "download-progress", payload: { percent: 42.5, transferred: 850, total: 2000, bytesPerSecond: 100 } },
          { event: "update-downloaded", payload: {} },
        ],
        settleOk: true,
      },
    ],
    ops: [{ op: "check" }, { op: "download" }],
  },
  {
    id: "download-derives-percent",
    scripts: [
      { events: [{ event: "checking-for-update" }, AVAILABLE], settleOk: true },
      {
        events: [
          { event: "download-progress", payload: { transferred: 50, total: 200 } },
          { event: "update-downloaded", payload: { version: "1.1.0", releaseNotes: "fallback kept?" } },
        ],
        settleOk: true,
      },
    ],
    ops: [{ op: "check" }, { op: "download" }],
  },
  {
    id: "download-cancel-midway",
    scripts: [
      { events: [{ event: "checking-for-update" }, AVAILABLE], settleOk: true },
      {
        events: [
          { event: "download-progress", payload: { percent: 30, transferred: 30, total: 100 } },
          { call: "cancelDownload" },
          { event: "error", payload: "Canceled" },
        ],
        settleOk: false,
        settleMessage: "Canceled",
      },
    ],
    ops: [{ op: "check" }, { op: "download" }],
  },
  {
    id: "download-error-event-cancel-regex",
    scripts: [
      { events: [{ event: "checking-for-update" }, AVAILABLE], settleOk: true },
      {
        events: [
          { event: "download-progress", payload: { percent: 10 } },
          { event: "error", payload: "User canceled the download." },
        ],
        settleOk: false,
        settleMessage: "User canceled the download.",
      },
    ],
    ops: [{ op: "check" }, { op: "download" }],
  },
  {
    // A payload OBJECT exposes .message to the /cancel/i probe, but
    // describeError still sees String(err) — plain objects are not Errors.
    id: "download-error-event-object-message-cancel-probe",
    scripts: [
      { events: [{ event: "checking-for-update" }, AVAILABLE], settleOk: true },
      {
        events: [
          { event: "download-progress", payload: { percent: 40 } },
          { event: "error", payload: { message: "Update canceled before completion" } },
        ],
        settleOk: false,
        settleMessage: "aborted",
      },
    ],
    ops: [{ op: "check" }, { op: "download" }],
  },
  {
    id: "download-error-event-object-no-message",
    scripts: [
      { events: [{ event: "checking-for-update" }, AVAILABLE], settleOk: true },
      {
        events: [{ event: "error", payload: { code: 42 } }],
        settleOk: true,
      },
    ],
    ops: [{ op: "check" }, { op: "download" }],
  },
  {
    id: "download-error-event-integrity",
    scripts: [
      { events: [{ event: "checking-for-update" }, AVAILABLE], settleOk: true },
      {
        events: [
          { event: "download-progress", payload: { percent: 80 } },
          { event: "error", payload: "sha512 mismatch on downloaded file" },
        ],
        settleOk: false,
        settleMessage: "sha512 mismatch on downloaded file",
      },
    ],
    ops: [{ op: "check" }, { op: "download" }],
  },
  {
    id: "download-resolves-without-events",
    scripts: [
      { events: [{ event: "checking-for-update" }, AVAILABLE], settleOk: true },
      { events: [], settleOk: true },
    ],
    ops: [{ op: "check" }, { op: "download" }],
  },
  {
    id: "download-guard-no-available",
    scripts: [{ events: [], settleOk: true }],
    ops: [{ op: "download" }],
  },
  {
    id: "dismiss-then-channel",
    scripts: [{ events: [{ event: "checking-for-update" }, AVAILABLE], settleOk: true }],
    ops: [{ op: "check" }, { op: "dismiss" }, { op: "setChannel", channel: "prerelease" }],
  },
  {
    id: "setchannel-same-noop",
    scripts: [{ events: [{ event: "checking-for-update" }, AVAILABLE], settleOk: true }],
    ops: [{ op: "check" }, { op: "setChannel", channel: "stable" }],
  },
  {
    id: "install-downloaded-starts",
    scripts: [
      { events: [{ event: "checking-for-update" }, AVAILABLE], settleOk: true },
      { events: [{ event: "update-downloaded", payload: { version: "1.1.0" } }], settleOk: true },
    ],
    ops: [{ op: "check" }, { op: "download" }, { op: "install" }],
  },
  {
    id: "install-blocked-by-active-jobs",
    activeJobs: 2,
    scripts: [
      { events: [{ event: "checking-for-update" }, AVAILABLE], settleOk: true },
      { events: [{ event: "update-downloaded", payload: { version: "1.1.0" } }], settleOk: true },
    ],
    ops: [
      { op: "check" },
      { op: "download" },
      { op: "install" },
      { op: "install", force: true },
    ],
  },
  {
    id: "install-not-ready",
    scripts: [{ events: [], settleOk: true }],
    ops: [{ op: "install" }],
  },
  {
    id: "cancel-without-download-noop",
    scripts: [{ events: [], settleOk: true }],
    ops: [{ op: "cancel" }],
  },
  {
    id: "dismiss-without-available-noop",
    scripts: [{ events: [], settleOk: true }],
    ops: [{ op: "dismiss" }],
  },
  {
    id: "full-cycle-checks-download-install",
    initialPrefs: { channel: "stable", dismissedVersion: null, lastCheckedAt: "2026-01-01T00:00:00.000Z" },
    scripts: [
      { events: [{ event: "checking-for-update" }, AVAILABLE], settleOk: true },
      {
        events: [
          { event: "download-progress", payload: { percent: 55.44, transferred: 554, total: 1000 } },
          { event: "update-downloaded", payload: { version: "1.1.0" } },
        ],
        settleOk: true,
      },
    ],
    ops: [{ op: "check" }, { op: "download" }, { op: "install" }, { op: "check" }],
  },
];

const utilsCorpus = {
  id: "_utils",
  utils: {
    comparePairs: [
      ["1.2.0", "1.1.9"],
      ["1.2.0", "1.2.0"],
      ["1.2.0", "1.2.1"],
      ["2.0", "1.99.99"],
      ["1.2.0-rc.1", "1.2.0"],
      ["1.2.0", "1.2.0-rc.1"],
      ["1.2.0-rc.2", "1.2.0-rc.1"],
      ["1.2.0-rc.10", "1.2.0-rc.9"],
      ["v1.5.0", "1.4.9"],
      ["V2.0.0", "1.9.9"],
      ["1.5.0+build9", "1.5.0"],
      ["1.5.0+b", "1.5.0+a"],
      ["1.2.3-a-b", "1.2.3-a"],
      ["x.y", "0.0"],
      ["1.2.10", "1.2.4"],
      ["1.2", "1.2.0"],
      ["", ""],
      ["", "0.0.1"],
      ["1.0.0-alpha.1", "1.0.0-alpha"],
      ["0.0.1", "0.0.2"],
    ],
    newerPairs: [
      ["1.1.0", "1.0.0"],
      ["1.0.0", "1.0.0"],
      ["1.0.0-rc.1", "1.0.0"],
      ["2", "1.9"],
    ],
    notes: [
      { raw: "<h2>Title</h2><ul><li>one</li><li>two &amp; more</li></ul>" },
      { raw: "plain text" },
      { raw: ["first", { note: "second" }, 3] },
      { raw: { note: "single note" } },
      { raw: { other: "no note key" } },
      { raw: "   " },
      { raw: "" },
      { raw: 42 },
      { raw: null },
      { raw: ["a", null, "b"] },
      { raw: "line1<br>line2<BR/><br />line3" },
      { raw: "<li>bullet</li><li>crlf\r\ninside</li>" },
      { raw: "trailing space   \nnext" },
      { raw: "one\n\n\n\n\ntwo" },
      { raw: "&lt;escaped&gt; &quot;quoted&quot; &#39;single&#39; &nbsp;done" },
      { raw: "😀😀😀", max: 4 },
      { raw: "abcdefghij", max: 10 },
      { raw: "abcdefghij", max: 9 },
      { raw: "cap ends with space   ", max: 16 },
      { raw: "no </weird> tags here" },
      { raw: "<div>block close</div><ol>x</ol>" },
    ],
    progress: [
      { percent: 42.56, transferred: 850, total: 2000, bytesPerSecond: 100 },
      { transferred: 50, total: 200 },
      { percent: 140 },
      { percent: -5 },
      { percent: "banana" },
      { percent: null, transferred: 10, total: 100 },
      {},
      { total: 0, transferred: 5 },
      { transferred: "12.5", total: "25.5" },
      { percent: true },
      { percent: [7] },
      { bytesPerSecond: 1e9 },
    ],
    percents: [0, 100, 99.949, 99.95, -3, 100.4, 55.44, 42.5],
  },
};

const fixtures = [utilsCorpus, ...cases];

// ---------------------------------------------------------------------------
// TypeScript oracle runs
// ---------------------------------------------------------------------------
const tsResults = [];
tsResults.push({ id: "_utils", utilsOut: runTsUtils(utilsCorpus.utils) });
for (const caseObj of cases) {
  tsResults.push(await runTsCaseWithInitial(caseObj));
}

// ---------------------------------------------------------------------------
// Rust dump
// ---------------------------------------------------------------------------
const tauriDir = path.join(repoRoot, "src-tauri");
const fixturePath = path.join(TMP, "update-fixtures.json");
const dumpPath = path.join(TMP, "update-dump.jsonl");
fs.writeFileSync(fixturePath, JSON.stringify(fixtures));
const cargo = spawnSync(
  "cargo",
  ["test", "--lib", "dump_update_differential_cases", "--", "--ignored", "--quiet"],
  {
    cwd: tauriDir,
    encoding: "utf8",
    env: { ...process.env, KIREA_UPDATE_FIXTURES: fixturePath, KIREA_UPDATE_DUMP: dumpPath },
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
  dump.set(entry.id, entry);
}

// ---------------------------------------------------------------------------
// Compare
// ---------------------------------------------------------------------------
const failures = [];
function describe(value) {
  const text = JSON.stringify(value);
  return text === undefined ? String(value) : text.length > 300 ? text.slice(0, 300) + "…" : text;
}
function normNums(value) {
  // 55.44 round-trips identically on both sides; guard float formatting by
  // comparing numbers with a tiny epsilon.
  if (typeof value === "number") return Math.round(value * 1e6) / 1e6;
  if (Array.isArray(value)) return value.map(normNums);
  if (value && typeof value === "object") {
    const out = {};
    for (const key of Object.keys(value)) out[key] = normNums(value[key]);
    return out;
  }
  return value;
}
function compare(caseId, at, expected, actual) {
  const e = normNums(expected);
  const a = normNums(actual);
  if (Array.isArray(e) || Array.isArray(a)) {
    if (!Array.isArray(e) || !Array.isArray(a)) {
      failures.push(`${caseId} @${at}: array kind mismatch ${describe(e)} vs ${describe(a)}`);
      return;
    }
    if (e.length !== a.length) {
      failures.push(`${caseId} @${at}: array length ${e.length} vs ${a.length}`);
      return;
    }
    e.forEach((item, index) => compare(caseId, `${at}[${index}]`, item, a[index]));
    return;
  }
  if (e && a && typeof e === "object" && typeof a === "object") {
    const keys = new Set([...Object.keys(e), ...Object.keys(a)]);
    for (const key of keys) compare(caseId, `${at}.${key}`, e[key], a[key]);
    return;
  }
  if (e === null && (a === null || a === undefined)) return;
  if (a === null && (e === null || e === undefined)) return;
  if (e === a) return;
  failures.push(`${caseId} @${at}: ${describe(e)} vs ${describe(a)}`);
}

for (const result of tsResults) {
  if (!dump.has(result.id)) {
    failures.push(`${result.id}: missing from Rust dump`);
    continue;
  }
  compare(result.id, "$", result, dump.get(result.id));
}

fs.rmSync(TMP, { recursive: true, force: true });

console.log(
  `update differential: ${cases.length} service-scenario cases + 1 pure-utils corpus (${utilsCorpus.utils.comparePairs.length} version pairs, ${utilsCorpus.utils.notes.length} note shapes, ${utilsCorpus.utils.progress.length} progress shapes)`
);
if (failures.length > 0) {
  console.error(`FAILURES (${failures.length}):`);
  for (const failure of failures.slice(0, 80)) console.error("  - " + failure);
  process.exit(1);
}
console.log("update differential gate PASS: Rust mirrors match the TypeScript source of truth.");
