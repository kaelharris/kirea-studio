# Electron Retirement Plan — Completed

**Status:** **EXECUTED** — Milestone 00.5 (2026-12-24)  
**Sole desktop backend:** Tauri 2 + Rust (`src-tauri/`, crate/binary `kirea-studio`, identifier `com.kireastudio.desktop`, productName `Kirea Studio`)  
**Rollback checkpoint:** Annotated git tag `pre-electron-retirement` → commit `e56b096` (Milestone 00)

## Backups preserved outside repository

Location: `C:\Users\Harris\Kirea-Backups\pre-electron-retirement-2026-12-24\`

- `kirea-studio.db` — SQLite online backup (`PRAGMA quick_check: ok`, `13,475,840` bytes, `sha256: b55f57faf375a6ba5d862b95c695dc737b7d2368d0a5f87252f4580234d1f0c6`, 36 tables, `721` images, `1,289` jobs, `217` models, `4` settings rows)
- `secrets/` — opaque copy of legacy DPAPI-encrypted provider credential envelopes
- `runtime-manifest.json` — pre-retirement managed ComfyUI runtime manifest
- `Kirea-Studio-Setup-1.1.1-win-x64.exe` (`146,851,467` bytes) and `latest.yml` — Electron v1.1.1 rollback installer

## Pre-removal verification completed

- Built `1.1.1` and `1.1.2` preview NSIS installers (**9.19 MiB** each, down **93.4%** from the `140.0 MiB` Electron installer) with bundled `training/sd_scripts_adapter.py` and `bin/7za.exe`.
- **`scripts/verify-installer-native.mjs`: 23/23 checks passed** (silent install, layout/registry/shortcuts, bundled `sd_scripts_adapter.py` + `bin/7za.exe`, live CDP boot, `/UPDATE /S` upgrade `1.1.1` → `1.1.2`, shortcut target + preference preservation, silent uninstall, legacy `%APPDATA%\ai-image-studio-desktop` survival, zero residue).
- **`scripts/verify-update-native.mjs`: 31/31 checks passed** (real GitHub Releases feed check, `KIREA_DISABLE_UPDATES=1` gate, startup timer seam, loopback `latest.yml` download + SHA-512 verify, tampered-payload discard + integrity error, zero residue).

## What was permanently removed

- `src/main/` (entire Electron main process, preload, IPC handlers, Node DB/Comfy/services)
- `src/splash.html`, `src/shared/ipc-channels.ts`, `tsconfig.main.json`, `electron-builder.yml`, `dist-electron/`, `build/`
- Electron rollback build artifacts removed from workspace `release/` (preserved in external backup above)
- 44 obsolete `src/main`-dependent test files + `tests/helpers/workflow-zip.ts` (22 pure frontend/shared/bridge/Python tests retained alongside Rust `cargo test --lib`)
- 18 obsolete Electron-only / Node-differential / `sharp`-dependent scripts under `scripts/`
- Electron npm packages pruned (**289 packages removed** from `node_modules`): `electron`, `electron-builder`, `electron-updater`, `@electron/rebuild`, `better-sqlite3`, `@types/better-sqlite3`, `sharp`, `ws`, `@types/ws`, `7zip-bin`

## What replaced Electron

- Production Tauri identity flipped from `Kirea Studio Preview` to `Kirea Studio` (`kirea-studio.exe`, `com.kireastudio.desktop`) while continuing to read `%APPDATA%\ai-image-studio-desktop` without data migration or loss.
- `external/bin/7za.exe` bundled as `bin/7za.exe` resource; `src-tauri/src/download_manager.rs::resolve_7za_path()` checks `exe_dir/bin/7za.exe` first.
- Diagnostics API fields renamed from `electronVersion`/`chromeVersion`/`nodeVersion` to `shellVersion`/`webviewVersion`/`backendVersion`.
- `package.json` scripts and `.github/workflows/release.yml` converted to pure Tauri 2 + Rust CI/NSIS/`latest.yml` release pipeline.
- `scripts/verify-release-version.mjs` validates `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `src-tauri/src/civitai.rs`, `site/index.html`, `README.md`, `RELEASE_NOTES.md`, and `CHANGELOG.md`.

## Remaining post-cutover items

- Windows code signing secrets for CI NSIS builds (unsigned releases still verify via SHA-512 in `latest.yml`).
- First real published GitHub Release carrying `latest.yml` (exercised end-to-end via loopback feed + `/UPDATE /S` replay so far).
- Note: the user's pre-existing Electron install under `%LOCALAPPDATA%\Programs\Kirea Studio` was intentionally left untouched during automated verification; installing the new native `Kirea Studio` setup replaces shortcuts cleanly while retaining `%APPDATA%\ai-image-studio-desktop`.
