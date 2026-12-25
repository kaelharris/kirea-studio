<div align="center">
  <img src="docs/assets/banner.webp" alt="Kirea Studio — Your GPU. Your models. Your studio." width="100%" />
</div>

<h1 align="center">Kirea Studio</h1>

<p align="center">
  <strong>A lightweight, local-first AI creative studio for Windows.</strong><br/>
  Built on Tauri 2 + Rust around your own local ComfyUI engine — no account, no cloud queue, no node graph.
</p>

<p align="center">
  <a href="https://github.com/kaelharris/kirea-studio/releases/latest"><img alt="Download Kirea Studio 1.1.1 for Windows" src="https://img.shields.io/badge/Download-1.1.1%20for%20Windows-4f7bfc?style=flat-square&labelColor=17171a" /></a>
  <a href="#quick-start"><img alt="Platform: Windows 10 / 11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-d9c9a8?style=flat-square&labelColor=17171a" /></a>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-d9c9a8?style=flat-square&labelColor=17171a" /></a>
  <img alt="Tauri 2 + Rust" src="https://img.shields.io/badge/Tauri%202-Rust-d9c9a8?style=flat-square&labelColor=17171a" />
  <img alt="React 19" src="https://img.shields.io/badge/React-19-4f7bfc?style=flat-square&labelColor=17171a" />
  <img alt="281 JS + 182 Rust tests" src="https://img.shields.io/badge/tests-281%20JS%20%2B%20182%20Rust-3f9b6e?style=flat-square&labelColor=17171a" />
  <img alt="Local first, no telemetry" src="https://img.shields.io/badge/local--first-no%20telemetry-8b877e?style=flat-square&labelColor=17171a" />
</p>

---

Kirea Studio turns a local ComfyUI installation into a focused creative desktop studio with resource intelligence, creative freedom, and simplicity. Every prompt, seed, LoRA stack, model, dataset, and rendered file stays on your own disk.

## Seven focused workspaces

- **Create** — Write in plain language or tune every parameter: 1-click generate from Standby (auto-starts your configured local ComfyUI install), text-to-image, image-to-image, inpainting, outpainting, upscaling, high-res fix, multi-LoRA stacking, general reference-image workflows, and live WebSocket step previews.
- **Canvas** — Non-destructive layered **Layer Studio** (image, reference, mask, and annotation layers; brush/eraser inpaint masks; outpaint frame; `V/B/E/O` tool hotkeys & `Ctrl+S`; 40-step undo/redo history; Create handoffs), **Storyboard** layouts, **Projects & Scenes**, and native PNG/PDF export via offscreen WebView2 capture.
- **Motion** — Model-aware Wan 2.1 and LTX-Video workflows with 1-click `Start & Generate video` from Standby, quality presets, camera & motion controls (`motionShift`, single-frame `conditioningStrength`), Library + Disk start-frame picker (plus 1-click `Animate in Motion` from Library), manual FPS/sampler/scheduler overrides, readiness diagnostics, and speed/frame-step playback.
- **Model Hub** — Non-destructive local model vault (safetensors header inspection, duplicate flagging, previews, above-the-fold `Use Model` cards), curated catalog, Civitai Hub, and Hugging Face Hub with verified resumable downloads.
- **Library** — SQLite-indexed image and video library with compact 2-row horizontal filters, Smart Collections (incl. Favorites, Recent 7d, Versioned, High-Res ≥2K, Missing & Recovery + custom saved views), hover `Open in Canvas` & `Animate in Motion` handoffs, project filtering, advanced search, version lineage history, tombstone-archived deletions, asset relinking/recovery, and batch actions.
- **Training** — Complete local SDXL / Illustrious / Pony LoRA production studio via kohya `sd-scripts`: dataset/caption CRUD (Library multi-picker + bulk edits), hardware-aware presets (`8 / 12 / 16 / 24 GB`, `bf16` default), auto-preflight on enter, automatic Resource Engine VRAM unload, live loss/EMA telemetry & UTF-8 logs, checkpoint management, `--network_weights` resume/recovery, and 1-click `Install & Use in Create`.
- **System** — Consolidated 5-section settings (`Runtime & Engine`, `Resource & Defaults`, `Storage & Paths`, `Providers & Keys`, `Updates & Diagnostics`) for ComfyUI runtime controls, GPU/VRAM status, storage roots, performance profiles, DPAPI-protected provider credentials, updates, and diagnostics. Switch any workspace instantly with `Ctrl+1`–`Ctrl+7`.

> Pixel Studio, Pixelbolt, sprite production, and Character Studio were retired in Milestone 00 — Foundation Reset. Existing SQLite tables, datasets, models, and user files on disk are preserved.

## Two ways to run the engine

| | Option A — Existing install | Option B — Managed runtime |
|---|---|---|
| **Detection** | Finds `ComfyUI/main.py` or a Windows portable install | Downloads the official Comfy-Org Windows Portable NVIDIA release |
| **Footprint** | Read-only; launches with isolated output, temp, input, and user paths | Isolated under `%APPDATA%\ai-image-studio-desktop\runtime\comfyui-managed` |
| **Models** | Uses the folders you already have | Lives in a separate model store linked via `extra_model_paths.yaml` |
| **Ownership** | Never terminates a ComfyUI process it did not spawn | Owns and can stop the process it started |

Both modes communicate strictly over loopback HTTP/WebSocket (`127.0.0.1:8188` by default). See [Runtime Compatibility](docs/RUNTIME_COMPATIBILITY.md) for verified versions and CLI flags.

## Architecture

```mermaid
flowchart LR
  subgraph Renderer["Renderer — React 19 + Tailwind 4"]
    UI["Create · Canvas · Motion · Model Hub<br/>Library · Training · System"]
    Bridge["window.kirea<br/>156 ACL commands"]
  end
  subgraph Native["Tauri 2 + Rust (src-tauri)"]
    ACL["156 ACL-gated commands"]
    Media["kirea-media protocol<br/>Range streaming · 4 MiB chunks"]
    DB[("SQLite · WAL<br/>kirea-studio.db")]
  end
  UI --> Bridge --> ACL
  UI -->|"img / video Range"| Media
  ACL --> DB
  ACL -->|"loopback only"| Engine["ComfyUI<br/>127.0.0.1:8188"]
```

Kirea Studio is a standalone Tauri 2 + Rust desktop application (`com.kireastudio.desktop`). Electron was permanently retired in Milestone 00.5. See [Architecture](docs/ARCHITECTURE.md) and [Electron Retirement Plan](docs/migration/ELECTRON_RETIREMENT_PLAN.md).

## Quick start

Prerequisites: Windows 10/11 x64, Node.js 22+ (Node 24/26 tested), Rust stable MSVC toolchain, and optionally a local ComfyUI install.

```powershell
cd ai-image-studio-desktop
npm install
node .\node_modules\vite\bin\vite.js build
node .\node_modules\@tauri-apps\cli\tauri.js build --bundles nsis
```

If your repo path contains `&`, invoke `node .\node_modules\...` directly instead of `npm run` (Windows `cmd.exe` shim limitation). Full setup, scripts, and test gates live in [Development](docs/DEVELOPMENT.md).

## Where your data lives

| Data | Location |
|---|---|
| Database, logs, caches, secrets | `%APPDATA%\ai-image-studio-desktop` |
| Managed runtime | `%APPDATA%\ai-image-studio-desktop\runtime\comfyui-managed` |
| App-managed models | `%APPDATA%\ai-image-studio-desktop\models` |
| Generated media | `%USERPROFILE%\Pictures\Kirea Studio` (configurable) |

No accounts, no analytics, and no telemetry. Outbound traffic occurs only when you trigger Civitai/Hugging Face browsing or downloads, managed ComfyUI release checks, or app update checks.

## Documentation

| Document | What's inside |
|---|---|
| [Architecture](docs/ARCHITECTURE.md) | Process model, security, media Range streaming, persistence, retired scope |
| [Development](docs/DEVELOPMENT.md) | Setup, direct CLI commands, layout, verification gates |
| [Runtime Compatibility](docs/RUNTIME_COMPATIBILITY.md) | Verified ComfyUI versions, isolation flags, VRAM profiles |
| [Electron Retirement Plan](docs/migration/ELECTRON_RETIREMENT_PLAN.md) | Cutover gates and removal checklist for `src/main/` |
| [Baseline Benchmarks](docs/migration/BASELINE_BENCHMARKS.md) | Electron vs Tauri startup, RAM, CPU, and Library measurements |
| [Migration Progress](docs/migration/MIGRATION_PROGRESS.md) | Milestone checkpoints and verification limitations |
| [M09 Commercial Qualification](docs/migration/M09_COMMERCIAL_QUALIFICATION.md) | Flagship UX audit, before/after screenshots, GPU qualification, installer/updater verification |
| [Anima Optimization Report](docs/migration/ANIMA_OPTIMIZATION_REPORT.md) | Downloads audit, bit-exact parity proof, root-cause findings, 19-model Anima presets |
| [UI System Design](docs/UI_SYSTEM_DESIGN.md) | KIREA Atelier tokens, typography, theme model, performance & layout rules |
| [Third-Party Notices](THIRD_PARTY_NOTICES.md) | Dependencies, licenses, and integration boundaries |

## Release Verification (`v1.1.1`)

- **Installer:** `Kirea-Studio-Setup-1.1.1-win-x64.exe` (Rust + Tauri 2 NSIS)
- **Size:** `9,937,419` bytes (`9.48 MiB`) — replaces legacy Electron v1.1.1 (`146.9 MB`)
- **SHA-256:** `ecf65602127e83451b12d9c42dfa7f124ac4c97204039826c83dfc97afd9b01b`
- **Download:** https://github.com/kaelharris/kirea-studio/releases/tag/v1.1.1
- **Website:** https://kirea.kaellabsstudio.com/

## License

MIT © 2026 [kaellabsstudio](LICENSE). Kirea Studio is an independent application. ComfyUI is a separate GPL-3.0 project and is not bundled or linked; see [Third-Party Notices](THIRD_PARTY_NOTICES.md).
