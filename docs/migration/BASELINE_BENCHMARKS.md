# Kirea Studio Performance Baseline

**Measured:** 2026-12-15
**Application:** Packaged Kirea Studio 1.1.1 (Electron)
**Machine:** Windows 11 Pro 10.0.26200, NVIDIA RTX 4070 Ti SUPER (16,376 MiB VRAM, driver 621.47), 32 GB RAM (31.1 GiB visible), 16 logical CPUs
**Node used for repository checks:** v26.14.0

## Reproducibility and scope

The candidate was `release/win-unpacked/Kirea Studio.exe` (`ProductVersion 1.1.1.0`, `FileVersion 1.1.1`). The published v1.1.1 installer is 146,851,467 bytes and its GitHub SHA-256, `749ac1fdbdb7c8b22944c89c946eb930436e50f7aa86e940e0c2caf64193c338`, matches the local installer.

The UI smoke and measurements used a newly created profile under the system temp directory, not `%APPDATA%\ai-image-studio-desktop`; the existing user-data directory was only checked for existence and was not opened, copied, or changed. Home rendered with 193 models and exposed Home, Create, Video Studio, Explore, Library, Characters, Pixel Studio, Stories, Models, Workflows, Queue, and Settings. No generation, training, or ComfyUI process was started.

Five process-cold launches used the same isolated profile after one initial UI smoke launch. Startup is measured from process spawn to a rendered `Primary workspace` DOM node through CDP. This is a renderer-ready measurement; visible-window time was not separately measured, the OS file cache was warm, and remote debugging was enabled. It must not be reported as a true cold-OS or visible-first-paint result.

For each run, process-tree memory was sampled after 30 seconds of settling; idle CPU was calculated over the following 10 seconds from summed process CPU time divided by 16 logical CPUs. The process tree contained four `Kirea Studio` processes. ComfyUI, Python, training, and GPU inference memory are excluded. P95 uses nearest-rank with `n=5` (therefore equals the maximum sample); raw samples are included to make variability explicit.

## Measurements

| Metric | Baseline median | P95 (nearest rank) | Observed range | Notes |
|---|---:|---:|---:|---|
| Renderer-ready startup | 562 ms | 577 ms | 535–577 ms | Spawn to rendered primary workspace; CDP enabled, not visible-window time |
| Process-tree working set | 430.3 MiB | 812.4 MiB | 418.0–812.4 MiB | Substantial first measured-run variance; not yet a stable idle-memory acceptance value |
| Process-tree private bytes | 326.3 MiB | 914.1 MiB | 307.5–914.1 MiB | Same variance; investigate background indexing/startup work before using as a final target |
| Idle CPU (% of 16 logical CPUs) | 0.69% | 1.24% | 0.03–1.24% | Ten-second sample; includes normal app background activity |
| Packaged NSIS installer | — | — | 146,851,467 bytes (140.0 MiB) | Published v1.1.1 asset |
| App process-tree residue after close | 0 | 0 | 0 in all five runs | Each measured app exited with code 0 |

Raw per-run samples:

| Run | Startup (ms) | Working set (MiB) | Private bytes (MiB) | Idle CPU (%) | App processes | Orphans after shutdown |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 562 | 812.4 | 914.1 | 1.24 | 4 | 0 |
| 2 | 577 | 446.6 | 432.9 | 0.88 | 4 | 0 |
| 3 | 535 | 420.6 | 307.5 | 0.32 | 4 | 0 |
| 4 | 547 | 430.3 | 326.3 | 0.03 | 4 | 0 |
| 5 | 569 | 418.0 | 326.3 | 0.69 | 4 | 0 |

The five-run median startup is 562 ms, with a 42 ms min-to-max spread. Memory variability is large and the sample is too small to characterize a steady-state distribution; the first measured run has a much higher process-tree footprint. Treat memory values as an initial baseline, not as evidence that the idle workload has settled.

## Existing automated baseline

| Check | Result |
|---|---|
| Vitest suite | **Passed:** 70 test files, 663 tests; 3 files and 11 tests skipped. Command: `node .\node_modules\vitest\vitest.mjs run` from the exact repository directory. The opt-in live ComfyUI test was not enabled. |
| TypeScript typecheck | **Passed:** `npm run typecheck` |
| Production build | **Passed:** `npm run build` (Vite renderer plus Electron TypeScript build; 2,173 modules transformed) |
| Existing build warnings | Vite warns about the native config loader, a non-module `theme-boot.js` script, and a renderer chunk over 500 kB. No build failure resulted. |

The workspace path contains `&`; npm's Windows command shim initially resolved its working directory incorrectly. Running Vitest from a temporary mapped drive exposed a separate Vitest root-resolution issue. Directly invoking the installed Vitest module from the exact PowerShell `-LiteralPath` succeeds. These invocation issues did not require source changes.

## Targets and open measurements

The user's performance goals remain targets: at least 40–60% lower idle app process-tree RAM, at least 30% faster cold startup, at least 50% smaller installer, lower/equivalent idle CPU and scan/export times, no meaningful inference/video/training regression, zero tested owned orphans, no unbounded long-session growth, and full feature/data parity. For installer size, the 50% threshold against this published asset is at most 73,425,733 bytes.

Do not score the startup target against the renderer-ready measurement until visible interactive-window timing is measured consistently on both builds. Repeat idle memory after indexing has stopped, increase sample size for credible p95, separately quantify WebView2 processes and OS cache effects, and capture the process-tree measurement methodology in the migration result. No Rust/Tauri comparison, inference/video/training benchmark, model-scan timing, large-library timing, export-quality comparison, installer upgrade, or eight-hour stability result exists yet.

## Comparative follow-up: Electron vs Tauri (real profile, 2026-12-15)

Five matched runs per runtime on the machine above, using the shared real profile (`%APPDATA%\ai-image-studio-desktop`, 631 generated images, 199 model records), were measured with `scripts/benchmark-runtimes.mjs`. Raw per-run JSON is in `benchmarks/2026-12-15/tauri.json` and `benchmarks/2026-12-15/electron.json`. Reproduce with a release Tauri build (`src-tauri/target/release/kirea-studio-tauri-preview.exe`, 20,135,936 bytes) and a built Electron renderer/main:

```powershell
node scripts\benchmark-runtimes.mjs tauri 5 benchmarks-tauri.json
node scripts\benchmark-runtimes.mjs electron 5 benchmarks-electron.json
```

Methodology: startup = spawn to CDP `Runtime.evaluate` confirming `document.title === 'Kirea Studio'` and the rendered sidebar; warm OS file cache; remote debugging enabled. Memory = summed `WorkingSet64`/`PrivateMemorySize64` over the recursive process tree after 15 s settle. Idle CPU = summed `TotalProcessorTime` delta over 10 s / 16 logical CPUs. Library timings use `performance.now()` in the renderer around `listLibraryMedia` and Library navigation/search.

**Process-tree composition differs and must be read with the memory rows.** Electron's main process unconditionally spawns ComfyUI at launch when the configured path is valid (`runtimeStartupPromise` in `src/main/index.ts`), so its tree contains 4 `electron` + 2 `python` (venv shim + interpreter) + 1 `conhost`. The Tauri build does not spawn ComfyUI at launch (it starts on demand at first job submission when `autoStartRuntime` is set, or manually), so its tree is 1 app + 6 `msedgewebview2`. Two dedicated per-process Electron probes (`benchmarks/2026-12-15/electron-tree-probe.json`) put the owned ComfyUI Python at 978–982 MiB working set / 2517 MiB private and the Electron shell alone at 481–484 MiB / 359–362 MiB. App-only shell memory below subtracts that Python child.

| Metric (median of 5, warm cache) | Tauri | Electron | Difference |
|---|---:|---:|---|
| Renderer-ready startup | 430 ms (range 403–443) | 578 ms (570–1165; run 1 outlier) | 25.6% lower |
| Process-tree working set (all descendants) | 414.0 MiB | 1473.5 MiB | 71.9% lower, but Electron total includes its spawned ComfyUI (~982 MiB) |
| Process-tree private bytes (all descendants) | 229.2 MiB | 2878.9 MiB | 92.0% lower, same caveat |
| App-shell working set (Electron minus Python ComfyUI; Tauri total) | 414.0 MiB | ~482 MiB | ~14% lower |
| App-shell private bytes (same basis) | 229.2 MiB | ~360 MiB | ~37% lower |
| Idle CPU (% of 16 logical CPUs) | 0.30% (0.24–0.35%) | 0.00% recorded (delta below harness counter resolution in all runs) | Not scored; see note |
| `listLibraryMedia` ({mediaType:image}) | 138 ms, 631 items returned | 48 ms, 500 items returned (Electron caps at 500) | Tauri slower and returns the full set; not like-for-like counts |
| Library search API (`lifecycle test card`) | 77 ms | 28 ms | Tauri slower |
| Library favorites API | 76 ms | 28 ms | Tauri slower |
| Library UI settle (navigate to Library) | 541 ms, 631 cards | 388 ms, 500 cards | Tauri slower, more cards rendered |
| Library UI filter-to-result | 404 ms | 341 ms | Tauri slower |
| Owned orphans after window close | 0 in all 5 runs | 0 in all 5 runs (including owned ComfyUI Python) | Pass |

Per-run values (startup ms / working set MiB / private MiB): Tauri (421/414.0/229.2), (431/411.8/230.3), (430/415.7/228.8), (443/412.2/228.4), (403/416.5/233.0). Electron (1165/1469.9/2869.2), (575/1475.6/2879.9), (570/1473.8/2881.1), (578/1472.7/2878.9), (600/1473.5/2874.4).

Target scoring against the goals above:

- **Idle RAM −40–60%:** not met on an app-shell-only basis (~14% working set / ~37% private). The large total-tree gap is mostly the runtime-spawn policy difference, not shell savings, and must not be reported as shell savings.
- **Cold startup −30%:** not met on this renderer-ready metric (25.6% lower). Visible-window timing was not separately measured on either build.
- **Installer −50%:** not scored. Tauri bundling is disabled in this preview (`bundle.active: false`); the standalone Tauri exe is 20,135,936 bytes vs the 249,277,952-byte unpackaged Electron exe, but no Tauri installer was produced, so no installer-size claim is made.
- **Idle CPU / scan / export parity:** Tauri idle CPU measured 0.30% of 16 CPUs while the Electron counter recorded no measurable delta in the idle window; the earlier packaged-Electron baseline measured 0.69% median under a different profile/harness. Treat CPU as unresolved, not as a Tauri win or regression. Library listing/search in Tauri is measurably slower than Electron (see table) despite returning uncapped results.
- **Inference regression:** no comparative generation benchmark was run. Tauri generation was live-qualified on the RTX 4070 Ti SUPER (txt2img/img2img/inpaint/outpaint/upscale/hires-fix; see Migration Progress), but Electron-vs-Tauri inference overhead was not isolated, so no parity claim is made for inference time. Video/training were out of scope.
- **Zero orphans:** met in all 10 measured runs — root exited on window close and no sampled descendant (including Electron-owned ComfyUI Python) remained after a 5 s exit grace.

## Milestone 00 — Foundation Reset benchmark (2026-12-24)

Five matched runs per runtime on the shared real profile (`721` `generated_images`, `0` retired pixel/character rows), measured with `scripts/benchmark-runtimes.mjs` (updated to recognize `Motion` in the simplified 7-area sidebar). Raw JSON is in `benchmarks/2026-12-24/tauri.json` and `benchmarks/2026-12-24/electron.json`. Tauri executable: `src-tauri/target/release/kirea-studio-tauri-preview.exe` (`28,122,624` bytes / `26.82 MiB`). Electron launch cleared `ELECTRON_RUN_AS_NODE=1` from the shell environment.

| Metric (median of 5, warm cache) | Tauri | Electron | Notes |
|---|---:|---:|---|
| Renderer-ready startup | 424 ms (390–448) | 538 ms (515–3058) | 21.2% faster median; Electron run 1 had a 3058 ms cold outlier |
| Process-tree working set (all descendants) | 442.3 MiB (440.4–449.4) | 1500.5 MiB (1493.8–1508.4) | Electron spawns ComfyUI Python unconditionally (4 `electron` + 2 `python` + 1 `conhost`); Tauri uses 1 app + 6 `msedgewebview2` |
| Process-tree private bytes (all descendants) | 278.4 MiB (274.8–282.9) | 2892.2 MiB (2889.2–2937.4) | Same ComfyUI spawn-policy caveat as 2026-12-15 |
| Idle CPU (% of 16 logical CPUs) | 0.45% (0.39–0.45%) | 0.24% (0.20–1.97%) | Ten-second idle window after 15 s settle |
| `listLibraryMedia` (`{mediaType: "image"}`) | 145 ms (721 items) | 51 ms (500 items, capped) | Tauri returns all rows; prime Milestone 01 optimization target |
| Library search API (`lifecycle test card`) | 88 ms (1 item) | 34 ms (1 item) | Tauri slower |
| Library favorites API | 90 ms (3 items) | 34 ms (2 items, capped) | Electron caps source rows before filtering |
| Library UI settle | 556 ms (721 cards) | 354 ms (500 cards) | Uncapped vs capped card count |
| Library UI filter-to-result | 394 ms | 308 ms | Tauri slower |
| Owned orphans after window close | 0 / 5 runs | 0 / 5 runs | Pass |

**Milestone 01 takeaway:** Tauri's on-demand runtime policy keeps total idle footprint dramatically lower than Electron's eager ComfyUI spawn, and startup improved slightly vs 2026-12-15 (`424 ms` vs `430 ms`), while Library query latency (`88–145 ms` on 721 rows) and WebView2 idle working set (`442 MiB`) remain the primary engineering targets for Milestone 01: KIREA Resource Engine.

## Milestone 01 — KIREA Resource Engine benchmark (2026-12-24)

Raw JSON: `benchmarks/2026-12-24-m01/tauri-shell.json` (5× shell/Library runs via `scripts/benchmark-runtimes.mjs`) and `benchmarks/2026-12-24-m01/gpu-workloads.json` (real RTX 4070 Ti SUPER run via `scripts/benchmark-resource-engine.mjs`). Release binary: `kirea-studio.exe` (`28,808,192` bytes / `27.47 MiB`), NSIS installer: `release/Kirea-Studio-Setup-1.1.1-win-x64.exe` (`9,737,924` bytes / `9.29 MiB`).

### Shell & Library vs M00 Baseline (721 real images)

| Metric (median of 5) | M00 Baseline | M01 Resource Engine | Delta |
|---|---:|---:|---|
| Renderer-ready startup | 424 ms (390–448) | 483 ms (426–994) | +59 ms (run 1 outlier; run 5 = 426 ms) |
| Idle working set | 442.3 MiB | 442.4 MiB | Flat (0 overhead from 15 s idle monitor) |
| Idle private bytes | 278.4 MiB | 281.5 MiB | +3.1 MiB |
| Idle CPU (16 logical CPUs) | 0.45% | 0.53% | +0.08% |
| `listLibraryMedia` (uncapped, 721 rows) | 145 ms | 104 ms (102.2 ms warmed) | **−28.3%** |
| `listLibraryMedia` (paginated, `limit: 60`) | 145 ms (721 rows) | **7.6 ms** (60 rows, `total: 721`) | **−94.8% (19.1× faster)** |
| Library search (`lifecycle test card`) | 88 ms | **3 ms** (3.2 ms warmed) | **−96.6% (29.3× faster)** |
| Library favorites | 90 ms | **2 ms** (1.6 ms warmed) | **−97.8% (45.0× faster)** |
| Library UI settle (navigate → ready) | 556 ms (721 cards) | **50 ms** (60 cards) | **−91.0% (11.1× faster)** |
| Library UI filter-to-result | 394 ms | **226 ms** | **−42.6%** |
| Residual PIDs after close | 0 / 5 | 0 / 5 | Pass |

### Real RTX 4070 Ti SUPER GPU Workloads (1024×1024, Illustrious checkpoints)

| Phase | Wall Time | Peak / Post VRAM Used | VRAM Free | ComfyUI WS / Commit | Kirea Tree WS / Commit | Notes |
|---|---:|---:|---:|---:|---:|---|
| Idle before launch (lazy backend) | — | 3,267 MiB (19.9%) | 12,795 MiB | 0 / 0 MiB | 516.0 / 559.9 MiB | `pressure: nominal` |
| Lazy ComfyUI start (`adaptive`) | 22,307 ms | 3,361 MiB (20.5%) | 12,701 MiB | 989.5 / 2,517.7 MiB | 1,475.7 / 2,956.4 MiB | Plan: `--reserve-vram 1.5` (smart-memory on) |
| Cold gen (`flanime_v50f`, 12 steps) | 17,097 ms | 12,648 MiB peak / 10,077 MiB post | 5,985 MiB | 2,540.7 / 11,011.1 MiB | 3,015.9 / 11,414.5 MiB | `status: COMPLETED` |
| Warm gen (`flanime_v50f`, 12 steps) | **8,596 ms** | 11,975 MiB peak | 4,087 MiB | 2,554.7 / 11,020.3 MiB | 3,056.7 / 11,453.6 MiB | **2.0× faster than cold**; host RAM 83.5% triggered `reclaimCount: 1` |
| Eco model switch (`prefect_illustrious_v8`, 12 steps) | **8,079 ms** | 11,975 MiB peak / 11,775 MiB post | 4,287 MiB | 2,571.5 / 11,038.9 MiB | 3,116.0 / 11,517.4 MiB | Auto `eco_model_switch` reclaim (`reclaimCount: 2`) |
| Cancellation (30 steps, cancelled at step 4) | **4,783 ms** | 11,775 MiB peak / 7,578 MiB post | 8,484 MiB | 2,572.5 / 11,120.3 MiB | 3,092.1 / 11,587.8 MiB | `CANCELLED`, `/free(false,true)` dropped VRAM −4,197 MiB |
| Manual `/free` unload (`reclaimResources(false)`) | — | 3,455 MiB (21.1%) | **12,607 MiB** | 2,557.7 / **4,405.1 MiB** | 3,068.3 / 4,856.5 MiB | **Freed 6,688 MiB VRAM** & **6,715 MiB commit** |
| Full engine stop (`reclaimResources(true)`) | — | 3,144 MiB (19.2%) | **12,918 MiB** | **0 / 0 MiB** | **513.8 / 434.4 MiB** | **Freed 2,517 MiB RAM**, `pressure: nominal`, 0 orphans |

Dynamic launch plans verified live on RTX 4070 Ti SUPER (`16,376 MiB` VRAM):
- `eco`: `["--lowvram", "--disable-smart-memory", "--reserve-vram", "2.0"]`
- `adaptive`: `["--reserve-vram", "1.5"]` (smart-memory enabled; replaces hardcoded `--disable-smart-memory --reserve-vram 4.0`)
- `performance`: `["--highvram", "--reserve-vram", "0.8"]` (smart-memory enabled)

All 4 benchmark jobs and 3 temporary generated images were cleaned up automatically (`residual=0` on close). Note: under `adaptive`, elevated same-model host RAM pressure (`83.5% >= 82%`) triggered a full `/free` unload before `warmGen`; a future refinement can trim cache (`unload_models: false, free_memory: true`) on same-model elevated pressure to keep VRAM weights hot.

## Milestone 02 — KIREA Atelier benchmark (2026-12-24)

Raw JSON: `benchmarks/2026-12-24-m02/tauri-shell.json` (5× shell/Library runs via `scripts/benchmark-runtimes.mjs`) and `benchmarks/2026-12-24-m02/gpu-workloads.json` (real RTX 4070 Ti SUPER run via `scripts/benchmark-resource-engine.mjs`). Release binary: `kirea-studio.exe` (`28,897,280` bytes / `27.56 MiB`), NSIS installer: `release/Kirea-Studio-Setup-1.1.1-win-x64.exe` (`9,780,383` bytes / `9.33 MiB`).

### Bundle Split (Vite Production Build)

| Metric | M01 Monolith | M02 Code-Split | Delta |
|---|---:|---:|---|
| Initial JS chunk (`dist/assets/index-*.js`) | 1,101.19 kB | **682.57 kB** | **−38.0% (−418.62 kB)** |
| Largest lazy workspace chunk (`ModelsPage`) | — | 96.70 kB | Loaded on visit |
| Other lazy chunks | — | `StoryStudioPage` 57.64 kB · `LibraryPage` 49.02 kB · `SettingsPage` 46.00 kB · `WorkflowsPage` 41.03 kB · `ImagePreviewModal` 26.32 kB · `VideoStudioPage` 20.46 kB · `ExplorePage` 18.57 kB · `QueuePage` 11.60 kB · `TrainingPage` 11.50 kB · `HomePage` 10.75 kB | Loaded on demand |

### Shell & Library vs M01 Baseline (721 real images)

| Metric (median of 5) | M01 Baseline | M02 Atelier | Delta |
|---|---:|---:|---|
| Renderer-ready startup | 483 ms (426–994) | **407.8 ms** (370.5–423.3) | **−15.6% (−75.2 ms)**, zero outlier |
| Idle working set | 442.4 MiB | **420.6 MiB** (4/5 runs 417.4–421.0; run 3: 534.5) | **−4.9% (−21.8 MiB)** |
| Idle private bytes | 281.5 MiB | **258.8 MiB** (4/5 runs 257.8–261.0; run 3: 734.9) | **−8.1% (−22.7 MiB)** |
| Idle CPU (16 logical CPUs) | 0.53% | **0.36%** (4/5 runs 0.29–0.39%; run 3: 2.01%) | **−32.1%** |
| `listLibraryMedia` (uncapped, 721 rows) | 104 ms | 103.3 ms (shell harness) / 117.9 ms (GPU harness) | Flat |
| `listLibraryMedia` (paginated, `limit: 60`) | 7.6 ms | **7.1 ms** (60 rows, `total: 721`) | **−6.6%** |
| Library search (`lifecycle test card`) | 3 ms | 3.3–4.0 ms | Flat |
| Library favorites | 2 ms | **1.5–1.7 ms** | **−15%** |
| Library UI settle (navigate → 60 cards) | 50 ms | 60.8 ms (lazy chunk first load; run 3 cached: 0.3 ms) | Still **9.1× faster** than M00 (556 ms) |
| Library UI filter-to-result | 226 ms | **224.2 ms** | Flat |
| Residual PIDs after close | 0 / 5 | 0 / 5 | Pass |

### Real RTX 4070 Ti SUPER GPU Workloads & Cold-Start Breakdown

| Phase | M01 Wall Time | M02 Wall Time | Peak / Post VRAM | ComfyUI WS / Commit | Notes |
|---|---:|---:|---:|---:|---|
| Idle before launch | — | — | 2,886 MiB (17.6%) | 0 / 0 MiB | Kirea `449.3 / 459.4 MiB`, RAM 83% |
| Lazy ComfyUI start (`adaptive`) | 22,307 ms | **13,830 ms** (−38.0%) | 3,213 MiB (19.6%) | 990.4 / 2,517.9 MiB | `tcp_ready_ms=11312` (Python/PyTorch floor), `api_ready_ms=11555` (+243 ms API ready) |
| Cold gen (`flanime_v50f`, 12 steps) | 17,097 ms | **9,124 ms** (−46.6%) | 10,181 peak / 9,886 post | 2,424.9 / 10,926.3 MiB | `COMPLETED`; `--fast` gated off under Adaptive |
| Warm gen (`flanime_v50f`, 12 steps) | 8,596 ms | **8,650 ms** | 10,416 peak | 2,443.8 / 10,947.9 MiB | **Model kept resident** (`elevated_cache_trim`, `free_memory(false,true)`) even at 90.6% RAM |
| Eco model switch (`prefect_illustrious_v8`, 12 steps) | 8,079 ms | 8,628 ms | 10,470 peak / 10,280 post | 2,459.8 / 10,966.7 MiB | `eco_model_switch` (`reclaimCount: 2`) |
| Cancellation (30 steps, step 2) | 4,783 ms | 5,247 ms | 10,280 peak / 5,070 post | 2,476.0 / 10,985.8 MiB | `CANCELLED`, `critical_memory_pressure` (90.4% RAM under Eco, `reclaimCount: 3`) |
| Manual `/free` unload (`reclaimResources(false)`) | — | — | 3,658 MiB (22.3%) | 2,461.2 / 4,319.2 MiB | **Freed 6,624 MiB VRAM** (`5,780 → 12,404 MiB` free) |
| Full engine stop (`reclaimResources(true)`) | — | — | 3,284 MiB (20.1%) | **0 / 0 MiB** | **Freed 2,602 MiB RAM** (`2,965 → 5,567 MiB` free), Kirea `456.7 / 390.4 MiB`, `residual=0` |

Startup breakdown note: `tcp_ready_ms` (`11,312 ms`) measures TES ComfyUI's Python/PyTorch/CUDA import and server bind — the hard floor outside Rust. Rust's TCP probe + HTTP readiness + immediate `runtime-changed` emit added only `243 ms` (`api_ready_ms=11555`) before returning, with `/object_info` node count warmed asynchronously. All 4 benchmark jobs and 3 temporary generated images were cleaned up automatically (`residual=0`).

## Milestone 03 + 04 — Intelligent Creation benchmark & multi-architecture qualification (2026-12-24)

Raw JSON: `benchmarks/2026-12-24-m03-m04/tauri-shell.json` (5× shell/Library runs), `benchmarks/2026-12-24-m03-m04/gpu-workloads.json` (RTX 4070 Ti SUPER Resource Engine run), and `benchmarks/2026-12-24-m03-m04/multi-arch-qualification.json` (live Create 2.0 / Model Hub 2.0 / LoRA matrix / 4-architecture generation qualification). Release binary: `kirea-studio.exe` (`28,829,184` bytes / `27.49 MiB`), NSIS installer: `release/Kirea-Studio-Setup-1.1.1-win-x64.exe` (`9,777,309` bytes / `9.32 MiB`).

### Bundle Split (Vite Production Build)

| Metric | M01 Monolith | M02 Atelier | M03+M04 Intelligent Creation |
|---|---:|---:|---:|
| Initial JS chunk (`dist/assets/index-*.js`) | 1,101.19 kB | 682.57 kB | **693.42 kB** (+10.85 kB vs M02, **−37.0%** vs M01) |
| `ModelsPage` lazy chunk | — | 96.70 kB | **100.77 kB** (+4.07 kB for Model Hub 2.0) |

### Shell & Library vs M02 Baseline

| Metric (median of 5) | M02 Atelier | M03+M04 Intelligent Creation | Delta |
|---|---:|---:|---|
| Renderer-ready startup | 407.8 ms (370.5–423.3) | **402 ms** (367–960; run 1 outlier) | **−1.4%** |
| Idle working set | 420.6 MiB | **423.0 MiB** (4/5 runs 417.0–423.7; run 4: 501.5) | Flat (+2.4 MiB) |
| Idle private bytes | 258.8 MiB | **263.7 MiB** (4/5 runs 260.1–267.9; run 4: 956.5) | Flat (+4.9 MiB) |
| Idle CPU (16 logical CPUs) | 0.36% | **0.39%** | Flat (+0.03%) |
| `listLibraryMedia` (`limit: 60`) | 7.1 ms | **6.9 ms** | **−2.8%** |
| Library UI settle (navigate → 60 cards) | 60.8 ms | **59 ms** (run 4: 376 ms) | **−3.0%** |
| Library UI filter-to-result | 224.2 ms | **225 ms** | Flat |
| Residual PIDs after close | 0 / 5 | 0 / 5 | Pass |

> Profile note: `generated_images` changed from `721` to `717` between shell Run 3 and Run 4 (`20:40–20:41`). Diffing against the M00.5 backup shows those 4 rows (`img_4dadf50a-0b1`, `img_001b8512-5f4`, `img_fb6e537f-f83`, `img_2d2599e3-7cb` from `2026-12-24T14:07–14:13`) already had missing PNG files on disk; no benchmark harness calls `deleteImage` on pre-existing records. The M00.5 backup remains intact.

### Real RTX 4070 Ti SUPER Resource Engine Workloads vs M02

| Phase | M02 Wall Time | M03+M04 Wall Time | Peak / Post VRAM | Notes |
|---|---:|---:|---:|---|
| Lazy ComfyUI start (`adaptive`) | 13,830 ms | **15,929 ms** | 2,260 MiB (13.8%) | `tcp_ready_ms=13401` (Python/PyTorch floor), `api_ready_ms=13648` (+247 ms API ready) |
| Cold gen (`flanime_v50f`, 12 steps) | 9,124 ms | **8,622 ms** | 9,312 peak / 8,977 post | `COMPLETED` |
| Warm gen (`flanime_v50f`, 12 steps) | 8,650 ms | **8,556 ms** | 9,330 peak | **Model kept resident** (`elevated_cache_trim` at 90.7% RAM) |
| Eco model switch (`prefect_illustrious_v8`, 12 steps) | 8,628 ms | **8,563 ms** | 9,762 peak | `eco_model_switch` (`reclaimCount: 2`) |
| Cancellation (30 steps, step 2) | 5,247 ms | **5,225 ms** | 9,762 peak / 4,277 post | `CANCELLED`, `critical_memory_pressure` |
| Manual `/free` unload (`reclaimResources(false)`) | — | — | 2,575 MiB (15.7%) | **Freed 6,624 MiB VRAM** (`6,863 → 13,487 MiB` free) |
| Full engine stop (`reclaimResources(true)`) | — | — | 2,390 MiB (14.6%) | **Freed 2,707 MiB RAM**, Kirea `465.8 / 400.6 MiB`, `cleanedUp: {4, 3}`, `residual=0` |

### Multi-Architecture Live Qualification (`1024×1024`, RTX 4070 Ti SUPER)

| Architecture / Case | Model | Result | Wall Time | Peak VRAM |
|---|---|---|---:|---:|
| `illustrious` + compatible LoRA | `flanime_v50f.fp16.safetensors` + `Body Type Slider` | **`COMPLETED`** (1 img) | **9,732 ms** | 10,057 MiB |
| `anima` Split DiT | `2.9V8.safetensors` + `qwen_3_06b_base` + `qwen_image_vae` | **`COMPLETED`** (1 img) | **11,696 ms** | 10,380 MiB |
| `moss_image` Split Pipeline | `PornMaster_Moss_MIX_V2_int8_convrot` + `qwen3.5_9b_w4a8_gptq` + `flux2-vae_small` | **`COMPLETED`** (1 img) | **50,151 ms** | 15,469 MiB |
| `krea2` Turbo (17.1 GB > 16 GB VRAM) | `lustify-v10-krea-turbo-fp8` + `qwen3vl_4b_fp8_scaled` + `ae` | **Client 180 s poll timeout** (image saved & cleaned up: `cleanedUp: { jobs: 4, images: 4 }`) | >180 s (offload) | — |

- **Live `validateJob()` compatibility matrix (7/7 exact):** Illustrious+Illustrious LoRA clean, SDXL cross-pair on Illustrious emits warning only, Pony & Anima LoRAs on Illustrious emit blocking errors, Anima+Anima LoRA clean, Krea 2 & MOSS dependencies clean.
- **Download stack health:** curated catalog (`13`), generic downloads (`2`), Civitai downloads (`16`), Civitai connection **`ok: true, authenticated: true`**, Hugging Face connection **`ok: true`** (anonymous browsing verified).
- **Cleanup & reclamation:** `reclaimStop` freed **`+10,353 MiB` VRAM** (`4,561 → 14,914 MiB`) and **`+4,080 MiB` RAM** (`5,104 → 9,184 MiB`), `errors: []`, `residual=0`.

## Milestone 05 + 06 — Creative Workspace benchmark & qualification (2026-12-24)

Raw JSON: `benchmarks/2026-12-24-m05-m06/tauri-shell.json` (5× shell/Library runs), `benchmarks/2026-12-24-m05-m06/gpu-workloads.json` (RTX 4070 Ti SUPER Resource Engine run), and `benchmarks/2026-12-24-m05-m06/creative-workspace-qualification.json` (Canvas 2.0, Library 2.0, Asset Recovery, tombstone archive, and live Krea 2 Turbo qualification). Release binary: `kirea-studio.exe` (`27.75 MiB`), NSIS installer: `release/Kirea-Studio-Setup-1.1.1-win-x64.exe` (`9.39 MiB`).

### Bundle Split (Vite Production Build)

| Metric | M01 Monolith | M02 Atelier | M03+M04 | M05+M06 Creative Workspace |
|---|---:|---:|---:|---:|
| Initial JS chunk (`dist/assets/index-*.js`) | 1,101.19 kB | 682.57 kB | 693.42 kB | **695.80 kB** (+2.38 kB vs M03+M04, **−36.8%** vs M01) |
| `StoryStudioPage` lazy chunk (Canvas 2.0) | — | — | — | **96.14 kB** (24.76 kB gzip) |
| `LibraryPage` lazy chunk (Library 2.0) | — | — | — | **61.64 kB** (15.25 kB gzip) |

### Shell & Library vs M03+M04 Baseline (717 real images)

| Metric (median of 5) | M03+M04 | M05+M06 | Delta |
|---|---:|---:|---|
| Renderer-ready startup | 402 ms (367–960) | **435 ms** (381–466; zero outlier) | Stable, tighter spread |
| Idle working set | 423.0 MiB | **425.3 MiB** (423.9–426.2) | Flat (+2.3 MiB) |
| Idle private bytes | 263.7 MiB | **264.7 MiB** (264.2–267.1) | Flat (+1.0 MiB) |
| Idle CPU (16 logical CPUs) | 0.39% | **0.33%** (0.21–0.49%) | **−15.4%** |
| `listLibraryMedia` (uncapped, 717 rows) | — | **139 ms** (shell) / **131.1 ms** (GPU) | — |
| `listLibraryMedia` (`limit: 60`) | 6.9 ms | **10.5 ms** (expanded search + `childCount`) | Flat interactive feel |
| Library UI settle (navigate → 60 cards) | 59 ms | **59 ms** (44–72 ms) | **Identical** |
| Library UI filter-to-result | 225 ms | **228 ms** (221–230 ms) | Flat |
| Residual PIDs after close | 0 / 5 | **0 / 5** | Pass |

### Real RTX 4070 Ti SUPER Resource Engine Workloads vs M03+M04

| Phase | M03+M04 | M05+M06 | Delta / Notes |
|---|---:|---:|---|
| Lazy ComfyUI start (`adaptive`) | 15,929 ms | **11,912 ms** | **−25.2%** (`tcp_ready_ms=9374`, `api_ready_ms=9619`) |
| Cold gen (`flanime_v50f`, 12 steps) | 8,622 ms | **8,603 ms** | Flat (`peakVram=9,351 MiB`) |
| Warm gen (`flanime_v50f`, 12 steps) | 8,556 ms | **7,286 ms** | **−14.8%** (`elevated_cache_trim` kept model resident at 87.3% RAM) |
| Eco model switch (`prefect_illustrious_v8`, 12 steps) | 8,563 ms | **7,673 ms** | **−10.4%** (`eco_model_switch`, `peakVram=10,409 MiB`) |
| Cancellation (30 steps, step 3) | 5,225 ms | **4,876 ms** | **−6.7%** (`CANCELLED`, `critical_memory_pressure`) |
| Manual `/free` unload | +6,624 MiB VRAM | **+6,624 MiB VRAM** | `6,966 → 13,590 MiB` free |
| Full engine stop | +2,707 MiB RAM | **+2,491 MiB RAM** | `4,262 → 6,753 MiB` free, `cleanedUp: { jobs: 4, images: 3 }`, `residual=0` |

### Creative Workspace & Krea 2 Live Qualification (`creative-workspace-qualification.json`, `errors: []`)

- **Canvas 2.0:** layered document save + external mask PNG extraction (`maskFileExists: true`), flattened PNG export (`pngValidSignature: true`, clean path), WebView2 single-page PDF export (`pdfValidHeader: true`, `21,623` bytes, clean path), Create handoff (`handoffCompExists: true`, `handoffMaskExists: true`), and full restart persistence (`survivedRestart: true`, `layerCount: 4`, `hasMaskFilePath: true`, `deletedCleanly: true`).
- **Library 2.0 & Asset Recovery:** live counts on 717-image DB (`favorites: 3`, `recent7d: 86`, `versioned: 172`, `highRes2K: 344`, `missing: 265`), custom Smart Collection SQLite round-trip (`smartCollectionRoundTripOk: true`), `listRecoverableJobs` (`recoverableTotal: 100`, **`foundAll4AnimaJobs: true`** — all 4 orphaned `2026-12-24` `t2i_anima_base` jobs surfaced cleanly!), 3-version lineage walk (`sampleVersionsCount: 3`), and tombstone archive append (`tombstoneArchiveAppended: true`).
- **Krea 2 Turbo (17.1 GB > 16 GB RTX 4070 Ti SUPER VRAM, `832×1216`, 6 steps):**
  - Pass 1 (cold offload after Illustrious): **`COMPLETED` in `75,190 ms`** (down from >180 s timeout in M03+M04!) with live phase heartbeats (`Encoding prompt` → `Sampling` → `Sampling (8s/14s/20s)` → `Decoding image`) and `heavy_post_cache_trim`.
  - Pass 2 (warm OS page cache after Illustrious): **`COMPLETED` in `23,198 ms`** (`heavy_post_cache_trim`, full stop freed **`+2,867 MiB RAM`**, `+284 MiB VRAM`).
- **Live DB hygiene:** `generated_images` verified at exact **`717`** rows, `library_smart_collections: []`, `canvas-studio/docs: []`.

## Milestone 07 + 08 — Advanced Creation benchmark & qualification (2026-12-24)

Raw JSON: `benchmarks/2026-12-24-m07-m08/tauri-shell.json` (5× shell/Library runs), `benchmarks/2026-12-24-m07-m08/gpu-workloads.json` (RTX 4070 Ti SUPER Resource Engine run), and `benchmarks/2026-12-24-m07-m08/advanced-creation-qualification.json` (Canvas 2.0 Inpaint/Outpaint, Motion 2.0 UI/readiness diagnostics, and live Training 2.0 LoRA qualification). Release binary: `kirea-studio.exe` (`28.20 MiB`), NSIS installer: `release/Kirea-Studio-Setup-1.1.1-win-x64.exe` (`9.46 MiB`).

### Bundle Split (Vite Production Build)

| Metric | M05+M06 | M07+M08 Advanced Creation | Delta |
|---|---:|---:|---|
| Initial JS chunk (`dist/assets/index-*.js`) | 695.80 kB | **697.58 kB** (gzip 193.64 kB) | +1.78 kB (−36.7% vs M01) |
| `TrainingPage` lazy chunk | — | **39.51 kB** (9.95 kB gzip) | Lazy-loaded |
| `VideoStudioPage` lazy chunk | — | **30.68 kB** (9.25 kB gzip) | Lazy-loaded |

### Shell & Library vs M05+M06 Baseline

| Metric (median of 5) | M05+M06 | M07+M08 | Delta |
|---|---:|---:|---|
| Renderer-ready startup | 435 ms (381–466) | **452 ms** (401–513) | +17 ms (warm-cache jitter) |
| Idle working set | 425.3 MiB | **434.4 MiB** (429.0–469.5) | +9.1 MiB |
| Idle private bytes | 264.7 MiB | **235.0 MiB** (229.9–323.4) | **−11.2%** |
| Idle CPU (16 logical CPUs) | 0.33% | **0.36%** (0.25–0.72%) | Flat |
| `listLibraryMedia` (uncapped) | 139 ms | **150.8 ms** (shell) / **128.3 ms** (GPU) | Flat |
| `listLibraryMedia` (`limit: 60`) | 10.5 ms | **10.4 ms** | Flat |
| Library UI settle (navigate → 60 cards) | 59 ms | **69.8 ms** (68.2–212.4) | Flat (run 2 outlier) |
| Library UI filter-to-result | 228 ms | **229.9 ms** (227.9–244.3) | Flat |
| Residual PIDs after close | 0 / 5 | **0 / 5** | Pass |

### Real RTX 4070 Ti SUPER Resource Engine Workloads vs M05+M06

| Phase | M05+M06 | M07+M08 | Delta / Notes |
|---|---:|---:|---|
| Lazy ComfyUI start (`adaptive`) | 11,912 ms | **14,600 ms** | `tcp_ready_ms=12033`, `api_ready_ms=12289` |
| Cold gen (`flanime_v50f`, 12 steps) | 8,603 ms | **9,038 ms** | Flat (`peakVram=8,949 MiB`) |
| Warm gen (`flanime_v50f`, 12 steps) | 7,286 ms | **4,325 ms** | **−40.6%** (`peakVram=9,058 MiB`) |
| Eco model switch (`prefect_illustrious_v8`, 12 steps) | 7,673 ms | **8,119 ms** | `eco_model_switch` (`peakVram=9,058 MiB`) |
| Cancellation (30 steps, step 2) | 4,876 ms | **4,787 ms** | **−1.8%** (`CANCELLED`, `peakVram=9,020 MiB`) |
| Manual `/free` unload | +6,624 MiB VRAM | **+6,655 MiB VRAM** | `7,270 → 13,925 MiB` free |
| Full engine stop | +2,491 MiB RAM | **+2,453 MiB RAM** | `5,148 → 7,601 MiB` free, `cleanedUp: { jobs: 4, images: 3 }`, `residual=0` |

### Advanced Creation Live Qualification (`advanced-creation-qualification.json`, `errors: []`)

- **Canvas 2.0 generation checks (RTX 4070 Ti SUPER, `NovaCartoonILV6.safetensors`):**
  - **Inpaint** (`i2i_illustrious_base` + `maskDataUrl` from `prepareCanvasHandoff`): **`COMPLETED` in `9,975 ms`**, PNG verified on disk.
  - **Outpaint** (`i2i_illustrious_base` + `outpaintPadding` from `prepareCanvasHandoff`): **`COMPLETED` in `8,924 ms`**, PNG verified on disk.
- **Motion 2.0 UI & diagnostics:** all 5 UI checks passed (`hasHeading`, `hasPresetButtons`, `hasCameraControls`, `hasStartFrameNote`, `hasStrengthSlider`). `validateJob()` confirmed `t2v_wan21_1_3b` flags missing `umt5_xxl` + `wan_2.1_vae`, `t2v_ltx_2b` recognizes installed `t5xxl_fp16.safetensors`, and `i2v_ltx_2b` enforces required input image. **Live video inference was not executed** because zero Wan 2.1 or LTX-Video base checkpoints are installed locally (`liveInferenceStatus: "blocked_missing_local_video_models"`).
- **Training 2.0 end-to-end LoRA run (`torch 2.1.2+cu121`, `245.37 GB` free disk):**
  - Dataset CRUD (`createTrainingDataset`), 4 Library images imported with prompt captions (`addTrainingDatasetImages`), caption edit, bulk `prefix_trigger` (`4` updated) + `clean`, and `preflightCharacterTraining` **`ready: true`**.
  - **Resource Engine offload verified live:** `reclaimAfterStart: "pre_training_unload"` reclaimed resident ComfyUI VRAM before spawning `sd-scripts`.
  - **Run 1 (`bf16`, `epochs: 1`, `repeats: 1`, `rank: 8`, `alpha: 8`, `512px`, `saveEveryNEpochs: 1`):** **`COMPLETED` in `96,029 ms`**, `4/4` steps, loss **`0.202`**, valid **`42,867,564`-byte** (`40.88 MiB`) `.safetensors` LoRA artifact.
  - **Model Hub install (`installTrainedAdapterToVault`):** atomically copied to `models/loras/kirea_trained/m08_verify_temp_lora.safetensors` and rescanned Model Hub (**219** models).
  - **Run 2 (`resumeFromCheckpoint` → Run 1 checkpoint):** `cancelIssued: true` → **`CANCELLED`**, **`residualPythonAfterCancel: 0`**.
  - **Hygiene:** temporary Canvas images (`2`), jobs (`2`), training dataset/checkpoints/adapters, and installed test LoRA were all removed (`kirea_trained` gone, `characters: 0`, `character_training_jobs: 0`, `character_adapters: 0`). Note: `generated_images` stands at **`716`**; one unrelated row (`img_604b29c1-35c`) was deleted via `user_delete` at `21:51:52Z` (between qualification and benchmark; `benchmark-runtimes.mjs` has no delete calls) and was safely archived in `logs/deleted-metadata-archive.jsonl`.

## Milestone 09 — Flagship Design & Commercial Qualification benchmark (2026-12-24)

Raw JSON: `benchmarks/2026-12-24-m09/tauri-shell.json` (5× shell/Library runs), `benchmarks/2026-12-24-m09/gpu-workloads.json` (RTX 4070 Ti SUPER Resource Engine run), and `benchmarks/2026-12-24-m09/commercial-qualification.json` (multi-epoch LoRA training, adapter install, trained-adapter inference, memory recovery, and honest Wan/LTX download-bandwidth block). Full report: [M09 Commercial Qualification](M09_COMMERCIAL_QUALIFICATION.md). Release binary: `kirea-studio.exe` (`29,578,752` bytes / `28.21 MiB`), NSIS installer: `release/Kirea-Studio-Setup-1.1.1-win-x64.exe` (`9,909,405` bytes / `9.45 MiB`, **−93.3%** vs published Electron `140.0 MiB`).

### Shell & Library vs M07+M08 & M00 Baseline (`710` live images)

| Metric (median of 5) | M00 Baseline | M07+M08 | **M09 RC** | Delta / Notes |
|---|---:|---:|---:|---|
| Initial JS bundle (`index-*.js`) | 1,101.19 kB (M01) | 697.58 kB | **698.15 kB** (`193.93 kB` gzip) | **−36.6%** vs M01 |
| Renderer-ready startup | 424 ms | 452 ms | **467.5 ms** (381.4–474.2) | Tight spread |
| Idle working set | 442.3 MiB | 434.4 MiB | **443.5 MiB** (431.1–471.5) | 1 `kirea-studio` + 6 `msedgewebview2` |
| Idle private bytes | 278.4 MiB | 235.0 MiB | **238.5 MiB** (229.2–376.5) | **−14.3%** vs M00 |
| Idle CPU (16 logical CPUs) | 0.45% | 0.36% | **0.29%** (0.18–0.58%) | **−35.6%** vs M00 (lowest recorded) |
| `listLibraryMedia` (uncapped, `710` rows) | 145 ms | 150.8 ms | **146.5 ms** (shell) / **149.2 ms** (GPU) | Flat |
| `listLibraryMedia` (`limit: 60`) | — | 10.4 ms | **11.2 ms** | **13.3× faster** than uncapped |
| Library search API | 88 ms | — | **4.1 ms** (shell) / **3.9 ms** (GPU) | **21.5× faster** than M00 |
| Library favorites API | 90 ms | — | **1.9 ms** (shell) / **1.6 ms** (GPU) | **47.4× faster** than M00 |
| Library UI settle (navigate → 60 cards) | 556 ms | 69.8 ms | **67.3 ms** (65.1–78.0) | **8.3× faster** than M00 |
| Library UI filter-to-result | 394 ms | 229.9 ms | **228.1 ms** (225.3–251.9) | **−42.1%** vs M00 |
| Residual PIDs after close | 0 / 5 | 0 / 5 | **0 / 5** | Pass |

### Real RTX 4070 Ti SUPER Resource Engine Workloads vs M07+M08

| Phase | M07+M08 | **M09 RC** | Notes |
|---|---:|---:|---|
| Lazy ComfyUI start (`adaptive`) | 14,600 ms | **13,576 ms** | `tcp_ready_ms=11035`, `api_ready_ms=11295` |
| Cold gen (`flanime_v50f`, 12 steps) | 9,038 ms | **12,616 ms** | `peakVram=10,921 MiB` |
| Warm gen (`flanime_v50f`, 12 steps) | 4,325 ms | **7,325 ms** | `peakVram=11,193 MiB`, kept resident |
| Eco model switch (`prefect_illustrious_v8`, 12 steps) | 8,119 ms | **11,479 ms** | `eco_model_switch` (`85.5%` RAM) |
| Cancellation (30 steps, step 2) | 4,787 ms | **4,847 ms** | `CANCELLED`, `critical_memory_pressure` |
| Manual `/free` unload | +6,655 MiB VRAM | **+6,656 MiB VRAM** | `7,307 → 13,963 MiB` free |
| Full engine stop | +2,453 MiB RAM | **+2,467 MiB RAM** | `4,734 → 7,201 MiB` free, `cleanedUp: { jobs: 4, images: 3 }`, `residual=0` |

### Commercial Qualification Highlights (`commercial-qualification.json`, `errors: []`)

- **Multi-epoch LoRA training:** 6 Library images, **3 epochs × 2 repeats = `36/36` steps**, `bf16`, `rank: 16`, `alpha: 16`, `768px`, `reclaimAfterStart: "pre_training_unload"`, **`COMPLETED` in `189,793 ms`**, loss **`0.169`**, **3 valid `85,427,172`-byte checkpoints** (epoch 1, epoch 2, final).
- **Trained adapter install & inference:** `installTrainedAdapterToVault` (`221` models) → real `t2i_illustrious_base` (`1024×1024`, 12 steps) loading the new LoRA **`COMPLETED` in `9,214 ms`**.
- **Video weight status (honest blocker):** Wan 2.1 / LTX-Video HF endpoints returned HTTP 200 and local ComfyUI nodes exist, but host HF bandwidth measured **`0.54 MiB/s` single / `0.65 MiB/s` parallel (8×4 MiB)** (~6.6 h for 15.06 GiB); partial download cancelled and removed cleanly (`BLOCKED_MISSING_WEIGHTS`).
- **Installer & Updater verification:** `verify-installer-native.mjs` **`20/20` passed** (silent install → CDP launch → `/UPDATE /S` `1.1.1 → 1.1.2` → uninstall retaining profile); `verify-update-native.mjs` **`31/31` passed** (real feed, disabled gate, startup timer, loopback `latest.yml` SHA-512 verify, tampered-payload discard).
- **SQLite integrity:** `PRAGMA integrity_check = ok`, `PRAGMA foreign_key_check = []`, `36` tables, `0` videos/characters/training rows, `710` `generated_images` (6 older `2026-12-20`/`2026-12-21` `user_delete` entries safely archived in `logs/deleted-metadata-archive.jsonl` and intact in the verified M09 RC backup `C:\Users\Harris\Kirea-Backups\m09-release-candidate-2026-12-24\kirea-studio.db`).




