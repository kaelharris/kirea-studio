import coverCreate from "./assets/dream/covers/create.webp";
import coverCanvas from "./assets/dream/covers/canvas.webp";
import coverMotion from "./assets/dream/covers/motion.webp";
import coverModelHub from "./assets/dream/covers/model-hub.webp";
import coverLibrary from "./assets/dream/covers/library.webp";
import coverTraining from "./assets/dream/covers/training.webp";
import coverSystem from "./assets/dream/covers/system.webp";
import { scrollToTarget } from "./smooth-scroll.js";

const DREAMS = [
  {
    id: "create",
    title: "Create",
    sub: "Zero-leak presets",
    meta: "01 / Generate · Anima · Illustrious · Pony · Krea 2",
    cat: "generate",
    workspace: "create",
    image: coverCreate,
    synopsis:
      "Kirea lifts a coral koi from wet pigment. Inside the app, model-aware generation pairs zero-leak per-model presets with Magic Danbooru tagging, 10-LoRA stacks, hires-fix, and live latent previews.",
  },
  {
    id: "canvas",
    title: "Canvas",
    sub: "Non-destructive layers",
    meta: "02 / Compose · Layers · Masks · PNG / PDF",
    cat: "compose",
    workspace: "canvas",
    image: coverCanvas,
    synopsis:
      "Floating painted panels overlap like dreams. Canvas gives them non-destructive image, reference, mask, and annotation layers, storyboards, undo history, and PNG/PDF exports.",
  },
  {
    id: "motion",
    title: "Motion",
    sub: "Wan 2.1 & LTX-Video",
    meta: "03 / Compose · Camera presets · Frame stepping",
    cat: "compose",
    workspace: "motion",
    image: coverMotion,
    synopsis:
      "A figure runs through a dissolving colonnade as ribbons turn to birds. Motion brings native ComfyUI Wan 2.1 and LTX-Video workflows, camera presets, motion shift, and one-click Library start frames.",
  },
  {
    id: "model-hub",
    title: "Model Hub",
    sub: "Local model vault",
    meta: "04 / Vault · Civitai · Hugging Face",
    cat: "vault",
    workspace: "models",
    image: coverModelHub,
    synopsis:
      "An olive cabinet of bottled worlds. Model Hub is a non-destructive local vault with hardware fit estimates, compatibility warnings, Civitai discovery, and resumable Hugging Face downloads.",
  },
  {
    id: "library",
    title: "Library",
    sub: "4.1 ms SQLite gallery",
    meta: "05 / Generate · Smart Collections · Recovery",
    cat: "generate",
    workspace: "library",
    image: coverLibrary,
    synopsis:
      "Every finished frame becomes a lantern in a vast archive. Library is a SQLite WAL-indexed gallery with 4.1 ms search, Smart Collections, version lineage, Tombstone Recovery, and direct Canvas / Motion handoffs.",
  },
  {
    id: "training",
    title: "Training",
    sub: "LoRA training studio",
    meta: "06 / Engine · bf16 presets · Live telemetry",
    cat: "engine",
    workspace: "training",
    image: coverTraining,
    synopsis:
      "A knight learning among constellations. Training is a hardware-aware kohya sd-scripts LoRA studio with bf16 presets, automatic VRAM unload, live loss / EMA telemetry, and one-click Vault install.",
  },
  {
    id: "system",
    title: "System",
    sub: "Rust Resource Engine",
    meta: "07 / Engine · Eco / Adaptive / Performance",
    cat: "engine",
    workspace: "system",
    image: coverSystem,
    synopsis:
      "A brass astrolabe balances every weight. System is the Rust Resource Engine controlling runtime modes, Eco / Adaptive / Performance / Custom profiles, external GPU guards, DPAPI keys, and updates.",
  },
];

const N = DREAMS.length;
const START = 0;
const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
const $ = (id) => document.getElementById(id);

export function initDreamShelf() {
  const section = document.querySelector("[data-dreams]");
  if (!section) return;

  const shelf = $("dream-shelf");
  const stage = $("dream-stage");
  const play = $("dream-play");
  const tabsRoot = $("dream-tabs");
  const ind = $("dream-ind");
  const detail = $("dream-detail");
  const closeBtn = $("dream-close");
  const watchBtn = $("dream-watch");
  const blobs = $("dream-blobs");
  const pimg = $("dream-pimg");
  if (!shelf || !stage || !play || !tabsRoot || !detail) return;

  /* ---------- build tapes (one per painted cover, no duplicates) ---------- */
  const tapes = [];
  DREAMS.forEach((dream, i) => {
    const el = document.createElement("div");
    el.className = "dreams__tape";
    el.setAttribute("aria-hidden", "true");
    el.innerHTML = `
      <div class="dreams__face dreams__face--sp" style="--art:url('${dream.image}')">
        <span class="dreams__spine-label">${dream.title}</span>
      </div>
      <div class="dreams__face dreams__face--cv">
        <div class="dreams__case">
          <div class="dreams__case-art">
            <img src="${dream.image}" alt="" loading="lazy" decoding="async" draggable="false" />
            <span class="dreams__case-tag">VHS</span>
            <span class="dreams__case-index">${String(i + 1).padStart(2, "0")}</span>
          </div>
          <div class="dreams__case-label">
            <span class="dreams__case-title">${dream.title}</span>
            <span class="dreams__case-sub">${dream.sub}</span>
          </div>
        </div>
      </div>`;
    el.addEventListener("pointerenter", () => {
      hover = i;
    });
    el.addEventListener("pointerleave", () => {
      if (hover === i) hover = -1;
    });
    el.addEventListener("click", () => {
      if (dragMoved) return;
      const r = rel(i, s);
      if (Math.abs(r) < 0.5) openDetail();
      else go(Math.round(T + r));
    });
    stage.appendChild(el);
    tapes.push({ el, sp: el.children[0], cv: el.children[1], v: i, lift: 0 });
  });

  /* ---------- geometry ---------- */
  let H = 360;
  let ws = 60;
  let d = 190;
  let gap = 10;
  let W = 1200;
  let cy = 0;
  let near = 0;
  let sideStep = 0;

  function measure() {
    shelf.style.removeProperty("--dream-H");
    const probe = document.createElement("div");
    probe.style.cssText =
      "position:absolute;height:var(--dream-H);visibility:hidden;pointer-events:none";
    shelf.appendChild(probe);
    H = probe.getBoundingClientRect().height;
    probe.remove();
    if (!H) H = Math.min(window.innerHeight * 0.46, window.innerWidth * 0.31);
    ws = (H * 142) / 840;
    d = (H * 474) / 900;
    gap = H * 0.03;
    W = shelf.clientWidth;
    near = d / 2 + ws / 2 + gap * 1.8;
    sideStep = ws + gap * 1.35;
    shelf.style.setProperty("--dream-H", `${H}px`);
    shelf.style.setProperty("--ws", `${ws}px`);
    shelf.style.setProperty("--d", `${d}px`);
    const r = shelf.getBoundingClientRect();
    cy = r.top + r.height / 2;
  }
  measure();
  window.addEventListener("resize", measure);

  const TOT = N;
  const rel = (v, slot) => {
    let r = (((v - slot) % TOT) + TOT) % TOT;
    if (r >= TOT / 2) r -= TOT;
    return r;
  };
  const slotBlend = (r) =>
    Math.abs(r) >= 1 ? Math.sign(r) * 0.5 : (r + Math.sin(Math.PI * r) / Math.PI) / 2;
  const travel = (r) => {
    const a = Math.abs(r);
    if (a < 1) return r * (ws + gap) + (d - ws + gap * 1.6) * slotBlend(r);
    return Math.sign(r) * (near + sideStep * (Math.min(a, 3.5) - 1));
  };
  const smooth = (x) => x * x * (3 - 2 * x);

  /* ---------- state ---------- */
  let s = START + N;
  let T = s;
  let hover = -1;
  let active = -1;
  let mx = W / 2;
  let my = window.innerHeight / 2;
  let cx = mx;
  let cyy = my;
  let tiltX = 0;
  let tiltY = 0;
  let onCover = false;
  let isOpen = false;
  let dragging = false;
  let dragMoved = false;
  let dx0 = 0;
  let T0 = 0;
  let hovered = false;
  let lastFocus = null;

  const go = (t) => {
    T = t;
  };

  /* ---------- caption swapping (mask slide, no fades) ---------- */
  function swap(el, text, dir) {
    if (!el) return;
    const olds = [...el.children];
    const next = document.createElement("span");
    next.textContent = text;
    el.appendChild(next);
    if (!olds.length || reduce) {
      olds.forEach((old) => old.remove());
      return;
    }
    const key = { duration: 650, easing: "cubic-bezier(.2,.8,.2,1)", fill: "both" };
    next.animate([{ transform: `translateY(${dir * 105}%)` }, { transform: "translateY(0)" }], key);
    olds.forEach((old) => {
      if (old.dataset.out) return;
      old.dataset.out = "1";
      const from = getComputedStyle(old).transform;
      old.getAnimations().forEach((a) => a.cancel());
      old.animate(
        [
          { transform: from === "none" ? "translateY(0)" : from },
          { transform: `translateY(${-dir * 105}%)` },
        ],
        key
      ).onfinish = () => old.remove();
    });
  }

  const tabs = [...tabsRoot.querySelectorAll("button")];
  function setActive(i, dir) {
    if (i === active) return;
    active = i;
    const dream = DREAMS[i];
    swap($("dream-cap-t"), dream.title, dir);
    swap($("dream-cap-s"), dream.sub, dir);
    swap($("dream-cap-y"), `${String(i + 1).padStart(2, "0")} / ${String(N).padStart(2, "0")}`, dir);
    const tab = tabs.find((b) => b.dataset.dreamCat === dream.cat) || tabs[0];
    tabs.forEach((b) => b.classList.toggle("is-on", b === tab));
    if (ind && tab) {
      ind.style.width = `${tab.offsetWidth}px`;
      ind.style.transform = `translateX(${tab.offsetLeft}px)`;
    }
    shelf.dataset.dreamActive = dream.id;
  }

  tabs.forEach((tab) => {
    tab.addEventListener("click", () => {
      const cat = tab.dataset.dreamCat;
      const base = Math.round(T);
      if (cat === "all") {
        let r = (((0 - base) % N) + N) % N;
        if (r > N / 2) r -= N;
        go(base + r);
        return;
      }
      const index = DREAMS.findIndex((d) => d.cat === cat);
      if (index < 0) return;
      let r = (((index - base) % N) + N) % N;
      if (r > N / 2) r -= N;
      go(base + r);
    });
  });
  $("dream-prev")?.addEventListener("click", () => go(Math.round(T) - 1));
  $("dream-next")?.addEventListener("click", () => go(Math.round(T) + 1));
  play.addEventListener("click", () => openDetail());

  /* ---------- drag, wheel, keyboard ---------- */
  shelf.addEventListener("pointerdown", (e) => {
    if (e.target.closest("button")) return;
    dragging = true;
    dragMoved = false;
    dx0 = e.clientX;
    T0 = T;
  });
  window.addEventListener("pointerup", () => {
    if (!dragging) return;
    dragging = false;
    T = Math.round(T);
    window.setTimeout(() => {
      dragMoved = false;
    }, 0);
  });
  shelf.addEventListener(
    "wheel",
    (e) => {
      if (isOpen) return;
      if (Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
        T += (e.deltaX / (ws + gap)) * 0.5;
        window.clearTimeout(wheelTimer);
        wheelTimer = window.setTimeout(() => {
          T = Math.round(T);
        }, 140);
      }
    },
    { passive: true }
  );
  let wheelTimer = 0;

  section.addEventListener("pointerenter", () => {
    hovered = true;
  });
  section.addEventListener("pointerleave", () => {
    hovered = false;
  });

  window.addEventListener("pointermove", (e) => {
    mx = e.clientX;
    my = e.clientY;
    if (dragging) {
      const dx = e.clientX - dx0;
      if (Math.abs(dx) > 5) dragMoved = true;
      if (dragMoved) T = T0 - dx / (ws + gap);
    }
  });

  window.addEventListener("keydown", (e) => {
    if (isOpen) {
      if (e.key === "Escape") {
        e.preventDefault();
        closeDetail();
      }
      return;
    }
    const focusInside = section.contains(document.activeElement);
    if (!hovered && !focusInside) return;
    if (e.key === "ArrowRight") {
      e.preventDefault();
      go(Math.round(T) + 1);
    } else if (e.key === "ArrowLeft") {
      e.preventDefault();
      go(Math.round(T) - 1);
    } else if (e.key === "Enter" && document.activeElement === shelf) {
      e.preventDefault();
      openDetail();
    }
  });

  /* ---------- main loop ---------- */
  let raf = 0;
  let last = performance.now();
  let inView = true;
  const io = new IntersectionObserver(
    (entries) => {
      inView = entries.some((entry) => entry.isIntersecting);
      if (inView && !raf) {
        last = performance.now();
        raf = window.requestAnimationFrame(frame);
      }
    },
    { rootMargin: "120px 0px" }
  );
  io.observe(section);

  function frame(now) {
    if (!inView) {
      raf = 0;
      return;
    }
    const dt = Math.min(0.05, (now - last) / 1000);
    last = now;
    const k = reduce ? 1 : 1 - Math.exp(-dt * (dragging ? 18 : 5.2));
    s += (T - s) * k;
    if (Math.abs(T - s) < 1e-4) s = T;
    if (s > TOT * 4 || s < -TOT * 4) {
      const shift = Math.round(s / TOT) * TOT;
      s -= shift;
      T -= shift;
    }

    const ai = ((Math.round(s) % N) + N) % N;
    if (ai !== active) setActive(ai, Math.sign(T - s) || 1);

    const ka = 1 - Math.exp(-dt * 7);
    cx += (mx - cx) * (1 - Math.exp(-dt * 16));
    cyy += (my - cyy) * (1 - Math.exp(-dt * 16));
    const coverHalf = d * 0.55;
    const shelfRect = shelf.getBoundingClientRect();
    cy = shelfRect.top + shelfRect.height / 2;
    onCover =
      !isOpen &&
      Math.abs(mx - (shelfRect.left + shelfRect.width / 2)) < coverHalf &&
      Math.abs(my - cy) < H * 0.55 &&
      Math.abs(T - s) < 0.3;
    tiltY += ((onCover ? ((mx - (shelfRect.left + shelfRect.width / 2)) / coverHalf) * 9 : ((mx - W / 2) / W) * 5) - tiltY) * ka;
    tiltX += ((onCover ? (-(my - cy) / (H / 2)) * 6 : 0) - tiltX) * ka;

    for (const tp of tapes) {
      const r = rel(tp.v, s);
      const ar = Math.abs(r);
      const o = smooth(Math.max(0, 1 - ar));
      const lift = tp.v === hover && ar > 0.5 && !isOpen ? 1 : 0;
      tp.lift += (lift - tp.lift) * (reduce ? 1 : 1 - Math.exp(-dt * 12));
      const x = travel(r);
      const fade = smooth(Math.min(1, Math.max(0, (ar - 3.05) / 0.3)));
      if (ar > 3.35 || Math.abs(x) > W / 2 + d * 1.5) {
        tp.el.style.visibility = "hidden";
        tp.el.style.opacity = "0";
        continue;
      }
      tp.el.style.visibility = "";
      tp.el.style.opacity = (1 - fade).toFixed(3);
      tp.el.style.pointerEvents = fade > 0.95 ? "none" : "";
      const rotY = -90 * o + tiltY * o;
      const rotX = tiltX * o;
      const rotZ = -4.5 * o;
      const z = o * H * 0.2;
      const y = -o * H * 0.025 - tp.lift * H * 0.045;
      tp.el.style.transform = `translate3d(${x}px,${y}px,${z}px) rotateZ(${rotZ}deg) rotateX(${rotX}deg) rotateY(${rotY}deg)`;
      tp.el.style.zIndex = String(Math.round(100 - ar * 4));
      tp.sp.style.setProperty("--shade", (o * 0.55).toFixed(3));
      tp.cv.style.setProperty("--shade", ((1 - Math.min(1, o)) * 0.5).toFixed(3));
    }

    const settle = smooth(Math.max(0, 1 - Math.abs(T - s) * 3));
    play.style.transform = `scale(${isOpen ? 0 : settle})`;

    raf = window.requestAnimationFrame(frame);
  }
  raf = window.requestAnimationFrame(frame);

  /* ---------- detail sheet: paper grows out of the cover, poster bleeds in like ink ---------- */
  const SVGNS = "http://www.w3.org/2000/svg";
  const BLOBS = [
    [150, 330, 0],
    [340, 600, 120],
    [250, 120, 220],
    [90, 760, 300],
    [400, 250, 360],
    [260, 860, 420],
    [230, 470, 180],
  ];
  let inkStart = -1;
  let coverRect = null;

  function coverBox() {
    const tp = tapes.reduce((a, b) => (Math.abs(rel(b.v, s)) < Math.abs(rel(a.v, s)) ? b : a));
    return tp.cv.getBoundingClientRect();
  }
  function clipFrom(r) {
    return `inset(${r.top}px ${window.innerWidth - r.right}px ${window.innerHeight - r.bottom}px ${r.left}px round 3px)`;
  }

  function openDetail() {
    if (isOpen) return;
    const dream = DREAMS[active];
    if (!dream) return;
    isOpen = true;
    T = Math.round(T);
    $("dream-dS").textContent = dream.sub;
    $("dream-dT").textContent = dream.title;
    $("dream-dM").textContent = dream.meta;
    $("dream-dP").textContent = dream.synopsis;
    pimg?.setAttribute("href", dream.image);
    blobs.innerHTML = BLOBS.map(([x, y]) => `<circle cx="${x}" cy="${y}" r="0" fill="#fff"/>`).join("");
    coverRect = coverBox();
    lastFocus = document.activeElement;
    detail.classList.add("is-open");
    detail.setAttribute("aria-hidden", "false");
    document.body.classList.add("is-locked");
    const ox = coverRect.left + coverRect.width / 2;
    const oy = coverRect.top + coverRect.height / 2;
    detail.style.transformOrigin = `${ox}px ${oy}px`;
    const dur = reduce ? 1 : 1050;
    detail.animate(
      [
        { clipPath: clipFrom(coverRect), transform: "rotate(-4.5deg)" },
        { clipPath: "inset(0px 0px 0px 0px round 0px)", transform: "rotate(0deg)" },
      ],
      { duration: dur, easing: "cubic-bezier(.76,0,.18,1)", fill: "both" }
    );
    detail.querySelectorAll(".dreams__ln").forEach((el, i) => {
      el.animate(
        [
          { transform: "translateY(110%)" },
          { transform: "translateY(0)" },
        ],
        {
          duration: reduce ? 1 : 900,
          delay: reduce ? 0 : 620 + i * 75,
          easing: "cubic-bezier(.2,.8,.2,1)",
          fill: "both",
        }
      );
    });
    inkStart = performance.now() + (reduce ? -5000 : 520);
    window.requestAnimationFrame(ink);
    closeBtn?.focus({ preventScroll: true });
  }

  function ink(now) {
    const t = now - inkStart;
    [...blobs.children].forEach((c, i) => {
      const p = Math.min(1, Math.max(0, (t - BLOBS[i][2]) / 1250));
      c.setAttribute("r", (720 * (1 - Math.pow(1 - p, 3))).toFixed(1));
    });
    if (isOpen && t < 2400) window.requestAnimationFrame(ink);
  }

  function closeDetail() {
    if (!isOpen) return;
    document.body.classList.remove("is-locked");
    const r = coverBox();
    const anim = detail.animate(
      [
        { clipPath: "inset(0px 0px 0px 0px round 0px)", transform: "rotate(0deg)" },
        { clipPath: clipFrom(r), transform: "rotate(-4.5deg)" },
      ],
      { duration: reduce ? 1 : 850, easing: "cubic-bezier(.76,0,.18,1)", fill: "both" }
    );
    anim.onfinish = () => {
      detail.classList.remove("is-open");
      detail.setAttribute("aria-hidden", "true");
      document.body.classList.remove("is-locked");
      detail.getAnimations().forEach((x) => x.cancel());
      detail.querySelectorAll(".dreams__ln").forEach((el) => el.getAnimations().forEach((x) => x.cancel()));
      if (lastFocus && typeof lastFocus.focus === "function") lastFocus.focus();
    };
    isOpen = false;
  }

  closeBtn?.addEventListener("click", closeDetail);
  detail.addEventListener("pointermove", () => {
    section.style.setProperty("--dream-cursor", "detail");
  });

  watchBtn?.addEventListener("click", () => {
    const dream = DREAMS[active];
    if (!dream) return;
    window.dispatchEvent(new CustomEvent("kirea:select-workspace", { detail: dream.workspace }));
    closeDetail();
    window.setTimeout(
      () => {
        scrollToTarget("#tour");
      },
      reduce ? 0 : 320
    );
  });

  detail.addEventListener("keydown", (e) => {
    if (e.key !== "Tab") return;
    const focusables = [...detail.querySelectorAll("button, [href], [tabindex]:not([tabindex='-1'])")].filter(
      (el) => !el.disabled && el.offsetParent !== null
    );
    if (!focusables.length) return;
    const first = focusables[0];
    const last = focusables[focusables.length - 1];
    if (e.shiftKey && document.activeElement === first) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  });

  measure();
  window.addEventListener("load", measure, { once: true });
  if (document.fonts?.ready) document.fonts.ready.then(measure);

  // Sync VHS tape selection with full-screen desktop scroll-pin trigger.
  const applyScrollTape = (idx) => {
    if (isOpen || dragging) return;
    if (typeof idx !== "number" || idx < 0 || idx >= N) return;
    const base = Math.round(T);
    let delta = (((idx - base) % N) + N) % N;
    if (delta > N / 2) delta -= N;
    if (delta !== 0) go(base + delta);
  };
  window.addEventListener("kirea:scroll-dream", (ev) => applyScrollTape(ev.detail?.index));
  if (typeof window.__kireaDreamScrollIdx === "number") {
    applyScrollTape(window.__kireaDreamScrollIdx);
  }
}
