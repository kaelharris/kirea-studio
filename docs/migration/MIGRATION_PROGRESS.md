# Migration Progress

**Branch:** `migration/kirea-rust-v2`
**Baseline commit:** `3d336a9` (`chore(brand): update remaining favicon asset`)
**Baseline release:** v1.1.1, published 2026-11-27
**As of:** 2026-12-15

## Phase status

| Phase | Status | Evidence / remaining work |
|---|---|---|
| 0. Repository audit and baseline | Complete | Clean baseline verified; API/dependency/storage/runtime/release inventory recorded; typecheck/build/Vitest pass; packaged Electron startup/memory/CPU sampled. See [Plan](RUST_MIGRATION_PLAN.md) and [Baseline Benchmarks](BASELINE_BENCHMARKS.md). |
| 1. Tauri foundation | In progress | Added isolated Tauri preview configuration, explicit dialog/HTTPS/settings/credential/path permissions, typed native commands, and direct TypeScript helpers. The preview still shows the bridge notice; workspace compatibility for the 200-method `window.kirea` contract, theme/media integrations, and full Tauri UI remain unqualified. |
| 2. Rust persistence and desktop core | Foundational work only | Settings-table and Electron-layout credential adapters have isolated-fixture tests, and Tauri commands resolve the legacy profile path without initializing missing data. No live profile command smoke test, actual Electron credential fixture, database migrations, or full filesystem qualification. Keep scope limited until Phase 1 acceptance. |
| 3. ComfyUI and runtime services | Foundational read-only client slice | Added a bounded, loopback-only Rust `/system_stats` client and Tauri command. The HTTP fixture validates response mapping and size limits; no live ComfyUI instance or inference has been qualified. Runtime lifecycle, WebSocket progress, jobs, downloads, and process ownership remain unimplemented. |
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
- Phase 1 host readiness: Rust and Cargo 1.100.0 are installed and Edge WebView2 runtime versions 158.0.4370.61 and 159.0.4402.55 are present. The Tauri CLI is available as a project-local npm dependency (2.13.1); it is not installed globally on `PATH`.
- Security work remains unimplemented: lexical-only path-root checks, development-origin prefix validation, symlink/junction-safe authorization, secure media serving, and command-level least privilege require focused remediation and tests. These are review targets, not claims of a confirmed exploit.
- The first Tauri slice uses a distinct preview application identifier and disables bundling, so it does not share or migrate the live Electron data directory and cannot replace the existing installation. Only `native_bootstrap` is currently registered; the React renderer still depends on the Electron-provided `window.kirea` API and is not yet a qualified Tauri launch.

## Verification run in Phase 0

- `npm run typecheck` — passed.
- `npm run build` — passed with existing Vite warnings recorded in [Baseline Benchmarks](BASELINE_BENCHMARKS.md).
- `node .\node_modules\vitest\vitest.mjs run` — 70 test files passed, 3 skipped; 663 passed, 11 skipped.
- Packaged Electron UI smoke — Home and all 12 workspace destinations appeared in the accessibility snapshot.
- Packaged Electron process-tree benchmark — five runs; exit code 0 and zero remaining app processes after each.

Phase 0 made no Rust source, Tauri manifest, or dependency changes. The first Phase 1 slice is tracked separately and does not alter Electron runtime behavior or live user data.

## Phase 1 work to date

- Added Tauri 2.13.1 CLI and JavaScript API 2.13.0, plus an isolated Windows preview configuration. Its application identifier is distinct from Electron and bundling is disabled, preventing the preview from sharing or replacing the existing installation or user-data directory.
- Added the initial main window, existing Kirea ICO branding, scoped dialog and HTTPS-command permissions, and a compile-time allowlist for `native_bootstrap` and `open_external_url`.
- Added a Serde command and a TypeScript caller that validates the response with Zod and is invoked non-blockingly at renderer startup only under Tauri. The command reports only application version and compiled platform/architecture; it does not inspect user files or touch persisted data.
- Registered the official Tauri dialog and opener plugins. Added typed directory/image picker helpers and an external URL command that enforces bounded, credential-free HTTPS URLs in Rust; the TypeScript caller validates inputs for clearer UI errors. These helpers are not yet wired to the `window.kirea` compatibility interface; path-opening and media-serving remain unimplemented.
- Added the first SQLite-backed settings service against the existing `settings` table contract. It requires an existing database, verifies integrity, keeps WAL and transaction behavior, merges defaults without dropping unknown JSON keys, validates strict settings patches, and serializes access through one mutex-protected connection. Tests use isolated temporary databases only; this service is not yet attached to the live profile or a Tauri command.
- Added a Windows credential store for the existing Electron `safeStorage` JSON files. It preserves the `secrets/civitai.json` and `secrets/huggingface.json` envelope layout, rejects plaintext/unsupported payloads, bounds input, encrypts/decrypts with current-user DPAPI, keeps decrypted UTF-8 in a zeroizing secret wrapper, validates profile paths against reparse points, and atomically replaces files. Tests use synthetic current-user DPAPI payloads and temporary profiles, including a real directory-junction rejection test. No existing credential files were read; the adapter is not wired to the live profile or Tauri commands.
- Added allowlisted Tauri commands and direct TypeScript helpers for reading/updating settings and setting Civitai/Hugging Face credentials. Commands explicitly resolve `%APPDATA%\\ai-image-studio-desktop`, reject a missing or reparse-point profile, require the existing database, derive default paths from the profile and Windows Pictures folder, and do not create or migrate a database. They are not yet exposed through `window.kirea`; command-level live-profile behavior is unqualified.
- Added allowlisted `open_path`, `pick_native_image`, and `get_file_data_url` commands. Path opening canonicalizes the target against profile, output, downloads, runtime, and model roots, rejects symbolic-link/junction ancestors, and opens only the canonical path. The image picker records only paths selected by the native dialog; that registry is capped at 4096 paths. Media reads require an approved profile root or a registered selection, reject reparse ancestors, stream base64 encoding, and cap in-memory previews at 64 MiB. Isolated tests exercise containment, a real Windows junction, selection authorization, media encoding, and oversized-file rejection.
- Added a Rust ComfyUI system-stats client and `get_comfy_system_stats` command. It accepts only loopback hosts, bounds ports, disables redirects, applies a four-second request timeout, caps response bodies at 1 MiB, and maps ComfyUI's snake_case device payload to a camelCase TypeScript-validated result. Tests use an isolated local HTTP fixture; no real ComfyUI connection, GPU qualification, or inference has been performed. The helper is not wired to `window.kirea`.
- The React renderer has not yet been adapted from `window.kirea`. Its startup requires 17 backend calls, so Tauri shows an explicit bridge-in-progress notice instead of mounting workspace components. This avoids uncaught calls or implying parity; the Electron preload and services remain unchanged.
- Verification: latest `cargo fmt --check`, `cargo test` (32 Rust tests passed, including loopback ComfyUI response mapping, redirect rejection, and body-size rejection), `cargo clippy --all-targets -- -D warnings`, `npm run typecheck`, and `npm run tauri:build -- --debug` passed. Earlier frontend checks passed: `npm run build` and Vitest (71 files passed, 3 skipped; 670 passed, 11 skipped). Windows UI Automation confirmed the preview window title and bridge notice; the app exited cleanly with no remaining child processes.
- The window smoke confirms only the preview and notice render, not workspace UI behavior. No installer, live-profile access, database migration, or feature-parity claim has been made. Continue Phase 1 with the boot-time `window.kirea` contract and native bridge before qualifying the React application inside Tauri.
