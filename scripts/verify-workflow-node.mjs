// Differential gate: runs the transpiled TypeScript source of truth
// (workflow-importer / workflow-archive / workflow-ledger / civitai-client)
// against the Rust mirrors in src-tauri (dump_differential_cases #[ignore]
// test) and deep-compares every case verdict.
//
// Documented JS/Rust quirks the corpus avoids instead of arguing about:
//  - JS Object.entries numericifies integer-like keys ("2","10") in numeric
//    order; Rust keeps document order. API-prompt fixtures use non-numeric ids.
//  - TS ledger keeps optionalNumbers as-is; the Rust record stores i64. Only
//    integer ids/counts are exercised.
//  - Non-string civitai raw.type values would throw in TS (typeof trim) and
//    pass through in Rust; only string/null types are exercised.
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import zlib from "node:zlib";

const require = createRequire(import.meta.url);
const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const ts = require("typescript");

const TMP = fs.mkdtempSync(path.join(os.tmpdir(), "kirea-wf-diff-"));
const SOURCES = [
  "src/main/workflows/workflow-importer.ts",
  "src/main/workflows/workflow-archive.ts",
  "src/main/workflows/workflow-ledger.ts",
  "src/main/civitai/civitai-client.ts",
  "src/shared/civitai-workflows.ts",
  "src/shared/civitai-image.ts",
];

for (const rel of SOURCES) {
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
}
fs.mkdirSync(path.join(TMP, "src/main/comfy"), { recursive: true });
fs.writeFileSync(
  path.join(TMP, "src/main/comfy/runtime-manager.js"),
  '"use strict";exports.resolveComfyInstallLayout=()=>({workflowsDir:"",modelsRoot:""});\n'
);

const importer = require(path.join(TMP, "src/main/workflows/workflow-importer.js"));
const archive = require(path.join(TMP, "src/main/workflows/workflow-archive.js"));
const ledger = require(path.join(TMP, "src/main/workflows/workflow-ledger.js"));
const civitai = require(path.join(TMP, "src/main/civitai/civitai-client.js"));

// ---------------------------------------------------------------------------
// zip builder (deterministic bytes shared via base64 with the Rust dump)
// ---------------------------------------------------------------------------
const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let i = 0; i < 256; i += 1) {
    let v = i;
    for (let b = 0; b < 8; b += 1) v = v & 1 ? 0xedb88320 ^ (v >>> 1) : v >>> 1;
    table[i] = v >>> 0;
  }
  return table;
})();
function crc32(buf) {
  let c = 0xffffffff;
  for (const byte of buf) c = CRC_TABLE[(c ^ byte) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function buildZip(entries) {
  const locals = [];
  const central = [];
  let offset = 0;
  for (const entry of entries) {
    const name = Buffer.from(entry.name, "utf8");
    let data = Buffer.isBuffer(entry.data) ? entry.data : Buffer.from(entry.data ?? "", "utf8");
    let method = entry.method ?? 0;
    let compressed = data;
    if (method === 8) compressed = zlib.deflateRawSync(data, { level: 6 });
    const crc = (entry.crcOverride ?? crc32(data)) >>> 0;
    const declaredSize = entry.uncompressedSizeOverride ?? data.length;
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(entry.flagUtf8 === false ? 0 : 0x0800, 6);
    local.writeUInt16LE(method, 8);
    local.writeUInt16LE(0, 10);
    local.writeUInt16LE(0x21, 12);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(compressed.length, 18);
    local.writeUInt32LE(declaredSize, 22);
    local.writeUInt16LE(name.length, 26);
    local.writeUInt16LE(0, 28);
    locals.push(local, name, compressed);

    const record = Buffer.alloc(46);
    record.writeUInt32LE(0x02014b50, 0);
    record.writeUInt16LE(20, 4);
    record.writeUInt16LE(20, 6);
    record.writeUInt16LE(entry.flagUtf8 === false ? 0 : 0x0800, 8);
    record.writeUInt16LE(method, 10);
    record.writeUInt16LE(0, 12);
    record.writeUInt16LE(0x21, 14);
    record.writeUInt32LE(crc, 16);
    record.writeUInt32LE(compressed.length, 20);
    record.writeUInt32LE(declaredSize, 24);
    record.writeUInt16LE(name.length, 28);
    record.writeUInt16LE(0, 30);
    record.writeUInt16LE(0, 32);
    record.writeUInt16LE(0, 34);
    record.writeUInt16LE(0, 36);
    record.writeUInt32LE(0, 38);
    record.writeUInt32LE(offset, 42);
    central.push(record, name);
    offset += local.length + name.length + compressed.length;
  }
  const centralBuf = Buffer.concat(central);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(entries.length, 8);
  eocd.writeUInt16LE(entries.length, 10);
  eocd.writeUInt32LE(centralBuf.length, 12);
  eocd.writeUInt32LE(offset, 16);
  return Buffer.concat([...locals, centralBuf, eocd]);
}

const GOOD_JSON = JSON.stringify({
  nodes: [
    { id: "1", type: "CheckpointLoaderSimple", widgets_values: ["sd_xl.safetensors"] },
    { id: "2", type: "KSampler", widgets_values: { seed: 5 } },
  ],
});
const SECOND_JSON = JSON.stringify({
  "a1": { class_type: "VAEDecode", inputs: { samples: ["b2", 0] } },
  "b2": { class_type: "CLIPTextEncode", inputs: { text: "hi", clip: null } },
});

const ZIPS = {
  "arc-ok": buildZip([
    { name: "good.json", data: GOOD_JSON },
    { name: "inner/api.json", data: SECOND_JSON, method: 8 },
    { name: "preview.png", data: Buffer.from([0x89, 0x50, 0x4e, 0x47, 1, 2, 3, 4]) },
    { name: "tools/sharp.exe", data: Buffer.from("MZdummy") },
    { name: "bundle/", data: "" },
    { name: "nested.zip", data: buildZip([]) },
  ]),
  "arc-traversal": buildZip([{ name: "../evil.json", data: GOOD_JSON }]),
  "arc-absolute": buildZip([{ name: "/abs.json", data: GOOD_JSON }]),
  "arc-backslash": buildZip([{ name: "sub\\x.json", data: GOOD_JSON }]),
  "arc-deep": buildZip([{ name: "a/b/c/d/e/f/g/h/i.json", data: GOOD_JSON }]),
  "arc-badcrc": buildZip([{ name: "bad.json", data: GOOD_JSON, crcOverride: 0x12345678 }]),
  "arc-ratio": buildZip([
    { name: "huge.json", data: GOOD_JSON, method: 8, uncompressedSizeOverride: 4_000_000 },
  ]),
  "arc-method14": buildZip([{ name: "zip64.json", data: GOOD_JSON, method: 14 }]),
  "arc-empty": buildZip([]),
  "arc-noname": buildZip([{ name: "readme.txt", data: "hello" }]),
};
const TRUNCATED_ZIP = ZIPS["arc-ok"].subarray(0, ZIPS["arc-ok"].length - 26);

const b64 = (buf) => buf.toString("base64");

// ---------------------------------------------------------------------------
// analysis fixtures
// ---------------------------------------------------------------------------
const MODEL_BASE = {
  id: "m1",
  name: "sd_xl.safetensors",
  relativePath: "checkpoints/sd_xl.safetensors",
  filePath: "C:\\ComfyUI\\models\\checkpoints\\sd_xl.safetensors",
  category: "checkpoint",
  architecture: "sd15",
  sizeBytes: 1000,
  sourceRoot: "C:\\ComfyUI\\models",
  isDuplicate: false,
  duplicateOf: null,
  isIncomplete: false,
  compatibleWorkflows: [],
  license: null,
  description: null,
  installed: true,
  lastSeenAt: "2026-12-01T00:00:00.000Z",
  metadata: null,
  discovery: null,
};
const MODELS = [
  MODEL_BASE,
  { ...MODEL_BASE, id: "m2", name: "detail.safetensors", filePath: "C:\\ComfyUI\\models\\loras\\detail.safetensors", category: "lora" },
  { ...MODEL_BASE, id: "m3", name: "4x.pt", filePath: "C:\\ComfyUI\\models\\upscale_models\\4x.pt", category: "upscale" },
  { ...MODEL_BASE, id: "m4", name: "clip_vit.safetensors", filePath: "C:\\ComfyUI\\models\\text_encoders\\clip_vit.safetensors", category: "text_encoder" },
  { ...MODEL_BASE, id: "m5", name: "wan.safetensors", filePath: "C:\\ComfyUI\\models\\diffusion_models\\wan.safetensors", category: "diffusion_model" },
  { ...MODEL_BASE, id: "m6", name: "orphan.safetensors", filePath: "C:\\ComfyUI\\models\\vae\\orphan.safetensors", category: "vae", installed: false },
  { ...MODEL_BASE, id: "m7", name: "detail.safetensors", filePath: "C:\\ComfyUI\\models\\checkpoints\\detail.safetensors", category: "checkpoint", isDuplicate: true, duplicateOf: "m2" },
];

const UI_WORKFLOW = JSON.stringify({
  last_node_id: 5,
  nodes: [
    { id: "1", type: "CheckpointLoaderSimple", widgets_values: { ckpt_name: "sd_xl.safetensors" } },
    { id: 2, type: "LoraLoader", widgets_values: ["detail.safetensors", 0.8, 1] },
    { id: "3", type: "VAEDecode", widgets_values: [] },
    { id: "4", type: "Note", widgets_values: { text: "front-end only" } },
    { id: "5", type: "Group>1", widgets_values: null },
    { id: "6", type: 42 },
    { id: "7" },
    { id: "8", type: "UpscaleModelLoader", widgets_values: ["4x.pt"] },
    { id: "9", type: "VAELoader", widgets_values: ["orphan.safetensors"] },
    { id: "10", type: "KSampler", widgets_values: [123, "fixed", 4, 7, true, 0.5] },
    { id: "11", type: "CLIPTextEncode", inputs: { text: "prompt" }, widgets_values: ["prompt"] },
    { id: "12", type: "LoraLoader", widgets_values: ["detail.safetensors"] },
  ],
  links: [[1, 1, 0, 3, 0, "MODEL"]],
  definitions: { subgraphs: [{ id: "s1" }, { id: "s2" }] },
});

const API_WORKFLOW = JSON.stringify({
  "a1": { class_type: "CheckpointLoaderSimple", inputs: { ckpt_name: "sd_xl.safetensors", extra: { deep: [1, "two", null, true] } } },
  "b2": { class_type: "LoraLoader", inputs: { lora_name: "detail.safetensors", strength: 1.5, zeta: 1, alpha: 2 } },
  "c3": { class_type: "WANImageToVideo", inputs: { positive: ["b2", 0], clip_name: "clip_vit.safetensors" } },
});

const VIDEO_WORKFLOW = JSON.stringify({
  nodes: [
    { id: "1", type: "WANTextEncoding", widgets_values: ["hello"] },
    { id: "2", type: "CreateVideo", widgets_values: { fps: 16 } },
    { id: "3", type: "LoadImage", widgets_values: ["in.png"] },
  ],
});

const cases = [];
const push = (caseObj) => cases.push(caseObj);

// --- parse ---
push({ id: "parse-ui", kind: "parse", text: UI_WORKFLOW });
push({ id: "parse-api", kind: "parse", text: API_WORKFLOW });
push({ id: "parse-bom", kind: "parse", text: "\uFEFF" + UI_WORKFLOW });
push({ id: "parse-broken", kind: "parse", text: "{not json" });
push({ id: "parse-empty-nodes", kind: "parse", text: JSON.stringify({ nodes: [{ id: 1 }] }) });
push({ id: "parse-not-workflow", kind: "parse", text: JSON.stringify({ foo: 1 }) });
push({ id: "parse-array", kind: "parse", text: "[1,2,3]" });
push({ id: "parse-api-mixed", kind: "parse", text: JSON.stringify({ "a1": { class_type: "X", inputs: {} }, "b2": { class_type: "Y" } }) });
push({ id: "parse-ui-widgets-null", kind: "parse", text: JSON.stringify({ nodes: [{ id: 1, type: "T", widgets_values: undefined }] }) });
push({ id: "parse-subgraph-only", kind: "parse", text: JSON.stringify({ nodes: [{ id: "s", type: "Subgraph>1", widgets_values: [] }], definitions: { subgraphs: [1, 2, 3] } }) });

// --- analyze ---
push({
  id: "analyze-ui-runtime", kind: "analyze", text: UI_WORKFLOW,
  options: {
    name: "Cool 风格 Workflow", sourceKind: "file", sourceLabel: "C:\\wf\\cool.json",
    models: MODELS, availableNodeClasses: ["CheckpointLoaderSimple", "LoraLoader", "VAEDecode", "Note", "UpscaleModelLoader", "KSampler", "CLIPTextEncode", "VAELoader"],
    runtimeChecked: true, civitaiModelId: null, civitaiVersionId: null,
    originalFileName: "cool.json", sourceUrl: null, archiveEntry: null,
  },
});
push({
  id: "analyze-ui-unchecked", kind: "analyze", text: UI_WORKFLOW,
  options: { name: "No runtime", sourceKind: "url", sourceLabel: "https://example.test/w", models: [], runtimeChecked: false },
});
push({
  id: "analyze-api", kind: "analyze", text: API_WORKFLOW,
  options: { name: "API graph", sourceKind: "civitai", sourceLabel: "civitai/55", models: MODELS, availableNodeClasses: null, runtimeChecked: false, civitaiModelId: 55, civitaiVersionId: 66, originalFileName: "", sourceUrl: "https://civitai.com/api/download/models/66", archiveEntry: null },
});
push({
  id: "analyze-video", kind: "analyze", text: VIDEO_WORKFLOW,
  options: { name: "Wan video", sourceKind: "archive", sourceLabel: "bundle.zip", models: MODELS, availableNodeClasses: ["LoadImage"], runtimeChecked: true, archiveEntry: "inner/video.json" },
});
push({ id: "analyze-broken", kind: "analyze", text: "nope", options: { name: "bad", sourceKind: "url", sourceLabel: "", models: [] } });
push({ id: "analyze-empty-nodes", kind: "analyze", text: JSON.stringify({ nodes: [] }), options: { name: "empty", sourceKind: "url", sourceLabel: "", models: [] } });
push({
  id: "analyze-availability-partial", kind: "analyze", text: API_WORKFLOW,
  options: { name: "Partial set", sourceKind: "file", sourceLabel: "x", models: MODELS, availableNodeClasses: ["CheckpointLoaderSimple"], runtimeChecked: true },
});

// --- sanitize ---
for (const [index, name] of [
  "  Hello   World  ",
  'bad<>:"/\\|?*chars',
  "...leading.dots",
  "trailing.  .",
  "a".repeat(150),
  "ctrl\u0001\u001f chars",
  "日本語 ワークフロー★",
  "   ",
  "*.json",
  "normal-name",
].entries()) {
  push({ id: `sanitize-${index}`, kind: "sanitize", name });
}

// --- url safety ---
for (const [index, raw] of [
  "  https://civitai.com/models/123/w  ",
  "http://example.test/a",
  "file:///C:/wf.json",
  "https://localhost/w",
  "https://127.0.0.1:8188/w",
  "https://10.1.2.3/w",
  "https://192.168.0.5/w",
  "https://172.16.0.1/w",
  "https://172.32.0.1/w",
  "https://[::1]/x",
  "https://[fd00::1]/x",
  "https://host.local/w",
  "https://user:pw@example.com/w",
  "not a url",
  "https://8.8.8.8/w",
  "HTTP://Example.COM/Path",
  "ftp://example.test/x",
  "https://example.com/a/b?c=1#frag",
].entries()) {
  push({ id: `url-${index}`, kind: "urlSafety", raw });
}

// --- basename / strip_json / pathInside ---
for (const [index, raw] of [
  "C:\\work\\sub\\a.JSON", "/x/y/", "z", "C:\\x/", "a\\b/c.json", "", "C:\\", "C:", "C:a", "x/", "///",
].entries()) {
  push({ id: `basename-${index}`, kind: "basename", raw });
}
for (const [index, raw] of ["x.json.json", "UP.ZIP", "noext", "x.Json", "json", "a.JSON", "x.zip"].entries()) {
  push({ id: `strip-${index}`, kind: "stripJson", raw });
}
const WF_DIR = "C:\\ComfyUI\\user\\default\\workflows";
for (const [index, [filePath, workflowsDir]] of [
  [`${WF_DIR}\\a.json`, WF_DIR],
  [`${WF_DIR}\\sub\\deep\\a.json`, WF_DIR],
  [`${WF_DIR.toUpperCase()}\\A.json`, WF_DIR],
  [`${WF_DIR}\\..\\models\\a.json`, WF_DIR],
  ["C:\\ComfyUI\\user\\default\\models\\a.json", WF_DIR],
  ["C:\\ComfyUI\\user\\default\\workflows2\\a.json", WF_DIR],
  ["/srv/wf/a.json", "/srv/wf"],
  ["/srv/wf2/a.json", "/srv/wf"],
].entries()) {
  push({ id: `inside-${index}`, kind: "pathInside", filePath, workflowsDir });
}

// --- crc32 ---
for (const [index, data] of [
  Buffer.from("123456789"), Buffer.alloc(0), Buffer.from([0, 255, 128, 1]),
].entries()) {
  push({ id: `crc-${index}`, kind: "crc32", dataBase64: b64(data) });
}

// --- archive inspect / read ---
for (const [name, buffer] of Object.entries(ZIPS)) {
  push({ id: `inspect-${name}`, kind: "archiveInspect", zipBase64: b64(buffer) });
}
push({ id: "inspect-truncated", kind: "archiveInspect", zipBase64: b64(TRUNCATED_ZIP) });
for (const [index, [zip, entryPath]] of [
  ["arc-ok", "good.json"],
  ["arc-ok", "inner/api.json"],
  ["arc-ok", "preview.png"],
  ["arc-ok", "missing.json"],
  ["arc-badcrc", "bad.json"],
  ["arc-method14", "zip64.json"],
  ["arc-ratio", "huge.json"],
].entries()) {
  push({ id: `read-${index}`, kind: "archiveRead", zipBase64: b64(ZIPS[zip]), entryPath });
}

// --- ledger ---
push({
  id: "ledger-mixed", kind: "ledgerParse", fileContent: JSON.stringify([
    { id: "a", workflowName: "A", sourceKind: "civitai", sourceLabel: "lab", sourceUrl: "  ", civitaiModelId: 12, civitaiVersionId: 13, originalFileName: "", fileName: "a.json", filePath: "C:\\wf\\a.json", folder: "C:\\wf", importedAt: "2026-01-01T00:00:00.000Z", format: "api", compatibility: "compatible", missingNodeCount: 2, missingModelCount: 1, archiveEntry: "e.json" },
    { id: "", workflowName: "", fileName: "e.json", filePath: "C:\\wf\\e.json", folder: "C:\\wf", importedAt: "x", sourceKind: "weird", compatibility: "bogus", format: "nope", missingNodeCount: "7", missingModelCount: null },
    { id: 7, workflowName: "skip numeric", fileName: "f.json", filePath: "C:\\x", folder: "C:", importedAt: "x" },
    null,
    "string",
    { workflowName: "missing fields" },
  ]),
});
push({ id: "ledger-nonarray", kind: "ledgerParse", fileContent: '{"a":1}' });
push({ id: "ledger-garbage", kind: "ledgerParse", fileContent: "not json{" });
push({ id: "ledger-empty", kind: "ledgerParse", fileContent: "" });

// --- civitai categories ---
for (const [index, input] of [
  { name: "cinematic inpaint fix", tags: [] },
  { name: "4x UltraSharp upscale", tags: ["ESRGAN"] },
  { name: "img2img relight pack", tags: [] },
  { name: "animatediff motion module", tags: ["wan"] },
  { name: "runway style video", tags: [] },
  { name: "text2image portrait lora", tags: [], fileNames: ["flux.safetensors"] },
  { name: "plain scheduler graph", tags: ["util"] },
  { name: "outpaint + super resolution + motion + runway + img2img + lora stack", tags: [], baseModel: "SDXL 1.0", versionName: "v2 animatediff" },
].entries()) {
  push({ id: `cat-${index}`, kind: "categories", name: input.name, tags: input.tags ?? [], baseModel: input.baseModel ?? "", versionName: input.versionName ?? null, fileNames: input.fileNames ?? [] });
}

// --- civitai mapping ---
const CIVITAI_RAW_FULL = {
  id: 55,
  name: "  Cool Workflow  ",
  type: "model",
  nsfw: true,
  tags: ["sdxl", 42, "video", null, "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q"],
  creator: { username: "  maker  ", name: "Maker" },
  modelVersions: [
    {
      id: 100,
      name: "",
      baseModel: "SDXL 1.0",
      publishedAt: "2026-01-01T00:00:00.000Z",
      description: "<p>hi</p>",
      images: [
        { url: "https://image.civitai.com/x/one.png", width: 512, height: 512 },
        { url: "https://image.civitai.com/x/two.png", width: 10, height: 10 },
        { url: "not-an-url", width: 512, height: 512 },
        { url: "https://image.civitai.com/x/three.png" },
        { url: "https://image.civitai.com/x/4.png", width: 400, height: 300 },
        { url: "https://image.civitai.com/x/5.png", width: 400, height: 300 },
        { url: "https://image.civitai.com/x/6.png", width: 400, height: 300 },
        { url: "https://image.civitai.com/x/7.png", width: 400, height: 300 },
        { url: "https://image.civitai.com/x/8.png", width: 400, height: 300 },
        { url: "https://image.civitai.com/x/9.png", width: 400, height: 300 },
      ],
      files: [
        { fileId: 1, name: "wf.JSON", type: "Model", sizeKB: 12.4, hashes: { CRC32: "x" }, downloadUrl: "https://civitai.com/api/download/models/100", secondaryDownloadUrl: null },
        { fileId: 2, name: "weights.safetensors", type: "Model", sizeKB: 90000, hashes: { SHA256: "ABCDEF" }, downloadUrl: "https://civitai.com/api/download/models/100?type=Models" },
      ],
      stats: { downloads: "12.5e3", thumbsUp: null, thumbsDown: 3 },
    },
    {
      id: 101,
      name: "v2",
      baseModel: "SD 1.5",
      images: [],
      files: [{ fileId: 3, name: "pack.zip", sizeKB: 2000, hashes: {}, downloadUrl: "" }],
    },
  ],
};
push({ id: "map-full", kind: "mapWorkflow", raw: CIVITAI_RAW_FULL });
push({ id: "map-no-versions", kind: "mapWorkflow", raw: { id: 56, name: "empty", modelVersions: [] } });
push({ id: "map-bad-type", kind: "mapWorkflow", raw: { id: 57, name: "ckpt", type: "Models", modelVersions: [{ id: 1, files: [{ name: "a.json" }] }] } });
push({ id: "map-string-id", kind: "mapWorkflow", raw: { id: "58", name: "x", modelVersions: [{ id: 1, files: [{ name: "a.json" }] }] } });
push({ id: "map-no-files", kind: "mapWorkflow", raw: { id: 59, name: "x", modelVersions: [{ id: 5, files: [] }] } });
push({ id: "map-no-creator", kind: "mapWorkflow", raw: { id: "", name: "", modelVersions: [{ id: 7, files: [{ name: "a.zip", downloadUrl: "https://dl.test/a.zip" }] }] } });
push({ id: "map-versions-cap", kind: "mapWorkflow", raw: { id: 61, name: "many", modelVersions: Array.from({ length: 25 }, (_, i) => ({ id: 1000 + i, files: [{ name: `w${i}.json`, downloadUrl: `https://dl.test/w${i}` }] })) } });
push({ id: "map-unsplash", kind: "mapWorkflow", raw: { id: 62, name: "only weights", type: "Workflow", creator: { name: "Display" }, modelVersions: [{ id: 9, name: "v", baseModel: "Flux.1 D", files: [{ name: "m.safetensors", type: "Model", sizeKB: 10, downloadUrl: "https://dl.test/m.safetensors" }], images: [{ url: "https://img.test/a.jpg", width: 800, height: 600 }], stats: { downloads: true, thumbsUp: "7" } }] } });

// ---------------------------------------------------------------------------
// run the Rust dump
// ---------------------------------------------------------------------------
const fixturePath = path.join(TMP, "fixtures.json");
const dumpPath = path.join(TMP, "rust-dump.jsonl");
fs.writeFileSync(fixturePath, JSON.stringify({ cases }));
const tauriDir = path.join(repoRoot, "src-tauri");
const cargo = spawnSync(
  "cargo",
  ["test", "--lib", "dump_differential_cases", "--", "--ignored", "--quiet"],
  {
    cwd: tauriDir,
    encoding: "utf8",
    env: { ...process.env, KIREA_WORKFLOW_FIXTURES: fixturePath, KIREA_WORKFLOW_DUMP: dumpPath },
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
  dump.set(entry.id, entry.out);
}

// ---------------------------------------------------------------------------
// Node-side expectations + deep compare
// ---------------------------------------------------------------------------
const failures = [];
function jsonSafe(value) {
  return JSON.parse(JSON.stringify(value ?? null));
}
function stripIsDirectory(inspection) {
  const drop = (entry) => {
    const { isDirectory, ...rest } = entry;
    return rest;
  };
  return {
    entries: inspection.entries.map(drop),
    jsonEntries: inspection.jsonEntries.map(drop),
    warnings: inspection.warnings,
  };
}
function expectedFor(caseObj) {
  switch (caseObj.kind) {
    case "parse":
      try {
        const parsed = importer.parseWorkflowJson(caseObj.text);
        return {
          ok: {
            format: parsed.format,
            subgraphCount: parsed.subgraphCount,
            nodes: parsed.nodes.map((n) => ({
              id: n.id,
              classType: n.classType,
              inputs: Object.entries(n.inputs),
              widgetValues: n.widgetValues,
            })),
          },
        };
      } catch (error) {
        return { error: error.message };
      }
    case "analyze": {
      const options = jsonSafe(caseObj.options);
      if (Array.isArray(caseObj.options.availableNodeClasses)) {
        options.availableNodeClasses = new Set(caseObj.options.availableNodeClasses);
      } else {
        options.availableNodeClasses = null;
      }
      try {
        return { report: importer.analyzeWorkflowText(caseObj.text, options) };
      } catch (error) {
        return { error: error.message };
      }
    }
    case "sanitize":
      return importer.sanitizeWorkflowFileBase(caseObj.name);
    case "urlSafety":
      try {
        const url = importer.assertSafeWorkflowUrl(caseObj.raw);
        return {
          ok: true,
          protocol: url.protocol.replace(/:$/, ""),
          hostname: url.hostname || null,
          pathname: url.pathname,
        };
      } catch (error) {
        return { error: error.message };
      }
    case "basename":
      return path.basename(caseObj.raw);
    case "stripJson": {
      // strip_json_ci mirror: trailing ".json" removed case-insensitively.
      const match = caseObj.raw.match(/^(.*?)\.json$/i);
      return match ? match[1] : caseObj.raw;
    }
    case "pathInside":
      return importer.isPathInsideWorkflowsDir(caseObj.filePath, caseObj.workflowsDir);
    case "crc32":
      return archive.crc32(Buffer.from(caseObj.dataBase64, "base64"));
    case "archiveInspect":
      try {
        return { ok: stripIsDirectory(archive.inspectWorkflowArchive(Buffer.from(caseObj.zipBase64, "base64"))) };
      } catch (error) {
        return { error: error.message };
      }
    case "archiveRead": {
      const buffer = Buffer.from(caseObj.zipBase64, "base64");
      let inspection;
      try {
        inspection = archive.inspectWorkflowArchive(buffer);
      } catch (error) {
        return { error: error.message };
      }
      const entry = inspection.entries.find((item) => item.path === caseObj.entryPath);
      if (!entry) return { missingEntry: caseObj.entryPath };
      try {
        return { text: archive.readWorkflowArchiveJson(buffer, entry) };
      } catch (error) {
        return { error: error.message };
      }
    }
    case "ledgerParse": {
      const temp = path.join(TMP, `ledger-node-${caseObj.id}.json`);
      fs.writeFileSync(temp, caseObj.fileContent);
      const records = new ledger.WorkflowImportLedger(temp).list();
      fs.unlinkSync(temp);
      return records;
    }
    case "categories":
      return civitai.detectWorkflowCategories({
        name: caseObj.name,
        tags: caseObj.tags,
        baseModel: caseObj.baseModel,
        versionName: caseObj.versionName,
        fileNames: caseObj.fileNames,
      });
    case "mapWorkflow":
      return { summary: civitai.mapCivitaiWorkflow(caseObj.raw) };
    default:
      throw new Error(`unhandled kind ${caseObj.kind}`);
  }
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
      failures.push(`${caseId} @${at}: array length ${expected.length} vs ${actual.length} (${describe(expected)} vs ${describe(actual)})`);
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

for (const caseObj of cases) {
  if (!dump.has(caseObj.id)) {
    failures.push(`${caseObj.id}: missing from Rust dump`);
    continue;
  }
  let expected;
  try {
    expected = expectedFor(caseObj);
  } catch (error) {
    failures.push(`${caseObj.id}: TS side threw unexpectedly: ${error.message}`);
    continue;
  }
  compare(caseObj.id, "$", jsonSafe(expected), dump.get(caseObj.id));
}

fs.rmSync(TMP, { recursive: true, force: true });

const byKind = {};
for (const caseObj of cases) byKind[caseObj.kind] = (byKind[caseObj.kind] ?? 0) + 1;
console.log(`workflow differential: ${cases.length} cases (${Object.entries(byKind).map(([k, n]) => `${k}:${n}`).join(", ")})`);
if (failures.length > 0) {
  console.error(`FAILURES (${failures.length}):`);
  for (const failure of failures) console.error("  - " + failure);
  process.exit(1);
}
console.log("workflow differential gate PASS: Rust mirrors match the TypeScript source of truth.");
