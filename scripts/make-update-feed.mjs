// Generates an electron-builder-parity `latest.yml` for the Tauri NSIS
// installer, consumable by src-tauri/src/update_service.rs::parse_latest_yml
// (flat version/path/sha512 + files[] url/sha512/size, base64 sha512 — the
// same encoding electron-builder writes). CI usage and GitHub publication
// are documented in docs/migration/INSTALLER_PACKAGING.md; this script only
// produces the file locally.
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import process from "node:process";

export function buildLatestYml({ filePath, version, baseUrl, releaseDate }) {
  const bytes = readFileSync(filePath);
  const sha512 = createHash("sha512").update(bytes).digest("base64");
  const fileName = path.basename(filePath);
  // GitHub release asset URLs percent-encode spaces; keep the base-url form
  // valid so the joined download URL parses (Tauri setup names contain spaces).
  const assetUrl = baseUrl
    ? `${baseUrl.replace(/\/+$/, "")}/${encodeURIComponent(fileName)}`
    : fileName;
  const date = releaseDate ?? new Date();
  if (Number.isNaN(date.getTime())) throw new Error(`invalid release date: ${releaseDate}`);
  const iso = date.toISOString();
  return [
    `version: ${version}`,
    "files:",
    `  - url: ${assetUrl}`,
    `    sha512: ${sha512}`,
    `    size: ${bytes.length}`,
    `path: ${assetUrl}`,
    `sha512: ${sha512}`,
    `releaseDate: '${iso}'`,
    "",
  ].join("\n");
}

function parseArgs(argv) {
  const out = {};
  for (let i = 0; i < argv.length; i++) {
    const token = argv[i];
    if (token === "--help") out.help = true;
    else if (token.startsWith("--")) out[token.slice(2)] = argv[++i];
    else throw new Error(`unexpected positional argument: ${token}`);
  }
  return out;
}

function main() {
  const args = parseArgs(process.argv.slice(2));
  if (args.help || !args.file) {
    console.error(
      "usage: node scripts/make-update-feed.mjs --file <installer.exe> [--version x.y.z] [--base-url http(s)://host[:port]] [--release-date ISO] [--out latest.yml]"
    );
    process.exit(args.help ? 0 : 1);
  }
  const pkg = JSON.parse(readFileSync(path.resolve(import.meta.dirname, "../package.json"), "utf8"));
  const yml = buildLatestYml({
    filePath: path.resolve(args.file),
    version: args.version ?? pkg.version,
    baseUrl: args.baseUrl,
    releaseDate: args.releaseDate,
  });
  if (args.out) {
    writeFileSync(path.resolve(args.out), yml);
    console.log(`latest.yml written to ${args.out}`);
  } else {
    process.stdout.write(yml);
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(import.meta.filename)) {
  main();
}
