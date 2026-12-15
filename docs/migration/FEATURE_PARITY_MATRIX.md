# Feature Parity Matrix

**Baseline:** Kirea Studio 1.1.1
**Current implementation:** Electron / Node.js
**Target:** Tauri 2 / Rust with the existing React, TypeScript, and Tailwind renderer
**Status convention:** `Baseline inventoried` means current behavior was found in source/docs; it does not mean Rust parity exists.

| Capability | Baseline contract/evidence | Rust status | Qualification required |
|---|---|---|---|
| Desktop shell and startup | `src/main/index.ts`, `src/splash.html`, `src/main/startup`; single-instance lock, splash gate, lifecycle, branding, settings-based theme | In progress: isolated Tauri preview window config only | Window behavior, splash, first paint, theme persistence, lifecycle, frontend launch and uncaught-error checks |
| Native integration | Preload API includes directory/image pickers, open/reveal paths, external URLs, media reads, logs, diagnostics | In progress: native picker, HTTPS opener, settings, credential, approved-root path-open, and scoped image-data commands; paths reject symlink/junction traversal and image reads are streamed with a 64 MiB cap, but helpers are not wired to `window.kirea` | Dialog/filter behavior, clipboard, secure media URLs, path-root parity, media reads, logs, diagnostics, and end-to-end frontend integration |
| Typed frontend boundary | `KireaDesktopApi` has 200 methods; 184 request IPC channels and 14 push-event channels | In progress: one Serde command and validated TypeScript caller | Contract parity, input validation, serialization, event ordering, unsubscribe and cancellation |
| Settings and credentials | SQLite-backed settings; Electron `safeStorage` protects Civitai and Hugging Face credentials on Windows | In progress: Rust settings commands and Electron-layout credential commands use the legacy profile path; persistence modules are tested against isolated fixtures, but commands are not connected to `window.kirea` | Full settings round-trip through the UI, live profile backup, compatibility against copied Electron credential files, and explicit migration/re-entry behavior; no plaintext fallback |
| SQLite persistence | `kirea-studio.db`, WAL, transactions, append-only schema migrations 1–17, repository layer | In progress: settings-table subset only; no schema migration | Copies of representative databases, all migrations/backups, WAL integrity, existing Electron reopen test |
| Image generation | Text-to-image, image-to-image, inpaint/outpaint, upscale/high-res workflows, sampling controls, LoRA stacks, batch and retry/cancel | Not started | Request/graph parity, validation, queue ordering, cancellation, real ComfyUI outputs |
| Progress and recovery | ComfyUI HTTP plus WebSocket previews/progress, job state persistence, history recovery and error classification | Not started | WS disconnect/reconnect, preview fidelity, interrupted-job recovery, terminal-state behavior |
| Workflow templates/import | Versioned ComfyUI graphs, discovery, URL/file/archive analysis, validation, installation, revalidation and removal | Not started | Same supported graph/node contracts, safe archive handling, provenance and compatibility checks |
| Model Vault | Existing-root and `extra_model_paths.yaml` scanning, safetensors headers, architecture classification, duplicates, previews | Not started | Non-destructive scan parity, bounded I/O, classification fixtures, extra paths, large libraries |
| Model catalogs/downloads | Civitai and Hugging Face search/details/compatibility, verified streaming downloads, pause/resume/cancel | Not started | Auth behavior, redirect rules, free-space checks, checksum verification, interrupted/resumed downloads |
| Image Library | SQLite-indexed images/videos, search, tags, favorites, collections, batch operations and history | Not started | Large-library responsiveness, persistence, missing-file handling, batch semantics |
| Image export/provenance | PNG `prompt`, `workflow`, and `kirea_meta`; JPEG/WebP conversion and optional metadata stripping via Sharp | Not started | Pixel/metadata/quality parity and measured export speed before selecting Rust image crates |
| Character Studio | Persistent identity/DNA, references, outfits, tags, dataset validation/export, adapters, training configuration | Not started | Profile/data parity, reference approvals/tags, dataset structure and training preflight |
| Vision and LoRA training | Existing Python/sd-scripts adapter; subprocess job tracking, telemetry, logs, cancellation, adapter validation | Not started | Keep Python pipeline; test real training, cancellation, process ownership, recovery, and produced weights |
| Story Studio | Stories/scenes, cast, scene planning/generation, saved images and story exports | Not started | CRUD/reorder/cast/generation behavior and serialization parity |
| Story Canvas | Layout math, overlays, PNG capture and PDF export currently use Electron rendering | Not started | Rendering dependency replacement must match layout, fonts, overlays, page breaks, and output fidelity |
| Video Studio | Video workflow templates/settings, frame count, model dependencies, generated-video library and export | Not started | Live supported video workflow, preview, output formats, and no meaningful generation regression |
| Pixel Studio | Deterministic CPU Pixelbolt generation, projects/characters/assets/frames/palettes/versions, editing and packaging | Not started | Fixture-by-fixture deterministic output parity, state persistence, timeline behavior, package validation |
| SpriteKiln integration | Separate local `ComfyUI-SpriteKiln` tree and ComfyUI-backed AI jobs; Pixelbolt is separately licensed MIT code | Not started | Keep integration boundaries; qualify AI status/progress/cancel and all existing exports |
| Hardware/resource reporting | GPU/VRAM, memory/disk checks, runtime logs and active job state | Not started | Compare telemetry to OS/GPU sources; rate-limit polling; never preempt active generation/training |
| Runtime modes | External ComfyUI discovery/isolated paths and managed ComfyUI install/download/extract/update | Not started | External installation remains untouched; managed install integrity/resume/recovery and model roots preserved |
| Updates/distribution | electron-updater, GitHub draft release feed, per-user x64 NSIS, Desktop/Start shortcuts, app data retained at uninstall | Not started | Explicit Electron-to-Tauri transition, no parallel install/data loss, signed updater, checksums and rollback |

## Baseline boundary and evidence

The inventory is derived from `src/shared/api.ts`, `src/shared/ipc-channels.ts`, the Electron preload and IPC handler registration, `src/main/` services, `src/main/db/migrations.ts`, the README, architecture/runtime/development docs, and the current packaging/release configuration. Live ComfyUI generation, video generation, Python training, and Pixel Studio export parity have not been performed as part of Phase 0.

Update each row only after behavior has been implemented and qualified. For rows with an external runtime, a mocked test alone is not live qualification. See [Migration Progress](MIGRATION_PROGRESS.md) for phase status and [Baseline Benchmarks](BASELINE_BENCHMARKS.md) for measured evidence.
