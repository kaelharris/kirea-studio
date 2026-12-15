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
