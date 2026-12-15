# Migration Progress

**Branch:** `migration/kirea-rust-v2`
**Baseline commit:** `3d336a9` (`chore(brand): update remaining favicon asset`)
**Baseline release:** v1.1.1, published 2026-11-27
**As of:** 2026-12-15

## Phase status

| Phase | Status | Evidence / remaining work |
|---|---|---|
| 0. Repository audit and baseline | Complete | Clean baseline verified; API/dependency/storage/runtime/release inventory recorded; typecheck/build/Vitest pass; packaged Electron startup/memory/CPU sampled. See [Plan](RUST_MIGRATION_PLAN.md) and [Baseline Benchmarks](BASELINE_BENCHMARKS.md). |
| 1. Tauri foundation | Not started | Add a parallel Tauri shell, capabilities, typed compatibility bridge, window/theme/media/native integration, and production/development configuration. Preserve Electron build. |
| 2. Rust persistence and desktop core | Not started | Preserve and test data contracts, user-data paths, 17 SQLite migrations, credentials, and safe filesystem semantics. |
| 3. ComfyUI and runtime services | Not started | Port and qualify both external and managed runtime modes, WebSocket progress, jobs, downloads, and owned-process lifecycle. |
| 4. Creative workspace parity | Not started | Port/qualify every matrix row, including real video/training and deterministic Pixel Studio fixtures. |
| 5. Performance engineering | Not started | Resolve baseline memory variance; repeat matched, visible-startup and steady-state tests; compare matched workloads. |
| 6. Testing and qualification | Not started | Rust/Windows integration, live AI workflows, eight-hour stability, security review, low-resource and recovery scenarios. |
| 7. Installer, updater, distribution | Not started | Qualify signed Tauri updater and the Electron-to-Tauri transition; no release authorization has been requested or used. |

## Phase 0 findings

- The nested app directory is the Git repository; the working tree was clean at baseline. The requested migration branch was created from `main`.
- Current tree: React 19, TypeScript, Tailwind 4, Vite 8, Electron 45.3.0, Node.js main/preload services, better-sqlite3, Sharp, WebSocket client, Electron updater, and bundled 7-Zip support.
- Source inventory: 73 main-process TypeScript files, 73 renderer TS/TSX files, 26 shared TypeScript files, 200 frontend API methods, 184 request channels, and 14 push-event channels.
- The database has 17 append-only migrations, not 5 as the current `docs/ARCHITECTURE.md` summary states. Its migration list is corrected to 1–17 in this checkpoint.
- Current test execution passed 663 tests with 11 skipped; the README's test badge/status has been updated to this measured count. The opt-in live ComfyUI inference test was not run.
- Local user data exists at `%APPDATA%\ai-image-studio-desktop`; it was not inspected or modified. Generated image default is `%USERPROFILE%\Pictures\Kirea Studio`.
- The existing Electron app, NSIS installer, Electron updater, Python training adapter/sd-scripts, ComfyUI integrations, Pixelbolt, and SpriteKiln must remain independently operational during migration.
- The original release pipeline is tag-triggered and publishes Windows NSIS/update artifacts through electron-builder. The remote v1.1.1 installer hash matches the local asset.
- Phase 1 host readiness: Rust and Cargo 1.100.0 are installed and Edge WebView2 runtime versions 158.0.4370.61 and 159.0.4402.55 are present; the Tauri CLI is not currently on `PATH`.
- Security work remains unimplemented: lexical-only path-root checks, development-origin prefix validation, symlink/junction-safe authorization, secure media serving, and command-level least privilege require focused remediation and tests. These are review targets, not claims of a confirmed exploit.

## Verification run in Phase 0

- `npm run typecheck` — passed.
- `npm run build` — passed with existing Vite warnings recorded in [Baseline Benchmarks](BASELINE_BENCHMARKS.md).
- `node .\node_modules\vitest\vitest.mjs run` — 70 test files passed, 3 skipped; 663 passed, 11 skipped.
- Packaged Electron UI smoke — Home and all 12 workspace destinations appeared in the accessibility snapshot.
- Packaged Electron process-tree benchmark — five runs; exit code 0 and zero remaining app processes after each.

No Rust source, Tauri manifest, dependency, installer, or user-data migration has been added in Phase 0.
