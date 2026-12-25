// Static ES imports so Vite hashes and emits every comparison WebP into dist-site/assets/
import beforeKyotoKaleido from "./assets/demos/before-kyoto-kaleido.webp";
import afterKyotoKaleido from "./assets/demos/anima-kyoto-kaleido.webp";
import beforeCafe29v8 from "./assets/demos/before-cafe-29v8.webp";
import afterCafe29v8 from "./assets/demos/anima-cafe-29v8.webp";
import beforeCafeKaleido from "./assets/demos/before-cafe-kaleido.webp";
import afterCafeKaleido from "./assets/demos/after-cafe-kaleido.webp";

const COMPARE_PAIRS = [
  {
    id: "kyoto",
    label: "Kaleido · Kyoto Alley",
    eyebrow: "Prompt B · Seed 420420 · Full-body anatomy & color",
    title: "From neon distortion to golden-hour fidelity.",
    desc: "When SDXL settings leaked into Anima flow-matching models, colors clipped neon green and cyan and full-body boots broke perspective. KIREA's zero-leak preset switch restores natural lighting, olive fabric, and clean anatomy automatically.",
    beforeImg: beforeKyotoKaleido,
    afterImg: afterKyotoKaleido,
    beforeAlt: "Kaleido 2.9B Kyoto alley rendered with leaked SDXL settings showing neon green jacket and oversaturated cyan cobblestones.",
    afterAlt: "Kaleido 2.9B Kyoto alley rendered with KIREA auto-preset showing olive jacket, warm glowing lanterns, and clean full-body stride.",
    beforeSpec: "dpmpp_2m_sde / karras · 28s · CFG 6.5",
    beforeNote: "Leaked SDXL defaults & generic negative prompt. Blown sky, wrong jacket color, distorted perspective (27.6s).",
    afterSpec: "er_sde / sgm_uniform · 30s · CFG 4.8",
    afterNote: "Verified Kaleido preset & Anima negative. Accurate olive jacket, warm lanterns, crisp anatomy (21.9s).",
  },
  {
    id: "cafe29v8",
    label: "2.9V8 · Warm Café",
    eyebrow: "Prompt A · Seed 420420 · Dynamic range & lighting",
    title: "Eliminating CFG burn on Anima 2.9B.",
    desc: "Running Anima 2.9V8 at CFG 6.5 with Karras scheduling produced nuclear orange contrast burn and crushed wool coat shadows. Promoting er_sde / sgm_uniform at CFG 4.5 unlocked luminous café light and razor-sharp filigree.",
    beforeImg: beforeCafe29v8,
    afterImg: afterCafe29v8,
    beforeAlt: "Anima 2.9V8 portrait showing severe orange/yellow oversaturation and crushed black shadows.",
    afterAlt: "Anima 2.9V8 portrait with KIREA auto-preset showing balanced warm café window light, amber eyes, and detailed teacup.",
    beforeSpec: "dpmpp_2m_sde / karras · 28s · CFG 6.5",
    beforeNote: "Severe orange/yellow burn, bleached silver hair, lost fabric texture, flat black shadows.",
    afterSpec: "er_sde / sgm_uniform · 32s · CFG 4.5",
    afterNote: "Promoted in Round 2 sweep: sharper eyes, fine gold cup filigree, natural chiaroscuro (23.4s).",
  },
  {
    id: "hands",
    label: "Kaleido · Hand Anatomy",
    eyebrow: "Prompt A · Seed 420420 · Multi-hand defect recovery",
    title: "Fixing the three-hand anatomy failure.",
    desc: "Identical seed, identical prompt — zero manual node editing. Removing the mismatched Karras schedule eliminated a phantom third gloved hand and restored natural two-hand porcelain teacup grip.",
    beforeImg: beforeCafeKaleido,
    afterImg: afterCafeKaleido,
    beforeAlt: "Kaleido 2.9B portrait showing a three-hand anatomy error with an extra black gloved hand.",
    afterAlt: "Kaleido 2.9B portrait with KIREA auto-preset showing clean anatomical two hands holding a porcelain teacup.",
    beforeSpec: "dpmpp_2m_sde / karras · 28s · CFG 6.5",
    beforeNote: "Phantom third black-gloved hand, crushed dark coat, chalky white hair shading.",
    afterSpec: "er_sde / sgm_uniform · 30s · CFG 4.8",
    afterNote: "Clean two-hand grip, expressive eyes, natural navy wool stitching and café depth (23.3s).",
  },
];

export function initCompareLab() {
  const root = document.querySelector("[data-compare-lab]");
  if (!root) return;

  const viewport = root.querySelector("[data-compare-viewport]");
  const beforeImg = root.querySelector("[data-compare-before]");
  const afterImg = root.querySelector("[data-compare-after]");
  const handle = root.querySelector("[data-compare-handle]");
  const eyebrowEl = root.querySelector("[data-compare-eyebrow]");
  const titleEl = root.querySelector("[data-compare-title]");
  const descEl = root.querySelector("[data-compare-desc]");
  const beforeSpecEl = root.querySelector("[data-compare-before-spec]");
  const beforeNoteEl = root.querySelector("[data-compare-before-note]");
  const afterSpecEl = root.querySelector("[data-compare-after-spec]");
  const afterNoteEl = root.querySelector("[data-compare-after-note]");
  const pairBtns = Array.from(root.querySelectorAll("[data-compare-pair]"));
  const modeBtns = Array.from(root.querySelectorAll("[data-compare-mode]"));

  if (!viewport || !beforeImg || !afterImg || !handle) return;

  const reduce = window.matchMedia("(prefers-reduced-motion: reduce)");
  const touch = window.matchMedia("(hover: none)");

  let mode = "split";
  let splitPct = 50;
  let dragging = false;

  // Spotlight lerp state (MotionSites depth-and-interaction.md §4)
  let tx = 0;
  let ty = 0;
  let sx = 0;
  let sy = 0;
  let seeded = false;
  let spotRaf = 0;

  function setSplit(pct) {
    splitPct = Math.max(4, Math.min(96, pct));
    viewport.style.setProperty("--split", `${splitPct.toFixed(1)}%`);
    handle.setAttribute("aria-valuenow", String(Math.round(splitPct)));
  }

  function applyPair(id) {
    const pair = COMPARE_PAIRS.find((p) => p.id === id) || COMPARE_PAIRS[0];
    pairBtns.forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.comparePair === pair.id)));
    beforeImg.src = pair.beforeImg;
    beforeImg.alt = pair.beforeAlt;
    afterImg.src = pair.afterImg;
    afterImg.alt = pair.afterAlt;
    if (eyebrowEl) eyebrowEl.textContent = pair.eyebrow;
    if (titleEl) titleEl.textContent = pair.title;
    if (descEl) descEl.textContent = pair.desc;
    if (beforeSpecEl) beforeSpecEl.textContent = pair.beforeSpec;
    if (beforeNoteEl) beforeNoteEl.textContent = pair.beforeNote;
    if (afterSpecEl) afterSpecEl.textContent = pair.afterSpec;
    if (afterNoteEl) afterNoteEl.textContent = pair.afterNote;
  }

  function setMode(next) {
    mode = next;
    modeBtns.forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.compareMode === mode)));
    const isSpot = mode === "spotlight";
    viewport.classList.toggle("is-spotlight", isSpot);
    if (isSpot) {
      const r = viewport.getBoundingClientRect();
      if (!seeded && r.width > 0) {
        tx = r.width * 0.5;
        ty = r.height * 0.44;
        sx = tx;
        sy = ty;
        seeded = true;
      }
      viewport.style.setProperty("--spot-x", `${sx.toFixed(1)}px`);
      viewport.style.setProperty("--spot-y", `${sy.toFixed(1)}px`);
      viewport.classList.add("is-lit");
    } else {
      viewport.classList.remove("is-lit");
    }
  }

  function spotLoop() {
    const k = reduce.matches ? 1 : 0.12;
    sx += (tx - sx) * k;
    sy += (ty - sy) * k;
    viewport.style.setProperty("--spot-x", `${sx.toFixed(1)}px`);
    viewport.style.setProperty("--spot-y", `${sy.toFixed(1)}px`);
    if (Math.abs(tx - sx) > 0.2 || Math.abs(ty - sy) > 0.2) {
      spotRaf = window.requestAnimationFrame(spotLoop);
    } else {
      spotRaf = 0;
    }
  }

  function setSpotTarget(x, y) {
    tx = x;
    ty = y;
    if (!seeded) {
      sx = x;
      sy = y;
      seeded = true;
    }
    viewport.classList.add("is-lit");
    if (!spotRaf) spotRaf = window.requestAnimationFrame(spotLoop);
  }

  function pctFromEvent(e) {
    const r = viewport.getBoundingClientRect();
    return ((e.clientX - r.left) / Math.max(1, r.width)) * 100;
  }

  viewport.addEventListener("pointerdown", (e) => {
    if (mode !== "split") return;
    dragging = true;
    viewport.setPointerCapture?.(e.pointerId);
    setSplit(pctFromEvent(e));
  });

  viewport.addEventListener("pointermove", (e) => {
    const r = viewport.getBoundingClientRect();
    if (mode === "spotlight") {
      setSpotTarget(e.clientX - r.left, e.clientY - r.top);
      return;
    }
    if (dragging) setSplit(pctFromEvent(e));
  });

  viewport.addEventListener("pointerup", () => {
    dragging = false;
  });

  viewport.addEventListener("pointerleave", () => {
    dragging = false;
    if (mode === "spotlight" && !touch.matches) {
      viewport.classList.remove("is-lit");
    }
  });

  handle.addEventListener("keydown", (e) => {
    if (e.key === "ArrowLeft") {
      e.preventDefault();
      setSplit(splitPct - 5);
    } else if (e.key === "ArrowRight") {
      e.preventDefault();
      setSplit(splitPct + 5);
    } else if (e.key === "Home") {
      e.preventDefault();
      setSplit(4);
    } else if (e.key === "End") {
      e.preventDefault();
      setSplit(96);
    }
  });

  pairBtns.forEach((btn) => btn.addEventListener("click", () => applyPair(btn.dataset.comparePair)));
  modeBtns.forEach((btn) => btn.addEventListener("click", () => setMode(btn.dataset.compareMode)));

  // Gentle autonomous spotlight drift on touch devices when Spotlight mode is active
  if (touch.matches && !reduce.matches) {
    const t0 = performance.now();
    function drift(now) {
      if (mode === "spotlight") {
        const r = viewport.getBoundingClientRect();
        if (r.width > 0) {
          const p = (now - t0) / 1000;
          setSpotTarget(
            r.width * (0.5 + 0.24 * Math.sin(p * 0.55)),
            r.height * (0.46 + 0.16 * Math.sin(p * 0.9))
          );
        }
      }
      window.requestAnimationFrame(drift);
    }
    window.requestAnimationFrame(drift);
  }

  setSplit(50);
  applyPair(COMPARE_PAIRS[0].id);
  setMode("split");
}
