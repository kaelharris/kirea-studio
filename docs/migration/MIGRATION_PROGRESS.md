# Migration Progress

**Branch:** `migration/kirea-rust-v2`
**Baseline commit:** `3d336a9` (`chore(brand): update remaining favicon asset`)
**Baseline release:** v1.1.1, published 2026-11-27
**As of:** 2026-12-15

## Phase status

| Phase | Status | Evidence / remaining work |
|---|---|---|
| 0. Repository audit and baseline | Complete | Clean baseline verified; API/dependency/storage/runtime/release inventory recorded; typecheck/build/Vitest pass; packaged Electron startup/memory/CPU sampled. See [Plan](RUST_MIGRATION_PLAN.md) and [Baseline Benchmarks](BASELINE_BENCHMARKS.md). |
| 1. Tauri foundation | Partially qualified | The isolated Tauri preview launches the existing Create creative UI through a limited native bridge; runtime status, GPU telemetry, image selection/display and the T2I flow work. The full 200-method `window.kirea` contract, other workspaces, splash/theme parity and complete lifecycle remain unqualified. |
| 2. Rust persistence and desktop core | Foundational, partially live | Native settings and generation commands use the existing profile/database without schema changes; a real job and image were persisted and reloaded. No database migration/backup qualification or full filesystem/credential qualification. Existing Civitai credential decryption still fails with DPAPI and was not changed. |
| 3. ComfyUI and runtime services | External ComfyUI T2I slice qualified | Connected to the existing loopback ComfyUI 0.45.2 installation, read RTX 4070 Ti SUPER telemetry, generated a real image, observed progress and a live preview, cancelled a separate job, and verified output/history after restart. Managed runtime, broader workflows, downloads, process ownership and recovery scenarios remain unimplemented. |
| 4. Creative workspace parity | Not started | Port/qualify every matrix row, including real video/training and deterministic Pixel Studio fixtures. |
| 5. Performance engineering | Not started | Resolve baseline memory variance; repeat matched, visible-startup and steady-state tests; compare matched workloads. |
| 6. Testing and qualification | Targeted slice checks passed | 43 Rust tests, frontend typecheck, 670 frontend tests, Tauri and Electron builds passed; real T2I/cancel/restart smoke checks passed. Full Windows integration, all AI workflows, eight-hour stability, security review, low-resource and recovery scenarios remain. |
| 7. Installer, updater, distribution | Not started | Qualify signed Tauri updater and the Electron-to-Tauri transition; no release authorization has been requested or used. |

## Phase 0 findings

- The nested app directory is the Git repository; the working tree was clean at baseline. The requested migration branch was created from `main`.
- Current tree: React 19, TypeScript, Tailwind 4, Vite 8, Electron 45.3.0, Node.js main/preload services, better-sqlite3, Sharp, WebSocket client, Electron updater, and bundled 7-Zip support.
- Source inventory: 73 main-process TypeScript files, 73 renderer TS/TSX files, 26 shared TypeScript files, 200 frontend API methods, 184 request channels, and 14 push-event channels.
- The database has 17 append-only migrations, not 5 as the current `docs/ARCHITECTURE.md` summary states. Its migration list is corrected to 1–17 in this checkpoint.
- Current test execution passed 663 tests with 11 skipped; the README's test badge/status has been updated to this measured count. The opt-in live ComfyUI inference test was not run.
- Phase 0 did not inspect or modify local user data. The later Create-slice qualification used the existing profile and database in place, added test generation records and new output files, and did not migrate the schema or edit existing settings, image records, models, or credential files. The generated-image default is `%USERPROFILE%\Pictures\Kirea Studio`.
- The existing Electron app, NSIS installer, Electron updater, Python training adapter/sd-scripts, ComfyUI integrations, Pixelbolt, and SpriteKiln must remain independently operational during migration.
- The original release pipeline is tag-triggered and publishes Windows NSIS/update artifacts through electron-builder. The remote v1.1.1 installer hash matches the local asset.
- Phase 1 host readiness: Rust and Cargo 1.100.0 are installed and Edge WebView2 runtime versions 158.0.4370.61 and 159.0.4402.55 are present. The Tauri CLI is available as a project-local npm dependency (2.13.1); it is not installed globally on `PATH`.
- Security work remains incomplete. The native slice has approved-root path checks, reparse-point rejection, bounded media reads and allowlisted commands, but the broader Electron path-containment/development-origin concerns and end-to-end security qualification remain open; these are review targets, not claims of a confirmed exploit.
- The first Tauri slice uses a distinct preview application identifier and disables bundling, so it does not share the Electron application's data directory or replace its installation. The existing profile is accessed explicitly through the legacy layout. Tauri launches the native Create host, but does not yet provide full `window.kirea` parity or qualify the rest of the application.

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
- Registered the official Tauri dialog and opener plugins. Added typed directory/image picker helpers and an external URL command that enforces bounded, credential-free HTTPS URLs in Rust; the TypeScript caller validates inputs for clearer UI errors. Native Create uses the needed image, path and media helpers; the complete legacy API and clipboard/logging/diagnostic contracts are not implemented.
- Added the first SQLite-backed settings service against the existing `settings` table contract. It requires an existing database, verifies integrity, keeps WAL and transaction behavior, merges defaults without dropping unknown JSON keys, validates strict settings patches, and serializes access through one mutex-protected connection. It is now exercised by the native Create host against the existing profile; no schema migration is performed.
- Added a Windows credential store for the existing Electron `safeStorage` JSON files. It preserves the `secrets/civitai.json` and `secrets/huggingface.json` envelope layout, rejects plaintext/unsupported payloads, bounds input, encrypts/decrypts with current-user DPAPI, keeps decrypted UTF-8 in a zeroizing secret wrapper, validates profile paths against reparse points, and atomically replaces files. Tests use synthetic current-user DPAPI payloads and temporary profiles, including a real directory-junction rejection test. Live profile loading exposed an existing Civitai DPAPI decryption failure; only encrypted-envelope presence is reported, and no secret file was changed.
- Added allowlisted Tauri commands and direct TypeScript helpers for reading/updating settings and setting Civitai/Hugging Face credentials. Commands explicitly resolve `%APPDATA%\\ai-image-studio-desktop`, reject a missing or reparse-point profile, require the existing database, derive default paths from the profile and Windows Pictures folder, and do not create or migrate a database. Native Create reads and updates its required settings through the native commands; credential migration/re-entry behavior remains unqualified.
- Added allowlisted `open_path`, `pick_native_image`, and `get_file_data_url` commands. Path opening canonicalizes the target against profile, output, downloads, runtime, and model roots, rejects symbolic-link/junction ancestors, and opens only the canonical path. The image picker records only paths selected by the native dialog; that registry is capped at 4096 paths. Media reads require an approved profile root or a registered selection, reject reparse ancestors, stream base64 encoding, and cap in-memory previews at 64 MiB. Isolated tests exercise containment, a real Windows junction, selection authorization, media encoding, and oversized-file rejection.
- Added a Rust ComfyUI client and native commands for runtime status, supported Create options, prompt submission, progress, previews, cancellation and output persistence. It accepts only loopback hosts, bounds ports, disables redirects, applies request timeouts and caps response bodies. The live connection reported ComfyUI 0.45.2, Python 3.13.12, PyTorch 2.12.1+cu130 and an NVIDIA GeForce RTX 4070 Ti SUPER with 16 GiB VRAM.
- Added a deliberately limited `window.kirea` compatibility bridge for native Create generation/media plus `getRuntimeState`, `testRuntimeConnection`, `startRuntime` and `stopRuntime`; these methods call the Rust ComfyUI probe/runtime commands. Mounted the existing Create creative UI inside Tauri. Unsupported bridge methods reject explicitly; the Electron preload and services remain unchanged. Other creative workspaces and the full 200-method contract are not exposed.
- A real UI generation initially lacked previews because ComfyUI binary frames contain both an outer event code and an inner image-type header. The Rust watcher now validates and decodes that frame structure. Live qualification showed a 512×512 JPEG preview during an active 24-step sample.
- Live qualification generated job `kirea-1797368556463-1` through the Create UI. It completed as a 1152×1152 PNG (`Kirea-kirea-1797368556463-1.png`, 1,504,161 bytes) in `%USERPROFILE%\\Pictures\\Kirea Studio`; the existing `generation_jobs` and `generated_images` tables contain the record and the file exists. After a clean Tauri restart, the image was reloaded and displayed in the Create Studio thread. This is not qualification of the separate Image Library workspace.
- A separate UI cancellation was previously verified as job `kirea-1797367946833-3`, persisted as `CANCELLED` with no output path or image row. The external ComfyUI installation was not modified or stopped by the native app.
- Verification: `cargo test` (43 passed), `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `npm run typecheck`, Vitest (71 files passed, 3 skipped; 670 passed, 11 skipped), `npm run tauri:build -- --debug`, and `npm run build` all passed. Vitest was run directly from the physical project path because invoking its npm shim from the mapped `K:` drive resolved an invalid `K:/K:` root; the first attempt failed for that path reason. Vite emitted existing config/module/chunk-size warnings during successful builds.
- This is a qualified external-runtime T2I slice, not phase acceptance: no full workspace parity, dedicated Library UI, database migration, managed runtime, installer/updater, performance comparison, eight-hour stability run, broad security assessment or release qualification has been completed.
