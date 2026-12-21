// Differential gate for the native pixel recipe builder (src-tauri/src/pixel_recipe.rs)
// against the untouched Electron source of truth (src/shared/pixel-recipe.ts).
//
// 1. Transpiles the TS builder with the repo-pinned TypeScript compiler
//    (this install has no standalone esbuild; npx shims also break on the
//    spaces + & workspace path, so the compiler API is invoked directly).
// 2. Runs the ignored Rust dump test to emit a recipe matrix as JSONL.
// 3. Rebuilds every case in Node and deep-compares (object keys canonicalised,
//    arrays order-sensitive), plus insertion-order checks for user-visible key
//    sequences (top-level fields, animation maps — first key is the default).
//
// Usage: node scripts/verify-pixel-recipes-node.mjs
import { createRequire } from "node:module";
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync, rmSync, mkdirSync } from "node:fs";
import path from "node:path";
import process from "node:process";
import { pathToFileURL } from "node:url";

const ROOT = path.resolve(import.meta.dirname, "..");
const SCRATCH = path.join(ROOT, "src-tauri", "target", "pixel-recipe-diff");
const DUMP = path.join(SCRATCH, "recipes.jsonl");
const BUNDLE = path.join(SCRATCH, "pixel-recipe.mjs");

mkdirSync(SCRATCH, { recursive: true });

const require_ = createRequire(import.meta.url);
const typescript = require_(path.join(ROOT, "node_modules", "typescript", "lib", "typescript.js"));
for (const file of ["pixel-types.ts", "pixel-recipe.ts"]) {
  const source = readFileSync(path.join(ROOT, "src", "shared", file), "utf8");
  const transpiled = typescript.transpileModule(source, {
    compilerOptions: { target: "es2022", module: "ESNext", verbatimModuleSyntax: true },
  }).outputText.replace(/(["'])\.\/pixel-types\1/g, '"./pixel-types.mjs"');
  writeFileSync(path.join(SCRATCH, file.replace(/\.ts$/, ".mjs")), transpiled);
}

execFileSync(
  "cargo",
  [
    "test",
    "--lib",
    "pixel_recipe::tests::dump_recipes_for_node_differential",
    "--",
    "--ignored",
  ],
  {
    cwd: path.join(ROOT, "src-tauri"),
    stdio: "inherit",
    env: { ...process.env, KIREA_PIXEL_DUMP: DUMP },
  }
);

const { buildPixelRecipe } = await import(pathToFileURL(BUNDLE).href);

const canonical = (value) => {
  if (Array.isArray(value)) return value.map(canonical);
  if (value && typeof value === "object") {
    return Object.keys(value)
      .sort()
      .map((key) => [key, canonical(value[key])]);
  }
  return value;
};

let checked = 0;
const failures = [];

for (const line of readFileSync(DUMP, "utf8").split("\n").filter(Boolean)) {
  const entry = JSON.parse(line);
  const input = {
    kind: entry.input.kind,
    name: "Differential Case",
    width: entry.input.width,
    height: entry.input.height,
    paletteId: entry.input.paletteId,
    seed: entry.input.seed,
    direction: entry.input.direction ?? undefined,
  };
  const expected = JSON.stringify(canonical(buildPixelRecipe(input)));
  const actual = JSON.stringify(canonical(JSON.parse(entry.json)));
  if (expected !== actual) {
    failures.push({ label: JSON.stringify(entry.input), expected, actual });
    continue;
  }
  // Key insertion order is user-visible for the animation map (first key is
  // the default clip) and for the recipe itself.
  const tsRecipe = buildPixelRecipe(input);
  const rustRecipe = JSON.parse(entry.json);
  const topExpected = Object.keys(tsRecipe);
  const topActual = Object.keys(rustRecipe);
  if (JSON.stringify(topExpected) !== JSON.stringify(topActual)) {
    failures.push({
      label: `top-level key order for ${JSON.stringify(entry.input)}`,
      expected: topExpected.join(","),
      actual: topActual.join(","),
    });
  }
  if (tsRecipe.animations && rustRecipe.animations) {
    const animExpected = Object.keys(tsRecipe.animations);
    const animActual = Object.keys(rustRecipe.animations);
    if (JSON.stringify(animExpected) !== JSON.stringify(animActual)) {
      failures.push({
        label: `animation key order for ${JSON.stringify(entry.input)}`,
        expected: animExpected.join(","),
        actual: animActual.join(","),
      });
    }
    for (const name of animExpected) {
      const frameKeysExpected = Object.keys(tsRecipe.animations[name]);
      const frameKeysActual = Object.keys(rustRecipe.animations[name]);
      if (JSON.stringify(frameKeysExpected) !== JSON.stringify(frameKeysActual)) {
        failures.push({
          label: `animation ${name} key order for ${JSON.stringify(entry.input)}`,
          expected: frameKeysExpected.join(","),
          actual: frameKeysActual.join(","),
        });
      }
    }
  }
  checked += 1;
}

rmSync(SCRATCH, { recursive: true, force: true });

if (failures.length) {
  console.error(`PIXEL RECIPE DIFF: ${failures.length} mismatching cases`);
  for (const failure of failures.slice(0, 5)) {
    console.error("---", failure.label);
    console.error("node:", String(failure.expected).slice(0, 400));
    console.error("rust:", String(failure.actual).slice(0, 400));
  }
  process.exit(1);
}
console.log(`PIXEL RECIPE DIFF OK: ${checked} cases match Electron pixel-recipe.ts`);
