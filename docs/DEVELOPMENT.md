# Development

Everything you need to run, test, and package Kirea Studio — a standalone **Tauri 2 + Rust** desktop application. For system architecture, read [Architecture](ARCHITECTURE.md).

## Prerequisites

| Requirement | Notes |
|---|---|
| Windows 10/11 x64 | Primary desktop target; renderer is standard React/Vite/Tailwind |
| Node.js 22+ | Node 24/26 tested |
| Rust toolchain (stable MSVC) | Required for Tauri backend builds, `cargo test`, and `cargo clippy` |
| WebView2 Runtime | Preinstalled on Windows 11; silent bootstrapper embedded in NSIS installer |
| A local ComfyUI install | Optional for UI/tests; required for image/video generation |

No Python, CUDA, or model weights are required to build the application. LoRA training uses the local `external/sd-scripts` and `external/sd-scripts-venv` installation when present. `external/bin/7za.exe` is bundled for managed ComfyUI archive extraction.

## Product Scope

Kirea Studio is organized around seven core areas:

- **Create** — text-to-image, image-to-image, inpainting, outpainting, upscaling, high-res fix, and general reference-image workflows
- **Canvas** — storyboards, scene sequences, layouts, and native PNG/PDF export
- **Motion** — local Wan 2.1 / LTX-Video workflows and video library playback
- **Model Hub** — non-destructive local vault, curated catalog, Civitai, and Hugging Face downloads
- **Library** — SQLite-indexed images and videos with search, filtering, favorites, collections, metadata, and batch actions
- **Training** — local SDXL / Illustrious / Pony LoRA training via `sd-scripts` using preserved datasets and adapters
- **System** — ComfyUI runtime controls, storage, performance profiles, provider credentials, updates, and diagnostics

Pixel Studio, Pixelbolt, sprite production, Character Studio (Milestone 00), and Electron (Milestone 00.5) have been retired. Legacy database tables and user files on disk remain preserved.

## Workspace Setup

```powershell
cd ai-image-studio-desktop
npm install
```

> **Windows path note:** If the parent directory path contains `&` (for example `AI & Creative Tools`), `npm run` shims fail under `cmd.exe`. Invoke local CLIs directly from PowerShell:
> - TypeScript: `node .\node_modules\typescript\bin\tsc --noEmit`
> - Vite build: `node .\node_modules\vite\bin\vite.js build`
> - Vitest: `node .\node_modules\vitest\vitest.mjs run`
> - Tauri CLI: `node .\node_modules\@tauri-apps\cli\tauri.js build --bundles nsis`

## Scripts

| Script | What it does |
|---|---|
| `npm run dev` | Starts Vite dev server on port 5173 (injects dev-only CSP allowing `localhost:5173`) |
| `npm run tauri:dev` | Launches Kirea Studio in development mode against Vite |
| `npm run build:renderer` | Builds the renderer into `dist/` with strict production CSP |
| `npm run build` / `npm run pack:win` | Builds the standalone Tauri release executable (`kirea-studio.exe`) |
| `npm run dist:win` | Builds the NSIS installer (`Kirea Studio_<version>_x64-setup.exe`) |
| `npm run typecheck` | Runs `tsc --noEmit` across renderer, shared modules, and tests |
| `npm test` | Runs the Vitest suite (renderer, shared, and bridge contracts) |
| `npm run test:rust` | Runs Rust unit tests (`cargo test --lib`) |
| `npm run verify:release` | Verifies version alignment across `package.json`, `Cargo.toml`, `tauri.conf.json`, `civitai.rs`, site, and release docs |

## Repository Layout

```
src-tauri/
  src/
    lib.rs               Tauri app setup, 156 allowlisted commands, MediaAccessCache, kirea-media Range streaming
    resource_engine.rs   Eco/Adaptive/Performance/Custom profiles, GPU lease scheduler, cache-trim vs full /free reclaim, OOM recovery
    hardware_stats.rs    Cached single-call nvidia-smi + Win32 CPU/RAM/process-tree telemetry
    native_runtime.rs    60 s path cache, --disable-manager-ui, Performance-only --fast, 2-phase TCP+HTTP startup probing + async node count warm
    canvas_export.rs     Offscreen WebView2 PNG/PDF canvas export
    comfy_*.rs           ComfyUI HTTP/WS client (/free + system stats), workflow builder, runtime manager
    library_store.rs     Cached RO SQLite + TTL file-exists cache + SQL pagination + scoped lineage
    model_*.rs           Vault scanning, safetensors classification, previews
    civitai_*.rs         Civitai Hub client and download manager
    hf_*.rs              Hugging Face Hub client and compatibility checks
    download_manager.rs  Verified resumable downloader + bundled bin/7za.exe extraction
    story_store.rs       Stories, scenes, cast, and canvas persistence
    story_planner.rs     Scene-to-generation request planner
    training_store.rs    Dataset/caption CRUD (preserved characters tables) + training job/adapter persistence
    training_manager.rs  sd-scripts adapter runner (UTF-8, repeats, resume --network_weights, checkpoints, Model Hub install)
    update_service.rs    GitHub Releases latest.yml updater with OnceLock regexes
    time_util.rs         Shared UTC timestamp helper
    ordered_map.rs       Insertion-order JSON map for workflow export parity
  build.rs               Tauri AppManifest command list (must match lib.rs + capabilities)
  capabilities/          default.json command permissions (must match lib.rs + build.rs)
src/
  renderer/              React 19 + Tailwind 4 UI (Create, Canvas, Motion, Model Hub, Library, Training, System)
    app/nativeDesktop.ts Full window.kirea Tauri bridge (156 ACL commands)
  shared/                Types, API contract, model-intelligence.ts, motion-presets.ts, training-presets.ts, workflow/model metadata, layout math
external/
  bin/7za.exe            Bundled archive extractor for managed ComfyUI installs
  training/              sd_scripts_adapter.py (UTF-8 enforced)
  sd-scripts/            Local kohya sd-scripts checkout (preserved)
  sd-scripts-venv/       Local Python training environment (preserved)
tests/
  unit/                  Pure renderer, shared, bridge contract, and Python adapter tests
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
node .\node_modules\vitest\vitest.mjs run
node .\node_modules\vite\bin\vite.js build
node scripts/verify-release-version.mjs
```

Whenever adding or removing a Tauri command, keep all three registration sites in sync:
1. `src-tauri/src/lib.rs` (`tauri::generate_handler![...]`)
2. `src-tauri/build.rs` (`AppManifest::commands(&[...])`)
3. `src-tauri/capabilities/default.json` (`allow-<kebab-case>`)

- **Commercial qualification (M09):** `node scripts/verify-commercial-qualification.mjs docs/migration/benchmarks/2026-12-24-m09/commercial-qualification.json` (Wan/LTX weight readiness, realistic multi-epoch LoRA training with `pre_training_unload`, Vault install, trained-adapter inference, `/free` + stop recovery, cleanup).
- **Workspace visual audit (M09):** `node scripts/capture-workspace-screenshots.mjs <output-dir>` (`1440×900` CDP PNG capture across all 7 workspaces plus Light-theme `Create`, waiting for GPU/model hydration and lazy-chunk `h1` settlement).
- **Installer & updater verification (M09):** `node scripts/verify-installer-native.mjs` (20-check silent NSIS install → CDP launch → `/UPDATE /S` upgrade → uninstall cycle) and `node scripts/verify-update-native.mjs` (31-check live feed, disabled gate, startup timer, loopback `latest.yml` SHA-512 verify, tampered-payload discard).
- **Advanced Creation qualification (M07+M08):** `node scripts/verify-advanced-creation.mjs docs/migration/benchmarks/2026-12-24-m07-m08/advanced-creation-qualification.json` (Canvas 2.0 `i2i_illustrious_base` Inpaint + Outpaint live jobs on ComfyUI, Motion 2.0 UI & `validateJob()` diagnostics disclosing missing local Wan/LTX base checkpoints, and live Training 2.0 LoRA run on RTX 4070 Ti SUPER with `pre_training_unload`, vault install, resume, cancel, zero residual Python, and full cleanup).
- **Creative Workspace qualification (M05+M06):** `node scripts/verify-creative-workspace.mjs docs/migration/benchmarks/2026-12-24-m05-m06/creative-workspace-qualification.json` (Canvas 2.0 layered doc save + mask extraction + PNG/PDF exports + Create handoff + full restart persistence, Library 2.0 Smart Collections CRUD + 4 orphaned `2026-12-24` Anima jobs + version lineage + tombstone archive, and live Krea 2 Turbo RTX 4070 Ti SUPER generation after Illustrious model switch).
- **Intelligent Creation multi-arch qualification (M03+M04):** `node scripts/verify-intelligent-creation.mjs docs/migration/benchmarks/2026-12-24-m03-m04/multi-arch-qualification.json` (Create 2.0 + Model Hub 2.0 UI, live `validateJob()` compatibility matrix, download stack health, real generations across Illustrious+LoRA, Anima, Krea 2, and MOSS-Image, full cleanup & `residual=0`).
- **Resource Engine benchmark (RTX 4070 Ti SUPER):** `node scripts/benchmark-resource-engine.mjs docs/migration/benchmarks/2026-12-24-m09/gpu-workloads.json` (lazy start with `tcp_ready_ms`/`api_ready_ms`, cold/warm gen with Adaptive cache-trim verification, Eco switch, cancel, `/free` unload, full stop reclaim, zero DB residue).
- **Shell & Library benchmark:** `node scripts/benchmark-runtimes.mjs tauri 5 docs/migration/benchmarks/2026-12-24-m09/tauri-shell.json`.
- **Current automated test suite:** **`27`** Vitest files (**`274`** tests), **`181`** Rust unit tests (`3` ignored differential dumps), and **`156/156/156`** triple-registered Tauri commands.
- **UI design system:** see [UI System Design — KIREA Atelier](UI_SYSTEM_DESIGN.md) for tokens, workspace standards, lazy hydration, and code-splitting rules.

## Packaging & Release Pipeline

Tagging `v<version>` triggers `.github/workflows/release.yml`, which validates versions, runs TypeScript/Vitest/Rust gates, builds the Tauri NSIS installer, renames it to `Kirea-Studio-Setup-<version>-win-x64.exe`, generates `latest.yml` via `scripts/make-update-feed.mjs`, and creates a draft GitHub Release.

## Local Data

| What | Where |
|---|---|
| Database, logs, caches, secrets | `%APPDATA%\ai-image-studio-desktop` |
| Managed runtime | `%APPDATA%\ai-image-studio-desktop\runtime\comfyui-managed` |
| App-managed models | `%APPDATA%\ai-image-studio-desktop\models` |
| Generated media | `%USERPROFILE%\Pictures\Kirea Studio` (configurable) |

Never drop shipped SQLite tables or delete user data under `%APPDATA%\ai-image-studio-desktop`.
