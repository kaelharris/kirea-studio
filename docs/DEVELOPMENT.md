# Development

Everything you need to run, test, and package Kirea Studio. For system architecture, read [Architecture](ARCHITECTURE.md).

## Prerequisites

| Requirement | Notes |
|---|---|
| Windows 10/11 x64 | Primary desktop target; renderer is standard React/Vite/Tailwind |
| Node.js 22+ | Node 24/26 tested |
| Rust toolchain (stable MSVC) | Required for Tauri backend builds and `cargo test` / `cargo clippy` |
| WebView2 Runtime | Preinstalled on Windows 11; silent bootstrapper embedded in NSIS installer |
| A local ComfyUI install | Optional for UI/tests; required for image/video generation |

No Python, CUDA, or model weights are required to build the application. LoRA training uses the local `external/sd-scripts` and `external/sd-scripts-venv` installation when present.

## Product Scope (Milestone 00 — Foundation Reset)

Kirea Studio is organized around seven core areas:

- **Create** — text-to-image, image-to-image, inpainting, outpainting, upscaling, high-res fix, and general reference-image workflows
- **Canvas** — storyboards, scene sequences, layouts, and native PNG/PDF export
- **Motion** — local Wan 2.1 / LTX-Video workflows and video library playback
- **Model Hub** — non-destructive local vault, curated catalog, Civitai, and Hugging Face downloads
- **Library** — SQLite-indexed images and videos with search, filtering, favorites, collections, metadata, and batch actions
- **Training** — local SDXL / Illustrious / Pony LoRA training via `sd-scripts` using preserved datasets and adapters
- **System** — ComfyUI runtime controls, storage, performance profiles, provider credentials, updates, and diagnostics

Pixel Studio, Pixelbolt, sprite production, and Character Studio were retired in Milestone 00. Legacy database tables and user files on disk remain preserved.

## Workspace Setup

```powershell
cd ai-image-studio-desktop
npm install
```

> **Windows path note:** If the parent directory path contains `&` (for example `AI & Creative Tools`), `npm run` shims fail under `cmd.exe`. Invoke local CLIs directly from PowerShell:
> - TypeScript: `node .\node_modules\typescript\bin\tsc --noEmit`
> - Electron main TS: `node .\node_modules\typescript\bin\tsc -p tsconfig.main.json`
> - Vite build: `node .\node_modules\vite\bin\vite.js build`
> - Vitest: `node .\node_modules\vitest\vitest.mjs run`
> - Tauri CLI: `node .\node_modules\@tauri-apps\cli\tauri.js build --no-bundle`

## Scripts

| Script | What it does |
|---|---|
| `npm run dev` | Starts Vite dev server on port 5173 (injects dev-only CSP allowing `localhost:5173`) |
| `npm run build:renderer` | Builds the renderer into `dist/` with strict production CSP |
| `npm run build:electron` | Compiles the retained Electron fallback main/preload into `dist-electron/` |
| `npm run build` | Builds both renderer and Electron fallback |
| `npm run tauri:dev` | Launches Tauri dev window against Vite |
| `npm run tauri:build` | Builds the Tauri release binary without bundling (`--no-bundle`) |
| `npm run typecheck` | Runs `tsc --noEmit` for both renderer/tests and Electron main |
| `npm test` | Runs the Vitest suite |
| `npm run test:integration` | Runs integration tests (live ComfyUI test is opt-in via `KIREA_E2E_COMFY_PATH`) |
| `npm run rebuild:electron` | Rebuilds `better-sqlite3` for Electron ABI (needed only for the Electron fallback) |
| `npm run dist:win` | Builds the retained Electron NSIS installer |

## Repository Layout

```
src-tauri/
  src/
    lib.rs               Tauri app setup, 130 allowlisted commands, MediaAccessCache, kirea-media Range streaming
    canvas_export.rs     Offscreen WebView2 PNG/PDF canvas export
    comfy_*.rs           ComfyUI HTTP/WS client, workflow builder, runtime manager
    library_store.rs     Image + video library queries and batch operations
    model_*.rs           Vault scanning, safetensors classification, previews
    civitai_*.rs         Civitai Hub client and download manager
    hf_*.rs              Hugging Face Hub client and compatibility checks
    download_manager.rs  Verified resumable downloader + 7za extraction
    story_store.rs       Stories, scenes, cast, and canvas persistence
    story_planner.rs     Scene-to-generation request planner
    training_store.rs    Read-only legacy dataset access + training job/adapter persistence
    training_manager.rs  sd-scripts adapter runner with UTF-8 env enforcement
    update_service.rs    GitHub Releases latest.yml updater with OnceLock regexes
    workflow_*.rs        ComfyUI workflow import, zip inspection, ledger, Civitai browser
    time_util.rs         Shared UTC timestamp helper
    ordered_map.rs       Insertion-order JSON map for workflow export parity
  build.rs               Tauri AppManifest command list (must match lib.rs + capabilities)
  capabilities/          default.json command permissions (must match lib.rs + build.rs)
src/
  renderer/              React 19 + Tailwind 4 UI (Create, Canvas, Motion, Model Hub, Library, Training, System)
    app/nativeDesktop.ts Full window.kirea Tauri compatibility bridge
  shared/                Types, API contract, workflow/model metadata, layout math
  main/                  Retained Electron 45 fallback until cutover (see Electron Retirement Plan)
external/
  training/              sd_scripts_adapter.py (UTF-8 enforced)
  sd-scripts/            Local kohya sd-scripts checkout (preserved)
  sd-scripts-venv/       Local Python training environment (preserved)
tests/
  unit/                  Unit, contract, repository, and bridge tests
  integration/           ComfyUI lifecycle + opt-in live generation test
```

## Verification Gates

Run all relevant gates before committing:

```powershell
# Rust
cargo fmt --manifest-path src-tauri/Cargo.toml --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --lib

# TypeScript & Frontend
node .\node_modules\typescript\bin\tsc --noEmit
node .\node_modules\typescript\bin\tsc -p tsconfig.main.json --noEmit
node .\node_modules\vitest\vitest.mjs run
node .\node_modules\vite\bin\vite.js build
```

Whenever adding or removing a Tauri command, keep all three registration sites in sync:
1. `src-tauri/src/lib.rs` (`tauri::generate_handler![...]`)
2. `src-tauri/build.rs` (`AppManifest::commands(&[...])`)
3. `src-tauri/capabilities/default.json` (`allow-<kebab-case>`)

## Packaging & Benchmarks

- **Tauri NSIS bundle:** See [Installer Packaging](migration/INSTALLER_PACKAGING.md) and [Electron Retirement Plan](migration/ELECTRON_RETIREMENT_PLAN.md).
- **Comparative runtime benchmarks:** Run `scripts/benchmark-runtimes.mjs` against both the release Tauri binary and the Electron build; see [Baseline Benchmarks](migration/BASELINE_BENCHMARKS.md).

## Local Data

| What | Where |
|---|---|
| Database, logs, caches, secrets | `%APPDATA%\ai-image-studio-desktop` |
| Managed runtime | `%APPDATA%\ai-image-studio-desktop\runtime\comfyui-managed` |
| App-managed models | `%APPDATA%\ai-image-studio-desktop\models` |
| Generated media | `%USERPROFILE%\Pictures\Kirea Studio` (configurable) |

Never drop shipped SQLite migrations (`src/main/db/migrations.ts`, versions 1–17) or delete user data under `%APPDATA%\ai-image-studio-desktop`.
