import "./demo-studio.css";
// Static ES module imports so Vite hashes and emits every WebP into dist-site/assets/
import cafe29v8Url from "./assets/demos/anima-cafe-29v8.webp";
import cafeTurboUrl from "./assets/demos/anima-cafe-turbo.webp";
import kyotoKaleidoUrl from "./assets/demos/anima-kyoto-kaleido.webp";
import knightDeltaUrl from "./assets/demos/anima-knight-deltamix.webp";
import aestheticUrl from "./assets/demos/anima-aesthetic.webp";
import beretmixUrl from "./assets/demos/anima-beretmix.webp";
import hosekiUrl from "./assets/demos/anima-hoseki.webp";
import kyoto29v8Url from "./assets/demos/anima-kyoto-29v8.webp";
import knightKaleidoUrl from "./assets/demos/anima-knight-kaleido.webp";
import heroLoopUrl from "./assets/art/kirea-hero-loop.mp4";
import heroPosterUrl from "./assets/art/kirea-hero-desktop-1504.webp";

const DEMO_MODELS = {
  "29v8": {
    id: "29v8",
    name: "Anima 2.9V8",
    arch: "ANIMA · 2.9B BF16",
    preset: "er_sde · sgm_uniform · 32s · CFG 4.5",
    steps: 32,
    cfg: "4.5",
    sampler: "er_sde / sgm_uniform",
    fit: "~8.4 GB · Optimal",
    timeLabel: "23.4s",
    vramPct: 53,
    vramFree: "7.3 / 16 GB free",
    prompt:
      "silver hair, amber eyes, tailored navy wool coat, crimson scarf, holding porcelain teacup, warm cafe window light",
    enhancedPrompt:
      "masterpiece, best quality, score_7, year 2025, 1girl, solo, silver hair, amber eyes, tailored navy wool coat, crimson scarf, porcelain teacup, detailed fingers, warm cafe window light",
    image: cafe29v8Url,
  },
  turbo: {
    id: "turbo",
    name: "One Obsession V5 Turbo",
    arch: "ANIMA TURBO · 2B FP16",
    preset: "euler · simple · 8s · CFG 1.0 (locked)",
    steps: 8,
    cfg: "1.0 🔒",
    sampler: "euler / simple",
    fit: "~6.8 GB · Optimal",
    timeLabel: "5.0s",
    vramPct: 44,
    vramFree: "8.9 / 16 GB free",
    prompt:
      "silver hair, amber eyes, tailored navy wool coat, crimson scarf, holding porcelain teacup, warm cafe window light",
    enhancedPrompt:
      "masterpiece, best quality, score_7, year 2025, 1girl, solo, silver hair, amber eyes, tailored navy wool coat, crimson scarf, porcelain teacup, soft warm cafe bokeh",
    image: cafeTurboUrl,
  },
  kaleido: {
    id: "kaleido",
    name: "Kaleido 2.9B",
    arch: "ANIMA · 2.9B BF16",
    preset: "er_sde · sgm_uniform · 30s · CFG 4.8",
    steps: 30,
    cfg: "4.8",
    sampler: "er_sde / sgm_uniform",
    fit: "~8.4 GB · Optimal",
    timeLabel: "21.9s",
    vramPct: 55,
    vramFree: "7.1 / 16 GB free",
    prompt:
      "full body, auburn hair, olive cropped jacket, pleated skirt, walking Kyoto alley at golden hour, glowing paper lanterns",
    enhancedPrompt:
      "masterpiece, best quality, score_7, year 2025, 1girl, full body, dynamic walking pose, auburn hair, olive cropped jacket, cobblestone Kyoto alley, paper lanterns, cherry blossoms",
    image: kyotoKaleidoUrl,
  },
};

const MODEL_HUB_CARDS = [
  {
    id: "29v8",
    name: "Anima 2.9V8",
    category: "diffusion",
    meta: "5.57 GB · 40-block BF16",
    preset: "er_sde · 32s · CFG 4.5",
    image: cafe29v8Url,
    selectable: "29v8",
    note: "26 LoRAs · 40-block warn",
  },
  {
    id: "kaleido",
    name: "Kaleido 2.9B",
    category: "diffusion",
    meta: "5.57 GB · 40-block BF16",
    preset: "er_sde · 30s · CFG 4.8",
    image: kyotoKaleidoUrl,
    selectable: "kaleido",
    note: "Optimal · 16 GB VRAM",
  },
  {
    id: "deltamix",
    name: "DeltaMix 3.8B V8",
    category: "diffusion",
    meta: "7.16 GB · 52-block BF16",
    preset: "euler_a · 32s · CFG 4.5",
    image: knightDeltaUrl,
    selectable: "29v8",
    note: "Optimal · 52-block DiT",
  },
  {
    id: "turbo",
    name: "One Obsession V5 Turbo",
    category: "diffusion",
    meta: "3.99 GB · 28-block FP16",
    preset: "euler · 8s · CFG 1.0",
    image: cafeTurboUrl,
    selectable: "turbo",
    note: "2.4× faster · CFG locked",
  },
  {
    id: "aesthetic",
    name: "Anima Aesthetic v1.1",
    category: "checkpoint",
    meta: "3.99 GB · 28-block BF16",
    preset: "er_sde · 30s · CFG 4.0",
    image: aestheticUrl,
    selectable: "29v8",
    note: "Official baseline",
  },
  {
    id: "beretmix",
    name: "beretMix MangaColor v2",
    category: "checkpoint",
    meta: "4.23 GB · 28-block FP16",
    preset: "er_sde/beta · 32s · CFG 4.0",
    image: beretmixUrl,
    selectable: "kaleido",
    note: "Manga cel-shaded",
  },
  {
    id: "hoseki",
    name: "Hoseki LustrousMix",
    category: "diffusion",
    meta: "3.99 GB · 28-block BF16",
    preset: "er_sde · 28s · CFG 4.5",
    image: hosekiUrl,
    selectable: "29v8",
    note: "Clean linework",
  },
  {
    id: "rimixao",
    name: "rimixao5050 LoRA",
    category: "lora",
    meta: "504 MiB · Anima style LoRA",
    preset: "Verified strength 0.65",
    image: knightKaleidoUrl,
    selectable: "29v8",
    note: "Verified compatible",
  },
];

const LIBRARY_ITEMS = [
  { id: "lib-1", title: "Silver Hair · Cafe Teacup", tags: "cafe teacup silver hair 2.9v8", model: "2.9V8", fav: true, image: cafe29v8Url },
  { id: "lib-2", title: "Kyoto Lantern Alley", tags: "kyoto alley lantern golden kaleido", model: "Kaleido", fav: true, image: kyotoKaleidoUrl },
  { id: "lib-3", title: "Stormy Ramparts Knight", tags: "knight sword armor cobalt deltamix", model: "DeltaMix 3.8B", fav: false, image: knightDeltaUrl },
  { id: "lib-4", title: "Kyoto Dusk Walk", tags: "kyoto alley walk petals 2.9v8", model: "2.9V8", fav: true, image: kyoto29v8Url },
  { id: "lib-5", title: "Classic Anime Portrait", tags: "cafe portrait aesthetic silver", model: "Aesthetic v1.1", fav: false, image: aestheticUrl },
  { id: "lib-6", title: "Manga Cel Window Light", tags: "manga cel scarf beretmix", model: "beretMix v2", fav: false, image: beretmixUrl },
];

const RESOURCE_PROFILES = {
  eco: {
    label: "ECO",
    flags: "--lowvram --disable-smart-memory --reserve-vram 2.0",
    detail: "Maximizes free VRAM headroom on 8–12 GB GPUs and reclaims aggressively on every model switch.",
  },
  adaptive: {
    label: "ADAPTIVE",
    flags: "--reserve-vram 1.5",
    detail: "Default smart-memory profile for 16 GB cards: keeps active weights hot, trims cache under RAM pressure.",
  },
  performance: {
    label: "PERFORMANCE",
    flags: "--highvram --reserve-vram 0.8",
    detail: "Pins resident models for fastest repeat renders when free VRAM and system RAM are plentiful.",
  },
  custom: {
    label: "CUSTOM",
    flags: "--normalvram --reserve-vram 1.2 (user override)",
    detail: "Full manual control over VRAM reserve, idle unload timeout, and offload policy.",
  },
};

const WORKSPACE_ORDER = ["create", "canvas", "motion", "models", "library", "training", "system"];
const WORKSPACE_META = {
  create: {
    label: "Create",
    caption: "Prompt typing, Magic Danbooru enhancement, live latent sharpening, and zero-leak preset switching between 2.9V8 and V5 Turbo.",
  },
  canvas: {
    label: "Canvas",
    caption: "Non-destructive Layer Studio: paint real inpaint masks directly on the image canvas, toggle layers, or hand off straight to Create.",
  },
  motion: {
    label: "Motion",
    caption: "Model-aware Wan 2.1 & LTX-Video workflows with camera controls, motion shift, frame scrubber, and honest weight-readiness diagnostics.",
  },
  models: {
    label: "Model Hub",
    caption: "Non-destructive local vault with hardware fit estimates, compatibility notices, verified presets, and 1-click Use Model handoffs.",
  },
  library: {
    label: "Library",
    caption: "SQLite WAL search (4.1 ms median across 710 records), Smart Collections, non-destructive Tombstone Recovery, and Canvas/Motion handoffs.",
  },
  training: {
    label: "Training",
    caption: "Hardware-aware LoRA production with automatic pre-training VRAM unload, live loss/EMA telemetry, checkpoints, and Vault install.",
  },
  system: {
    label: "System",
    caption: "Rust Resource Engine with Eco/Adaptive/Performance/Custom profiles, external GPU VRAM guard, and verified /free + stop reclamation.",
  },
};

const sleep = (ms) => new Promise((r) => window.setTimeout(r, ms));
const reducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;
const touchDevice = () => window.matchMedia("(hover: none)").matches;

/* ----------------------------------------------------- hero mini live demo -- */

export function initHeroMiniDemo() {
  const root = document.querySelector("[data-hero-demo]");
  if (!root) return;

  const imgEl = root.querySelector("[data-hdemo-img]");
  const archEl = root.querySelector("[data-hdemo-arch]");
  const presetEl = root.querySelector("[data-hdemo-preset]");
  const promptEl = root.querySelector("[data-hdemo-prompt]");
  const stepEl = root.querySelector("[data-hdemo-step]");
  const timeEl = root.querySelector("[data-hdemo-time]");
  const fillEl = root.querySelector("[data-hdemo-fill]");
  const frameEl = root.querySelector("[data-hdemo-frame]");
  const vramEl = root.querySelector("[data-hdemo-vram]");
  const vramFillEl = root.querySelector("[data-hdemo-vram-fill]");
  const chips = Array.from(root.querySelectorAll("[data-hdemo-model]"));

  const seq = ["29v8", "turbo", "kaleido"];
  let idx = 0;
  let runToken = 0;
  let paused = false;

  async function playModel(key) {
    const token = ++runToken;
    const m = DEMO_MODELS[key];
    if (!m) return;

    for (const c of chips) c.classList.toggle("is-active", c.dataset.hdemoModel === key);
    if (archEl) archEl.textContent = m.arch;
    if (presetEl) presetEl.textContent = m.preset;
    if (vramEl) vramEl.textContent = m.vramFree;
    if (vramFillEl) vramFillEl.style.setProperty("--vram-pct", `${m.vramPct || 50}%`);
    if (imgEl) imgEl.src = m.image;

    if (reducedMotion()) {
      if (promptEl) promptEl.textContent = m.prompt;
      if (stepEl) stepEl.textContent = `Step ${m.steps}/${m.steps} · Complete`;
      if (timeEl) timeEl.textContent = m.timeLabel;
      if (fillEl) fillEl.style.setProperty("--fill", "100%");
      if (frameEl) {
        frameEl.style.setProperty("--latent-blur", "0px");
        frameEl.style.setProperty("--latent-sat", "1");
      }
      return;
    }

    if (promptEl) promptEl.innerHTML = `<span class="sim-caret"></span>`;
    if (fillEl) fillEl.style.setProperty("--fill", "0%");
    if (frameEl) {
      frameEl.style.setProperty("--latent-blur", "14px");
      frameEl.style.setProperty("--latent-sat", "0.65");
    }

    // Quick typewriter
    const shortPrompt = "silver hair, amber eyes, navy wool coat, crimson scarf, cafe window light";
    for (let i = 1; i <= shortPrompt.length; i += 3) {
      if (token !== runToken) return;
      if (promptEl) promptEl.innerHTML = `${shortPrompt.slice(0, i)}<span class="sim-caret"></span>`;
      await sleep(16);
    }
    if (promptEl) promptEl.textContent = shortPrompt;

    // Latent-to-sharp step animation
    const total = m.steps;
    const tickMs = key === "turbo" ? 95 : 55;
    for (let s = 1; s <= total; s += 1) {
      if (token !== runToken) return;
      const p = s / total;
      const blur = Math.max(0, (1 - p) * 14);
      const sat = 0.65 + p * 0.35;
      if (stepEl) stepEl.textContent = `Step ${String(s).padStart(2, "0")}/${total} · ${m.sampler}`;
      if (timeEl) timeEl.textContent = s === total ? m.timeLabel : `${Math.round(p * 100)}%`;
      if (fillEl) fillEl.style.setProperty("--fill", `${(p * 100).toFixed(1)}%`);
      if (frameEl) {
        frameEl.style.setProperty("--latent-blur", `${blur.toFixed(1)}px`);
        frameEl.style.setProperty("--latent-sat", sat.toFixed(2));
      }
      await sleep(tickMs);
    }
  }

  for (const chip of chips) {
    chip.addEventListener("click", () => {
      paused = true;
      const key = chip.dataset.hdemoModel;
      idx = Math.max(0, seq.indexOf(key));
      playModel(key);
    });
  }

  playModel(seq[0]);

  if (!reducedMotion()) {
    window.setInterval(() => {
      if (paused || document.hidden) return;
      idx = (idx + 1) % seq.length;
      playModel(seq[idx]);
    }, 5200);
  }
}

/* ------------------------------------------- full 7-workspace simulator -- */

function buildSimulatorMarkup() {
  const modelCardsHtml = MODEL_HUB_CARDS.slice(0, 4)
    .map(
      (m) => `
      <article class="sim-model-card" data-sim-model-card="${m.id}" data-cat="${m.category}">
        <div class="sim-model-card__art">
          <img src="${m.image}" alt="${m.name} generated preview" loading="lazy" decoding="async" />
        </div>
        <div class="sim-model-card__body">
          <h4 class="sim-model-card__title">${m.name}</h4>
          <span class="sim-model-card__fit">${m.note}</span>
          <span class="sim-model-card__meta">${m.meta}</span>
          <span class="sim-model-card__preset">${m.preset}</span>
          <button type="button" class="sim-btn sim-btn--sand" data-use-model="${m.selectable}" data-model-name="${m.name}">Use Model</button>
        </div>
      </article>`
    )
    .join("");

  const libCardsHtml = LIBRARY_ITEMS.map(
    (item) => `
      <article class="sim-lib-card" data-lib-card="${item.id}" data-tags="${item.tags}" data-fav="${item.fav}">
        <div class="sim-lib-card__media">
          <img src="${item.image}" alt="${item.title}" loading="lazy" decoding="async" />
          <div class="sim-lib-card__actions">
            <button type="button" data-lib-to-canvas="${item.id}">Open in Canvas</button>
            <button type="button" data-lib-to-motion="${item.id}">Animate</button>
          </div>
        </div>
        <div class="sim-lib-card__foot">
          <strong>${item.title}</strong>
          <button type="button" class="sim-fav-btn ${item.fav ? "is-fav" : ""}" data-lib-fav="${item.id}" aria-label="Toggle favorite">
            ${item.fav ? "★" : "☆"}
          </button>
        </div>
      </article>`
  ).join("");

  return `
    <div class="atelier-topbar">
      <div class="atelier-topbar__left">
        <span class="atelier-tl" aria-hidden="true"><i></i><i></i><i></i></span>
        <span class="atelier-gpu">
          <span class="atelier-gpu__name">NVIDIA GeForce RTX 4070 Ti SUPER</span>
          <span class="atelier-gpu__vram" data-sim-vram-text>13.9 / 16 GB free</span>
        </span>
        <span class="atelier-vram-bar" aria-hidden="true">
          <span class="atelier-vram-bar__fill" data-sim-vram-fill></span>
        </span>
        <span class="atelier-gpu__therm" data-sim-therm>54°C · 39W</span>
      </div>
      <div class="atelier-topbar__right">
        <span class="sim-pill" data-sim-profile-pill>ADAPTIVE</span>
        <span class="sim-pill sim-pill--ok" data-sim-status-pill><i class="sim-pill__dot"></i><span data-sim-status-text>ONLINE<span class="sim-status-host"> · 127.0.0.1:8188</span></span></span>
        <button type="button" class="sim-theme-btn" data-sim-theme-toggle aria-label="Toggle simulator light or dark theme">Light</button>
      </div>
    </div>

    <div class="atelier-body">
      <aside class="atelier-rail" aria-label="Simulated KIREA workspace rail">
        <div>
          <div class="atelier-brand">
            <span class="atelier-brand__mark" aria-hidden="true">K</span>
            <span class="atelier-brand__text"><strong>KIREA</strong><span>ATELIER</span></span>
          </div>
          <div class="atelier-nav-group">
            <div class="atelier-nav-group__label">Workspace</div>
            <button type="button" class="atelier-nav-btn is-active" data-rail-ws="create">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9L12 3z"/></svg>
              Create<kbd>^1</kbd>
            </button>
            <button type="button" class="atelier-nav-btn" data-rail-ws="canvas">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="3" y="3" width="7" height="7" rx="1"/><rect x="14" y="3" width="7" height="7" rx="1"/><rect x="3" y="14" width="7" height="7" rx="1"/><rect x="14" y="14" width="7" height="7" rx="1"/></svg>
              Canvas<kbd>^2</kbd>
            </button>
            <button type="button" class="atelier-nav-btn" data-rail-ws="motion">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="3" y="5" width="18" height="14" rx="2"/><path d="M10 9l5 3-5 3V9z"/></svg>
              Motion<kbd>^3</kbd>
            </button>
            <button type="button" class="atelier-nav-btn" data-rail-ws="library">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M4 19V5a2 2 0 0 1 2-2h12a2 2 0 0 1 2 2v14"/><path d="M4 15l4-4 4 4 4-4 4 4"/></svg>
              Library<kbd>^4</kbd>
            </button>
          </div>
          <div class="atelier-nav-group">
            <div class="atelier-nav-group__label">Studio</div>
            <button type="button" class="atelier-nav-btn" data-rail-ws="models">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M12 2l9 5-9 5-9-5 9-5z"/><path d="M3 12l9 5 9-5"/><path d="M3 17l9 5 9-5"/></svg>
              Model Hub<kbd>^5</kbd>
            </button>
            <button type="button" class="atelier-nav-btn" data-rail-ws="training">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><polyline points="22 12 18 12 15 21 9 3 6 12 2 12"/></svg>
              Training<kbd>^6</kbd>
            </button>
          </div>
        </div>
        <div class="atelier-rail__foot">
          <button type="button" class="atelier-nav-btn" data-rail-ws="system">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.6.77 1.02 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg>
            System<kbd>^7</kbd>
          </button>
        </div>
      </aside>

      <div class="atelier-viewport">
        <!-- 01: Create -->
        <section class="sim-pane is-active" data-sim-pane="create" aria-label="Create workspace simulation">
          <div class="sim-pane__head">
            <div class="sim-pane__title">
              <h3>Create</h3>
              <span>Zero-leak per-model presets stay synced with Advanced mode.</span>
            </div>
            <div class="sim-seg" role="group" aria-label="Create mode">
              <button type="button" class="is-active" data-create-mode="creative">Creative</button>
              <button type="button" data-create-mode="advanced">Advanced</button>
            </div>
          </div>

          <div class="sim-mask-banner" data-create-mask-banner>
            <span>●</span>
            <span>Mask &amp; reference loaded from Canvas Layer Studio · Inpaint mode ready</span>
          </div>

          <div class="sim-create-thread">
            <div class="sim-create-render" data-create-render-wrap>
              <img src="${cafe29v8Url}" alt="Anima 2.9V8 live generated portrait" data-create-img />
              <button type="button" class="sim-inspect-btn" data-create-inspect aria-label="Inspect generated render full size">Inspect</button>
              <div class="sim-create-render__overlay">
                <span data-create-step>32 / 32</span>
                <span data-create-time>23.4s</span>
              </div>
            </div>
            <div class="sim-create-details">
              <div class="sim-meta-row">
                <span class="sim-chip sim-chip--blue" data-create-arch>ANIMA · 2.9B BF16</span>
                <span class="sim-chip" data-create-sampler>er_sde / sgm_uniform</span>
                <span class="sim-chip sim-chip--ok" data-create-fit>~8.4 GB · Optimal</span>
              </div>
              <p class="sim-prompt-readout" data-create-output-prompt>${DEMO_MODELS["29v8"].enhancedPrompt}</p>
              <div class="sim-progress-line">
                <div class="sim-meta-row" style="justify-content:space-between">
                  <span data-create-phase>Completed · bit-exact ComfyUI graph</span>
                  <span data-create-cfg-readout>CFG 4.5 · 832×1216</span>
                </div>
                <div class="sim-progress-line__bar"><div class="sim-progress-line__fill" data-create-fill></div></div>
              </div>
            </div>
          </div>

          <div class="sim-composer">
            <div class="sim-composer__status">
              <span data-create-preset-bar>${DEMO_MODELS["29v8"].name} · ${DEMO_MODELS["29v8"].preset}</span>
              <span class="sim-chip sim-chip--ok">● Zero-leak switch</span>
            </div>
            <textarea class="sim-composer__input" rows="2" data-create-input aria-label="Prompt composer">${DEMO_MODELS["29v8"].prompt}</textarea>
            <div class="sim-composer__row">
              <div style="display:flex;flex-wrap:wrap;gap:6px;align-items:center">
                <select class="sim-select" data-create-select aria-label="Select checkpoint">
                  <option value="29v8">Anima 2.9V8 (BF16)</option>
                  <option value="turbo">One Obsession V5 Turbo (FP16)</option>
                  <option value="kaleido">Kaleido 2.9B (BF16)</option>
                </select>
                <button type="button" class="sim-enhance-btn" data-create-enhance>✦ Magic Danbooru</button>
                <button type="button" class="sim-lora-btn" data-create-lora aria-pressed="false">+ rimixao5050 (0.65)</button>
              </div>
              <button type="button" class="sim-btn sim-btn--accent" data-create-generate>Generate</button>
            </div>
          </div>
        </section>

        <!-- 02: Canvas -->
        <section class="sim-pane" data-sim-pane="canvas" aria-label="Canvas workspace simulation">
          <div class="sim-pane__head">
            <div class="sim-pane__title">
              <h3>Canvas</h3>
              <span>Non-destructive Layer Studio, inpaint masks &amp; exports.</span>
            </div>
            <div class="sim-seg" role="group" aria-label="Canvas view">
              <button type="button" class="is-active">Layer Studio</button>
              <button type="button">Storyboard</button>
              <button type="button">Projects</button>
            </div>
          </div>

          <div class="sim-canvas-layout">
            <div class="sim-canvas-main">
              <div class="sim-canvas-toolbar">
                <div class="sim-seg" role="group" aria-label="Canvas tools">
                  <button type="button" data-canvas-tool="move">Move V</button>
                  <button type="button" class="is-active" data-canvas-tool="brush">Mask B</button>
                  <button type="button" data-canvas-tool="erase">Erase E</button>
                  <button type="button" data-canvas-tool="outpaint">Outpaint O</button>
                </div>
                <div style="display:flex;gap:6px">
                  <button type="button" class="sim-btn" data-canvas-undo>Undo</button>
                  <button type="button" class="sim-btn" data-canvas-export>Export PNG</button>
                  <button type="button" class="sim-btn" data-canvas-clear>Clear</button>
                  <button type="button" class="sim-btn sim-btn--sand" data-canvas-send>Send to Create</button>
                </div>
              </div>
              <div class="sim-canvas-stage">
                <div class="sim-canvas-art-wrap" data-canvas-wrap>
                  <img src="${kyotoKaleidoUrl}" alt="Kyoto alley composition in Canvas Layer Studio" data-canvas-base />
                  <canvas width="360" height="526" data-canvas-pad aria-label="Interactive inpaint mask drawing canvas"></canvas>
                  <span class="sim-brush-ring" data-brush-ring aria-hidden="true"></span>
                  <div class="sim-canvas-ref" data-canvas-ref><img src="${kyoto29v8Url}" alt="Reference overlay" /></div>
                  <div class="sim-canvas-note" data-canvas-note>Soft glow on lanterns</div>
                </div>
              </div>
            </div>
            <aside class="sim-side-panel">
              <div class="sim-meta-row" style="justify-content:space-between">
                <strong style="color:var(--sim-fg)">Layers</strong>
                <span>4 active</span>
              </div>
              <div class="sim-layer-list">
                <label class="sim-layer-row"><span>Base Image</span><input type="checkbox" checked data-layer-toggle="base" /></label>
                <label class="sim-layer-row"><span>Inpaint Mask</span><input type="checkbox" checked data-layer-toggle="mask" /></label>
                <label class="sim-layer-row"><span>Reference Overlay</span><input type="checkbox" checked data-layer-toggle="ref" /></label>
                <label class="sim-layer-row"><span>Annotation Note</span><input type="checkbox" checked data-layer-toggle="note" /></label>
              </div>
              <div class="sim-history-list" data-canvas-history>
                <span class="is-latest">• Mask Brush · soft 44px</span>
                <span>• Added Reference layer</span>
                <span>• Loaded Kaleido 2.9B</span>
              </div>
            </aside>
          </div>
        </section>

        <!-- 03: Motion -->
        <section class="sim-pane" data-sim-pane="motion" aria-label="Motion workspace simulation">
          <div class="sim-pane__head">
            <div class="sim-pane__title">
              <h3>Motion</h3>
              <span>Model-aware Wan 2.1 &amp; LTX-Video workflows.</span>
            </div>
            <div class="sim-seg" role="group" aria-label="Motion mode">
              <button type="button" class="is-active" data-motion-mode="t2v">Text to Video</button>
              <button type="button" data-motion-mode="i2v">Image to Video</button>
            </div>
          </div>

          <div class="sim-motion-layout">
            <div class="sim-motion-form">
              <div class="sim-field">
                <label><span>Pipeline</span></label>
                <select class="sim-select" style="width:100%" data-motion-workflow aria-label="Video workflow">
                  <option value="wan">Wan 2.1 1.3B Text-to-Video</option>
                  <option value="ltx">LTX-Video 2B Image-to-Video</option>
                </select>
              </div>
              <div class="sim-field">
                <label><span>Quality Preset</span></label>
                <div class="sim-seg" style="width:100%;justify-content:space-between">
                  <button type="button" data-motion-preset="draft">Draft</button>
                  <button type="button" data-motion-preset="balanced">Balanced</button>
                  <button type="button" class="is-active" data-motion-preset="cinematic">Cinematic</button>
                </div>
              </div>
              <div class="sim-field">
                <label><span>Camera Move</span></label>
                <div class="sim-seg" style="width:100%;justify-content:space-between">
                  <button type="button" class="is-active" data-motion-cam="dolly">Dolly In</button>
                  <button type="button" data-motion-cam="pan">Orbit Pan</button>
                  <button type="button" data-motion-cam="static">Static</button>
                </div>
              </div>
              <div class="sim-field">
                <label><span>Motion shift</span><strong data-motion-shift-val>8.0</strong></label>
                <input type="range" min="1" max="12" step="0.5" value="8" class="sim-range" data-motion-shift aria-label="Motion shift" />
              </div>
              <div class="sim-note-box">
                Local ComfyUI Wan 2.1 &amp; LTX-Video workflows — install compatible base weights via Model Hub.
              </div>
            </div>
            <div class="sim-motion-view">
              <div class="sim-video-box">
                <video src="${heroLoopUrl}" poster="${heroPosterUrl}" muted loop playsinline preload="none" data-motion-video></video>
                <div class="sim-video-hud">
                  <span data-motion-hud-wf>Wan 2.1 1.3B · 832×480 · 16 fps</span>
                  <span data-motion-hud-cam>Dolly In · shift 8.0</span>
                </div>
              </div>
              <div class="sim-scrubber">
                <span data-motion-frame>Frame 18 / 48</span>
                <input type="range" min="1" max="48" value="18" class="sim-range" style="flex:1" data-motion-scrub aria-label="Preview frame scrubber" />
                <div class="sim-seg">
                  <button type="button" data-motion-speed="0.5">0.5×</button>
                  <button type="button" class="is-active" data-motion-speed="1">1×</button>
                  <button type="button" data-motion-speed="2">2×</button>
                </div>
              </div>
            </div>
          </div>
        </section>

        <!-- 04: Model Hub -->
        <section class="sim-pane" data-sim-pane="models" aria-label="Model Hub workspace simulation">
          <div class="sim-pane__head">
            <div class="sim-pane__title">
              <h3>Model Hub</h3>
              <span>Non-destructive local vault · 213 indexed models.</span>
            </div>
            <div class="sim-seg">
              <button type="button" class="is-active">Local Vault</button>
              <button type="button">Discover</button>
              <button type="button">Downloads</button>
            </div>
          </div>
          <div class="sim-filter-row" role="group" aria-label="Model category filters">
            <button type="button" class="sim-filter-pill is-active" data-hub-filter="all">All (213)</button>
            <button type="button" class="sim-filter-pill" data-hub-filter="diffusion">Diffusion / UNET</button>
            <button type="button" class="sim-filter-pill" data-hub-filter="checkpoint">Checkpoints</button>
            <button type="button" class="sim-filter-pill" data-hub-filter="lora">LoRAs (26)</button>
          </div>
          <div class="sim-model-grid" data-hub-grid>${modelCardsHtml}</div>
        </section>

        <!-- 05: Library -->
        <section class="sim-pane" data-sim-pane="library" aria-label="Library workspace simulation">
          <div class="sim-pane__head">
            <div class="sim-pane__title">
              <h3>Library</h3>
              <span>Paginated SQLite WAL index &amp; asset recovery.</span>
            </div>
            <span class="sim-chip sim-chip--ok" data-lib-latency>SQLite WAL · 4.1 ms</span>
          </div>
          <div class="sim-lib-toolbar">
            <input type="search" class="sim-search" placeholder="Search prompts, models, tags..." data-lib-search aria-label="Search library items" />
            <div class="sim-seg" role="group" aria-label="Smart collections">
              <button type="button" class="is-active" data-lib-coll="all">All Media</button>
              <button type="button" data-lib-coll="fav">Favorites</button>
              <button type="button" data-lib-coll="kyoto">Kyoto</button>
            </div>
          </div>
          <div class="sim-recovery">
            <span><strong>Non-destructive Tombstone Recovery</strong> — metadata is never silently deleted.</span>
            <span class="sim-chip sim-chip--warn">Archive intact</span>
          </div>
          <div class="sim-lib-grid" data-lib-grid>${libCardsHtml}</div>
        </section>

        <!-- 06: Training -->
        <section class="sim-pane" data-sim-pane="training" aria-label="Training workspace simulation">
          <div class="sim-pane__head">
            <div class="sim-pane__title">
              <h3>Training</h3>
              <span>Hardware-aware kohya sd-scripts LoRA studio.</span>
            </div>
            <div style="display:flex;gap:8px;align-items:center">
              <span class="sim-chip sim-chip--ok">Preflight ✓ bf16 · torch 2.1.2</span>
              <button type="button" class="sim-btn sim-btn--accent" data-train-start>Start Training</button>
            </div>
          </div>
          <div class="sim-note-box" style="border-color:rgba(79,123,252,0.3);background:var(--sim-accent-soft)">
            Resource Engine automatically runs <code>pre_training_unload</code> (−6.66 GB VRAM) before training starts.
          </div>
          <div class="sim-train-grid">
            <div class="sim-chart-card">
              <div class="sim-meta-row" style="justify-content:space-between">
                <strong style="color:var(--sim-fg)">Loss &amp; EMA · 3 epochs × 2 repeats</strong>
                <span data-train-step>Step 36 / 36 · loss 0.169</span>
              </div>
              <svg class="sim-loss-svg" viewBox="0 0 420 150" preserveAspectRatio="none" aria-label="LoRA training loss curve from 0.42 to 0.169">
                <g stroke="rgba(245,243,238,0.08)" stroke-width="1">
                  <line x1="0" y1="26" x2="420" y2="26" />
                  <line x1="0" y1="74" x2="420" y2="74" />
                  <line x1="0" y1="120" x2="420" y2="120" />
                </g>
                <g fill="rgba(165,174,190,0.65)" font-family="Geist Mono, monospace" font-size="9">
                  <text x="10" y="20">0.42</text>
                  <text x="10" y="138">epoch 1</text>
                  <text x="192" y="138">epoch 2</text>
                  <text x="366" y="138">epoch 3</text>
                  <text x="380" y="114" fill="#34d399">0.169</text>
                </g>
                <path data-train-raw d="M12,26 L44,44 L76,38 L108,62 L140,56 L172,78 L204,70 L236,88 L268,94 L300,104 L332,110 L364,116 L406,120" fill="none" stroke="rgba(79,123,252,0.45)" stroke-width="1.8" stroke-dasharray="420" stroke-dashoffset="0" />
                <path data-train-ema d="M12,28 C84,48 164,74 248,96 C308,110 356,116 406,121" fill="none" stroke="#4f7bfc" stroke-width="2.6" stroke-linecap="round" stroke-dasharray="440" stroke-dashoffset="0" />
              </svg>
              <div class="sim-log-box" data-train-log>
                [resource] pre_training_unload: ComfyUI VRAM freed (+6.66 GB)<br />
                [sd-scripts] epoch 3/3 · step 36/36 · loss=0.169 · bf16 · rank 16<br />
                [training] COMPLETED in 189.8s · 3 valid safetensors checkpoints
              </div>
            </div>
            <div class="sim-ckpt-card">
              <div class="sim-meta-row" style="justify-content:space-between">
                <strong style="color:var(--sim-fg)">Checkpoints (3)</strong>
                <span>81.5 MiB each</span>
              </div>
              <div class="sim-ckpt-row is-ready" data-ckpt-row><span>epoch-1.safetensors</span><span class="sim-chip sim-chip--ok">Valid</span></div>
              <div class="sim-ckpt-row is-ready" data-ckpt-row><span>epoch-2.safetensors</span><span class="sim-chip sim-chip--ok">Valid</span></div>
              <div class="sim-ckpt-row is-ready" data-ckpt-row><span>final.safetensors</span><span class="sim-chip sim-chip--ok">loss 0.169</span></div>
              <button type="button" class="sim-btn sim-btn--sand" style="margin-top:auto;width:100%" data-train-install>Install &amp; Use in Create</button>
            </div>
          </div>
        </section>

        <!-- 07: System & Resource Engine -->
        <section class="sim-pane" data-sim-pane="system" aria-label="System and Resource Engine simulation">
          <div class="sim-pane__head">
            <div class="sim-pane__title">
              <h3>System &amp; Resource Engine</h3>
              <span>5 consolidated settings · Rust VRAM/RAM allocation.</span>
            </div>
            <span class="sim-chip sim-chip--ok">Loopback 127.0.0.1:8188</span>
          </div>
          <div class="sim-sys-grid">
            <div class="sim-sys-card is-active">
              <div class="sim-meta-row" style="justify-content:space-between">
                <h4>Option A · Existing ComfyUI</h4>
                <span class="sim-chip sim-chip--ok">Active</span>
              </div>
              <p>Read-only connection to your local ComfyUI install. Outputs, temp files, and SQLite live strictly under KIREA.</p>
            </div>
            <div class="sim-sys-card">
              <div class="sim-meta-row" style="justify-content:space-between">
                <h4>Option B · App-Managed Runtime</h4>
                <span class="sim-chip">Isolated</span>
              </div>
              <p>Official Comfy-Org portable runtime kept separate from your models via <code>extra_model_paths.yaml</code>.</p>
            </div>
          </div>
          <div class="sim-sys-card">
            <div class="sim-meta-row" style="justify-content:space-between">
              <h4>Resource Profile &amp; Launch Plan</h4>
              <div class="sim-seg" role="group" aria-label="Resource engine profile">
                <button type="button" data-sys-profile="eco">Eco</button>
                <button type="button" class="is-active" data-sys-profile="adaptive">Adaptive</button>
                <button type="button" data-sys-profile="performance">Performance</button>
                <button type="button" data-sys-profile="custom">Custom</button>
              </div>
            </div>
            <div class="sim-flag-box" data-sys-flags>${RESOURCE_PROFILES.adaptive.flags}</div>
            <p data-sys-detail>${RESOURCE_PROFILES.adaptive.detail}</p>
            <div class="sim-reclaim-row">
              <button type="button" class="sim-btn" data-sys-unload>Unload Models (/free)</button>
              <button type="button" class="sim-btn" data-sys-ext-gpu aria-pressed="false">Simulate External GPU App</button>
              <button type="button" class="sim-btn sim-btn--sand" data-sys-stop>Stop Engine</button>
              <span class="sim-reclaim-log" data-sys-log>External GPU guard active · 0 orphan PIDs</span>
            </div>
            <div class="sim-ext-warn" data-sys-ext-warn role="alert">
              <span><strong>External GPU Warning:</strong> Another application (<code>llama-server.exe</code>) is occupying the GPU (13.5 GB used, 2.2 GB free of 16 GB). Close or pause it before generating.</span>
              <span class="sim-chip sim-chip--warn">Guard triggered</span>
            </div>
          </div>
        </section>

        <div class="sim-toast" data-sim-toast role="status" aria-live="polite"></div>
      </div>
    </div>

    <div class="demo-cursor" data-demo-cursor aria-hidden="true">
      <svg class="demo-cursor__pointer" viewBox="0 0 24 24" fill="#f5f3ee" stroke="#0e0f13" stroke-width="1.6" stroke-linejoin="round">
        <path d="M4 3l14 9-6.2 1.2L9.5 19.5 4 3z" />
      </svg>
      <span class="demo-cursor__ripple"></span>
      <span class="demo-cursor__tag" data-cursor-tag>Interactive</span>
    </div>
  `;
}

export function initStudioDemos() {
  const sim = document.querySelector("[data-demo-stage]");
  if (!sim) return;

  sim.innerHTML = buildSimulatorMarkup();

  const tabs = Array.from(document.querySelectorAll("[data-demo-workspace]"));
  const railButtons = Array.from(sim.querySelectorAll("[data-rail-ws]"));
  const panes = Array.from(sim.querySelectorAll("[data-sim-pane]"));
  const captionEl = document.querySelector("[data-demo-caption]");
  const stateEl = document.querySelector("[data-demo-state]");
  const autoBtn = document.querySelector("[data-demo-autotour]");
  const replayBtn = document.querySelector("[data-demo-replay]");
  const cursorEl = sim.querySelector("[data-demo-cursor]");
  const cursorTagEl = sim.querySelector("[data-cursor-tag]");
  const toastEl = sim.querySelector("[data-sim-toast]");
  const vramText = sim.querySelector("[data-sim-vram-text]");
  const vramFill = sim.querySelector("[data-sim-vram-fill]");
  const thermEl = sim.querySelector("[data-sim-therm]");
  const viewportEl = sim.querySelector(".atelier-viewport");
  const statusPill = sim.querySelector("[data-sim-status-pill]");
  const statusText = sim.querySelector("[data-sim-status-text]");
  const profilePill = sim.querySelector("[data-sim-profile-pill]");
  const themeBtn = sim.querySelector("[data-sim-theme-toggle]");

  // Toast helper
  let toastTimer = 0;
  function showToast(msg) {
    if (!toastEl) return;
    toastEl.textContent = msg;
    toastEl.classList.add("is-visible");
    window.clearTimeout(toastTimer);
    toastTimer = window.setTimeout(() => toastEl.classList.remove("is-visible"), 2600);
  }

  function setTelemetry({ vramPct, vramLabel, status, tone = "ok", therm }) {
    if (vramFill && typeof vramPct === "number") {
      vramFill.style.setProperty("--vram-pct", `${vramPct}%`);
      vramFill.classList.toggle("is-busy", tone === "busy");
      vramFill.classList.toggle("is-warn", tone === "warn");
    }
    if (thermEl) {
      thermEl.textContent = therm || (tone === "busy" ? "62°C · 214W" : tone === "warn" ? "58°C · 118W" : "54°C · 39W");
    }
    if (vramText && vramLabel) vramText.textContent = vramLabel;
    if (statusText && status) {
      const idx = status.indexOf(" · ");
      if (idx !== -1) {
        statusText.innerHTML = `${status.slice(0, idx)}<span class="sim-status-host">${status.slice(idx)}</span>`;
      } else {
        statusText.textContent = status;
      }
    }
    if (statusPill) {
      statusPill.classList.remove("sim-pill--ok", "sim-pill--busy", "sim-pill--warn");
      statusPill.classList.add(tone === "busy" ? "sim-pill--busy" : tone === "warn" ? "sim-pill--warn" : "sim-pill--ok");
    }
  }

  // Cursor choreography engine
  let cursorX = 320;
  let cursorY = 260;
  let scriptToken = 0;
  let autoTour = !reducedMotion() && !touchDevice();
  let inView = false;
  let activeWs = "create";

  function canRunCursor() {
    return !reducedMotion() && !touchDevice() && window.innerWidth > 860 && autoTour;
  }

  function hideCursor() {
    cursorEl?.classList.remove("is-visible", "is-clicking");
  }

  async function moveCursorTo(target, label, duration = 640) {
    if (!cursorEl || !canRunCursor()) return;
    const el = typeof target === "string" ? sim.querySelector(target) : target;
    if (!el) return;
    const sRect = sim.getBoundingClientRect();
    const tRect = el.getBoundingClientRect();
    if (tRect.width === 0 || tRect.height === 0) return;

    const endX = Math.max(24, Math.min(sRect.width - 28, tRect.left - sRect.left + tRect.width * 0.5));
    const endY = Math.max(24, Math.min(sRect.height - 28, tRect.top - sRect.top + tRect.height * 0.5));
    cursorEl.classList.toggle("is-flip-left", endX > sRect.width - 230);
    if (cursorTagEl && label) cursorTagEl.textContent = label;
    cursorEl.classList.add("is-visible");

    const startX = cursorX;
    const startY = cursorY;
    const t0 = performance.now();
    const myToken = scriptToken;

    await new Promise((resolve) => {
      function tick(now) {
        if (myToken !== scriptToken || !autoTour) return resolve();
        const p = Math.min(1, (now - t0) / duration);
        const eased = 1 - Math.pow(1 - p, 3);
        cursorX = startX + (endX - startX) * eased;
        cursorY = startY + (endY - startY) * eased;
        cursorEl.style.transform = `translate3d(${cursorX.toFixed(1)}px, ${cursorY.toFixed(1)}px, 0)`;
        if (p < 1) window.requestAnimationFrame(tick);
        else resolve();
      }
      window.requestAnimationFrame(tick);
    });
  }

  async function clickCursor() {
    if (!cursorEl || !canRunCursor()) return;
    cursorEl.classList.remove("is-clicking");
    void cursorEl.offsetWidth;
    cursorEl.classList.add("is-clicking");
    await sleep(180);
    cursorEl.classList.remove("is-clicking");
  }

  function updateAutoUi() {
    if (autoBtn) {
      autoBtn.classList.toggle("is-active", autoTour);
      autoBtn.textContent = autoTour ? "Pause Tour" : "Resume Auto-Tour";
      autoBtn.setAttribute("aria-pressed", String(autoTour));
    }
    if (stateEl) {
      stateEl.textContent = autoTour ? "Auto-tour playing · click inside to take over" : "Interactive mode · click anything inside";
    }
    if (!autoTour) hideCursor();
  }

  function pauseForUser() {
    if (!autoTour) return;
    autoTour = false;
    scriptToken += 1;
    setTelemetry({ vramPct: 16, vramLabel: "13.9 / 16 GB free", status: "ONLINE · 127.0.0.1:8188", tone: "ok" });
    updateAutoUi();
  }

  // Pause auto-tour immediately on any real user interaction inside the simulator
  sim.addEventListener("pointerdown", pauseForUser);
  sim.addEventListener("input", pauseForUser);

  // Theme toggle
  themeBtn?.addEventListener("click", () => {
    const next = sim.dataset.simTheme === "light" ? "dark" : "light";
    sim.dataset.simTheme = next;
    themeBtn.textContent = next === "light" ? "Dark" : "Light";
    showToast(next === "light" ? "Switched to Warm Paper Light theme" : "Switched to Obsidian Dark theme");
  });

  // ---- Workspace 01: Create ----
  const cImg = sim.querySelector("[data-create-img]");
  const cStep = sim.querySelector("[data-create-step]");
  const cTime = sim.querySelector("[data-create-time]");
  const cArch = sim.querySelector("[data-create-arch]");
  const cSampler = sim.querySelector("[data-create-sampler]");
  const cFit = sim.querySelector("[data-create-fit]");
  const cOutPrompt = sim.querySelector("[data-create-output-prompt]");
  const cPhase = sim.querySelector("[data-create-phase]");
  const cCfg = sim.querySelector("[data-create-cfg-readout]");
  const cFill = sim.querySelector("[data-create-fill]");
  const cPresetBar = sim.querySelector("[data-create-preset-bar]");
  const cInput = sim.querySelector("[data-create-input]");
  const cSelect = sim.querySelector("[data-create-select]");
  const cEnhance = sim.querySelector("[data-create-enhance]");
  const cRenderWrap = sim.querySelector("[data-create-render-wrap]");
  const cMaskBanner = sim.querySelector("[data-create-mask-banner]");

  let currentModelKey = "29v8";

  function applyCreateModel(key, silent = false) {
    const m = DEMO_MODELS[key] || DEMO_MODELS["29v8"];
    currentModelKey = m.id;
    if (cSelect) cSelect.value = m.id;
    if (cArch) cArch.textContent = m.arch;
    if (cSampler) cSampler.textContent = m.sampler;
    if (cFit) cFit.textContent = m.fit;
    if (cPresetBar) cPresetBar.textContent = `${m.name} · ${m.preset}`;
    if (cCfg) cCfg.textContent = `CFG ${m.cfg} · 832×1216`;
    if (cInput) cInput.value = m.prompt;
    if (cOutPrompt) cOutPrompt.textContent = m.enhancedPrompt;
    if (cEnhance) cEnhance.classList.remove("is-done");
    if (cImg) cImg.src = m.image;
    if (cStep) cStep.textContent = `${m.steps} / ${m.steps}`;
    if (cTime) cTime.textContent = m.timeLabel;
    if (cFill) cFill.style.setProperty("--step-pct", "100%");
    if (cRenderWrap) {
      cRenderWrap.style.setProperty("--gen-blur", "0px");
      cRenderWrap.style.setProperty("--gen-sat", "1");
    }
    if (!silent) showToast(`Switched to ${m.name} · zero leaked settings`);
  }

  async function runCreateGeneration(myToken) {
    const m = DEMO_MODELS[currentModelKey];
    if (!m) return;
    setTelemetry({ vramPct: m.vramPct, vramLabel: m.vramFree, status: "GENERATING · 127.0.0.1:8188", tone: "busy" });
    if (cPhase) cPhase.textContent = `Sampling ${m.sampler}…`;
    if (cImg) cImg.src = m.image;
    const total = m.steps;
    const stepDelay = reducedMotion() ? 0 : m.id === "turbo" ? 80 : 38;
    for (let s = 1; s <= total; s += 1) {
      if (myToken && myToken !== scriptToken) return;
      const p = s / total;
      if (cStep) cStep.textContent = `${s} / ${total}`;
      if (cTime) cTime.textContent = s === total ? m.timeLabel : `${Math.round(p * 100)}%`;
      if (cFill) cFill.style.setProperty("--step-pct", `${(p * 100).toFixed(1)}%`);
      if (cRenderWrap) {
        cRenderWrap.style.setProperty("--gen-blur", `${((1 - p) * 16).toFixed(1)}px`);
        cRenderWrap.style.setProperty("--gen-sat", (0.6 + p * 0.4).toFixed(2));
      }
      if (stepDelay) await sleep(stepDelay);
    }
    if (cPhase) cPhase.textContent = `Completed · ${m.timeLabel} · bit-exact graph`;
    setTelemetry({ vramPct: 24, vramLabel: "13.9 / 16 GB free", status: "ONLINE · 127.0.0.1:8188", tone: "ok" });
  }

  cSelect?.addEventListener("change", () => applyCreateModel(cSelect.value));
  cEnhance?.addEventListener("click", () => {
    const m = DEMO_MODELS[currentModelKey];
    if (cInput && m) cInput.value = m.enhancedPrompt;
    cEnhance.classList.add("is-done");
    showToast("Enhanced with Magic Danbooru tags");
  });
  const cLoraBtn = sim.querySelector("[data-create-lora]");
  let loraEnabled = false;
  cLoraBtn?.addEventListener("click", () => {
    loraEnabled = !loraEnabled;
    cLoraBtn.classList.toggle("is-active", loraEnabled);
    cLoraBtn.setAttribute("aria-pressed", String(loraEnabled));
    cLoraBtn.textContent = loraEnabled ? "✓ rimixao5050 (0.65)" : "+ rimixao5050 (0.65)";
    if (cPhase) cPhase.textContent = loraEnabled ? "LoRA stacked: rimixao5050.safetensors @ 0.65" : "Completed · bit-exact ComfyUI graph";
    showToast(loraEnabled ? "Stacked verified Anima LoRA rimixao5050 @ 0.65" : "Removed rimixao5050 LoRA");
  });
  sim.querySelector("[data-create-inspect]")?.addEventListener("click", () => {
    const lightbox = document.querySelector("[data-lightbox]");
    const lImg = lightbox?.querySelector("[data-lightbox-image]");
    const lCap = lightbox?.querySelector("[data-lightbox-caption]");
    if (!lightbox || !lImg || !cImg) return;
    lImg.src = cImg.currentSrc || cImg.src;
    lImg.alt = cImg.alt;
    if (lCap) lCap.textContent = `${DEMO_MODELS[currentModelKey]?.name || "Anima"} · ${DEMO_MODELS[currentModelKey]?.preset || ""}`;
    lightbox.classList.remove("lightbox--fullscreen");
    if (!lightbox.open) lightbox.showModal();
    document.body.classList.add("is-locked");
  });
  sim.querySelector("[data-create-generate]")?.addEventListener("click", () => {
    cMaskBanner?.classList.remove("is-visible");
    runCreateGeneration(0);
  });
  sim.querySelectorAll("[data-create-mode]").forEach((btn) => {
    btn.addEventListener("click", () => {
      sim.querySelectorAll("[data-create-mode]").forEach((b) => b.classList.toggle("is-active", b === btn));
    });
  });

  // ---- Workspace 02: Canvas ----
  const pad = sim.querySelector("[data-canvas-pad]");
  const ctx = pad?.getContext("2d");
  const cWrap = sim.querySelector("[data-canvas-wrap]");
  const cBase = sim.querySelector("[data-canvas-base]");
  const cRef = sim.querySelector("[data-canvas-ref]");
  const cNote = sim.querySelector("[data-canvas-note]");
  const cHistory = sim.querySelector("[data-canvas-history]");
  const brushRing = sim.querySelector("[data-brush-ring]");
  const undoStack = [];
  let canvasTool = "brush";
  let drawing = false;

  function saveCanvasSnapshot() {
    if (!ctx || !pad) return;
    try {
      undoStack.push(ctx.getImageData(0, 0, pad.width, pad.height));
      if (undoStack.length > 12) undoStack.shift();
    } catch {}
  }

  function addHistory(entry) {
    if (!cHistory) return;
    cHistory.querySelectorAll("span").forEach((s) => s.classList.remove("is-latest"));
    const span = document.createElement("span");
    span.className = "is-latest";
    span.textContent = `• ${entry}`;
    cHistory.prepend(span);
    while (cHistory.children.length > 4) cHistory.lastElementChild?.remove();
  }

  function strokeMask(x, y, tool = canvasTool) {
    if (!ctx || !pad) return;
    ctx.save();
    ctx.globalCompositeOperation = tool === "erase" ? "destination-out" : "source-over";
    const g = ctx.createRadialGradient(x, y, 4, x, y, 36);
    if (tool === "erase") {
      g.addColorStop(0, "rgba(0,0,0,1)");
      g.addColorStop(1, "rgba(0,0,0,0)");
    } else {
      g.addColorStop(0, "rgba(79,123,252,0.58)");
      g.addColorStop(0.65, "rgba(214,198,168,0.28)");
      g.addColorStop(1, "rgba(79,123,252,0)");
    }
    ctx.fillStyle = g;
    ctx.beginPath();
    ctx.arc(x, y, 36, 0, Math.PI * 2);
    ctx.fill();
    ctx.restore();
  }

  function seedDefaultMask() {
    if (!ctx || !pad) return;
    ctx.clearRect(0, 0, pad.width, pad.height);
    const pts = [
      [78, 170], [88, 200], [92, 232],
      [272, 168], [268, 198], [260, 224],
    ];
    for (const [x, y] of pts) strokeMask(x, y, "brush");
  }
  seedDefaultMask();

  function padPoint(e) {
    const r = pad.getBoundingClientRect();
    return [((e.clientX - r.left) / r.width) * pad.width, ((e.clientY - r.top) / r.height) * pad.height];
  }

  pad?.addEventListener("pointerdown", (e) => {
    if (canvasTool === "move" || canvasTool === "outpaint") return;
    saveCanvasSnapshot();
    drawing = true;
    const [x, y] = padPoint(e);
    strokeMask(x, y, canvasTool);
  });
  pad?.addEventListener("pointermove", (e) => {
    const r = pad.getBoundingClientRect();
    if (brushRing && canvasTool !== "move" && canvasTool !== "outpaint") {
      brushRing.style.left = `${(e.clientX - r.left).toFixed(1)}px`;
      brushRing.style.top = `${(e.clientY - r.top).toFixed(1)}px`;
      brushRing.classList.add("is-visible");
    }
    if (!drawing) return;
    const [x, y] = padPoint(e);
    strokeMask(x, y, canvasTool);
  });
  pad?.addEventListener("pointerleave", () => brushRing?.classList.remove("is-visible"));
  window.addEventListener("pointerup", () => {
    if (drawing) {
      drawing = false;
      addHistory(canvasTool === "erase" ? "Eraser pass · 36px" : "Mask Brush · soft 36px");
    }
  });

  sim.querySelectorAll("[data-canvas-tool]").forEach((btn) => {
    btn.addEventListener("click", () => {
      canvasTool = btn.dataset.canvasTool;
      sim.querySelectorAll("[data-canvas-tool]").forEach((b) => b.classList.toggle("is-active", b === btn));
      cWrap?.classList.toggle("is-outpaint", canvasTool === "outpaint");
      addHistory(`Tool → ${btn.textContent.trim()}`);
    });
  });
  sim.querySelector("[data-canvas-undo]")?.addEventListener("click", () => {
    const prev = undoStack.pop();
    if (prev && ctx) {
      ctx.putImageData(prev, 0, 0);
      addHistory("Undo last stroke");
      showToast("Undid last mask edit");
    } else {
      showToast("No more steps to undo");
    }
  });
  sim.querySelector("[data-canvas-export]")?.addEventListener("click", () => {
    addHistory("Exported 1024×1024 PNG");
    showToast("Exported 1024×1024 PNG via WebView2 offscreen capture");
  });
  sim.querySelector("[data-canvas-clear]")?.addEventListener("click", () => {
    saveCanvasSnapshot();
    ctx?.clearRect(0, 0, pad.width, pad.height);
    addHistory("Cleared mask layer");
  });
  sim.querySelector("[data-canvas-send]")?.addEventListener("click", () => {
    applyCreateModel("kaleido", true);
    cMaskBanner?.classList.add("is-visible");
    selectWorkspace("create", true);
    showToast("Sent Canvas mask & base image to Create");
  });
  sim.querySelectorAll("[data-layer-toggle]").forEach((cb) => {
    cb.addEventListener("change", () => {
      const k = cb.dataset.layerToggle;
      const op = cb.checked ? "1" : "0";
      if (k === "base" && cBase) cBase.style.opacity = op;
      if (k === "mask" && pad) pad.style.opacity = op;
      if (k === "ref" && cRef) cRef.style.opacity = op;
      if (k === "note" && cNote) cNote.style.opacity = op;
    });
  });

  // ---- Workspace 03: Motion ----
  const mVideo = sim.querySelector("[data-motion-video]");
  const mWf = sim.querySelector("[data-motion-workflow]");
  const mShift = sim.querySelector("[data-motion-shift]");
  const mShiftVal = sim.querySelector("[data-motion-shift-val]");
  const mHudWf = sim.querySelector("[data-motion-hud-wf]");
  const mHudCam = sim.querySelector("[data-motion-hud-cam]");
  const mScrub = sim.querySelector("[data-motion-scrub]");
  const mFrame = sim.querySelector("[data-motion-frame]");
  let camMode = "Dolly In";

  function syncMotionHud() {
    if (mHudWf && mWf) {
      mHudWf.textContent = mWf.value === "ltx" ? "LTX-Video 2B · 768×512 · 24 fps" : "Wan 2.1 1.3B · 832×480 · 16 fps";
    }
    if (mHudCam && mShift) {
      mHudCam.textContent = `${camMode} · shift ${Number(mShift.value).toFixed(1)}`;
    }
    if (mVideo) {
      mVideo.style.setProperty("--cam-scale", camMode === "Dolly In" ? "1.1" : "1.02");
      mVideo.style.setProperty("--cam-x", camMode === "Orbit Pan" ? "-20px" : "0px");
    }
  }
  mWf?.addEventListener("change", syncMotionHud);
  mShift?.addEventListener("input", () => {
    if (mShiftVal) mShiftVal.textContent = Number(mShift.value).toFixed(1);
    syncMotionHud();
  });
  mScrub?.addEventListener("input", () => {
    if (mFrame) mFrame.textContent = `Frame ${String(mScrub.value).padStart(2, "0")} / 48`;
  });
  sim.querySelectorAll("[data-motion-mode]").forEach((b) => {
    b.addEventListener("click", () => {
      sim.querySelectorAll("[data-motion-mode]").forEach((x) => x.classList.toggle("is-active", x === b));
      if (mWf) mWf.value = b.dataset.motionMode === "i2v" ? "ltx" : "wan";
      syncMotionHud();
    });
  });
  sim.querySelectorAll("[data-motion-preset]").forEach((b) => {
    b.addEventListener("click", () => {
      sim.querySelectorAll("[data-motion-preset]").forEach((x) => x.classList.toggle("is-active", x === b));
      if (mShift) {
        mShift.value = b.dataset.motionPreset === "draft" ? "4" : b.dataset.motionPreset === "balanced" ? "6" : "8";
        if (mShiftVal) mShiftVal.textContent = Number(mShift.value).toFixed(1);
      }
      syncMotionHud();
    });
  });
  sim.querySelectorAll("[data-motion-cam]").forEach((b) => {
    b.addEventListener("click", () => {
      sim.querySelectorAll("[data-motion-cam]").forEach((x) => x.classList.toggle("is-active", x === b));
      camMode = b.textContent.trim();
      syncMotionHud();
    });
  });
  sim.querySelectorAll("[data-motion-speed]").forEach((b) => {
    b.addEventListener("click", () => {
      sim.querySelectorAll("[data-motion-speed]").forEach((x) => x.classList.toggle("is-active", x === b));
      if (mVideo) mVideo.playbackRate = Number(b.dataset.motionSpeed) || 1;
    });
  });

  // ---- Workspace 04: Model Hub ----
  const hubGrid = sim.querySelector("[data-hub-grid]");
  function renderHub(filter = "all") {
    if (!hubGrid) return;
    const filtered = MODEL_HUB_CARDS.filter((m) => filter === "all" || m.category === filter).slice(0, 4);
    hubGrid.innerHTML = filtered
      .map(
        (m) => `
      <article class="sim-model-card" data-sim-model-card="${m.id}" data-cat="${m.category}">
        <div class="sim-model-card__art">
          <img src="${m.image}" alt="${m.name} generated preview" loading="lazy" decoding="async" />
        </div>
        <div class="sim-model-card__body">
          <h4 class="sim-model-card__title">${m.name}</h4>
          <span class="sim-model-card__fit">${m.note}</span>
          <span class="sim-model-card__meta">${m.meta}</span>
          <span class="sim-model-card__preset">${m.preset}</span>
          <button type="button" class="sim-btn sim-btn--sand" data-use-model="${m.selectable}" data-model-name="${m.name}">Use Model</button>
        </div>
      </article>`
      )
      .join("");
    hubGrid.querySelectorAll("[data-use-model]").forEach((btn) => {
      btn.addEventListener("click", () => {
        applyCreateModel(btn.dataset.useModel, false);
        selectWorkspace("create", true);
      });
    });
  }
  sim.querySelectorAll("[data-hub-filter]").forEach((pill) => {
    pill.addEventListener("click", () => {
      sim.querySelectorAll("[data-hub-filter]").forEach((p) => p.classList.toggle("is-active", p === pill));
      renderHub(pill.dataset.hubFilter);
    });
  });
  renderHub("all");

  // ---- Workspace 05: Library ----
  const libSearch = sim.querySelector("[data-lib-search]");
  const libLatency = sim.querySelector("[data-lib-latency]");
  const libCards = Array.from(sim.querySelectorAll("[data-lib-card]"));
  let libCollection = "all";

  function applyLibraryFilter() {
    const q = (libSearch?.value || "").trim().toLowerCase();
    let visible = 0;
    for (const card of libCards) {
      const tags = (card.dataset.tags || "").toLowerCase();
      const isFav = card.dataset.fav === "true";
      const matchColl = libCollection === "all" || (libCollection === "fav" && isFav) || (libCollection === "kyoto" && tags.includes("kyoto"));
      const matchSearch = !q || tags.includes(q);
      const show = matchColl && matchSearch;
      card.hidden = !show;
      if (show) visible += 1;
    }
    if (libLatency) {
      const ms = libCollection === "fav" ? "1.9 ms" : q ? "4.1 ms" : "11.2 ms";
      libLatency.textContent = `SQLite WAL · ${ms} · ${visible} shown`;
    }
  }
  libSearch?.addEventListener("input", applyLibraryFilter);
  sim.querySelectorAll("[data-lib-coll]").forEach((btn) => {
    btn.addEventListener("click", () => {
      libCollection = btn.dataset.libColl;
      sim.querySelectorAll("[data-lib-coll]").forEach((b) => b.classList.toggle("is-active", b === btn));
      applyLibraryFilter();
    });
  });
  sim.querySelectorAll("[data-lib-fav]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const card = btn.closest("[data-lib-card]");
      if (!card) return;
      const next = card.dataset.fav !== "true";
      card.dataset.fav = String(next);
      btn.classList.toggle("is-fav", next);
      btn.textContent = next ? "★" : "☆";
      applyLibraryFilter();
    });
  });
  sim.querySelectorAll("[data-lib-to-canvas]").forEach((btn) => {
    btn.addEventListener("click", () => {
      selectWorkspace("canvas", true);
      showToast("Opened image in Canvas Layer Studio");
    });
  });
  sim.querySelectorAll("[data-lib-to-motion]").forEach((btn) => {
    btn.addEventListener("click", () => {
      selectWorkspace("motion", true);
      showToast("Loaded image as Motion I2V start frame");
    });
  });

  // ---- Workspace 06: Training ----
  const tRaw = sim.querySelector("[data-train-raw]");
  const tEma = sim.querySelector("[data-train-ema]");
  const tStep = sim.querySelector("[data-train-step]");
  const tLog = sim.querySelector("[data-train-log]");
  const tCkpts = Array.from(sim.querySelectorAll("[data-ckpt-row]"));

  async function runTrainingDemo(myToken) {
    setTelemetry({ vramPct: 14, vramLabel: "14.0 / 16 GB free", status: "PRE_TRAINING_UNLOAD", tone: "warn" });
    if (tLog) tLog.innerHTML = `[resource] pre_training_unload: ComfyUI VRAM freed (+6.66 GB)<br />[sd-scripts] initializing bf16 LoRA rank 16…`;
    tCkpts.forEach((c) => c.classList.remove("is-ready"));
    if (tRaw) tRaw.style.strokeDashoffset = "420";
    if (tEma) tEma.style.strokeDashoffset = "440";
    await sleep(reducedMotion() ? 0 : 380);
    setTelemetry({ vramPct: 68, vramLabel: "5.2 / 16 GB free", status: "TRAINING · 36 STEPS", tone: "busy" });

    for (let s = 1; s <= 36; s += 1) {
      if (myToken && myToken !== scriptToken) return;
      const p = s / 36;
      const loss = (0.42 - 0.251 * Math.pow(p, 0.72)).toFixed(3);
      if (tStep) tStep.textContent = `Step ${s} / 36 · loss ${loss}`;
      if (tRaw) tRaw.style.strokeDashoffset = String(Math.round(420 * (1 - p)));
      if (tEma) tEma.style.strokeDashoffset = String(Math.round(440 * (1 - p)));
      if (s === 12) tCkpts[0]?.classList.add("is-ready");
      if (s === 24) tCkpts[1]?.classList.add("is-ready");
      if (s === 36) tCkpts[2]?.classList.add("is-ready");
      if (!reducedMotion()) await sleep(36);
    }
    if (tLog) {
      tLog.innerHTML =
        `[resource] pre_training_unload: ComfyUI VRAM freed (+6.66 GB)<br />` +
        `[sd-scripts] epoch 3/3 · step 36/36 · loss=0.169 · bf16 · rank 16<br />` +
        `[training] COMPLETED in 189.8s · 3 valid safetensors checkpoints`;
    }
    setTelemetry({ vramPct: 16, vramLabel: "13.9 / 16 GB free", status: "ONLINE · 127.0.0.1:8188", tone: "ok" });
  }
  sim.querySelector("[data-train-start]")?.addEventListener("click", () => runTrainingDemo(0));
  sim.querySelector("[data-train-install]")?.addEventListener("click", () => {
    applyCreateModel("29v8", true);
    selectWorkspace("create", true);
    showToast("Installed LoRA to Vault & opened in Create");
  });

  // ---- Workspace 07: System & Resource Engine ----
  const sFlags = sim.querySelector("[data-sys-flags]");
  const sDetail = sim.querySelector("[data-sys-detail]");
  const sLog = sim.querySelector("[data-sys-log]");

  sim.querySelectorAll("[data-sys-profile]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const p = RESOURCE_PROFILES[btn.dataset.sysProfile];
      if (!p) return;
      sim.querySelectorAll("[data-sys-profile]").forEach((b) => b.classList.toggle("is-active", b === btn));
      if (sFlags) sFlags.textContent = p.flags;
      if (sDetail) sDetail.textContent = p.detail;
      if (profilePill) profilePill.textContent = p.label;
      showToast(`Resource profile switched to ${p.label}`);
    });
  });
  const sExtBtn = sim.querySelector("[data-sys-ext-gpu]");
  const sExtWarn = sim.querySelector("[data-sys-ext-warn]");
  let extGpuSimulated = false;
  sExtBtn?.addEventListener("click", () => {
    extGpuSimulated = !extGpuSimulated;
    sExtBtn.setAttribute("aria-pressed", String(extGpuSimulated));
    sExtWarn?.classList.toggle("is-visible", extGpuSimulated);
    if (extGpuSimulated) {
      setTelemetry({ vramPct: 84, vramLabel: "2.2 / 16 GB free", status: "GPU BUSY · EXTERNAL APP", tone: "warn", therm: "60°C · 142W" });
      if (sLog) sLog.textContent = "Detected llama-server.exe occupying VRAM — warning surfaced in Create.";
      showToast("External GPU warning triggered (llama-server.exe)");
    } else {
      setTelemetry({ vramPct: 16, vramLabel: "13.9 / 16 GB free", status: "ONLINE · 127.0.0.1:8188", tone: "ok" });
      if (sLog) sLog.textContent = "External GPU guard active · 0 orphan PIDs";
      showToast("External GPU cleared — full VRAM available");
    }
  });
  sim.querySelector("[data-sys-unload]")?.addEventListener("click", () => {
    extGpuSimulated = false;
    sExtBtn?.setAttribute("aria-pressed", "false");
    sExtWarn?.classList.remove("is-visible");
    setTelemetry({ vramPct: 13, vramLabel: "14.0 / 16 GB free", status: "ONLINE · CACHE EMPTY", tone: "ok" });
    if (sLog) sLog.textContent = "Manual /free unload: +6,656 MiB VRAM freed (7,307 → 13,963 MiB).";
    showToast("Freed +6.66 GB VRAM via /free");
  });
  sim.querySelector("[data-sys-stop]")?.addEventListener("click", () => {
    setTelemetry({ vramPct: 11, vramLabel: "14.3 / 16 GB free", status: "STANDBY · LAZY START", tone: "ok" });
    if (sLog) sLog.textContent = "Engine stopped: +2,467 MiB RAM freed · 0 orphan PIDs.";
    showToast("Stopped ComfyUI · +2.47 GB RAM freed");
  });

  // ---- Workspace Switching & Choreography ----
  async function runSceneChoreography(ws, myToken) {
    if (!canRunCursor() || !inView) return;
    await sleep(320);
    if (myToken !== scriptToken || !autoTour) return;

    if (ws === "create") {
      applyCreateModel("29v8", true);
      if (cInput) {
        cInput.value = "";
        const targetText = DEMO_MODELS["29v8"].prompt;
        for (let i = 1; i <= targetText.length; i += 4) {
          if (myToken !== scriptToken) return;
          cInput.value = targetText.slice(0, i);
          await sleep(16);
        }
        cInput.value = targetText;
      }
      await moveCursorTo("[data-create-enhance]", "Enhance with Danbooru tags");
      if (myToken !== scriptToken) return;
      await clickCursor();
      cEnhance?.classList.add("is-done");
      await moveCursorTo("[data-create-generate]", "Generate · Anima 2.9V8");
      if (myToken !== scriptToken) return;
      await clickCursor();
      await runCreateGeneration(myToken);
      if (myToken !== scriptToken) return;
      await sleep(500);
      await moveCursorTo("[data-create-select]", "Switch → V5 Turbo (zero leak)");
      if (myToken !== scriptToken) return;
      await clickCursor();
      applyCreateModel("turbo", true);
      await runCreateGeneration(myToken);
    } else if (ws === "canvas") {
      ctx?.clearRect(0, 0, pad.width, pad.height);
      await moveCursorTo('[data-canvas-tool="brush"]', "Mask Brush [B]");
      if (myToken !== scriptToken) return;
      await clickCursor();
      const sRect = sim.getBoundingClientRect();
      const pRect = pad.getBoundingClientRect();
      const pts = [
        [0.24, 0.34], [0.26, 0.40], [0.28, 0.46],
        [0.74, 0.34], [0.73, 0.40], [0.71, 0.45],
      ];
      for (const [nx, ny] of pts) {
        if (myToken !== scriptToken) return;
        const fakeEl = {
          getBoundingClientRect: () => ({
            left: pRect.left + pRect.width * nx,
            top: pRect.top + pRect.height * ny,
            width: 1,
            height: 1,
          }),
        };
        await moveCursorTo(fakeEl, "Painting non-destructive mask", 260);
        strokeMask(nx * pad.width, ny * pad.height, "brush");
      }
      addHistory("Mask Brush · soft 36px");
      await moveCursorTo("[data-canvas-send]", "Send mask to Create");
      if (myToken !== scriptToken) return;
      await sleep(500);
      void sRect;
    } else if (ws === "motion") {
      await moveCursorTo('[data-motion-preset="cinematic"]', "Cinematic Motion preset");
      await clickCursor();
      await moveCursorTo("[data-motion-shift]", "Motion shift · 8.0");
      await moveCursorTo('[data-motion-mode="i2v"]', "Image to Video · LTX");
      await clickCursor();
      if (mWf) mWf.value = "ltx";
      syncMotionHud();
      await moveCursorTo("[data-motion-scrub]", "Frame scrubber · 18 / 48");
    } else if (ws === "models") {
      await moveCursorTo('[data-hub-filter="diffusion"]', "Filter: Diffusion / UNET");
      await clickCursor();
      renderHub("diffusion");
      await moveCursorTo('[data-sim-model-card="29v8"] [data-use-model]', "Use Model · 26 LoRAs ready");
      await sleep(600);
    } else if (ws === "library") {
      if (libSearch) libSearch.value = "";
      applyLibraryFilter();
      await moveCursorTo("[data-lib-search]", 'Search "kyoto"');
      await clickCursor();
      for (const ch of "kyoto") {
        if (myToken !== scriptToken) return;
        if (libSearch) libSearch.value += ch;
        applyLibraryFilter();
        await sleep(90);
      }
      await moveCursorTo('[data-lib-card="lib-2"]', "4.1 ms · Open in Canvas");
      sim.querySelector('[data-lib-card="lib-2"]')?.classList.add("is-spotlight");
      await sleep(700);
      sim.querySelector('[data-lib-card="lib-2"]')?.classList.remove("is-spotlight");
    } else if (ws === "training") {
      await moveCursorTo("[data-train-start]", "Start LoRA Training");
      await clickCursor();
      await runTrainingDemo(myToken);
      await moveCursorTo("[data-train-install]", "Install & Use in Create");
      await sleep(600);
    } else if (ws === "system") {
      await moveCursorTo('[data-sys-profile="performance"]', "Performance · --highvram");
      await clickCursor();
      sim.querySelector('[data-sys-profile="performance"]')?.click();
      await sleep(500);
      await moveCursorTo("[data-sys-unload]", "Unload Models (/free)");
      await clickCursor();
      setTelemetry({ vramPct: 13, vramLabel: "14.0 / 16 GB free", status: "ONLINE · CACHE EMPTY", tone: "ok" });
      if (sLog) sLog.textContent = "Manual /free unload: +6,656 MiB VRAM freed (7,307 → 13,963 MiB).";
      await sleep(500);
      await moveCursorTo('[data-sys-profile="adaptive"]', "Restore Adaptive profile");
      await clickCursor();
      if (sFlags) sFlags.textContent = RESOURCE_PROFILES.adaptive.flags;
      if (profilePill) profilePill.textContent = "ADAPTIVE";
      sim.querySelectorAll("[data-sys-profile]").forEach((b) => b.classList.toggle("is-active", b.dataset.sysProfile === "adaptive"));
    }

    if (myToken === scriptToken && autoTour && inView) {
      await sleep(1400);
      if (myToken !== scriptToken || !autoTour || !inView) return;
      // When scroll-pinned on desktop, let scrolling advance to the next workspace.
      if (document.querySelector("#tour.is-scroll-pinned")) return;
      const nextIdx = (WORKSPACE_ORDER.indexOf(ws) + 1) % WORKSPACE_ORDER.length;
      selectWorkspace(WORKSPACE_ORDER[nextIdx], false);
    }
  }

  const WS_GLOWS = {
    create: "rgba(79, 123, 252, 0.11)",
    canvas: "rgba(214, 198, 168, 0.10)",
    motion: "rgba(99, 102, 241, 0.11)",
    models: "rgba(214, 198, 168, 0.10)",
    library: "rgba(52, 211, 153, 0.09)",
    training: "rgba(79, 123, 252, 0.12)",
    system: "rgba(52, 211, 153, 0.10)",
  };

  function selectWorkspace(ws, fromUser = false) {
    if (!WORKSPACE_ORDER.includes(ws)) return;
    if (fromUser) pauseForUser();
    activeWs = ws;
    scriptToken += 1;
    const myToken = scriptToken;

    if (viewportEl) viewportEl.style.setProperty("--ws-glow", WS_GLOWS[ws] || WS_GLOWS.create);
    tabs.forEach((t) => {
      const sel = t.dataset.demoWorkspace === ws;
      t.setAttribute("aria-selected", String(sel));
      t.tabIndex = sel ? 0 : -1;
      t.style.setProperty("--tour-p", sel ? "1" : "0");
    });
    railButtons.forEach((r) => r.classList.toggle("is-active", r.dataset.railWs === ws));
    panes.forEach((p) => p.classList.toggle("is-active", p.dataset.simPane === ws));
    if (captionEl) captionEl.textContent = WORKSPACE_META[ws]?.caption || "";
    const counterEl = document.querySelector("[data-demo-counter]");
    if (counterEl) {
      const idxLabel = String(WORKSPACE_ORDER.indexOf(ws) + 1).padStart(2, "0");
      counterEl.textContent = `${idxLabel} / 07 · ${WORKSPACE_META[ws]?.label || ws}`;
    }

    if (mVideo) {
      if (ws === "motion" && inView && !reducedMotion()) mVideo.play().catch(() => {});
      else mVideo.pause();
    }

    if (!fromUser && autoTour && inView) {
      runSceneChoreography(ws, myToken);
    }
  }

  // Bind top director tabs with roving tabindex keyboard navigation
  tabs.forEach((tab, i) => {
    tab.addEventListener("click", () => selectWorkspace(tab.dataset.demoWorkspace, true));
    tab.addEventListener("keydown", (e) => {
      let next = null;
      if (e.key === "ArrowRight" || e.key === "ArrowDown") next = (i + 1) % tabs.length;
      else if (e.key === "ArrowLeft" || e.key === "ArrowUp") next = (i - 1 + tabs.length) % tabs.length;
      else if (e.key === "Home") next = 0;
      else if (e.key === "End") next = tabs.length - 1;
      if (next === null) return;
      e.preventDefault();
      selectWorkspace(tabs[next].dataset.demoWorkspace, true);
      tabs[next].focus();
    });
  });

  railButtons.forEach((btn) => {
    btn.addEventListener("click", () => selectWorkspace(btn.dataset.railWs, true));
  });

  autoBtn?.addEventListener("click", () => {
    autoTour = !autoTour;
    updateAutoUi();
    scriptToken += 1;
    if (autoTour && inView) runSceneChoreography(activeWs, scriptToken);
  });

  replayBtn?.addEventListener("click", () => {
    if (reducedMotion() || touchDevice()) {
      if (activeWs === "create") runCreateGeneration(0);
      if (activeWs === "training") runTrainingDemo(0);
      if (activeWs === "canvas") seedDefaultMask();
      return;
    }
    autoTour = true;
    updateAutoUi();
    scriptToken += 1;
    runSceneChoreography(activeWs, scriptToken);
  });

  // Start choreography only when simulator enters viewport
  const io = new IntersectionObserver(
    (entries) => {
      const visible = entries.some((e) => e.isIntersecting);
      inView = visible;
      if (visible && autoTour) {
        scriptToken += 1;
        runSceneChoreography(activeWs, scriptToken);
      } else if (!visible) {
        scriptToken += 1;
        mVideo?.pause();
      }
    },
    { threshold: 0.28 }
  );
  io.observe(sim);

  window.addEventListener("kirea:select-workspace", (ev) => {
    const ws = ev.detail;
    if (typeof ws === "string" && WORKSPACE_ORDER.includes(ws)) {
      selectWorkspace(ws, true);
    }
  });
  window.addEventListener("kirea:scroll-workspace", (ev) => {
    const detail = ev.detail || {};
    const ws = detail.workspace;
    const idx = typeof detail.index === "number" ? detail.index : WORKSPACE_ORDER.indexOf(ws);
    if (typeof ws !== "string" || !WORKSPACE_ORDER.includes(ws)) return;
    if (ws === activeWs && !autoTour) return;
    autoTour = true;
    if (autoBtn) {
      autoBtn.classList.add("is-active");
      autoBtn.setAttribute("aria-pressed", "true");
      autoBtn.textContent = "Pause Tour";
    }
    if (stateEl && idx >= 0) {
      stateEl.textContent = `Scroll to step · ${String(idx + 1).padStart(2, "0")} / 07 · ${WORKSPACE_META[ws]?.label || ws}`;
    }
    if (ws !== activeWs) {
      selectWorkspace(ws, false);
    }
  });
  window.__kireaSelectDemoWorkspace = (ws) => selectWorkspace(ws, true);

  // Mobile Prev/Next workspace stepper
  document.querySelector("[data-demo-prev]")?.addEventListener("click", () => {
    const cur = WORKSPACE_ORDER.indexOf(activeWs);
    const prev = (cur - 1 + WORKSPACE_ORDER.length) % WORKSPACE_ORDER.length;
    selectWorkspace(WORKSPACE_ORDER[prev], true);
  });
  document.querySelector("[data-demo-next]")?.addEventListener("click", () => {
    const cur = WORKSPACE_ORDER.indexOf(activeWs);
    const next = (cur + 1) % WORKSPACE_ORDER.length;
    selectWorkspace(WORKSPACE_ORDER[next], true);
  });

  // Number keys 1-7 jump directly between workspaces while the demo is in view
  window.addEventListener("keydown", (e) => {
    if (!inView || e.ctrlKey || e.metaKey || e.altKey) return;
    const tag = e.target?.tagName;
    if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || e.target?.isContentEditable) return;
    const num = Number(e.key);
    if (num >= 1 && num <= 7) {
      selectWorkspace(WORKSPACE_ORDER[num - 1], true);
    }
  });

  updateAutoUi();
  if (captionEl) captionEl.textContent = WORKSPACE_META.create.caption;
}
