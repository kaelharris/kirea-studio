# Electron Retirement Plan

**Status:** Ready for cutover preparation (Milestone 00 — Foundation Reset, 2026-12-24)  
**Target runtime:** Tauri 2 + Rust (`src-tauri/`) with the existing React 19 / TypeScript / Tailwind 4 renderer  
**Retained fallback until cutover:** Electron 45 (`src/main/`, `electron-builder.yml`, `release/win-unpacked`, `release/Kirea-Studio-Setup-1.1.1-win-x64.exe`)

## Current readiness

Milestone 00 closed the remaining product-surface gaps between the Tauri binary and the Electron fallback:

- **100% of `KireaDesktopApi` methods are bridged** in `src/renderer/app/nativeDesktop.ts` across 130 triple-registered Tauri commands (`src-tauri/src/lib.rs`, `src-tauri/build.rs`, `src-tauri/capabilities/default.json`).
- **Canvas PNG/PDF export is implemented natively** in `src-tauri/src/canvas_export.rs` (WebView2 offscreen render + `CapturePreview` / `PrintToPdf`), removing the last deferred workspace command.
- **Retired areas are removed from both runtimes:** Pixel Studio, Pixelbolt, sprite production, and Character Studio UI/commands/tests/dependencies were removed without dropping legacy SQLite tables or deleting user data.
- **LoRA training, Model Hub (curated/Civitai/Hugging Face), Motion (Video), Canvas/Stories, Create, Library, Workflow Import, Managed Runtime, and Updater** all run natively in Rust/Tauri.
- **Security & reliability hardening:** production CSP strips `localhost:5173`/`ws://localhost:5173` (moved to `devCsp` and Vite dev-only plugin); `kirea-media` uses bounded HTTP `Range` streaming (4 MiB chunk cap, 64 MiB full-read cap) with a TTL-cached root allowlist and persistent read-only SQLite connection; `PYTHONUTF8=1` and `PYTHONIOENCODING=utf-8` fix the `sd_scripts_adapter.py` cp1252 crash; `update_service.rs` hoists compiled regexes into `OnceLock`.
- **Electron remains independently buildable** (`tsc -p tsconfig.main.json --noEmit` green) and rollback artifacts (`release/win-unpacked`, `release/Kirea-Studio-Setup-1.1.1-win-x64.exe`, `release/latest.yml`) are preserved locally.

## Cutover gates (must pass before deleting `src/main/`)

1. **Production release identity flip:**
   - Update `src-tauri/tauri.conf.json` from preview identity (`productName: "Kirea Studio Preview"`, `mainBinaryName: "kirea-studio-tauri-preview"`, `identifier: "com.kaellabsstudio.kirea.rust-preview"`) to production identity (`Kirea Studio`, `kirea-studio`, `com.kireastudio.desktop` or documented successor).
   - Verify on a disposable Windows profile containing an installed Electron v1.1.1 app that fresh install + upgrade cleanly replaces Desktop/Start Menu `.lnk` targets, preserves `%APPDATA%\ai-image-studio-desktop` untouched, and does not leave confusing dual entries without documentation.
2. **Code signing & CI release pipeline:**
   - Configure Windows code signing for the Tauri NSIS installer and executable (or document unsigned release checksum policy).
   - Add a CI workflow step running `tauri build --bundles nsis`, renaming the output `{productName}_{version}_{arch}-setup.exe` (because pinned Tauri 2.13 has no `bundle.artifactName`), running `scripts/make-update-feed.mjs` to generate `latest.yml`, and uploading both artifacts to a draft GitHub Release.
3. **Updater end-to-end proof on real feed:**
   - Publish a signed/checksummed release with `latest.yml` to a staging/prerelease tag and execute one real upgrade (`v1.1.x` → `v1.2.0`) through the in-app updater (beyond the existing loopback seam and `/UPDATE /S` replay).
4. **Live qualification gaps closed:**
   - Verify `deleteModel` on a sacrificial model copy.
   - Verify bundled `7za.exe` resource resolution inside a packaged Tauri install (currently resolves `node_modules/7zip-bin` from exe ancestors in dev layout).
   - Verify multi-GB Hugging Face download completion with SHA-256 verification across restart.
   - Run an extended soak session (zero memory leak / orphaned WebView2 or Python processes).
5. **User-data backup & rollback rehearsal:**
   - Snapshot `%APPDATA%\ai-image-studio-desktop\kirea-studio.db` via SQLite backup API and confirm rollback to Electron 1.1.1 still opens the database cleanly (`PRAGMA quick_check`).

## Removal steps (executed only after cutover gates pass)

1. Remove Electron-only entry points and services:
   - Delete `src/main/` (including `src/main/index.ts`, `preload.ts`, `db/`, `comfy/`, `ipc/`, `characters/`, `training/`, `stories/`, `library/`, `models/`, `downloads/`, `civitai/`, `huggingface/`, `workflows/`, `images/`, `video/`, `update/`).
   - Delete `tsconfig.main.json`, `electron-builder.yml`, `src/splash.html` (if replaced by Tauri splash/window boot).
2. Remove Electron-only npm dependencies:
   - `electron`, `electron-builder`, `electron-updater`, `@electron/rebuild`, `better-sqlite3`, `@types/better-sqlite3`, `sharp`, `ws`, `@types/ws`.
   - Keep `@tauri-apps/api`, `@tauri-apps/plugin-dialog`, `@tauri-apps/cli`, `react`, `react-dom`, `tailwindcss`, `vite`, `vitest`, `typescript`, `zod`, `lucide-react`, `sonner`.
3. Update `package.json` scripts so `start`, `build`, `pack:win`, and `dist:win` invoke Tauri directly; delete `rebuild:electron` and `build:electron`.
4. Migrate or retire Node-only unit/integration tests under `tests/` that import `src/main/**`, keeping pure `src/shared/**`, renderer, bridge-contract, and `cargo test` coverage as the single gate.
5. Delete Electron rollback binaries from `release/` once the first Tauri production release has soaked cleanly.

## Immediate rollback rule

Until step 1 of **Removal steps** completes, follow [ROLLBACK_PLAN.md](ROLLBACK_PLAN.md): close Tauri cleanly and relaunch the packaged Electron 1.1.1 build (`release/win-unpacked/Kirea Studio.exe` or `release/Kirea-Studio-Setup-1.1.1-win-x64.exe`). Never delete or alter `%APPDATA%\ai-image-studio-desktop` or user model/output directories during rollback.
