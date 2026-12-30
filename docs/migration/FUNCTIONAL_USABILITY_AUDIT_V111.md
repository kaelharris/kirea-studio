# Kirea Studio 1.1.1 — End-to-End Functional Usability Audit

**Date:** 2026-12-30  
**Branch:** `migration/kirea-rust-v2` (UI frozen at `aa1e3c2`)  
**Audited Binary:** `C:\Users\Harris\AppData\Local\Kirea Studio\kirea-studio.exe` (launched with `cwd = os.tmpdir()`, independent of dev workspace)  
**Known-Good Installer Backup:** `C:\Users\Harris\AppData\Roaming\ai-image-studio-desktop\backups\Kirea-Studio-1.1.1-known-good-setup.exe` (`ReadOnly`, `11,783,269` bytes, SHA-256 `E81CEF43366C96A8D3EE924A0E638409DB99FCAE2B0B869CE5CCF67AA4B20387`)  
**Harness:** [audit-functional-v111.mjs](../../scripts/audit-functional-v111.mjs)  
**Visual Design Status:** **Frozen** — zero CSS/layout/cosmetic edits during this audit.

---

## 1. Executive Summary Matrix

| Workspace / Chain | Status | Evidence & Metrics |
| --- | --- | --- |
| **Create** (validation, Txt2Img, Img2Img / Variations) | **PASS** | Empty prompt caught (`1` issue). Lazy ComfyUI auto-start + Anima+Kuroha `768×768` Txt2Img completed in **`22s`**. Direct Img2Img variation from output completed in **`8s`** with `parentImageId` lineage linked (`true`). Peak VRAM **`6,597 MiB`**. |
| **Create → Canvas 2.0 → Create Inpaint → Library** | **PASS** | Non-destructive Canvas doc persisted (`canvas_audit_v111`). PNG (`89504e47`) and PDF (`%PDF-`) exported cleanly inside approved `Pictures\Kirea Studio`. `prepareCanvasHandoff` passed `{ imagePath, maskPath }` directly into unified `i2i_illustrious_base` masked inpaint (**`7s`**, `COMPLETED`). Storyboard CRUD + `planStoryScene` passed (`true`). |
| **Library** (search, favorites, tags, collections, lineage, export) | **PASS (notes)** | Search returned all `3` audit images in **`11ms`**. Favorite toggled (`true`), `listImageVersions` returned `2` linked versions, PNG `kirea_meta` chunk verified (`true`). See note below on `updateImageMeta` (`void`) & composite `"image:<id>"` batch IDs. |
| **Motion** (video workflows & validation) | **BLOCKED (weights)** | `4` workflows registered (`t2v_wan21_1_3b`, `t2v_wan21_14b`, `t2v_ltx_2b`, `i2v_ltx_2b`). Validation accurately reports missing `umt5_xxl_fp8_e4m3fn_scaled.safetensors`, `wan_2.1_vae.safetensors`, and `ltx_video` checkpoint. **`0` video models installed on disk** — live video rendering could not be executed. |
| **Model Hub** (vault scan, catalog, memory lifecycle) | **PARTIAL** | `217` models scanned in **`2.36s`** (`14` checkpoints, `22` diffusion models, `161` LoRAs, `6` text encoders, `6` upscalers, `8` VAEs). Frozen `kuroha_anima.safetensors` detected as `anima`. `reclaimResources(true)` stopped ComfyUI and freed **`2,662 MiB` RAM + `289 MiB` VRAM**. **Gap found:** `window.kirea.getCredentialDiagnostics()` is unbridged in `nativeDesktop.ts`. |
| **Training** (dataset hygiene, checkpoints, baseline) | **PASS** | Abandoned empty `Kirea Anima E2E Probe` (`ds_e286aa48b3d7`, `0` refs / `0` jobs / `0` adapters) deleted cleanly (`datasetCount: 0`). Frozen Kuroha Epoch 24 SHA-256 verified unchanged (`2DF15A9B...`). Prior full live train/pause/resume/preview/remap E2E verified in [ANIMA_LORA_TRAINING_BASELINE_REPORT.md](ANIMA_LORA_TRAINING_BASELINE_REPORT.md). |
| **System** (profiles, settings, diagnostics, cleanup) | **PASS** | `eco` (`--lowvram --disable-smart-memory --reserve-vram 2.0`), `adaptive` (`--reserve-vram 1.5`), and `performance` (`--highvram --reserve-vram 0.8`) profile plans verified. Settings persistence round-trip passed (`true`), version `1.1.1`. All 7 nav routes mounted with **`0` console errors / `0` exceptions**. |

---

## 2. Verified Cross-Workspace Continuity

1. **Create (Txt2Img) → Create (Variation/Img2Img) → Library:** Zero manual export/import. `imgB` (`job_118b9704812c`) directly consumed `imgA.filePath` and persisted `parentImageId = imgA.id`, confirmed via `listImageVersions(imgA.id)` returning `2` linked versions.
2. **Create → Canvas 2.0 → Create (Inpaint) → Library:** `imgA` loaded into a layered non-destructive Canvas document, exported valid PNG & PDF inside `Pictures\Kirea Studio`, handed off via `prepareCanvasHandoff` (returning `{ imagePath, maskPath }`), and completed masked inpainting in `7s` on `Animixy².safetensors` (`i2i_illustrious_base`).
3. **Resource Lifecycle & Idle Reclamation:**
   - Idle baseline before audit: `0%` GPU util, `1,857 MiB` used / `14,205 MiB` free VRAM
   - Peak during Anima `768×768` Txt2Img: **`6,597 MiB` used** (`~6.4 GiB`)
   - Peak during Img2Img: **`6,590 MiB` used**
   - After `reclaimResources(true)` + shutdown: **`1%` GPU util, `1,866 MiB` used / `14,196 MiB` free VRAM**, **`0` residual ComfyUI/training Python processes**, **`2,662 MiB` RAM reclaimed**.

---

## 3. Concrete Defects, Gaps & Next-Cycle Priorities

1. **Real Bridge Gap (Medium) — `getCredentialDiagnostics` missing in `nativeDesktop.ts`:**  
   The Rust command `get_credential_diagnostics` exists and is allowlisted in `build.rs` and `capabilities/default.json`, but `src/renderer/app/nativeDesktop.ts` does not wire it, so calling `window.kirea.getCredentialDiagnostics()` rejects with `"not available in this desktop build"`.
2. **Honest Media Blocker (High for Motion) — No Wan/LTX video weights installed:**  
   Motion workflows validate cleanly and surface actionable missing-file messages, but live T2V/I2V video rendering requires installing Wan 2.1 (`umt5_xxl_fp8_e4m3fn_scaled.safetensors` + `wan_2.1_vae.safetensors` + diffusion model) or LTX-Video (`ltx_video` checkpoint).
3. **Ergonomics / API Sharp Edges (Low):**
   - `batch_set_library_collection` in `library_store.rs` silently returns `{ updatedCount: 0 }` when given raw image IDs rather than composite `"image:<id>"` IDs (no error/warning).
   - `prepareCanvasHandoff` returns `{ imagePath, maskPath }`, while `submitJob` expects `inputImagePath` / `maskPath`.
   - `updateImageMeta` returns `void` rather than the updated `GeneratedImageRecord`, unlike `toggleImageFavorite`.
   - `Training` shows `checkpointCount: 1` from an older training run folder under `<userData>\models\loras\characters\`; worth confirming whether to keep or remove manually.
4. **Approved-Directory Security Guard (Confirmed Good):**  
   `exportCanvasStudioPng` / `exportCanvasStudioPdf` correctly rejected `os.tmpdir()` and allowed `Pictures\Kirea Studio`.

---

## 4. Cleanup Performed
- Deleted abandoned empty `Kirea Anima E2E Probe` (`ds_e286aa48b3d7`).
- Deleted all temporary audit outputs (`imgA`, `imgB`, `imgC`, jobs, temp collection, temp Canvas doc, temp Storyboard story, temp PNG/PDF exports).
- Verified frozen `kuroha_anima.safetensors` SHA-256 unchanged (`2DF15A9B24919A52D52C5F90F34444CA2255A8BA39B2A237D122459A444260EF`), **`0` console errors**, **`0` residual processes**, and idle GPU (`14,196 MiB` free VRAM).
