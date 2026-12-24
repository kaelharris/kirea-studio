# KIREA — Anima Model & Workflow Optimization Report

**Date:** 2026-12-24
**Branch:** `migration/kirea-rust-v2`
**Build Verified:** `kirea-studio.exe` (`v1.1.1`), NSIS `Kirea-Studio-Setup-1.1.1-win-x64.exe` (`9.47 MiB`)
**Test Machine:** Windows 11 Pro `10.0.26200`, NVIDIA RTX 4070 Ti SUPER (`16,376 MiB` VRAM), ComfyUI `0.45.2`

---

## 1. Windows Downloads Inspection & Verified Copies

All AI model files in `C:\Users\Harris\Downloads` were inspected (safetensors header validation, tensor count, block count, dtype, full SHA-256). Completed models were **copied** (originals preserved in `Downloads`):

| Source (`Downloads`) | Size (bytes) | Architecture / Audit | Destination (`ComfyUI/models`) | Full SHA-256 (Source = Destination) | Status |
|---|---:|---|---|---|---|
| `One obsession_animaV5turbo.safetensors` | `4,182,229,969` | Anima 2B Turbo (`28` blocks, `685` F16 tensors, `llm_adapter=True`) | `diffusion_models\anima\One obsession_animaV5turbo.safetensors` | `fa070a7893839cd7e110a9bff6d9e3b856c4f7ae01d8d2d77f8b91c61a957261` | **Copied & Indexed** |
| `SteinIllustrious-V17-2.safetensors` | `6,938,040,706` | Illustrious-XL checkpoint (`2,515` F16 tensors, CLIP+VAE baked) | `checkpoints\illustrious\SteinIllustrious-V17-2.safetensors` | `15e1e1df3bc3dfcf5f6e06ca49d490c57f653acbc0f7ecbbe226421b2c77cd60` | **Copied & Indexed** |
| `Unconfirmed 678438.crdownload` | `223,830,384` | Incomplete browser download | — | — | **Skipped (left untouched)** |

---

## 2. Removed Obsolete / Broken Artifacts

Before deletion, `kirea-studio.db` (`lora_recipes`, `lora_recipe_items`, `characters`, `character_adapters`, `stories`, `story_scenes`) was checked and returned **0 references**.

| Removed Path | Size | Reason |
|---|---:|---|
| `models\diffusion_models\anima\Pearly Milk.safetensors.part` | `19,038,073` B (`18.16 MiB`) | Abandoned incomplete `.part` download (unrunnable) |
| `models\checkpoints\anima\NovaOrangeAMV60.safetensors.part` | `948,779,743` B (`904.83 MiB`) | Abandoned incomplete `.part` download (unrunnable) |
| `models\checkpoints\anima\` (empty directory) | `0` B | Empty after removing `.part` file |

**Total disk reclaimed:** `967,817,816` bytes (`922.98 MiB`). Both entries were confirmed pruned from `kirea-studio.db` after `window.kirea.scanModels()`.

### Flagged Candidates Conservatively Kept Pending Live GPU Test
Because an unrelated host process (`llama-server.exe`, PID `756036`, launched by `Hermes.exe`) claimed ~12 GiB of VRAM mid-session, live generation tests on these 3 items could not finish without killing the user's process. They were **kept intact** rather than removed blindly:

| File | Size | Audit Finding | Recommended Action After Freeing VRAM |
|---|---:|---|---|
| `diffusion_models\anima\Anima-2.9B-preview-v1_int8_convrot.safetensors` | `2,939.7 MiB` | Early `v0.1` 40-block INT8 ConvRot preview for `<6 GB` GPUs; superseded on 16 GB RTX 4070 Ti SUPER by 4 full BF16 2.9B models (`2.9V8`, `Kaleido`, `One obsession_anima29B_v2`, `NovaCartoonAMV30`). | Safe to remove if unused; keep preset active meanwhile. |
| `diffusion_models\anima\IrokaAnima-int8_convrot.safetensors` | `3,176.7 MiB` | Only installed copy of Iroka Anima v1.0 (40-block INT8 ConvRot). | Test load/quality vs BF16 download before deciding. |
| `loras\anima\rimixao5050.safetensors` | `504.2 MiB` | Header lists `modelspec.architecture: stable-diffusion-v1/lora` with `lora_te_layers_*`; **`Rimixoa.safetensors` header explicitly proves `lora_paths: rimixao5050.safetensors` at `1.0` is already baked in.** | Do not stack on `Rimixoa.safetensors`; remove if confirmed redundant/incompatible in `LoraLoaderModelOnly`. |

---

## 3. Root-Cause Findings — Why Recent Anima Generations Looked Worse

1. **KIREA's Graph Has 100% Bit-Exact Parity with Official ComfyUI (Not a Graph Bug)**
   - Comparing ComfyUI's official `image_anima_base_v1.json` template against KIREA's `t2i_anima_base` graph on `anima-aesthetic-v1.1.safetensors` (`1024×1024`, `er_sde`, `simple`, `30 steps`, `CFG 4.0`, seed `420420`) produced:
     - **`max abs diff: 0.0`**, **`mean abs diff: 0.0`**, **`MSE: 0.0`**, **`nonzero pixels: 0.0%`**.
   - Conditioning (`CLIPLoader` `qwen_3_06b_base.safetensors` type `stable_diffusion`), latent (`EmptyLatentImage`), precision (`UNETLoader` `default`), and decoding (`VAELoader` `qwen_image_vae.safetensors`) are completely identical to CircleStone Labs / Comfy-Org's reference pipeline.
2. **Confirmed Primary Root Cause: Leaked SDXL Sampler / Scheduler / CFG Settings**
   - Every single Anima job on `2026-12-24` (`One obsession_anima29B_v2`, `Anima-2.9B-preview-v1_int8_convrot`, `Atomix_Anima_V2`, `anima-aesthetic-v1.1`, `BlackberryPieAnima`, `Kaleido`) and `2026-12-20` (`2.9V8`) ran at **`steps=28, cfg=6.5, sampler=dpmpp_2m_sde, scheduler=karras`** with generic SDXL negative prompts — leaked from `app_settings` defaults / `Reuse Settings`.
   - Earlier `2026-12-19` runs also executed non-turbo `2.9V8` at **`CFG 1.0, euler/simple`** (causing washed-out low-contrast haze) and stacked **`anima-turbo-lora-v0.2` at `28 steps, CFG 6.5, dpmpp_2m_sde/karras`**.
3. **Missing Presets & Turbo Profile**
   - Only **5 of 19** Anima models had per-model presets in `model-presets.ts`, and `sampling-profiles.ts` had **no `anima` Turbo variant** (`One obsession_animaV5turbo` would have wrongly defaulted to 30 steps / CFG 4.5 / `er_sde`).
4. **Hardcoded Hires-Fix Refiner Sampler**
   - `src-tauri/src/workflow_graph.rs::attach_hires_fix_pass()` forced `dpmpp_2m_sde` + `karras` whenever `pipeline == "refiner"`, corrupting Anima hires passes.
5. **Missing Optional `ModelSamplingAuraFlow` Flow Shift & Standby Samplers**
   - `workflow_graph.rs` lacked optional `modelShift` (`ModelSamplingAuraFlow`) support for manual tuning, and `useAppController.ts` pre-connect lists omitted `er_sde`, `sgm_uniform`, and `beta`.
6. **28-Block LoRA Mismatch on 40-Block (2.9B) & 52-Block (3.8B) Models**
   - All **26 installed Anima LoRAs** target `blocks.0..27` (28 blocks), while **6 installed Anima models are 40-block (2.9B)** and **1 is 52-block (3.8B)**, with no block-remapping custom node installed in `ComfyUI/custom_nodes/`.

---

## 4. Controlled Visual Comparisons (RTX 4070 Ti SUPER, Seed `420420`)

All images live in `docs/migration/benchmarks/2026-12-24-anima-optimization/images/`:

- **Graph Parity:** [sheet_graph_parity.png](benchmarks/2026-12-24-anima-optimization/images/sheet_graph_parity.png) (`parity_official.png` vs `parity_kirea.png` — **`MSE = 0.0`**, bit-exact match)
- **Before vs After (`anima-aesthetic-v1.1`):** [sheet_aesthetic_before_after.png](benchmarks/2026-12-24-anima-optimization/images/sheet_aesthetic_before_after.png)
  - **`before_aesthetic_bad.png`** (`dpmpp_2m_sde / karras / 28s / CFG 6.5`, SDXL neg): severely over-cooked white hair with harsh black sketch lines, deformed multi-segmented robotic hand, crushed coat shadows.
  - **`after_aesthetic_ersde.png`** (`er_sde / simple / 30s / CFG 4.0`, official Anima neg): crisp clean anime linework, accurate two hands holding porcelain teacup, warm cafe window lighting, expressive amber eyes, detailed brass buttons.
  - **`after_aesthetic_euler.png`** (`euler / simple / 30s / CFG 3.5`, official Anima neg): equally clean anatomy with softer cinematic cel shading.
- **2.9V8 Broken Modes:** [sheet_29v8_before_modes.png](benchmarks/2026-12-24-anima-optimization/images/sheet_29v8_before_modes.png)
  - **`before_29v8_bad.png`** (`dpmpp_2m_sde / karras / 28s / CFG 6.5`): extreme orange/yellow contrast burn and heavy hatching artifacts.
  - **`before_29v8_cfg1.png`** (`euler / simple / 28s / CFG 1.0`): washed-out low-contrast haze (reproduces `2026-12-19` runs).
- **Kaleido Broken Mode:** [before_kaleido_bad.png](benchmarks/2026-12-24-anima-optimization/images/before_kaleido_bad.png) (`dpmpp_2m_sde / karras / 28s / CFG 6.5`): **3-hand anatomy failure** (two red knitted hands under chin + random black gloved hand holding a tiny teacup).

> **Remaining 20 cases paused cleanly:** Mid-run at case 9/28, `C:\Users\Harris\AppData\Local\hermes\tools\llamacpp-cuda-12969-win32-x64\llama-server.exe` (`PID 756036`, spawned by `Hermes.exe`) occupied ~12 GiB VRAM (leaving `2,241–2,336 MiB` free VRAM and `3.0–3.3 GiB` free RAM). We did not terminate that user process. Re-run `node scripts/verify-anima-optimization.mjs` once VRAM is free to complete the remaining per-model sweep renders.

---

## 5. Complete Installed Anima Inventory & Final Recommended Defaults

Shared companion dependencies verified present & valid in `ComfyUI/models/`:
- **Text Encoder:** `text_encoders\qwen_3_06b_base.safetensors` (`1,192,135,096` B, `310` BF16 tensors)
- **VAE:** `vae\qwen_image_vae.safetensors` (`253,806,246` B, `194` BF16 tensors)
- **Anima LoRAs:** `26` files under `loras\anima\` — **all 26 target 28 blocks (`blocks.0..27`)** (note: `rimixao5050.safetensors` flagged above).

All **19 installed Anima diffusion models** now resolve to explicit per-model presets (verified in `tests/unit/anima-optimization.test.ts`):

| Model (`diffusion_models\anima\`) | Blocks / Dtype / Size | Workflow | Sampler / Scheduler | Steps | CFG | Shift | Notes |
|---|---:|---|---|---:|---:|---:|---|
| `One obsession_animaV5turbo.safetensors` | 28 · F16 · `3,988.5 MiB` | `t2i_anima_base` | `euler` / `simple` | `8` | **`1.0` (locked)** | Native `3.0` | Copied from Downloads; Turbo distilled |
| `anima-aesthetic-v1.1.safetensors` | 28 · BF16 · `3,988.5 MiB` | `t2i_anima_base` | `er_sde` / `simple` | `30` | `4.0` | Native `3.0` | Official CircleStone Labs default |
| `2.9V8.safetensors` | 40 · BF16 · `5,572.5 MiB` | `t2i_anima_base` | `euler_ancestral` / `simple` | `32` | `4.5` | Native `3.0` | Creator notes; 28-block LoRA warning |
| `Kaleido.safetensors` | 40 · BF16 · `5,572.6 MiB` | `t2i_anima_base` | `er_sde` / `sgm_uniform` | `30` | `4.8` | Native `3.0` | Embedded metadata; 28-block LoRA warning |
| `One obsession_anima29B_v2.safetensors` | 40 · BF16 · `5,572.6 MiB` | `t2i_anima_base` | `euler_ancestral` / `normal` | `30` | `4.5` | Native `3.0` | Creator notes; 28-block LoRA warning |
| `DeltaMix 3.8B V8.safetensors` | 52 · BF16 · `7,156.6 MiB` | `t2i_anima_base` | `euler_ancestral` / `sgm_uniform` | `32` | `4.5` | Native `3.0` | Native `qwen_3_06b_base` only; 52-block warning |
| `NovaCartoonAMV30.safetensors` | 40 · BF16 · `5,572.5 MiB` | `t2i_anima_base` | `euler_ancestral` / `normal` | `25` | `5.0` | Native `3.0` | Cartoon/toon `score_9` prefix |
| `NovaAnimeAMV802B.safetensors` | 28 · BF16 · `3,988.5 MiB` | `t2i_anima_base` | `euler_ancestral` / `normal` | `28` | `5.0` | Native `3.0` | Creator score tags |
| `BlackberryPieAnima.safetensors` | 28 · BF16 · `3,988.5 MiB` | `t2i_anima_base` | `er_sde` / `normal` | `30` | `4.5` | Native `3.0` | Pie series creator notes |
| `Atomix_Anima_V2.safetensors` | 28 · BF16 · `3,988.5 MiB` | `t2i_anima_base` | `er_sde` / `simple` | `28` | `4.5` | Native `3.0` | Official Anima baseline |
| `DarkBubble_HyperB_A2.1.safetensors` | 28 · BF16 · `3,988.5 MiB` | `t2i_anima_base` | `euler_ancestral` / `normal` | `30` | `5.0` | Native `3.0` | GrimCel × Bubbly Pin-Up merge |
| `Diving-Anima_v9.0.safetensors` | 28 · BF16 · `3,988.5 MiB` | `t2i_anima_base` | `euler_ancestral` / `simple` | `24` | `4.0` | Native `3.0` | Embedded creator workflow (`864×1152`) |
| `Hoseki_LustrousMix_animaBaseV1_v1.safetensors` | 28 · BF16 · `3,988.5 MiB` | `t2i_anima_base` | `er_sde` / `simple` | `28` | `4.5` | Native `3.0` | Creator notes |
| `QualityLearningMaturaAnimaV10.safetensors` | 28 · FP16 · `4,051.2 MiB` | `t2i_anima_base` | `er_sde` / `simple` | `28` | `5.0` | Native `3.0` | Sublime / OGMustard (`score_7`) |
| `beretMix_Anima_MangaColor_v20.safetensors` | 28 · FP16 · `4,230.5 MiB` | `t2i_anima_base` | `er_sde` / `beta` | `32` | `4.0` | Native `3.0` | Contains baked VAE; runs with `qwen_image_vae` |
| `Rimixoa.safetensors` | 28 · BF16 · `3,988.5 MiB` | `t2i_anima_base` | `er_sde` / `simple` | `32` | `3.0` | Native `3.0` | `rimixao5050` already baked at `1.0` |
| `hentai_studio_quality-000008.safetensors` | 28 · BF16 · `3,988.5 MiB` | `t2i_anima_base` | `er_sde` / `simple` | `30` | `5.0` | Native `3.0` | Optional trigger words |
| `IrokaAnima-int8_convrot.safetensors` | 40 · INT8 · `3,176.7 MiB` | `t2i_anima_base` | `euler_ancestral` / `simple` | `25` | `5.5` | Native `3.0` | INT8 ConvRot caveat; pending live test |
| `Anima-2.9B-preview-v1_int8_convrot.safetensors` | 40 · INT8 · `2,939.7 MiB` | `t2i_anima_base` | `euler` / `sgm_uniform` | `28` | `4.5` | Native `3.0` | Early preview INT8; superseded on 16 GB VRAM |

Also added preset for copied Downloads checkpoint: **`SteinIllustrious-V17-2.safetensors`** (`illustrious`, `t2i_illustrious_base`, `dpmpp_2m / karras`, `32` steps, `CFG 4.5`).

---

## 6. Code & Model Intelligence Changes Verified

- **`src/shared/types.ts`:** added optional `modelShift?: number | null` to `GenerationRequest` & `LoraRecipeSettings`.
- **`src/shared/sampling-profiles.ts`:** added `anima_turbo_txt2img` / `anima_turbo_img2img` (`8/10` steps, `euler/simple`, `CFG 1.0` locked), updated `anima_base` CFG to official `4.0`, tracked `modelShift` in `isProfileCustomized`.
- **`src/shared/model-presets.ts`:** expanded Anima presets from `5 → 19` (100% coverage) + `SteinIllustrious-V17-2` + optional `modelShift` propagation.
- **`src/shared/model-intelligence.ts`:** surfaced Anima size/variant tags (`Turbo`, `2.9B`, `3.8B`) and `shift` in `summarizeModelPreset`.
- **`src-tauri/src/workflow_graph.rs`:** added optional `ModelSamplingAuraFlow` node (`"31"`) when `modelShift` is explicitly set (leaving `None` bit-exact with ComfyUI native `shift=3.0`), fixed `attach_hires_fix_pass()` to preserve Anima's sampler/scheduler instead of forcing `dpmpp_2m_sde/karras`, and added 4 non-blocking Anima quality-guard warnings (`cfg > 6.0`, non-turbo `cfg <= 1.5`, turbo `cfg > 2.0 / steps > 14`, `dpmpp_2m_sde + karras`, and 28-block LoRA on 40/52-block checkpoints).
- **`src/renderer/app/useAppController.ts`:** added `er_sde`, `sgm_uniform`, and `beta` to standby sampler/scheduler lists.
- **`src/renderer/components/create/useCreateController.ts` & `src/renderer/App.tsx`:** propagated `modelShift`, auto-applied target presets when switching architecture or Turbo↔Base variant (preserving custom overrides within the same architecture/variant), and auto-populated Anima negative prompt over empty/generic SDXL defaults.
- **`src/renderer/components/create/CreateGenerationSidebar.tsx`:** added optional `Flow Shift` slider (`0.5–12.0`, `Reset` to `Native (3.0)`) for Anima.

### Verification Evidence
- `tsc --noEmit`: **0 errors**
- Vitest: **28/28 files, 278/278 passed** (`621 ms`), including new `tests/unit/anima-optimization.test.ts`
- `cargo fmt -- --check`: **clean**; `cargo clippy --all-targets -- -D warnings`: **0 warnings**; `cargo test --lib workflow_graph`: **7/7 passed** (`0.00 s`)
- Release build: `kirea-studio.exe`, `Kirea-Studio-Setup-1.1.1-win-x64.exe` (`9.47 MiB`), `release/latest.yml`, `verify-release-version.mjs` **passed (`v1.1.1`)**
- Live CDP check on rebuilt `kirea-studio.exe`: `scanModels()` indexed **217** models (`19` Anima diffusion models + `SteinIllustrious-V17-2`), pruned both `.part` files, and verified live `validateJob()` warnings fire cleanly for bad/turbo-hot configs with `[]` issues on clean Turbo config.

---

## 7. Research Sources
- Official ComfyUI template bundled locally: `comfyui_workflow_templates_json/templates/image_anima_base_v1.json` (`er_sde`, `simple`, `30` steps, `CFG 4.0`, `qwen_3_06b_base`, `qwen_image_vae`)
- ComfyUI `0.45.2` source: `comfy/supported_models.py` (`Anima` `shift: 3.0`), `comfy/model_detection.py`, `comfy/model_base.py`, `comfy/text_encoders/anima.py`
- CircleStone Labs / Hugging Face: [circlestone-labs/Anima](https://huggingface.co/circlestone-labs/Anima)
- Installed Civitai model cards (`.civitai.info`) & embedded safetensors metadata (`Kaleido`, `Diving-Anima_v9.0`, `Rimixoa`, `beretMix_Anima_MangaColor_v20`, `2.9V8`, `DeltaMix 3.8B V8`, `One obsession_anima29B_v2`, `NovaCartoonAMV30`, `NovaAnimeAMV802B`, `BlackberryPieAnima`, `DarkBubble_HyperB_A2.1`, `Hoseki_LustrousMix_animaBaseV1_v1`, `QualityLearningMaturaAnimaV10`, `IrokaAnima-int8_convrot`, `Anima-2.9B-preview-v1_int8_convrot`, `hentai_studio_quality-000008`)
- Community guidance: Civitai Anima-Turbo / Anima-2.9B / SteinIllustrious V17 references, ComfyUI-Anima-2.9B block-expansion documentation
