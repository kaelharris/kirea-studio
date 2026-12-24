# Kirea Studio — KIREA Atelier UI Design System

Status: **Implemented (Milestone 09 — Flagship Atelier Polish)** · 2026-12-24
Source of truth: `src/renderer/index.css`, `src/renderer/components/ui/Primitives.tsx`, `src/renderer/app/SidebarNav.tsx`, `src/renderer/App.tsx`.

---

## 1. Visual Principles

1. **Content before chrome.** Generated artwork and creative canvases command the viewport; navigation and status surfaces stay quiet, flat, and compact.
2. **Layered neutrals, hairline edges.** Depth comes from stepped obsidian/warm-paper surfaces and 1 px hairline borders — never heavy shadows or neon gradients.
3. **Calm status language.** Idle lazy-stopped ComfyUI reads `Standby` (neutral tone, static dot) rather than a pulsing warning; electric blue marks interactive focus, active indicators, and primary commit actions.
4. **Accessible contrast in both themes.** Dark (Obsidian Atelier) is canonical; Light (Warm-Paper Atelier) mirrors every token role with the same contrast hierarchy.
5. **Motion restraint.** Fast ease-out micro-transitions only (`--ease-out: cubic-bezier(0.23, 1, 0.32, 1)`, `--ease-in-out: cubic-bezier(0.77, 0, 0.175, 1)`), subtle `active:scale-[0.97]` button feedback, zero-animation `Ctrl+1..Ctrl+7` workspace switching, and full `prefers-reduced-motion` compliance.
6. **Unified segmented controls.** Every workspace tab bar and mode switcher uses `.atelier-segmented` / `.atelier-seg-item` from `src/renderer/index.css` so active states, borders, and spacing feel native across all seven workspaces.

## 2. Color Tokens

### 2.1 Dark — Obsidian Atelier (`html[data-theme="dark"]`)

| Token | Hex | Role |
|---|---|---|
| `--bg` | `#111215` | Main viewport ground, inputs |
| `--surface` | `#17181c` | Left rail, top bar, cards |
| `--surface-elevated` | `#1e2026` | Popovers, modal headers, menus |
| `--surface-subtle` | `#24262e` | Hover fills, active nav/tab surface |
| `--border` | `#2a2c35` | Hairline structural borders |
| `--border-strong` | `#3b3e4a` | Emphasized edges, scrollbar |
| `--divider` | `#20222a` | Internal row dividers |
| `--well` | `#0b0c0e` | Recessed image wells, log consoles, telemetry tiles |
| `--fg` | `#f4f2ed` | Primary gallery off-white ink |
| `--fg-muted` | `#9e9fa8` | Secondary labels, inactive nav |
| `--fg-subtle` | `#7e808a` | Captions, metadata |
| `--fg-faint` | `#676974` | Group labels, placeholders |

### 2.2 Light — Warm-Paper Atelier (`html[data-theme="light"]`)

| Token | Hex | Role |
|---|---|---|
| `--bg` | `#f5f2eb` | Warm-paper viewport ground |
| `--surface` | `#fcfaf6` | Left rail, top bar, cards |
| `--surface-elevated` | `#ffffff` | Popovers, modal headers |
| `--surface-subtle` | `#ece6da` | Hover fills, active nav/tab surface |
| `--border` | `#ded8cb` | Hairline structural borders |
| `--border-strong` | `#c9c0ae` | Emphasized edges |
| `--divider` | `#e6dfd2` | Internal dividers |
| `--well` | `#e9e3d7` | Recessed image wells, log consoles, telemetry tiles |

### 2.3 Brand & Semantic Accents

| Token | Dark | Light | Role |
|---|---|---|---|
| `--sand` | `#d6c6a8` | `#d6c6a8` | Primary identity actions & wordmark (`ATELIER`) |
| `--accent` | `#4f7bfc` | `#4f7bfc` | Focus rings, active rail bar, commit buttons, progress |
| `--terracotta` | `#d9846f` | `#a94f37` | Creative mode / secondary studio accent |
| `--success` | `#35b98a` | `#0a7a56` | Connected engine, completed jobs |
| `--warning` | `#d9a13a` | `#8a5a12` | Starting engine, non-fatal warnings |
| `--danger` | `#e87070` | `#c02b2b` | Destructive actions, failed jobs |

## 3. Window Shell & Navigation

```
┌ Native Windows title bar ────────────────────────────────────────────────┐
├ 52–208 px rail ┬ 40 px top status bar ───────────────────────────────────┤
│ KIREA ATELIER  │ GPU · free VRAM  │  Queue [n]  │  Standby  │  Create    │
│                ├─────────────────────────────────────────────────────────┤
│ WORKSPACE      │ Compact workspace header (36 px Create / compact SH)    │
│ ▏Create        │ ─────────────────────────────────────────────────────── │
│  Canvas        │                                                         │
│  Motion        │ Active workspace viewport                               │
│  Library       │ (Create/Motion: tight studio padding; others: 1680 max) │
│ STUDIO         │                                                         │
│  Model Hub     │                                                         │
│  Training      │                                                         │
│ ────────────── │                                                         │
│  System        │                                                         │
│  Theme switch  │                                                         │
└────────────────┴─────────────────────────────────────────────────────────┘
```

- **Sidebar (`SidebarNav.tsx`):** `w-14` (icon rail) below 1280 px, `w-52` at ≥1280 px. Seven workspaces grouped into `Workspace` (`Create`, `Canvas`, `Motion`, `Library`), `Studio` (`Model Hub`, `Training`), and pinned `System`, with `(Ctrl+1)`–`(Ctrl+7)` keyboard hints and guarded zero-animation global switching in `App.tsx`. Active items use a quiet `bg-surface-subtle` fill with a 2 px left `--accent` bar rather than a saturated full-width pill.
- **Top bar (`App.tsx`):** slim `h-10` status strip with GPU name, free/total VRAM, compact `Queue` button (showing active count badge), calm `Standby` / `Engine Ready` status badge, conditional `Start Engine`, and contextual `Create` shortcut.
- **Brand mark (`BrandMark.tsx`):** `KIREA` wordmark paired with monospace `ATELIER` sub-label.

## 4. Typography

- **Sans:** `Manrope` (`400–800`) bundled locally in `src/renderer/fonts/`.
- **Mono:** `Geist Mono` (`100–900`) with `tabular-nums` for VRAM, RAM, timings, seeds, dimensions, and counts.
- **Scale (`@theme inline`):**
  - `--text-h1`: `22px / 28px`, weight `700`, tracking `-0.025em`
  - `--text-h2`: `16px / 22px`, weight `600`, tracking `-0.015em`
  - `--text-h3`: `14px / 20px`, weight `600`, tracking `-0.01em`
  - `--text-body`: `14px / 21px`
  - `--text-small`: `13px / 19px`
  - `--text-caption`: `11px / 16px`
  - `.label-mono`: `10px / 14px`, uppercase, tracking `0.12em`

## 5. Workspace Standards

- **Create (Create 2.0, M03+M04):** single 36 px studio header row with `Creative` / `Advanced` segmented tablist, `Settings` and `Inspector` toggles; `DEFAULT_INSPECTOR_OPEN = false` so the canvas leads. Creative Mode adds a compact single-row **Atelier Model Intelligence strip** (architecture badge, active sampler/steps/CFG with `Reset preset` and `+ Recipe tags`, dependency readiness pill linking to Model Hub Catalog, VRAM fit pill with 1-click `Switch to Eco` on offload/heavy), replaces the retired `Character` button with `LoRAs` (reusing the shared LoRA picker modal) + `Models` handoff button, shows active LoRA chips, and puts inline denoise control on reference-image chips (fixed `1.00` for MOSS-Image Edit). Advanced Mode replaces the dead Character Identity block and MOSS-only amber box with a unified flat `border-l-2` **Model Readiness & Resource Fit** notice linking to Model Hub.
- **Canvas (Canvas 2.0, M05+M06):** `StoryStudioPage` defaults to the non-destructive **Layer Studio** (`CanvasStudioWorkspace.tsx`) with 3 tabs (`Layer Studio` / `Storyboard` / `Projects & Scenes`). Includes a top studio bar (doc switcher, project link, dimensions badge, Undo/Redo, PNG/PDF export, primary `Inpaint / Outpaint / Send to Create` handoff), tool strip (`Move`, `Mask Brush`, `Eraser`, `Outpaint`), interactive stage with outpaint border guide and zoom/pan, and a compact 3-tab right dock (`Layers`, `Props`, `History` with bounded 40-step immutable snapshots). Storyboard panels include an `Edit in Layer Studio` handoff.
- **Motion (Motion 2.0, M07+M08; M09 polish):** compact sticky `SectionHeader` with profile and calm `Standby` badges, unified `.atelier-segmented` tabs, 1-click `Start & Generate video` from Standby (auto-applying active camera preset), quality preset row (`Fast Draft`, `Balanced`, `Cinematic Motion` / `Expressive`), camera preset + intensity prompt helper, Wan `motionShift` (`1..14`) and LTX I2V single-frame `conditioningStrength` (`0.1..1.0`) sliders, Library + Disk start-frame picker modal (plus 1-click `Animate in Motion` handoff from Library/lightbox), manual FPS/sampler/scheduler overrides, readiness card linking to Model Hub, and playback speed (`0.5×–2×`) + `-1f/+1f` frame-step player controls.
- **Model Hub (Model Hub 2.0, M03+M04; M09 polish):** compact sticky `SectionHeader` with unified `.atelier-segmented` tabs (`Local Vault`, `Discover Hub`, `Downloads`). Local Vault renders memoized `VaultModelCard` tiles (`aspect-[4/5]`, truncated title, capped trigger/workflow chips so `Use Model` stays above the fold) with `.atelier-card-vis` and 60-card incremental pagination, adds a `Readiness` filter (`All status` / `Ready` / `Needs deps`), surfaces dependency status, VRAM fit, compatible LoRA/base counts, and preset summaries, and unlocks 1-click `Use Model` across split diffusion architectures (`anima`, `moss_image`, `krea2`, `z_image`). Civitai Hub / Details and completed Civitai & Hugging Face Downloads expose compatible counts, VRAM fit, and 1-click `Use in Create` handoffs. Seamless Create ↔ Model Hub navigation passes target filters without extra reloads.
- **Library (Library & Projects 2.0, M05+M06; M09 polish):** compact sticky 2-row horizontal filter toolbar (`~140 px` reclaimed above the fold) with built-in **Smart Collections** (`All Media`, `Favorites`, `Recent 7d`, `Versioned`, `High-Res ≥2K`, `Missing & Recovery`) plus user-saved custom views (`+ Save View`, persisted in `settings`), Project selector, expanded search (`prompt`, `negative`, `seed`, `workflow`, `sampler`, `model`, `tags`, `filename`), hairline `bg-well` media cards with `v2+` version badges, hover `Open in Canvas` quick action, `React.memo` on `MediaCard`/`MediaRow`, `decoding="async"`, and `.atelier-card-vis`. The **Asset Recovery** banner replaces destructive one-button purging with relink (`pickImage` → `relinkImageFile`), orphaned completed-job restoration (`restoreImageFromJob`), recipe regeneration, and explicit tombstone-archived removal (`deleted-metadata-archive.jsonl`). `MediaInspector` and `ImagePreviewModal` expose interactive Version Lineage strips (`Compare vs Parent`) and 1-click `Open in Canvas` / `Animate in Motion` handoffs.
- **Training (Training 2.0, M07+M08; M09 polish):** 4-tab Atelier production studio with unified `.atelier-segmented` tabs (`Datasets & Captions`, `Configure & Train`, `Monitor & Logs`, `Checkpoints & Adapters`), inline `Configure & Train →` progression, auto-preflight when entering `Configure & Train` with ≥2 approved images, dataset creation/deletion, Library multi-picker importing prompt captions, bulk caption toolbar, hardware-aware presets (`8 / 12 / 16 / 24 GB`, `bf16` default with `.fp16` advisory), interruption recovery banner, recessed `bg-well` loss/EMA curve and UTF-8 streaming console, saved checkpoint management, and 1-click `Install & Use in Create`.
- **System (`SettingsPage`, M09 consolidated):** compact `SectionHeader`, quiet left-bar 5-section rail (`Runtime & Engine`, `Resource & Defaults`, `Storage & Paths`, `Providers & Keys`, `Updates & Diagnostics`) with `Tools` quick links (`Job Queue`, `Workflows`), `bg-well` Resource Engine telemetry tiles, soft active selection borders (`border-accent/60 bg-accent-soft/5`), and Eco / Adaptive / Performance / Custom profile controls.

## 6. Performance & Rendering Rules

- **Route-level code splitting:** keep `CreatePage` eager; lazy-load all other workspaces and `ImagePreviewModal` (mounted only when open) via `React.lazy` + `<Suspense>`. Initial JS bundle stays well below the pre-M02 `1,101 kB` monolith (`698.15 kB` / `193.93 kB` gzip after M09; `StoryStudioPage` `95.93 kB`, `LibraryPage` `62.35 kB`, `TrainingPage` `40.22 kB`, `VideoStudioPage` `30.97 kB`, `SettingsPage` `46.11 kB`).
- **Lazy workspace hydration:** `useAppController.ts` fetches only boot-critical state (`listImages({ limit: 60 })`), defers `getUpdateState` (+2.5 s) and `scanModels` (+5 s), and hydrates catalog/downloads/stories/canvases/collections/prompts once per slice on first workspace visit.
- **Visibility-aware polling:** hardware polling skips ticks while `document.hidden`, runs every 30 s when idle and 5 s during active work, and refreshes on `visibilitychange`. Runtime polling runs only when `status === "starting"`.
- **Card defaults:** `Card` defaults to `variant="flat"` (`bg-transparent`); use `variant="raised"` only where an explicit raised sheet is needed.
