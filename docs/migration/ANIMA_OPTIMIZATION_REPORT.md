# KIREA — Anima Model & Workflow Optimization Report

**Date:** 2026-12-25 (Round 1: 2026-12-24, Round 2 full GPU qualification: 2026-12-25)
**Branch:** `migration/kirea-rust-v2`
**Build Verified:** `kirea-studio.exe` (`v1.1.1`), NSIS `Kirea-Studio-Setup-1.1.1-win-x64.exe` (`9,937,419` B / `9.48 MiB`)
**Test Machine:** Windows 11 Pro `10.0.26200`, NVIDIA RTX 4070 Ti SUPER (`16,376 MiB` VRAM), ComfyUI `0.45.2`

---

## 1. Windows Downloads Inspection & Verified Copies

All AI model files in `C:\Users\Harris\Downloads` were inspected (safetensors header validation, tensor count, block count, dtype, full SHA-256). Completed models were **copied** (originals preserved in `Downloads`):

| Source (`Downloads`) | Size (bytes) | Architecture / Audit | Destination (`ComfyUI/models`) | Full SHA-256 (Source = Destination) | Status |
|---|---:|---|---|---|---|
| `One obsession_animaV5turbo.safetensors` | `4,182,229,969` | Anima 2B Turbo (`28` blocks, `685` F16 tensors, `llm_adapter=True`) | `diffusion_models\anima\One obsession_animaV5turbo.safetensors` | `fa070a7893839cd7e110a9bff6d9e3b856c4f7ae01d8d2d77f8b91c61a957261` | **Copied, Qualified & Indexed** |
| `SteinIllustrious-V17-2.safetensors` | `6,938,040,706` | Illustrious-XL checkpoint (`2,515` F16 tensors, CLIP+VAE baked) | `checkpoints\illustrious\SteinIllustrious-V17-2.safetensors` | `15e1e1df3bc3dfcf5f6e06ca49d490c57f653acbc0f7ecbbe226421b2c77cd60` | **Copied & Indexed** |
| `Unconfirmed 678438.crdownload` | `223,830,384` | Incomplete browser download | — | — | **Skipped (left untouched)** |

---

## 2. Removed Obsolete / Superseded Artifacts

All deletions were verified against `kirea-studio.db` (`lora_recipes`, `lora_recipe_items`, `characters`, `character_adapters`, `stories`, `story_scenes` — **0 active references**) and confirmed pruned via live `window.kirea.scanModels()`.

| Round | Removed Path | Size | Reason |
|---|---|---:|---|
| 1 | `models\diffusion_models\anima\Pearly Milk.safetensors.part` | `19,038,073` B (`18.16 MiB`) | Abandoned incomplete `.part` download (unrunnable) |
| 1 | `models\checkpoints\anima\NovaOrangeAMV60.safetensors.part` | `948,779,743` B (`904.83 MiB`) | Abandoned incomplete `.part` download (unrunnable) |
| 1 | `models\checkpoints\anima\` (empty directory) | `0` B | Empty after removing `.part` file |
| 2 | `models\diffusion_models\anima\Anima-2.9B-preview-v1_int8_convrot.safetensors` | `3,082,486,758` B (`2,939.69 MiB`) | Early `v0.1` INT8 ConvRot preview; visually flatter/softer than all 4 full BF16 2.9B models (`2.9V8`, `Kaleido`, `One obsession_anima29B_v2`, `NovaCartoonAMV30`). 1 historical completed job log (`job_9bcbd17a-e77`) preserved; 0 active recipe/character/story refs. |
| 2 | `models\diffusion_models\anima\Anima-2.9B-preview-v1_int8_convrot.civitai.info` | `6,747` B | Sidecar for removed preview checkpoint |
| 2 | `models\diffusion_models\anima\Anima-2.9B-preview-v1_int8_convrot.preview.png` | `2,029,244` B (`1.94 MiB`) | Sidecar for removed preview checkpoint |

**Total disk reclaimed:** `4,052,340,565` bytes (**`3,864.61 MiB` / `3.77 GiB`**).

### Previously Flagged Candidates Verified & Kept
| File | Size | Live Qualification Result | Decision |
|---|---:|---|---|
| `diffusion_models\anima\IrokaAnima-int8_convrot.safetensors` | `3,176.7 MiB` | Rendered cleanly in `13.4s` with **0 loader warnings**, razor-sharp eyes, clean fingers, vibrant café lighting, and zero visible INT8 quantization noise. | **KEEP** |
| `loras\anima\rimixao5050.safetensors` | `504.2 MiB` | Loaded cleanly in `LoraLoaderModelOnly` on `anima-aesthetic-v1.1` (`strength=0.65`, **0 warnings**, `12.7s`). Pixel diff vs base Aesthetic v1.1: **`MSE = 5561.1`** (`99.997%` pixels changed), visibly transferring Rimixoa's glossy semi-realistic style onto another Anima base model. Still do not stack on top of `Rimixoa.safetensors` (already baked at `1.0`). | **KEEP** |

---

## 3. Root-Cause Findings — Why Recent Anima Generations Looked Worse

1. **KIREA's Graph Has 100% Bit-Exact Parity with Official ComfyUI (Not a Graph Bug)**
   - Comparing ComfyUI's official `image_anima_base_v1.json` template against KIREA's `t2i_anima_base` graph on `anima-aesthetic-v1.1.safetensors` (`1024×1024`, `er_sde`, `simple`, `30 steps`, `CFG 4.0`, seed `420420`) produced:
     - **`max abs diff: 0.0`**, **`mean abs diff: 0.0`**, **`MSE: 0.0`**, **`nonzero pixels: 0.0%`**.
2. **Primary Root Cause: Leaked SDXL Sampler / Scheduler / CFG Settings**
   - Every recent Anima run on `2026-12-20` and `2026-12-24` used **`steps=28, cfg=6.5, sampler=dpmpp_2m_sde, scheduler=karras`** with generic SDXL negative prompts — leaked across checkpoint switches / `app_settings` defaults / `Reuse Settings`.
   - Earlier `2026-12-19` runs also executed non-turbo `2.9V8` at **`CFG 1.0, euler/simple`**, producing washed-out low-contrast haze.
3. **Missing Presets & Turbo Profile**
   - Only `5` of `19` Anima models originally had dedicated presets, and `sampling-profiles.ts` lacked an `anima` Turbo variant (`8` steps, `euler/simple`, `CFG 1.0` locked).
4. **Hardcoded Hires-Fix Refiner Sampler**
   - `src-tauri/src/workflow_graph.rs::attach_hires_fix_pass()` forced `dpmpp_2m_sde` + `karras` when `pipeline == "refiner"`, corrupting Anima hires passes.
5. **External GPU Memory Contention Without Warnings**
   - During Round 1, an external GPU process (`llama-server.exe`) claimed ~12 GiB VRAM mid-run with no pre-generation warning in KIREA. Round 2 adds live `--query-compute-apps` detection in Rust, UI warnings, and pre-flight guards.
6. **28-Block LoRA Mismatch on 40-Block (2.9B) & 52-Block (3.8B) Models**
   - All `26` installed Anima LoRAs target `blocks.0..27` (`28` blocks); `5` remaining installed Anima checkpoints are `40`-block (`2.9B`) and `1` is `52`-block (`3.8B`), surfaced via non-blocking quality warnings.

---

## 4. Full Visual Comparison Gallery (`44/44 OK`, RTX 4070 Ti SUPER)

All renders and contact sheets live in `docs/migration/benchmarks/2026-12-24-anima-optimization/images/` (`comparison-results.json` records every prompt, seed, timing, hash, and loader warning).

- **Prompts tested:**
  - **Prompt A** (seed `420420`): Silver-haired portrait holding porcelain teacup with both hands, warm café window lighting (tests hands, eyes, glass highlights, fabric textures, lighting balance).
  - **Prompt B** (seed `420420`): Full-body dynamic walking pose in cobblestone Kyoto alley at golden hour, olive jacket, cherry blossom petals (tests full-body anatomy, boots/perspective, color accuracy, complex backgrounds).
  - **Prompt C** (seed `777888`): Low-angle fantasy knight with short cobalt hair gripping ornate sword hilt on stormy ramparts (tests second seed, dynamic lighting, armor reflections, prompt color adherence).

| Contact Sheet | Coverage |
|---|---|
| [sheet_flagship_before_after.png](benchmarks/2026-12-24-anima-optimization/images/sheet_flagship_before_after.png) | Side-by-side BEFORE vs AFTER for `Aesthetic v1.1`, `2.9V8`, `Kaleido` (Prompt A & Prompt B), and `One obsession_animaV5turbo` (`CFG 4.5` control vs `8s CFG 1.0`). |
| [sheet_29b_models.png](benchmarks/2026-12-24-anima-optimization/images/sheet_29b_models.png) | `2.9V8` (`euler_a/simple`, `er_sde/sgm_uniform`, `shift=4.0`, `896×1344`), `Kaleido` (`er_sde/sgm_uniform`, `euler_a/normal`, `896×1344`), and `One obsession_anima29B_v2` (`euler_a/normal`, `er_sde/simple`). |
| [sheet_2b_models.png](benchmarks/2026-12-24-anima-optimization/images/sheet_2b_models.png) | All `10` installed 2B fine-tunes rendered with their creator-recommended workflows on Prompt A (`seed=420420`). |
| [sheet_special_turbo_int8_38b.png](benchmarks/2026-12-24-anima-optimization/images/sheet_special_turbo_int8_38b.png) | `One obsession_animaV5turbo` sweeps, `DeltaMix 3.8B V8`, `Rimixoa`, `hentai_studio_quality-000008`, `IrokaAnima-int8_convrot`, removed `Anima-2.9B-preview-v1_int8_convrot`, and `Aesthetic v1.1 + rimixao5050` LoRA verification. |
| [sheet_multiseed_multiprompt.png](benchmarks/2026-12-24-anima-optimization/images/sheet_multiseed_multiprompt.png) | Prompt B (`Kaleido` BEFORE vs AFTER, `2.9V8`) and Prompt C (`seed=777888`: `Aesthetic v1.1`, `2.9V8`, `Kaleido`, `OneObs 29B v2`, `V5 Turbo`, `DeltaMix 3.8B`). |
| [sheet_graph_parity.png](benchmarks/2026-12-24-anima-optimization/images/sheet_graph_parity.png) | Official ComfyUI template vs KIREA graph (`MSE = 0.0`, bit-exact). |

### Key Visual Findings & Preset Promotions
- **`2.9V8.safetensors` → promoted to `er_sde / sgm_uniform` (32 steps, CFG 4.5, native shift):** Sharper eyes, teacup filigree, and lighting separation than `euler_ancestral / simple`, **2.9s faster** (`23.4s` vs `26.3s`), and clean Prompt B full-body rendering. `shift=4.0` (`MSE = 941.6` vs default) softened midtone contrast slightly without improving anatomy, so native default shift (`3.0`) is kept.
- **`One obsession_anima29B_v2.safetensors` → promoted to `er_sde / simple` (30 steps, CFG 4.5):** Clearly sharper anime eyes, hair strands, natural asymmetric hand grip, richer contrast, and **2.0s faster** (`21.3s` vs `23.3s`) vs `euler_ancestral / normal`.
- **`One obsession_animaV5turbo.safetensors` → confirmed `euler / simple`, 8 steps, CFG 1.0 (locked):** `2.4×` faster than `20s CFG 4.5` (`5.0s` vs `12.0s`) with cleaner, softer highlights and better hands than `10s er_sde` (`euler` avoids the slightly long left-hand fingers and harsher cel lines seen in `er_sde`).
- **`Kaleido.safetensors` → confirmed `er_sde / sgm_uniform`, 30 steps, CFG 4.8:** Prompt A BEFORE produced a 3-hand mutant failure; Prompt B BEFORE rendered neon green jacket + cyan cobblestones + broken boot perspective. AFTER fixes both cleanly with olive jacket, warm golden-hour Kyoto alley, and natural hands/stride. (1 benign loader warning: `unet unexpected: ['pos_embedder.dim_spatial_range', 'pos_embedder.dim_temporal_range', 'pos_embedder.seq']`.)
- **`DeltaMix 3.8B V8.safetensors` (`31.1s`):** Rich atmospheric painterly shading on both Prompt A and Prompt C with strong armor rim lighting and exact cobalt hair adherence.
- **Honest Caveats Observed:**
  - `One obsession_animaV5turbo` rendered silver/white hair instead of `short cobalt hair` on Prompt C (`seed=777888`), a normal prompt-color adherence trade-off of distilled `CFG 1.0` 8-step inference compared to full-CFG `4.0–4.8` models (all 5 full-CFG Prompt C models matched cobalt hair accurately).
  - `hentai_studio_quality-000008` at creator-default `CFG 5.0` ran slightly bright on white porcelain highlights with a loosely hovering left hand on Prompt A; noted in preset tooltip to try `CFG 4.0–4.5` if highlights clip.

---

## 5. Final Per-Model Settings Table (18 Installed Anima Models)

Shared companion dependencies verified present:
- **Text Encoder:** `text_encoders\qwen_3_06b_base.safetensors` (`1,192,135,096` B, `310` BF16 tensors)
- **VAE:** `vae\qwen_image_vae.safetensors` (`253,806,246` B, `194` BF16 tensors)
- **Anima LoRAs:** `26` files under `loras\anima\` (all `28`-block; `rimixao5050.safetensors` live-verified working on non-Rimixoa base models).

| Model (`diffusion_models\anima\`) | Blocks / Dtype / Size | Workflow | Sampler / Scheduler | Steps | CFG | Shift | Prompt A Time | Notes |
|---|---:|---|---|---:|---:|---:|---:|---|
| `One obsession_animaV5turbo.safetensors` | 28 · F16 · `3,988.5 MiB` | `t2i_anima_base` | `euler` / `simple` | `8` | **`1.0` (locked)** | Native `3.0` | `5.0s` | Turbo winner; Prompt C color drift caveat |
| `anima-aesthetic-v1.1.safetensors` | 28 · BF16 · `3,988.5 MiB` | `t2i_anima_base` | `er_sde` / `simple` | `30` | `4.0` | Native `3.0` | `18.4s`* | Bit-exact official baseline |
| `2.9V8.safetensors` | 40 · BF16 · `5,572.5 MiB` | `t2i_anima_base` | **`er_sde` / `sgm_uniform`** | `32` | `4.5` | Native `3.0` | `23.4s` | **Promoted in Round 2**; 28-block LoRA warn |
| `Kaleido.safetensors` | 40 · BF16 · `5,572.6 MiB` | `t2i_anima_base` | `er_sde` / `sgm_uniform` | `30` | `4.8` | Native `3.0` | `23.3s` | Fixes 3-hand & neon alley fails; benign key warn |
| `One obsession_anima29B_v2.safetensors` | 40 · BF16 · `5,572.6 MiB` | `t2i_anima_base` | **`er_sde` / `simple`** | `30` | `4.5` | Native `3.0` | `21.3s` | **Promoted in Round 2**; 28-block LoRA warn |
| `DeltaMix 3.8B V8.safetensors` | 52 · BF16 · `7,156.6 MiB` | `t2i_anima_base` | `euler_ancestral` / `sgm_uniform` | `32` | `4.5` | Native `3.0` | `31.1s` | Stunning depth; 52-block LoRA warn |
| `NovaCartoonAMV30.safetensors` | 40 · BF16 · `5,572.5 MiB` | `t2i_anima_base` | `euler_ancestral` / `normal` | `25` | `5.0` | Native `3.0` | `19.8s` | Stylized cartoon/toon `score_9` prefix |
| `NovaAnimeAMV802B.safetensors` | 28 · BF16 · `3,988.5 MiB` | `t2i_anima_base` | `euler_ancestral` / `normal` | `28` | `5.0` | Native `3.0` | `16.3s` | Crisp modern anime |
| `BlackberryPieAnima.safetensors` | 28 · BF16 · `3,988.5 MiB` | `t2i_anima_base` | `er_sde` / `normal` | `30` | `4.5` | Native `3.0` | `17.0s` | Rich warm lighting & texture |
| `Atomix_Anima_V2.safetensors` | 28 · BF16 · `3,988.5 MiB` | `t2i_anima_base` | `er_sde` / `simple` | `28` | `4.5` | Native `3.0` | `16.3s` | Soft painterly café bokeh |
| `DarkBubble_HyperB_A2.1.safetensors` | 28 · BF16 · `3,988.5 MiB` | `t2i_anima_base` | `euler_ancestral` / `normal` | `30` | `5.0` | Native `3.0` | `17.0s` | Bold thick-inked stylized look |
| `Diving-Anima_v9.0.safetensors` | 28 · BF16 · `3,988.5 MiB` | `t2i_anima_base` | `euler_ancestral` / `simple` | `24` | `4.0` | Native `3.0` | `14.1s` | Embedded creator workflow (`864×1152`) |
| `Hoseki_LustrousMix_animaBaseV1_v1.safetensors` | 28 · BF16 · `3,988.5 MiB` | `t2i_anima_base` | `er_sde` / `simple` | `28` | `4.5` | Native `3.0` | `16.3s` | Luminous clean linework |
| `QualityLearningMaturaAnimaV10.safetensors` | 28 · FP16 · `4,051.2 MiB` | `t2i_anima_base` | `er_sde` / `simple` | `28` | `5.0` | Native `3.0` | `17.8s` | Mature detailed lineart (`score_7`) |
| `beretMix_Anima_MangaColor_v20.safetensors` | 28 · FP16 · `4,230.5 MiB` | `t2i_anima_base` | `er_sde` / `beta` | `32` | `4.0` | Native `3.0` | `19.9s` | Crisp manga cel-color; baked VAE |
| `Rimixoa.safetensors` | 28 · BF16 · `3,988.5 MiB` | `t2i_anima_base` | `er_sde` / `simple` | `32` | `3.0` | Native `3.0` | `18.3s` | `rimixao5050` already baked at `1.0` |
| `hentai_studio_quality-000008.safetensors` | 28 · BF16 · `3,988.5 MiB` | `t2i_anima_base` | `er_sde` / `simple` | `30` | `5.0` | Native `3.0` | `17.1s` | Bright highlights caveat at CFG 5.0 |
| `IrokaAnima-int8_convrot.safetensors` | 40 · INT8 · `3,176.7 MiB` | `t2i_anima_base` | `euler_ancestral` / `simple` | `25` | `5.5` | Native `3.0` | `13.4s` | **Verified clean (0 warns)**; kept |

*\*`anima-aesthetic-v1.1` Prompt A was resumed from Round 1; `18.4s` is Prompt C (`832×1216`, `30s`, seed `777888`).*

Also registered preset for copied Downloads checkpoint: **`SteinIllustrious-V17-2.safetensors`** (`illustrious`, `t2i_illustrious_base`, `dpmpp_2m / karras`, `32` steps, `CFG 4.5`). Catalog preset for removed `Anima-2.9B-preview-v1_int8_convrot` is retained for historical job metadata lookup.

---

## 6. Code & Model Intelligence Changes (Rounds 1 & 2)

- **Zero-leak per-model preset switching (`src/shared/preset-switch.ts`):** Pure `computeCheckpointSwitchPatch()` wired into `useCreateController.ts` and `App.tsx::onUseModel`. Applies every checkpoint's exact `steps`, `sampler`, `scheduler`, `cfg`, `modelShift`, and auto-negative with zero leaked values, **never clobbers custom user-typed negative prompts**, and supports an explicit Advanced-mode toggle (`"Keep custom overrides when switching models (same family)"` in `CreateGenerationSidebar.tsx`) while always enforcing locked distilled parameters (`Turbo CFG 1.0`).
- **External GPU VRAM detection & warnings:**
  - `src-tauri/src/hardware_stats.rs`: queries `nvidia-smi --query-compute-apps=pid,process_name` (WDDM-safe), filters desktop shell/browser processes, surfaces `externalGpuApps` and `externalVramWarning` on `GpuStats`.
  - `src-tauri/src/native_generation.rs`: `validate_job` is now `async fn` emitting `field: "vram"` warnings when external apps consume GPU memory; `process_single_job` logs `[vram-warn]` and emits `"resource-updated"` pre-submit.
  - `src/shared/model-intelligence.ts`, `CreatePage.tsx`, `CreateCreativeMode.tsx`: `evaluateHardwareFit()` downgrades tone to `warning`/`danger` (`GPU busy`) naming external apps; Create displays a deduplicated callout above Generate.
- **Round 1 core fixes preserved:** `modelShift` (`ModelSamplingAuraFlow` node `"31"`), `anima_turbo` profile (`8/10s`, `euler/simple`, `CFG 1.0` locked), `anima_base` `CFG 4.0`, hires-fix sampler preservation, 4 Anima quality-guard warnings, standby `er_sde/sgm_uniform/beta` lists, and `Flow Shift` UI slider.
- **Verification harness (`scripts/verify-anima-optimization.mjs`):** Added GPU VRAM (`>= 6,500 MiB`) & RAM (`>= 5,000 MiB`) pre-flight abort guard naming external GPU apps and `--resume` disk skipping.

### Final Verification Evidence
- `tsc --noEmit`: **0 errors**
- Vitest: **28/28 files, 281/281 passed** (including `tests/unit/anima-optimization.test.ts` with 8-model zero-leak switch test, custom-negative preservation, Advanced same-family override + Turbo locked-CFG test, and `evaluateHardwareFit` GPU-busy test)
- `cargo fmt -- --check`: **clean**
- `cargo clippy --all-targets -- -D warnings`: **0 warnings**
- `cargo test --lib`: **182 passed; 0 failed; 3 ignored** (`3.17 s`)
- 3-way ACL parity (`lib.rs` / `build.rs` / `capabilities/default.json`): **`156 / 156 / 156`** (0 missing, 0 extra)
- Release build: `kirea-studio.exe`, `Kirea-Studio-Setup-1.1.1-win-x64.exe` (`9,937,419` B / `9.48 MiB`), `release/latest.yml`, `verify-release-version.mjs` **passed (`v1.1.1`)**
- Live CDP verification on rebuilt `kirea-studio.exe`:
  - `scanModels()`: **`213` installed** (`18` Anima diffusion models, `previewStillInstalled: 0`, `irokaInstalled: 1`, `rimixaoLoraInstalled: 1`, `steinInstalled: 1`)
  - `getHardwareStats()`: `RTX 4070 Ti SUPER`, `13,406 MiB` free / `16,376 MiB` total, `externalGpuApps: []`, `externalVramWarning: null` (zero false positives)
  - `validateJob()`: clean Turbo → **`[]`**; bad SDXL-leaked Anima config → both `cfg` and `sampler` warnings fired
  - Live Create UI sequential switch: `2.9V8` (`32s er_sde CFG 4.5`) → `Kaleido` (`30s er_sde CFG 4.8`) → `One obsession_animaV5turbo` (`8s euler CFG 1`) → `One obsession_anima29B_v2` (`30s er_sde CFG 4.5`) → `Rimixoa` (`32s er_sde CFG 3`) — **zero leaked settings**
- SQLite `PRAGMA integrity_check = ok`, `PRAGMA foreign_key_check = []`; **0** lingering `kirea-studio.exe` or ComfyUI Python processes.

---

## 7. Research Sources
- Official ComfyUI template bundled locally: `comfyui_workflow_templates_json/templates/image_anima_base_v1.json`
- ComfyUI `0.45.2` source: `comfy/supported_models.py`, `comfy/model_detection.py`, `comfy/model_base.py`, `comfy/text_encoders/anima.py`
- CircleStone Labs / Hugging Face: [circlestone-labs/Anima](https://huggingface.co/circlestone-labs/Anima)
- Installed Civitai model cards (`.civitai.info`) & embedded safetensors metadata for all installed Anima models
- Community guidance: Civitai Anima-Turbo / Anima-2.9B / SteinIllustrious V17 references, ComfyUI-Anima-2.9B block-expansion documentation
