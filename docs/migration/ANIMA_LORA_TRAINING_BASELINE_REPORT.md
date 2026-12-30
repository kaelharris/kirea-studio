# Anima LoRA Training Baseline & Integration Report

**Date:** 2026-12-27  
**Branch:** `migration/kirea-rust-v2`  
**Hardware:** NVIDIA GeForce RTX 4070 Ti SUPER (`16,376 MiB` VRAM)  
**Baseline Verdict:** **Validated — no retraining required.**

---

## 1. Frozen Kuroha Epoch 24 Training Baseline

All validated training artifacts and environments are frozen and preserved untouched outside git:

- **Freeze manifest:** `%APPDATA%\ai-image-studio-desktop\training\anima-baseline-kuroha-ep24.json` (Windows `+R` read-only)
- **Frozen LoRA:** `ComfyUI\models\loras\anima\kuroha_anima.safetensors` (Windows `+R` read-only, SHA-256 `2DF15A9B24919A52D52C5F90F34444CA2255A8BA39B2A237D122459A444260EF`)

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

### Automated Unit & Build Checks

- **Python adapter dry-run & compile:** `py_compile` + unit check verified `--qwen_image_vae_2d`, `--network_train_unet_only`, `--save_state`, `--save_last_n_epochs_state=1`, `--resume=`, `--n` negative prompt in Anima sample prompts, `shuffle_caption = false`, `keep_tokens = 1`, `bucket_reso_steps = 16`, `networks.lora_anima`, `network_reg_lrs=.*llm_adapter.*=5e-05`, `anima_train_network.py` resolution, and `avr_loss=` regex parsing.
- **TypeScript:** `tsc --noEmit` passed (`0` errors).
- **Frontend unit tests:** `vitest run` passed **29/29 files, 292/292 tests**.
- **Rust tests:** `cargo test --lib` passed **200 passed, 0 failed, 4 ignored** (including `anima_dataset_folder_import_sidecar_and_no_double_trigger` and `resume_state_lookup_and_mark_paused_behavior`).
- **Clippy & formatting:** `rustfmt --edition 2021` clean; `0` Clippy warnings in `training_store.rs`, `training_manager.rs`, and `lib.rs`. Pre-existing unrelated edits/warnings in `resource_engine.rs` and `tag_intelligence.rs` were left untouched.
- **Standalone Tauri production build:** `node .\node_modules\@tauri-apps\cli\tauri.js build --no-bundle` (`58.59s`, embeds `dist/` via `custom-protocol`). Installed `C:\Users\Harris\AppData\Local\Kirea Studio\kirea-studio.exe` (`36,502,528` bytes) and synced `sd_scripts_adapter.py` to both `target\release\training\` and `C:\Users\Harris\AppData\Local\Kirea Studio\training\`.

### Real Bugs Caught & Fixed During Live E2E

1. Bare `cargo build --release` omitted Tauri's `custom-protocol` feature (binary tried to load `http://localhost:5173`). Fixed by building with `tauri build --no-bundle`.
2. `import_training_dataset_folder` and `pause_character_training` were missing from `src-tauri/build.rs` and `src-tauri/capabilities/default.json`, causing Tauri ACL rejection at runtime. Added both permissions.
3. The Anima branch of `external/training/sd_scripts_adapter.py` omitted `--network_train_unet_only`, triggering `anima_train_network.py`'s assertion when `--cache_text_encoder_outputs` is enabled (`llm_adapter` lives inside the DiT and remains trained).
4. `src-tauri/target/release/training/sd_scripts_adapter.py` had a stale pre-fix copy preferred over `external/training/`. Synced both `target/release/training/` and installed `AppData\Local\Kirea Studio\training\`.
5. Also fixed: `create_dataset_in_db` rejecting `"anima"` architecture, `build_dataset_items` double-prefixing existing trigger tokens, sidecar `.txt` caption loading on folder import, and persistent `kirea-media://` access for `character_references` across restarts.

### Live End-to-End Verification Through `kirea-studio.exe` (`scripts/verify-anima-training-e2e.mjs`)

- **Zero console errors / zero runtime exceptions** (`errors: []`).
- **Frozen Kuroha check:** `frozen: true`, SHA-256 `2DF15A9B24919A52D52C5F90F34444CA2255A8BA39B2A237D122459A444260EF`.
- **Dataset import & captions:** `architecture: "anima"`, `addedCount: 2`, `captionedCount: 2`, `kirea-media://` thumbnail loaded (`1024×1024`), caption edit + bulk trigger prefix verified.
- **Preflight:** `ready: true`, `anima-venv\Scripts\python.exe`, `torch=2.11.0+cu128`, auto-resolved `qwen_3_06b_base.safetensors` & `qwen_image_vae.safetensors`.
- **Run 1 + Live Telemetry + Pause:** `40s` to Epoch 1 checkpoint → `PAUSED`, `3` progress & `3` telemetry events, `lastLoss: 0.0877`, **`peakVramUsedMB: 7494`** (`~7.3 GiB`), `stateDirExists: true`, `procsAfterPause: 0`, GPU reclaimed (`13,821 MiB` free).
- **Run 2 Resume + Preview + State Cleanup:** `58s` → `COMPLETED`, `resumedFromStateInLogs: true` (`--resume=`), `finalLoss: 0.1`, real **`896×1152`** checkpoint preview loaded via `kirea-media://`, `stateDirCleanedAfterComplete: true`.
- **Model Hub install:** Installed to `models\loras\anima\kirea_anima_e2e_temp_probe.safetensors` (`architecture: "anima"`).
- **40-block auto-remap generation:** `submitJob` (`t2i_anima_base`) on `2.9V8.safetensors` completed in `35s`; runtime log confirmed:
  `[anima] Auto-remapped LoRA 'anima\kirea_anima_e2e_temp_probe.safetensors' (28-block -> 40-block).`
- **Cleanup & idle state:** Temporary dataset, jobs, checkpoints, installed probe LoRA, generated image, and remapped cache removed. Final GPU: **`0%` utilization, `13,889 MiB` free VRAM**, **`0` residual training processes**.
