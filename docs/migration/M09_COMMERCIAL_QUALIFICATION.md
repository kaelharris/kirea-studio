# Milestone 09 — Flagship Design & Commercial Qualification Report

**Date:** 2026-12-24
**Branch:** `migration/kirea-rust-v2`
**Release Candidate:** Kirea Studio **v1.1.1** (Tauri 2 + Rust standalone, `com.kireastudio.desktop`)
**Binary:** `src-tauri/target/release/kirea-studio.exe` (`29,578,752` bytes / `28.21 MiB`)
**NSIS Installer:** `release/Kirea-Studio-Setup-1.1.1-win-x64.exe` (`9,909,405` bytes / `9.45 MiB`)
**Update Feed:** `release/latest.yml` (`sha512: geGiM2hZNE4wfPL8AzlBcCTbQlOMBmOQgkaWIzqlHvBatAvVosCGBnJB8QmSZrkKMUBHufJqc5b23eUNZFF2PA==`)
**Test Machine:** Windows 11 Pro `10.0.26200`, NVIDIA RTX 4070 Ti SUPER (`16,376 MiB` VRAM), 32 GB RAM (`31,849 MiB` visible), 16 logical CPUs

> Feature development was frozen for Milestone 09. All work focused on Apple-inspired Atelier polish, interaction reduction across all seven workspaces, commercial GPU qualification, security/data integrity audits, backup verification, installer/upgrade/updater verification, and final benchmarks.

---

## 1. Visual Refinement — Before & After Screenshots

All screenshots were captured at `1440×900` against the real release binary (`kirea-studio.exe`) via `scripts/capture-workspace-screenshots.mjs`.

| Workspace | Before | After | Key Visual Refinements |
|---|---|---|---|
| **Create (Dark)** | [before/01-create.png](benchmarks/2026-12-24-m09/screenshots/before/01-create.png) | [after/01-create.png](benchmarks/2026-12-24-m09/screenshots/after/01-create.png) | Unified `.atelier-segmented` `Creative / Advanced` control, removed redundant offline banner over top-bar `Start Engine`, calm hairline geometry |
| **Create (Light)** | [before/01-create-light.png](benchmarks/2026-12-24-m09/screenshots/before/01-create-light.png) | [after/01-create-light.png](benchmarks/2026-12-24-m09/screenshots/after/01-create-light.png) | Warm-Paper Atelier contrast parity, quiet segmented controls, consistent focus/press tokens |
| **Canvas** | [before/02-canvas.png](benchmarks/2026-12-24-m09/screenshots/before/02-canvas.png) | [after/02-canvas.png](benchmarks/2026-12-24-m09/screenshots/after/02-canvas.png) | Unified `.atelier-segmented` tab bar (`Layer Studio / Storyboard / Projects & Scenes`), single-key tool shortcuts |
| **Motion** | [before/03-motion.png](benchmarks/2026-12-24-m09/screenshots/before/03-motion.png) | [after/03-motion.png](benchmarks/2026-12-24-m09/screenshots/after/03-motion.png) | Unified `.atelier-segmented`, direct `Start & Generate video` CTA from Standby, calmer preset & camera layout |
| **Library** | [before/04-library.png](benchmarks/2026-12-24-m09/screenshots/before/04-library.png) | [after/04-library.png](benchmarks/2026-12-24-m09/screenshots/after/04-library.png) | Collapsed vertical filter bloat into a sleek 2-row horizontal toolbar (`~140 px` reclaimed above the fold), hover `Open in Canvas`, `Animate in Motion` |
| **Model Hub** | [before/05-models.png](benchmarks/2026-12-24-m09/screenshots/before/05-models.png) | [after/05-models.png](benchmarks/2026-12-24-m09/screenshots/after/05-models.png) | Unified `.atelier-segmented` tabs, tightened `VaultModelCard` (`aspect-[4/5]`, truncated title, capped chips) so `Use Model` stays cleanly visible above the fold |
| **Training** | [before/06-training.png](benchmarks/2026-12-24-m09/screenshots/before/06-training.png) | [after/06-training.png](benchmarks/2026-12-24-m09/screenshots/after/06-training.png) | Unified `.atelier-segmented` tabs, inline `Configure & Train →` progression, auto-preflight on enter |
| **System** | [before/07-system.png](benchmarks/2026-12-24-m09/screenshots/before/07-system.png) | [after/07-system.png](benchmarks/2026-12-24-m09/screenshots/after/07-system.png) | Consolidated **7 → 5** clean sections, softened active card border (`border-accent/60 bg-accent-soft/5`), fixed `Managed Location` wrapping, removed stale `Cancelled 0%` progress bar |

> Note on baseline capture: `before/01-create.png` and `before/02-canvas.png` were captured before `capture-workspace-screenshots.mjs` waited for GPU hydration and lazy-chunk `h1` settlement; `after/` captures wait for full GPU/model hydration and matching `h1` text.

---

## 2. UX Audit & Measured Interaction Reductions

All motion updates use subtle, compositor-only Atelier curves (`--ease-out: cubic-bezier(0.23, 1, 0.32, 1)`, `--ease-in-out: cubic-bezier(0.77, 0, 0.175, 1)`), subtle `active:scale-[0.97]` button feedback, calm `ConfirmDialog` typography, and zero-animation `Ctrl+1..Ctrl+7` workspace switching.

| User Journey | Before (Steps / Clicks) | After (Steps / Clicks) | Reduction | How Achieved |
|---|---:|---:|---:|---|
| Generate first image from **Standby** | **3 steps** (toggle/click Start Engine → wait → click Generate) | **1 click** | **−67%** | `native_generation.rs::submit_job` auto-starts configured local ComfyUI install whenever a valid install path exists |
| Generate first video from **Standby** | **3–4 steps** (start engine → pick/bake camera preset → generate) | **1 click** | **−67% to −75%** | `VideoStudioPage.tsx` enables `Start & Generate video` from Standby and auto-applies the active camera preset on generate (manual `Bake` kept optional) |
| Animate a **Library** image in **Motion** | **5 steps** (download/locate path → switch to Motion → switch to I2V → open picker → select image) | **1 click** (`Animate in Motion` / lightbox `Animate`) | **−80%** | `App.tsx::handleSendToMotion` passes `pendingMotionStartFrame` directly into Motion I2V mode with the image preloaded |
| Open a **Library** card in **Canvas** | **3 steps** (open inspector/lightbox → click Canvas handoff) | **1 click** (hover quick action) | **−67%** | Added hover `Open in Canvas` button directly on `MediaCard` |
| Switch between the **7 workspaces** | **1 mouse move + click** across rail | **1 chord** (`Ctrl+1` .. `Ctrl+7`) | Keyboard-native | Zero-animation global shortcut handler guarded against interactive inputs and open dialogs; hints added to sidebar tooltips |
| Switch **Canvas** tools & save | **1 toolbar click per tool switch + Save click** | **Single key** (`V`, `B`, `E`, `O`) / `Ctrl+S` | Keyboard-native | Added guarded hotkeys in `CanvasStudioWorkspace.tsx` |
| Navigate **System** settings | **7 fragmented tabs** (`Runtime`, `Performance`, `Storage`, `Civitai`, `Hugging Face`, `Updates`, `Diagnostics`) | **5 consolidated sections** (`Runtime & Engine`, `Resource & Defaults`, `Storage & Paths`, `Providers & Keys`, `Updates & Diagnostics`) | **−29% nav items** | Merged Civitai + Hugging Face into `Providers & Keys` and About + Diagnostics into `Updates & Diagnostics` |
| Start **Training** preflight & install finished LoRA | **4–5 steps** (Dataset → tab switch → click Run Preflight → wait → Checkpoints tab → Install → Create) | **2 clicks** (`Configure & Train →` auto-runs preflight; `Install & Use in Create` on completion card) | **−50% to −60%** | Auto-runs preflight when entering `Configure & Train` with ≥2 approved images; added 1-click `Install & Use in Create` in `Monitor & Logs` |
| Filter **Library** grid above the fold | Stacked vertical dropdowns (~140 px extra height) | Compact 2-row horizontal toolbar (`grid-cols-2 md:grid-cols-3 lg:grid-cols-5`) | **~140 px saved** | More artwork visible immediately without scrolling |

---

## 3. Commercial GPU Qualification (RTX 4070 Ti SUPER)

Harness: `scripts/verify-commercial-qualification.mjs`
Raw evidence: [commercial-qualification.json](benchmarks/2026-12-24-m09/commercial-qualification.json) (`errors: []`)

| Capability | Result | Evidence |
|---|---|---|
| **Wan 2.1 1.3B T2V (`t2v_wan21_1_3b`)** | **`BLOCKED_MISSING_WEIGHTS`** | Local ComfyUI has all required nodes (`EmptyHunyuanLatentVideo`, `CreateVideo`, `SaveVideo`) and HF endpoints returned HTTP 200 (`wan2.1_t2v_1.3B_fp16`: `2,706.8 MiB`, `umt5_xxl_fp8_e4m3fn_scaled`: `6,423.9 MiB`, `wan_2.1_vae`: `242.1 MiB`). Host Hugging Face throughput measured **`0.54 MiB/s` single-stream** and **`0.65 MiB/s` across 8×4 MiB parallel streams** (~6.6 h for 15.06 GiB). Partial `156.16 MiB` `wan_2.1_vae.safetensors` download was cancelled and deleted cleanly. |
| **LTX-Video 2B T2V (`t2v_ltx_2b`)** | **`BLOCKED_MISSING_WEIGHTS`** | Required nodes (`EmptyLTXVLatentVideo`, `LTXVConditioning`) and `t5xxl_fp16.safetensors` exist locally; base checkpoint `ltx-video-2b-v0.9.5` (`6,047.0 MiB`) blocked by the same `0.54–0.65 MiB/s` HF download cap. |
| **LTX-Video 2B I2V (`i2v_ltx_2b`)** | **`BLOCKED_MISSING_WEIGHTS`** | Required node (`LTXVImgToVideo`) exists locally; base checkpoint blocked by the same `0.54–0.65 MiB/s` HF download cap. |
| **Multi-epoch LoRA Training (Training 2.0)** | **`COMPLETED` (QUALIFIED)** | 6 Library images, **3 epochs × 2 repeats = `36/36` steps**, `NovaCartoonILV6.safetensors`, `bf16`, `rank: 16`, `alpha: 16`, `768px`, `saveEveryNEpochs: 1`, `torch 2.1.2+cu121`. Preflight `ready: true` (`advisories: []`, `blockers: []`). **`reclaimAfterStart: "pre_training_unload"`** freed resident ComfyUI VRAM before training. Elapsed **`189,793 ms`**, final loss **`0.169`**, **3 valid `85,427,172`-byte (`81.47 MiB`) `.safetensors` checkpoints** (epoch 1, epoch 2, final). |
| **Model Hub Adapter Install** | **`COMPLETED` (QUALIFIED)** | `installTrainedAdapterToVault` installed `kirea_trained\m09_atelier_commercial_test.safetensors` and rescanned Model Hub (`221` models). |
| **Trained Adapter Inference** | **`COMPLETED` (QUALIFIED)** | Real `t2i_illustrious_base` (`1024×1024`, 12 steps) loading the newly trained LoRA at `0.85/0.85` strength: **`9,214 ms`**, output PNG verified on disk. |
| **Memory Pressure Recovery** | **`COMPLETED` (QUALIFIED)** | Manual `/free` + full stop freed **`+2,031 MiB` RAM** (`5,804 → 7,835 MiB` free) and **`+280 MiB` VRAM** (`13,961 → 14,241 MiB` free), `comfyWsMB: 0`. Full cleanup removed test images (`2`), jobs (`2`), dataset (`ds_e847dd6e69cc`), checkpoints, and installed test LoRA. |

> **Honest qualification note:** End-to-end LoRA training, adapter installation, trained-adapter inference, Canvas Inpaint/Outpaint (M07+M08), Krea 2 heavy offload (M05+M06), and Illustrious/Anima/MOSS-Image generation (M03+M04) are all **live-qualified on the RTX 4070 Ti SUPER**. Live Wan 2.1 and LTX-Video `.mp4` generation remain **blocked solely on external Hugging Face download bandwidth (`0.54–0.65 MiB/s`)** to fetch 15.06 GiB of base weights; no synthetic or mocked video results were substituted.

---

## 4. Security, Data Integrity, Backup, Installer & Updater Audit

| Gate | Status | Evidence |
|---|---|---|
| **Static TypeScript** | **PASS** | `tsc --noEmit` — **0 errors** |
| **Frontend & Bridge Unit Tests** | **PASS** | Vitest — **27/27 files, 274/274 passed** (includes `tests/unit/m09-flagship-polish.test.ts`) |
| **Rust Formatting, Clippy & Tests** | **PASS** | `cargo fmt -- --check` clean; `cargo clippy --all-targets -- -D warnings` **0 warnings**; `cargo test --lib` **181 passed, 0 failed, 3 ignored** |
| **3-Way ACL Parity** | **PASS** | Exact **`156 / 156 / 156`** commands across `lib.rs`, `build.rs`, and `capabilities/default.json` |
| **Release Version Alignment** | **PASS** | `node scripts/verify-release-version.mjs` — **v1.1.1** aligned across all manifests/docs |
| **Production CSP** | **PASS** | `src-tauri/tauri.conf.json` and built `dist/index.html` contain **zero** `localhost:5173` / `ws://localhost` dev origins |
| **Electron Runtime Zero-Residue** | **PASS** | Comments only in `src-tauri/src/*.rs`; zero Electron dependencies or runtime calls |
| **SQLite Integrity & Backups** | **PASS** | `PRAGMA integrity_check = ok`, `PRAGMA foreign_key_check = []`, `36` tables, `0` `generated_videos`, `0` `characters` / `character_training_jobs` / `character_adapters`. Verified online backup saved at `C:\Users\Harris\Kirea-Backups\m09-release-candidate-2026-12-24\kirea-studio.db` (`13,475,840` bytes, SHA-256 `7a2b64a2eb74421cfb47a02996931bfd5115973f4b8826cdf57e19a766386d87`, `integrity_check: ok`). Pre-retirement M00.5 backup remains intact. |
| **Tombstone Archive Hygiene** | **NOTED** | `generated_images` stands at **`710`** rows (down from `716` at start of M09). Six pre-existing `2026-12-20`/`2026-12-21` rows (`img_22faf5d362f4`, `img_22b9f8acb944`, `img_22c719d1f6f4`, `img_0bb30f1a80a8`, `img_6365e6f8-a44`, `img_96060512d9d2`) were deleted via `user_delete` between `22:12:12Z` and `22:12:44Z` outside `verify-commercial-qualification.mjs` cleanup (only `library_store.rs:delete_image` emits `"user_delete"`) and are safely archived in `logs/deleted-metadata-archive.jsonl` and intact in the M09 RC SQLite backup. |
| **NSIS Installer, Upgrade & Uninstall** | **PASS (20/20)** | Updated `scripts/verify-installer-native.mjs` to production `"Kirea Studio"` / `kirea-studio.exe`. Verified fresh silent `/S` install (`%LOCALAPPDATA%\Kirea Studio`, HKCU registry, Start Menu + Desktop shortcuts, bundled `training/sd_scripts_adapter.py` + `bin/7za.exe`), CDP launch, `/UPDATE /S` in-place upgrade (`1.1.1 → 1.1.2`) with shortcuts & prefs preserved byte-identical, and silent uninstall removing dir/HKCU/shortcuts while keeping `%APPDATA%\ai-image-studio-desktop` intact. Temp `1.1.2` installer removed after testing. |
| **Production Updater (`latest.yml`)** | **PASS (31/31)** | `scripts/verify-update-native.mjs` passed all 4 arms against `kirea-studio.exe` (`v1.1.1`): Pass A real GitHub feed + 8 bridge channels + state key parity + prefs restore, Pass B `KIREA_DISABLE_UPDATES=1` gate, Pass C automatic startup timer, Pass D loopback `latest.yml` download + SHA-512 match + tampered-payload discard + zero cache residue. |
| **Residual Processes** | **PASS** | `0` residual `kirea-studio.exe`, ComfyUI, or `sd-scripts` Python processes after every benchmark and qualification run. |

---

## 5. Final M09 Benchmarks vs M07+M08 & M00 Baseline

Raw JSON: [tauri-shell.json](benchmarks/2026-12-24-m09/tauri-shell.json) · [gpu-workloads.json](benchmarks/2026-12-24-m09/gpu-workloads.json)

| Metric (median of 5 shell runs) | M00 Baseline | M07+M08 | **M09 RC** | Notes |
|---|---:|---:|---:|---|
| Initial JS bundle (`index-*.js`) | 1,101.19 kB (M01) | 697.58 kB | **698.15 kB** (193.93 kB gzip) | **−36.6%** vs M01 monolith |
| NSIS installer size | 140.0 MiB (Electron) | 9.46 MiB | **9.45 MiB** (`9,909,405` B) | **−93.3%** vs published Electron v1.1.1 |
| Renderer-ready startup | 424 ms | 452 ms | **467.5 ms** (381.4–474.2) | Tight spread, run 3 = `381.4 ms` |
| Idle process-tree working set | 442.3 MiB | 434.4 MiB | **443.5 MiB** (431.1–471.5) | 1 `kirea-studio` + 6 `msedgewebview2` |
| Idle process-tree private bytes | 278.4 MiB | 235.0 MiB | **238.5 MiB** (229.2–376.5) | **−14.3%** vs M00 |
| Idle CPU (% of 16 logical CPUs) | 0.45% | 0.36% | **0.29%** (0.18–0.58%) | **−35.6%** vs M00 (lowest recorded) |
| `listLibraryMedia` (uncapped, `710` rows) | 145 ms | 150.8 ms | **146.5 ms** (shell) / **149.2 ms** (GPU) | Flat |
| `listLibraryMedia` (paginated, `limit: 60`) | — | 10.4 ms | **11.2 ms** | **13.3× faster** than uncapped |
| Library search API | 88 ms | — | **4.1 ms** (shell) / **3.9 ms** (GPU) | **21.5× faster** than M00 |
| Library favorites API | 90 ms | — | **1.9 ms** (shell) / **1.6 ms** (GPU) | **47.4× faster** than M00 |
| Library UI settle (60 cards) | 556 ms | 69.8 ms | **67.3 ms** (65.1–78.0) | **8.3× faster** than M00 |
| Library UI filter-to-result | 394 ms | 229.9 ms | **228.1 ms** (225.3–251.9) | **−42.1%** vs M00 |
| GPU lazy start (`adaptive`) | 22,307 ms (M01) | 14,600 ms | **13,576 ms** | `tcp_ready_ms=11035`, `api_ready_ms=11295` |
| GPU cold gen (`flanime_v50f`, 12 steps) | 17,097 ms (M01) | 9,038 ms | **12,616 ms** | `peakVram=10,921 MiB` |
| GPU warm gen (`flanime_v50f`, 12 steps) | 8,596 ms (M01) | 4,325 ms | **7,325 ms** | `peakVram=11,193 MiB`, kept resident |
| Eco model switch (`prefect_illustrious_v8`) | 8,079 ms (M01) | 8,119 ms | **11,479 ms** | `eco_model_switch` reclaim fired (`85.5%` RAM) |
| GPU cancellation (30 steps, step 2) | 4,783 ms (M01) | 4,787 ms | **4,847 ms** | `CANCELLED`, `critical_memory_pressure` |
| Manual `/free` unload | +6,688 MiB VRAM | +6,655 MiB VRAM | **+6,656 MiB VRAM** | `7,307 → 13,963 MiB` free |
| Full engine stop | +2,517 MiB RAM | +2,453 MiB RAM | **+2,467 MiB RAM** | `4,734 → 7,201 MiB` free, `comfyWsMB: 0`, `residual=0` |

---

## 6. Commercial Release Prerequisites Requiring Human Action

The release candidate is technically green and locally verified end-to-end. Two external publishing steps intentionally require human credentials/approval and were not fabricated:

1. **Windows Authenticode Code-Signing Certificate:** Sign `kirea-studio.exe` and `Kirea-Studio-Setup-1.1.1-win-x64.exe` prior to public distribution to avoid SmartScreen warnings.
2. **First Live GitHub Release with `latest.yml`:** Publish `Kirea-Studio-Setup-1.1.1-win-x64.exe` and the generated `release/latest.yml` to `kaelharris/kirea-studio` Releases so the native updater (verified against loopback `latest.yml` in Pass D) transitions from `"No update feed is available for this version yet."` to live update checks.
3. **Optional Video Weight Qualification:** Once Wan 2.1 (`wan2.1_t2v_1.3B_fp16`, `umt5_xxl_fp8_e4m3fn_scaled`, `wan_2.1_vae`) and LTX-Video (`ltx-video-2b-v0.9.5`) are placed locally on a fast network connection, re-run `node scripts/verify-commercial-qualification.mjs` to close the final three blocked video items.
