# Architecture

Kirea Studio is a standalone local-first Windows desktop AI creative studio built solely on **Tauri 2 + Rust** (`src-tauri/`, identifier `com.kireastudio.desktop`, binary `kirea-studio.exe`) with a **React 19 + TypeScript + Tailwind 4** renderer (`src/renderer/`). Electron was permanently retired in Milestone 00.5; see [Electron Retirement Plan](migration/ELECTRON_RETIREMENT_PLAN.md).

## Design constraints

- **Local only.** Inference runs in a local ComfyUI process on loopback (`127.0.0.1` / `localhost` / `::1`). No hosted backend, no account, no telemetry.
- **Non-destructive.** Existing ComfyUI installs, model directories, datasets, and legacy SQLite tables are preserved and never overwritten or dropped.
- **Resource intelligence.** On-demand hidden ComfyUI startup (auto-started on 1-click Generate from Standby in `native_generation.rs` whenever a valid local install path exists) with 2-phase TCP+HTTP probing (`tcp_ready_ms` / `api_ready_ms`) and background `/object_info` warming, 60 s path discovery caching, `--disable-manager-ui` and Performance-only `--fast`, centralized GPU workload lease scheduling (`resource_engine.rs`), Eco/Adaptive/Performance/Custom profiles, dynamic `--reserve-vram` sizing, Adaptive cache-only trim (`free_memory(false, true)`) on same-model elevated host RAM pressure, idle `/free` unloading, safe single-retry OOM recovery, bounded HTTP `Range` media streaming, cached SQLite connections + TTL file-existence cache, and 60-card paginated Library rendering.
- **Model intelligence (M03+M04).** Single shared intelligence module (`src/shared/model-intelligence.ts`) providing architecture capability profiles, split-pipeline dependency checking (`anima`, `krea2`, `moss_image` incl. community fine-tunes, `z_image`), hardware VRAM fit estimation linked to Resource Engine profiles, strict LoRA/base compatibility counts, preset summaries, and unified `canUseModelInCreate()` handoff rules. Rust `workflow_graph.rs::validate_generation_request()` mirrors these dependency checks with non-blocking warnings so manual overrides and custom paths remain runnable.
- **Lightweight Atelier renderer.** Route-level `React.lazy` code splitting (`CreatePage` eager; secondary workspaces and `ImagePreviewModal` split), boot-critical hydration (`listImages({ limit: 60 })`), lazy once-per-slice data loading, visibility-aware hardware polling (30 s idle / 5 s active), `React.memo` + `content-visibility: auto` media cards in both Library and Model Hub (`VaultModelCard`), and `decoding="async"`.
- **One typed boundary.** The renderer has no direct filesystem, database, or network access; every call goes through `window.kirea` (`src/renderer/app/nativeDesktop.ts`), backed by 156 ACL-gated Tauri commands.

## Process model

```mermaid
flowchart LR
  subgraph Renderer["Renderer — React 19 + Tailwind 4 (WebView2)"]
    UI["Create · Canvas · Motion · Model Hub · Library · Training · System"]
    Bridge["window.kirea (nativeDesktop.ts)"]
  end
  subgraph Rust["Tauri 2 / Rust backend (src-tauri)"]
    ACL["156 ACL-gated commands<br/>lib.rs · build.rs · capabilities"]
    Res["Resource Engine<br/>Eco/Adaptive/Performance/Custom<br/>GPU lease · /free · OOM retry"]
    Media["kirea-media protocol<br/>MediaAccessCache · 4 MiB Range chunks"]
    Services["ComfyUI · Vault · Downloads · Hub<br/>Library · Stories · Canvas Export · Training · Updater"]
    DB[("SQLite · WAL<br/>kirea-studio.db")]
  end
  UI --> Bridge --> ACL
  UI -->|"img / video Range"| Media
  ACL --> Services --> DB
  Services -->|"loopback only"| Engine["ComfyUI (127.0.0.1:8188)"]
  Services -->|"PYTHONUTF8=1"| Train["sd_scripts_adapter.py"]
```

## Core workspaces

1. **Create** — model-aware Creative and Advanced modes with Atelier Model Intelligence strip (preset summary, `+ Recipe tags`, dependency readiness, VRAM fit + 1-click `Switch to Eco`), txt2img, img2img, inpaint, outpaint, upscale, hires-fix, multi-LoRA stacking with compatibility enforcement, reference-image workflows with inline denoise, and live WebSocket step previews.
2. **Canvas** — story sequences, scenes, cast assignments, panel layouts, overlays, and native offscreen WebView2 PNG/PDF export (`src-tauri/src/canvas_export.rs`).
3. **Motion** — model-aware Wan 2.1 / LTX-Video t2v and i2v workflows (`src/shared/motion-presets.ts`) with parameterized `video.fps`, Wan `motionShift`, and LTX I2V `conditioningStrength` in `workflow_graph.rs`, Library + Disk start-frame picker (single start frame via `LTXVImgToVideo`), camera presets, manual sampler/scheduler/FPS overrides, playback speed & `-1f/+1f` frame step, and readiness checks linking to Model Hub.
4. **Model Hub** — non-destructive local vault (safetensors header classification, duplicates, previews, 60-card paginated `VaultModelCard`, readiness filter, VRAM fit & compatible LoRA/base counts), curated catalog, Civitai Hub, and Hugging Face Hub with verified resumable downloads and 1-click `Use in Create` handoff from Vault, Civitai Details, and completed Downloads.
5. **Library** — SQLite-indexed images and videos (`generated_images`, `generated_videos`) with Smart Collections, custom views, version lineage, asset recovery/relinking, tombstone archival, search, filtering, favorites, collections, metadata inspection, and batch export/delete/collection operations.
6. **Training** — complete local SDXL / Illustrious / Pony LoRA production workspace (`src/shared/training-presets.ts`, `training_manager.rs`, `training_store.rs`, `external/training/sd_scripts_adapter.py`) with dataset creation/captioning (auto-seeded from Library prompts + bulk edit), hardware-aware presets (`8 / 12 / 16 / 24 GB`, defaulting to `bf16` with `.fp16` warnings), `pre_training_unload` VRAM reclamation, live loss/EMA telemetry & UTF-8 logs, checkpoint management, `--network_weights` resume/recovery, and 1-click atomic install to `<models_root>/loras/kirea_trained/` with Model Hub rescan and Create handoff.
7. **System** — Consolidated 5-section settings (`Runtime & Engine`, `Resource & Defaults`, `Storage & Paths`, `Providers & Keys`, `Updates & Diagnostics`) for ComfyUI runtime controls (external/managed), hardware/VRAM telemetry, storage paths, performance profiles, DPAPI-encrypted provider credentials, updater (`latest.yml`), and diagnostics.

Retired in Milestone 00: **Pixel Studio**, **Pixelbolt**, sprite production, and **Character Studio**. Existing SQLite tables (migrations 1–17) and user assets on disk are preserved without schema drops.

## Security & media boundary

| Layer | Enforcement |
|---|---|
| Production CSP | `src-tauri/tauri.conf.json` `csp` and built `dist/index.html` prohibit `localhost:5173`/`ws://localhost:5173`; dev origins live exclusively in `devCsp` and Vite's dev-only `kirea-dev-csp` plugin. |
| Command ACL | Every Tauri command must be registered identically in `src-tauri/src/lib.rs`, `src-tauri/build.rs`, and `src-tauri/capabilities/default.json` (**156** commands). |
| Path containment | Approved roots, canonicalization, and Windows reparse-point/junction ancestor checks guard file reads, writes, opens, and deletions. |
| `kirea-media` streaming | `MediaAccessCache` caches approved roots (10s TTL, invalidated on `update_settings`) and holds a persistent lazy read-only SQLite connection for `generated_images` fallback. Full reads are capped at 64 MiB (`413` above); HTTP `Range` requests return `206 Partial Content` capped at 4 MiB chunks (`416` on invalid ranges). |
| Credentials | Windows DPAPI + Chromium `os_crypt` AES-256-GCM decryption opens legacy Electron `safeStorage` envelopes (`secrets/civitai.json`, `secrets/huggingface.json`) read-only without exposing secrets to the renderer. |
| External URLs | Credential-free `https:` only (bounded length, SSRF checks on workflow URLs blocking loopback/RFC1918/link-local/ULA). |
| Training subprocess | `training_manager.rs` and `external/training/sd_scripts_adapter.py` enforce `PYTHONUTF8=1` and `PYTHONIOENCODING=utf-8` with `encoding="utf-8", errors="replace"` so non-ASCII sd-scripts output cannot terminate the reader thread. |
| Canvas export & studio | Offscreen WebView2 window locked to `about:blank` via `on_navigation` guard, HTML-escaped template rendering, and sanitized colors before PNG/PDF capture. Canvas 2.0 (`src-tauri/src/canvas_studio.rs`) persists layered docs atomically under `%APPDATA%\ai-image-studio-desktop\canvas-studio\` (`docs/*.json`, external `masks/*.png`, auto-pruned `handoffs/*.png`) with zero SQLite schema migrations. |
| Metadata safety | `library_store.rs` appends a JSONL tombstone record to `%APPDATA%\ai-image-studio-desktop\logs\deleted-metadata-archive.jsonl` before every `DELETE FROM generated_images` and provides non-destructive relinking (`relink_image_file`) and orphaned completed-job restoration (`list_recoverable_jobs` / `restore_image_from_job`). |
| Heavy-model Resource Engine | `resource_engine.rs` detects heavy offload models (e.g. Krea 2 ~17.1 GB on 16 GB VRAM) and proactively runs `FullUnload("heavy_model_switch")` before switching even under `Adaptive`, emits friendly graph-node phase heartbeats and `/queue` presence checks in `native_generation.rs`, unloads on heavy-model cancel, and runs `post_workload_trim_if_needed` after completion. |

## Persistence

Both prior Electron builds and current Tauri 2 builds share `%APPDATA%\ai-image-studio-desktop\kirea-studio.db` in WAL mode with append-only schema versions 1–17 (preserved untouched; legacy tables retained read-only):

| Version | Name | Scope |
|---:|---|---|
| 1 | `initial_schema` | Generations, models, settings, collections, saved prompts, downloads |
| 2 | `model_metadata_and_lora_recipes` | Model metadata, discovery records, favourites, LoRA recipes |
| 3 | `character_profiles` | Legacy dataset/profile tables (preserved read-only for Training & Canvas) |
| 4–5 | `story_studio_and_canvas`, `canvas_overlays` | Stories, scenes, canvas layouts, overlays, exports |
| 6–9 | `pixel_*` | Legacy retired tables (preserved untouched on disk; unused by app) |
| 10 | `generated_videos` | Generated video records |
| 11 | `image_operation_lineage` | Parent-image links and image operation history |
| 12 | `model_discovery_source_metadata` | Additional source metadata for discovered models |
| 13–16 | `character_*` | Legacy DNA/tag columns (preserved untouched) |
| 17 | `generation_job_startup_interrupted` | Startup-interrupted generation job state |

## Related docs

- [Development](DEVELOPMENT.md)
- [UI System Design — KIREA Atelier](UI_SYSTEM_DESIGN.md)
- [Runtime Compatibility](RUNTIME_COMPATIBILITY.md)
- [Installer Packaging](migration/INSTALLER_PACKAGING.md)
- [Electron Retirement Plan](migration/ELECTRON_RETIREMENT_PLAN.md)
- [Baseline Benchmarks](migration/BASELINE_BENCHMARKS.md)
- [Migration Progress](migration/MIGRATION_PROGRESS.md)
- [M09 Commercial Qualification](migration/M09_COMMERCIAL_QUALIFICATION.md)
