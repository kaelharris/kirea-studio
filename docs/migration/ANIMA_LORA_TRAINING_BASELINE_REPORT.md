# Anima LoRA Training Baseline & Integration Report

**Date:** 2026-12-27  
**Branch:** `migration/kirea-rust-v2`  
**Hardware:** NVIDIA GeForce RTX 4070 Ti SUPER (`16,376 MiB` VRAM)  
**Baseline Verdict:** **Validated — no retraining required.**

---

## 1. Preserved Kuroha Training Baseline

All validated training artifacts and environments are preserved untouched outside git:

| Artifact | Path | Details |
| --- | --- | --- |
| Isolated Python venv | `%APPDATA%\ai-image-studio-desktop\training\anima-venv` | Python 3.12, PyTorch `2.11.0+cu128`, `transformers 5.27.1`, `accelerate 1.16.0`, `bitsandbytes 0.51.0` |
| Training repo | `%APPDATA%\ai-image-studio-desktop\training\anima-sd-scripts` | `kohya-ss/sd-scripts` `main` (`anima_train_network.py`) |
| Run archive | `%APPDATA%\ai-image-studio-desktop\training\anima-runs\kuroha_anima` | Dataset (`49` pairs), `dataset.toml`, `logs/train.log`, epoch `4..24` checkpoints |
| Installed LoRA | `ComfyUI\models\loras\anima\kuroha_anima.safetensors` | Epoch `24`, `194.6 MiB`, `1,020` keys (`28` DiT + `6` `llm_adapter` blocks), SHA-256 `2DF15A9B24919A52D52C5F90F34444CA2255A8BA39B2A237D122459A444260EF` |

### Exact Validated Hyperparameters

- **Base model:** `anima-aesthetic-v1.1.safetensors` (28-block BF16 DiT)
- **Companions:** `qwen_3_06b_base.safetensors` (text encoder) + `qwen_image_vae.safetensors` (2D VAE, `--vae_chunk_size=32 --vae_disable_cache`)
- **Network:** `networks.lora_anima`, `dim = 32`, `alpha = 16`, `train_llm_adapter=True`, `network_reg_lrs=.*llm_adapter.*=5e-05`
- **Schedule:** `learning_rate = 1e-4`, `AdamW8bit`, `cosine`, `lr_warmup_steps = 40`, `24` epochs, `repeats = 2`, `batch_size = 1`, `gradient_accumulation_steps = 2`, `save_every_n_epochs = 4`
- **Precision & Flow:** `bf16`, `--sdpa`, `--gradient_checkpointing`, `--timestep_sampling=sigmoid`, `--discrete_flow_shift=1.0`
- **Dataset TOML:** `shuffle_caption = false` (required with `--cache_text_encoder_outputs`), `keep_tokens = 1`, `caption_dropout_rate = 0.05`, `enable_bucket = true`, `bucket_no_upscale = true`, `bucket_reso_steps = 16`
- **Run stats:** `1,176 / 1,176` steps in `1h 06m 40s` (`3.37 s/it`), `~8.5 GiB` peak VRAM (`blocks_to_swap = 0`), `0` NaNs

---

## 2. Stress-Test Results (13 Renders, RTX 4070 Ti SUPER)

Transient ComfyUI rendered 13 controlled tests using identical Anima node wiring (`UNETLoader`, `CLIPLoader(type="stable_diffusion")`, `VAELoader`, `LoraLoaderModelOnly`, `EmptyLatentImage`, `KSampler`). ComfyUI was terminated in `finally:` and GPU verified idle (`0%` utilization, `13,954 MiB` free VRAM).

| Test ID | Checkpoint | LoRA / Remap | Strength | Time | Result | Visual Findings |
| --- | --- | --- | ---: | ---: | --- | --- |
| `S01_outfit_suit` | `anima-aesthetic-v1.1` (28b) | raw | `0.85` | 17.2s | PASS | Zero uniform bleed; purple hair tips, purple eyes, glasses, ear piercings preserved |
| `S02_outfit_gown` | `anima-aesthetic-v1.1` (28b) | raw | `0.85` | 16.1s | PASS | Clean emerald silk gown & gold heart pendant; side ponytail + piercings kept |
| `S03_angle_low_angry` | `anima-aesthetic-v1.1` (28b) | raw | `0.85` | 16.1s | PASS | Strong low-angle Dutch tilt, angry glare, cyan/magenta neon rain rim light |
| `S04_angle_profile_laugh` | `anima-aesthetic-v1.1` (28b) | raw | `0.85` | 16.1s | PASS | Natural open-mouth laugh, crinkled eyes, cream hoodie, warm autumn light |
| `S05_style_watercolor` | `anima-aesthetic-v1.1` (28b) | raw | `0.85` | 16.1s | PASS | Authentic cold-press watercolor & ink wash; softer muted violet palette |
| `S06_style_cyberpunk_noir` | `anima-aesthetic-v1.1` (28b) | raw | `0.85` | 16.1s | PASS | Cyan hologram reflections on black-framed glasses, noir chiaroscuro |
| `S07_pose_seated_reading` | `anima-aesthetic-v1.1` (28b) | raw | `0.85` | 16.1s | PASS | Clean seated armchair anatomy and hands holding book; gaze drifted to viewer |
| `S08_pose_action_kick` | `anima-aesthetic-v1.1` (28b) | raw | `0.85` | 16.2s | PASS | Dynamic full-body mid-air kick, side ponytail, crisp dojo perspective |
| `S09_multi_char` | `anima-aesthetic-v1.1` (28b) | raw | `0.85` | 16.1s | PASS (note) | Zero bleed onto blonde character; single-pass `2girls` split into two panels and softened Kuroha hair/eyes without explicit hair/eye tags |
| `S10_ckpt_28b_hoseki` | `Hoseki_LustrousMix` (28b) | raw | `0.80` | 16.1s | PASS (note) | Clean portrait, zero bleed; slightly softer blue-violet eyes at `0.80` |
| `S11a_ckpt_40b_29v8_unremapped` | `2.9V8` (40b) | raw | `0.75` | 24.3s | FAIL (expected) | **Identity lost:** generic black bob, amber eyes, missing purple tips & piercings |
| `S11b_ckpt_40b_29v8_remapped` | `2.9V8` (40b) | `28→40` | `0.75` | 24.2s | **PASS** | Same seed (`4111`) — **full Kuroha identity restored** with KIREA remap |
| `S12_ckpt_52b_deltamix_remapped` | `DeltaMix 3.8B V8` (52b) | `28→52` | `0.70` | 31.4s | **PASS** | Full identity, trench coat, lace dress, rainy Tokyo crosswalk bokeh |

### Recommended Inference Strengths

- **28-block base (`anima-aesthetic-v1.1`):** `0.75–0.90`
- **28-block alternate merges (`Hoseki_LustrousMix`, etc.):** `0.85–0.95`
- **40-block (2.9B, auto-remapped `28→40`):** `0.75–0.85`
- **52-block (3.8B, auto-remapped `28→52`):** `0.65–0.80`
- **Multi-character scenes:** explicitly restate Kuroha's core traits (`black hair with purple highlights, purple eyes, black-framed glasses, ear piercings`) or use inpainting/regional conditioning.

---

## 3. KIREA Studio Integration Summary

Reuses the existing training architecture with zero UI redesign and zero new dependencies:

- **`src/shared/types.ts`:** Extended `CharacterTrainingConfig` with optional Anima parameters (`trainLlmAdapter`, `llmAdapterLr`, `timestepSampling`, `discreteFlowShift`, `optimizerType`, `lrScheduler`, `lrWarmupSteps`, `blocksToSwap`, `qwen3Path`, `vaePath`, `samplePrompt`) and `TrainingCheckpointSummary` with `previewImagePath`.
- **`src/shared/training-presets.ts`:** Exported `ANIMA_CHARACTER_PRESET`, `recommendAnimaBlocksToSwap` (`0` for `>=14.5 GB`, `8` for `11.5–14.5 GB`, `16` below `11.5 GB`), `applyAnimaCharacterPreset`, and `validateTrainingDatasetItems`.
- **`external/training/sd_scripts_adapter.py`:** Added `--base_model_family anima`, `anima_train_network.py` lookup (`--sd_scripts_dir` / `KIREA_ANIMA_SD_SCRIPTS_DIR` / `%APPDATA%\...\training\anima-sd-scripts`), validated Anima TOML (`shuffle_caption = false`, `keep_tokens = 1`, `bucket_reso_steps = 16`), `networks.lora_anima` + `train_llm_adapter=True` + `network_reg_lrs`, `--sample_prompts` / `--sample_every_n_epochs` previews, and fixed tqdm regex to match both `loss=` and `avr_loss=`.
- **`src-tauri/src/training_manager.rs`:** Added `"anima"` to `SUPPORTED_BASE_MODEL_FAMILIES`, strict allowlist validation, family-aware Python & `sd-scripts` resolvers pointing to the preserved `anima-venv` / `anima-sd-scripts`, auto-resolution of `qwen_3_06b_base.safetensors` + `qwen_image_vae.safetensors`, Anima DiT header inspection (with advisory for 40/52-block bases), automatic dataset file/caption/trigger validation in preflight, `ResourceEngine` VRAM lease integration (already active — unloads ComfyUI before training), checkpoint preview lookup from `<output_dir>/sample/`, and Anima LoRA installation directly into `models/loras/anima/`.
- **`src/renderer/pages/TrainingPage.tsx`:** Included Anima `diffusion_model`/`checkpoint` entries in `trainableCheckpoints`, added `Anima (28-block DiT)` option, added **"Anima Character (Validated)"** preset card (auto-selects `anima-aesthetic-v1.1.safetensors` when installed), compact dataset validation pills, optional checkpoint preview prompt input, and checkpoint preview thumbnails.

---

## 4. Verification Evidence

- **Python adapter dry-run & compile:** `py_compile` + unit check verified `shuffle_caption = false`, `keep_tokens = 1`, `bucket_reso_steps = 16`, `networks.lora_anima`, `network_reg_lrs=.*llm_adapter.*=5e-05`, sample prompt generation, `anima_train_network.py` resolution, and `avr_loss=` regex parsing.
- **TypeScript:** `tsc --noEmit` passed (`0` errors).
- **Frontend unit tests:** `vitest run` passed **29/29 files, 292/292 tests** (including 6 tests in `training-presets.test.ts`).
- **Rust tests:** `cargo test --lib` passed **198 passed, 0 failed, 4 ignored** (12/12 in `training_manager::tests`, including Anima config validation, DiT block-count inspection, preview matching, and `loras/anima` install subdir).
- **Clippy & formatting:** `rustfmt --edition 2021` clean; `0` Clippy warnings in `training_manager.rs` after fixing 2 hints (`sort_by_key` and identical `if`/`else if` blocks). Pre-existing unrelated edits/warnings in `resource_engine.rs` and `tag_intelligence.rs` were left untouched.
- **Production build:** `vite build` (`789ms`) + `cargo build --release` (`1m 06s`). Updated installed binary at `C:\Users\Harris\AppData\Local\Kirea Studio\kirea-studio.exe` and adapter at `C:\Users\Harris\AppData\Local\Kirea Studio\training\sd_scripts_adapter.py`.
