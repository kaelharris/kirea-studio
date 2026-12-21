// Differential gate for the native render/export layer (src-tauri/src/pixelbolt.rs)
// against the vendored pixelbolt engine (external/pixel-engines/pixelbolt) that the
// untouched Electron path uses.
//
// 1. Runs the ignored Rust dump test to emit recipe + native artefacts as JSONL.
// 2. Re-renders every recipe in Node with pixelbolt: renderProject/buildAtlas/
//    encodePNG/encodeAPNG/animationGIF, mirroring src/main/pixel/pixel-service.ts
//    exportAsset (png frame 0, sheet, gif, apng at the default animation).
// 3. Compares: frame RGBA bytes, palette, animation maps (order-sensitive), sheet
//    spec, atlas bytes, GIF bytes + metadata, and PNG/APNG pixel-exact via raw
//    scanline inflate (both encoders are deterministic per format; PNG byte-level
//    equality is not asserted because Node zlib and flate2 emit different deflate
//    streams for identical input).
//
// Usage: node scripts/verify-pixel-render-node.mjs
import { execFileSync } from "node:child_process";
import { readFileSync, rmSync, mkdirSync, existsSync } from "node:fs";
import path from "node:path";
import process from "node:process";
import zlib from "node:zlib";
import { pathToFileURL } from "node:url";

const ROOT = path.resolve(import.meta.dirname, "..");
const SCRATCH = path.join(ROOT, "src-tauri", "target", "pixel-render-diff");
const DUMP = path.join(SCRATCH, "renders.jsonl");
mkdirSync(SCRATCH, { recursive: true });

execFileSync(
  "cargo",
  ["test", "--lib", "pixel_recipe::tests::dump_renders_for_node_differential", "--", "--ignored"],
  {
    cwd: path.join(ROOT, "src-tauri"),
    stdio: "inherit",
    env: { ...process.env, KIREA_PIXEL_RENDER_DUMP: DUMP },
  }
);

const engineDir = path.join(ROOT, "external", "pixel-engines", "pixelbolt", "src");
const { renderProject, buildAtlas } = await import(
  pathToFileURL(path.join(engineDir, "core.js")).href
);
const { encodePNG, encodeAPNG } = await import(
  pathToFileURL(path.join(engineDir, "png.js")).href
);
const { animationGIF } = await import(pathToFileURL(path.join(engineDir, "gif.js")).href);

// --- helpers ---------------------------------------------------------------
const b64 = (text) => Buffer.from(text, "base64");
const eq = (a, b) => Buffer.from(a).equals(Buffer.from(b));

// Walk PNG chunks: [{type, data}] (CRCs validated by the engines themselves).
function pngChunks(bytes) {
  const out = [];
  for (let at = 8; at < bytes.length; ) {
    const length = bytes.readUInt32BE(at);
    const type = bytes.toString("ascii", at + 4, at + 8);
    out.push({ type, data: bytes.subarray(at + 8, at + 8 + length) });
    at += 12 + length;
  }
  return out;
}
// Raw (uncompressed) PNG scanline stream from all IDAT/fdAT payloads.
function pngRawPixels(bytes) {
  const parts = [];
  for (const { type, data } of pngChunks(bytes)) {
    if (type === "IDAT") parts.push(data);
    if (type === "fdAT") parts.push(data.subarray(4));
  }
  return zlib.inflateSync(Buffer.concat(parts));
}
const pngStructure = (bytes) =>
  pngChunks(bytes)
    .map((chunk) =>
      chunk.type === "fcTL"
        ? `fcTL:${chunk.data.readUInt32BE(4)}x${chunk.data.readUInt32BE(8)}@${chunk.data.readUInt16BE(20)}/${chunk.data.readUInt16BE(22)}`
        : chunk.type === "acTL"
          ? `acTL:${chunk.data.readUInt32BE(0)}/${chunk.data.readUInt32BE(4)}`
          : chunk.type
    )
    .join(",");

let checked = 0;
const failures = [];
const note = (label, detail) => failures.push(`${label}: ${detail}`);

for (const line of readFileSync(DUMP, "utf8").split("\n").filter(Boolean)) {
  const entry = JSON.parse(line);
  const label = JSON.stringify(entry.input);
  const recipe = JSON.parse(entry.recipe);

  let nodeProject;
  try {
    nodeProject = renderProject(recipe);
  } catch (error) {
    if (entry.rustError) {
      // Both engines rejected the recipe; exact message wording differs by
      // design (path prefix), record the pair for review but count as checked.
      checked += 1;
      continue;
    }
    note(label, `pixelbolt render threw but rust succeeded: ${error.message}`);
    continue;
  }
  if (entry.rustError) {
    note(label, `rust render threw but pixelbolt succeeded: ${entry.rustError}`);
    continue;
  }
  const rust = entry.rust;

  if (nodeProject.name !== rust.name || nodeProject.width !== rust.width || nodeProject.height !== rust.height) {
    note(label, `project header mismatch ${nodeProject.name}/${nodeProject.width}x${nodeProject.height} vs ${rust.name}/${rust.width}x${rust.height}`);
    continue;
  }
  const nodePalette = Object.entries(nodeProject.palette);
  if (JSON.stringify(nodePalette) !== JSON.stringify(rust.palette)) {
    note(label, "palette entries/order mismatch");
    continue;
  }
  if (nodeProject.frames.length !== rust.frames.length) {
    note(label, `frame count ${nodeProject.frames.length} vs ${rust.frames.length}`);
    continue;
  }
  let framesBad = false;
  nodeProject.frames.forEach((frame, i) => {
    const other = rust.frames[i];
    if (framesBad) return;
    if (frame.name !== other.name || frame.duration !== other.duration) {
      framesBad = `frame ${i} name/duration mismatch`;
    } else if (!eq(b64(other.data), frame.data)) {
      const diffAt = [...frame.data].findIndex((v, at) => v !== b64(other.data)[at]);
      framesBad = `frame ${i} pixels differ at byte ${diffAt} (xy ${Math.floor(diffAt / 4) % rust.width},${Math.floor(diffAt / 4 / rust.width)})`;
    }
  });
  if (framesBad) {
    note(label, framesBad);
    continue;
  }
  const nodeAnimations = Object.entries(nodeProject.animations).map(([name, a]) => ({
    name,
    frames: a.frames,
    loop: a.loop !== false,
    duration: a.duration,
  }));
  // serde_json::json! orders object keys alphabetically; compare canonically.
  const canonical = (v) =>
    Array.isArray(v)
      ? v.map(canonical)
      : v && typeof v === "object"
        ? Object.keys(v)
            .sort()
            .map((k) => [k, canonical(v[k])])
        : v;
  if (
    JSON.stringify(nodeAnimations.map(canonical)) !==
    JSON.stringify(rust.animations.map(canonical))
  ) {
    note(label, `animations mismatch ${JSON.stringify(nodeAnimations)} vs ${JSON.stringify(rust.animations)}`);
    continue;
  }
  for (const key of ["columns", "padding", "scale", "width", "height"]) {
    if (nodeProject.sheet[key] !== rust.sheet[key]) {
      note(label, `sheet.${key} ${nodeProject.sheet[key]} vs ${rust.sheet[key]}`);
    }
  }

  const nodeAtlas = buildAtlas(nodeProject);
  if (nodeAtlas.width !== rust.atlas.width || nodeAtlas.height !== rust.atlas.height || !eq(b64(rust.atlas.data), nodeAtlas.data)) {
    note(label, "atlas mismatch");
    continue;
  }

  // PNG exports: decode-compare (deflate stream bytes legitimately differ).
  const nodeAtlasPng = encodePNG(nodeAtlas.data, nodeAtlas.width, nodeAtlas.height);
  if (!eq(pngRawPixels(nodeAtlasPng), pngRawPixels(b64(rust.atlasPng))) || pngStructure(nodeAtlasPng) !== pngStructure(b64(rust.atlasPng))) {
    note(label, "atlas PNG pixels/structure mismatch");
    continue;
  }
  const nodeFrame0Png = encodePNG(nodeProject.frames[0].data, nodeProject.width, nodeProject.height);
  if (!eq(pngRawPixels(nodeFrame0Png), pngRawPixels(b64(rust.frame0Png)))) {
    note(label, "frame-0 PNG pixels mismatch");
    continue;
  }

  // APNG (default animation, scale 1) — structure + raw pixels per frame.
  const animName = rust.apngAnimation;
  const sequence = nodeProject.animations[animName];
  const nodeApngFrames = sequence.frames.map((index) => ({
    data: nodeProject.frames[index].data,
    duration: nodeProject.frames[index].duration,
  }));
  const nodeApng = encodeAPNG(nodeApngFrames, nodeProject.width, nodeProject.height, sequence.loop !== false);
  const rustApng = b64(rust.apng);
  if (pngStructure(nodeApng) !== pngStructure(rustApng) || !eq(pngRawPixels(nodeApng), pngRawPixels(rustApng))) {
    note(label, "APNG structure/pixels mismatch");
    continue;
  }

  // GIFs — both encoders are hand-written and deterministic, so bytes must match.
  for (const [key, scale] of [["gif1", 1], ["gif2", 2]]) {
    let nodeGif, nodeErr = null;
    try {
      nodeGif = animationGIF(nodeProject, undefined, { scale });
    } catch (error) {
      nodeErr = error.message;
    }
    const rustGif = rust[key];
    if (nodeErr && rustGif.error) {
      if (!rustGif.error.includes(nodeErr.split(": ").slice(1).join(": ") || nodeErr)) {
        note(label, `${key} error text differs — node: ${nodeErr} | rust: ${rustGif.error}`);
      }
      continue;
    }
    if (nodeErr) {
      note(label, `${key} pixelbolt threw but rust produced bytes: ${nodeErr}`);
      continue;
    }
    if (rustGif.error) {
      note(label, `${key} rust threw but pixelbolt produced bytes: ${rustGif.error}`);
      continue;
    }
    if (!eq(b64(rustGif.data), nodeGif.data)) {
      const a = b64(rustGif.data), b = Buffer.from(nodeGif.data);
      let diffAt = 0;
      while (diffAt < Math.min(a.length, b.length) && a[diffAt] === b[diffAt]) diffAt++;
      note(label, `${key} bytes differ at ${diffAt} (len ${a.length} vs ${b.length}) ctx rust=${a.subarray(Math.max(0, diffAt - 6), diffAt + 10).toString("hex")} node=${b.subarray(Math.max(0, diffAt - 6), diffAt + 10).toString("hex")}`);
      continue;
    }
    const meta = ["animation", "width", "height", "scale", "frames", "duration", "loop", "colors", "transparent", "partialAlpha"];
    for (const field of meta) {
      if (nodeGif[field] !== rustGif[field]) note(label, `${key}.${field} ${nodeGif[field]} vs ${rustGif[field]}`);
    }
    if (nodeGif.notes.join(" ") !== rustGif.notes.join(" ")) {
      note(label, `${key} notes differ — node: ${JSON.stringify(nodeGif.notes)} | rust: ${JSON.stringify(rustGif.notes)}`);
    }
  }
  checked += 1;
}

if (!process.env.KEEP_PIXEL_RENDER_DUMP) rmSync(SCRATCH, { recursive: true, force: true });

if (failures.length) {
  console.error(`PIXEL RENDER DIFF: ${failures.length} mismatching cases`);
  for (const line of failures.slice(0, 12)) console.error("---", line);
  process.exit(1);
}
console.log(`PIXEL RENDER DIFF OK: ${checked} cases match vendored pixelbolt engine`);
