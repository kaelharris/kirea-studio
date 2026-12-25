# KIREA Studio — marketing site

Standalone marketing and download page for KIREA Studio (`https://kaellabsstudio.com/kirea/`). Built separately from the Tauri desktop app via Vite into `dist-site/` using `base: "./"`.

## Commands

Requires Node 22+ and the repository's installed dependencies.

```powershell
node .\node_modules\vite\bin\vite.js --config vite.site.config.mts          # dev server
node .\node_modules\vite\bin\vite.js build --config vite.site.config.mts    # production build to dist-site/
node .\node_modules\vite\bin\vite.js preview --config vite.site.config.mts  # preview dist-site/
```

## Architecture & Interactive Demos

- **Seven-workspace interactive desktop simulator** (`site/demo-studio.js` + `site/demo-studio.css`): Live-coded KIREA Atelier UI covering **Create**, **Canvas**, **Motion**, **Model Hub**, **Library**, **Training**, and **System** with an animated cursor tour, Dark/Light Atelier theme switch, interactive HTML5 Canvas mask drawing, live SQLite-style Library search, LoRA loss curve playback, and Rust Resource Engine profile controls. Any interaction inside the simulator pauses the auto-tour so visitors can explore directly.
- **Hero mini live stage** (`data-hero-demo`): Auto-cycles through `Anima 2.9V8`, `One Obsession V5 Turbo`, and `Kaleido 2.9B` with latent-to-sharp transitions.
- **Engineering Evolution** (`#engineering`): Scroll-linked word-fill manifesto, count-up verified metrics, and side-by-side Electron v1.1.1 vs Rust/Tauri 2 (M09 RC) benchmark comparison bars.
- **Asset directories:**
  - `site/assets/demos/`: Optimized SFW WebP renders generated from verified KIREA Anima benchmark outputs (ES-imported so Vite hashes and bundles them into `dist-site/assets/`).
  - `site/assets/art/`: Original KIREA brand artwork and hero ambient loop (`kirea-hero-loop.mp4`).
  - `site/assets/brand/`: KIREA logo mark, favicons, GitHub, ComfyUI, Civitai, and Hugging Face marks.
  - `site/assets/fonts/`: Self-hosted `Manrope` and `Geist Mono` variable WOFF2 faces.

## Release Alignment

All download links, JSON-LD `SoftwareApplication` metadata, and displayed installer specs point to the verified **Kirea Studio v1.1.1** Rust/Tauri 2 Windows NSIS installer (`9.5 MB` / `9.48 MiB`). Update them together and verify with:

```powershell
node .\scripts\verify-release-version.mjs
node .\node_modules\vitest\vitest.mjs run tests/unit/site-design-refinement.test.ts
```

## Accessibility & Motion

- First CSS rule paints `#0f1015` background to prevent white flashes.
- Fail-safe entrance motion (`.appear` + 2-rAF `.is-in` fallback) never leaves content hidden if scripts or animations are unavailable.
- Choreographed cursor hides automatically on touch devices (`hover: none`) and `prefers-reduced-motion: reduce`.
- Workspace tabs implement roving `tabIndex` with Arrow, Home, and End keyboard support.
