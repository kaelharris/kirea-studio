# Kirea Studio Rust Migration Plan

**Target:** Kirea Studio 2.0.0 — Rust Edition
**Baseline:** Electron 1.1.1
**Status:** Phase 0 baseline established; implementation has not started.

## Mission and invariants

Move privileged desktop services from Electron/Node.js to Tauri 2 and Rust while keeping the React, TypeScript, Tailwind, visual system, local-first operation, and existing ComfyUI/Python/PyTorch workflows. Electron remains buildable and available until the Rust edition passes release acceptance.

Do not delete or rewrite user models, rewrite ComfyUI or Python training, replace working frontend behavior with placeholders, introduce required cloud services or telemetry, or change the MIT license and third-party obligations. Do not write to a user's existing data from Tauri until compatibility has been proven on verified copies and a rollback path is tested.

## Phase sequence

| Phase | Scope | Exit evidence |
|---|---|---|
| 0. Repository audit and baseline | Record source/API surface, dependencies, storage contracts, release configuration, tests, and packaged Electron measurements. | Required audit documents are present; baseline commands and limitations are reproducible; migration branch is isolated. |
| 1. Tauri foundation | Add a parallel Tauri 2 shell, retain the React renderer and existing `window.kirea` contract, implement least-privilege capabilities, and verify startup/theme/window/media/native integrations without removing Electron. | Tauri build and UI smoke pass; all existing pages render; no uncaught renderer exceptions or visual regressions; Electron still builds. |
| 2. Rust persistence and desktop core | Port command contracts, settings, SQLite access, logging, file dialogs, paths, credentials, and lifecycle. Keep filenames, data locations, migration history, WAL behavior, and serialization stable. | Contract, migration-copy, backup/restore, path-containment, credential, and persistence tests pass; Electron can reopen the validated database copy. |
| 3. ComfyUI/runtime services | Port HTTP/WebSocket client, jobs, workflow compilation/validation, downloads, runtime installation, and Windows process ownership. | External and managed runtime tests pass; real ComfyUI generation and recovery scenarios pass; no externally owned process is stopped. |
| 4. Workspace parity | Port Image Studio, Model Vault, Library, Characters/Training, Stories/Canvas, Video Studio, Pixel Studio, and Workflow Studio independently. Keep Python training and existing model engines intact. | Every row in the parity matrix has behavior-level tests and live/manual evidence; Pixelbolt output matches deterministic fixtures. |
| 5. Performance engineering | Measure process-tree memory/CPU, startup, scanning, library navigation, image exports, and stability using matched profiles and workloads. Optimize only measured bottlenecks. | Repeated same-machine benchmarks report median, p95, and variability; no inference/training/video regression; no unbounded long-session growth. |
| 6. Reliability and security qualification | Add Rust and Windows integration coverage for persistence, filesystem boundaries, downloads, process ownership, cancellation, recovery, and low-resource behavior. | Required automated checks and live/stability scenarios pass; security findings are fixed or explicitly risk-accepted. |
| 7. Installer, updates, and release | Produce signed Tauri update artifacts where credentials/certificates are available, qualify NSIS upgrade and rollback, and document the Electron-to-Tauri transition. | User-data and credential migration, install/upgrade/uninstall, updater, checksum, and rollback tests pass. No release is published without explicit authorization. |

## Contract and architecture constraints

The current frontend contract is `KireaDesktopApi` in `src/shared/api.ts`, with channel names in `src/shared/ipc-channels.ts`, the Electron adapter in `src/main/preload.ts`, validation in `src/main/ipc/schemas.ts`, and handlers under `src/main/ipc/handlers/`. The baseline inventory is 200 typed API methods, 184 request channels, and 14 event channels. Preserve those observable contracts while mapping them to typed Tauri commands/events; avoid a generic, unchecked string-RPC boundary.

The renderer must remain presentation-only. Rust commands must validate inputs, authorize canonical filesystem roots, use loopback-only ComfyUI destinations, emit bounded/cancellable events, and return explicit errors. Tauri capabilities must expose only the plugins and commands actually needed.

The app's current persistence is `%APPDATA%\ai-image-studio-desktop\kirea-studio.db` plus associated settings, credentials, caches, managed runtime, models, characters, and Pixel Studio files. Generated images default to `%USERPROFILE%\Pictures\Kirea Studio`. See [Rollback Plan](ROLLBACK_PLAN.md) and [Feature Parity Matrix](FEATURE_PARITY_MATRIX.md).

## Required implementation cadence

For each behavior: inspect the Electron implementation and tests, state its contract, implement the smallest Rust replacement, add focused contract/parity coverage, compare against Electron, record measured evidence, update the parity matrix, and checkpoint the phase. Do not remove the corresponding Electron path until its replacement is qualified.

The current architecture document is a description of the Electron baseline, not the target architecture. Update it only as each Rust capability is implemented and verified; do not describe intended behavior as shipped behavior.

## Release gate

Kirea Studio 2.0 is not production-ready until 100% of the existing user-facing capabilities and data are qualified; real inference, video, training, and Pixel Studio outputs pass; installer and updater migration work; security and process-ownership checks pass; performance targets are measured; an eight-hour stability run and rollback test pass; and no critical/high-severity regression remains. The targets are listed in [Baseline Benchmarks](BASELINE_BENCHMARKS.md); they are goals, not guaranteed improvements.
