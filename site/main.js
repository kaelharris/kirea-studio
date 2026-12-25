import "./scrollcraft.js";
import { initHeroMiniDemo, initStudioDemos } from "./demo-studio.js";
import { initCompareLab } from "./compare-lab.js";

const header = document.querySelector("[data-header]");
const hero = document.querySelector("[data-hero]");
const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
const mobileView = window.matchMedia("(max-width: 860px)");

/* ------------------------------------------- fail-safe entrance motion -- */

function initAppearMotion() {
  const appearEls = Array.from(document.querySelectorAll(".appear"));
  if (!appearEls.length) return;

  for (const el of appearEls) {
    el.addEventListener("animationend", (event) => {
      if (event.target === el) el.classList.add("is-in");
    });
  }

  window.requestAnimationFrame(() => {
    window.requestAnimationFrame(() => {
      const running = appearEls.some((el) =>
        (el.getAnimations ? el.getAnimations() : []).some(
          (anim) => anim.playState === "running" || anim.playState === "finished"
        )
      );
      if (!running || reducedMotion.matches) {
        for (const el of appearEls) el.classList.add("is-in");
      }
    });
  });
}

/* --------------------------------------------------------------- header -- */

if (header) {
  let compact = false;
  let compactTimer = 0;
  let compactThreshold = hero ? hero.offsetHeight * 0.5 : window.innerHeight * 0.5;

  const setCompact = (next) => {
    compact = next;
    header.classList.toggle("is-compact", compact);
  };

  const syncHeader = () => {
    header.classList.toggle("is-scrolled", window.scrollY > 14);
    const shouldCompact = window.scrollY > compactThreshold;
    if (shouldCompact === compact) return;

    if (!shouldCompact) {
      window.clearTimeout(compactTimer);
      compactTimer = 0;
      setCompact(false);
      return;
    }

    if (!compactTimer) {
      compactTimer = window.setTimeout(() => {
        compactTimer = 0;
        setCompact(true);
      }, 140);
    }
  };

  const measureHero = () => {
    compactThreshold = hero ? hero.offsetHeight * 0.5 : window.innerHeight * 0.5;
    syncHeader();
  };

  syncHeader();
  window.addEventListener("scroll", syncHeader, { passive: true });
  window.addEventListener("resize", measureHero);
  window.addEventListener("pagehide", () => window.clearTimeout(compactTimer));

  if (hero && "ResizeObserver" in window) {
    const heroObserver = new ResizeObserver(measureHero);
    heroObserver.observe(hero);
    window.addEventListener("pagehide", () => heroObserver.disconnect(), { once: true });
  }
}

/* --------------------------------------------- resource engine profiles -- */

const profileGroup = document.querySelector("[data-profile-group]");

if (profileGroup) {
  const profiles = {
    eco: {
      title: "Eco",
      copy:
        "Adds <code>--lowvram --disable-smart-memory --reserve-vram 2.0</code> and aggressively reclaims resident weights on every model switch.",
      detail: "Ideal for 8–12 GB VRAM cards or running alongside other GPU apps.",
    },
    adaptive: {
      title: "Adaptive (Default)",
      copy:
        "Uses <code>--reserve-vram 1.5</code> with smart-memory enabled. Keeps active weights warm between generations and trims cache cleanly under RAM pressure.",
      detail: "Recommended for 16 GB GPUs such as the RTX 4070 Ti SUPER.",
    },
    performance: {
      title: "Performance",
      copy:
        "Applies <code>--highvram --reserve-vram 0.8</code> to pin resident weights in VRAM for minimum latency across repeat renders.",
      detail: "Best when free VRAM and system RAM are plentiful.",
    },
    custom: {
      title: "Custom",
      copy:
        "Exposes manual controls for VRAM reserve, idle unload timeout, smart-memory mode, and per-model offload preferences.",
      detail: "Full creative and hardware freedom with external GPU guard active.",
    },
  };

  const buttons = Array.from(profileGroup.querySelectorAll("[data-profile]"));
  const title = profileGroup.querySelector("[data-profile-title]");
  const copy = profileGroup.querySelector("[data-profile-copy]");
  const detail = profileGroup.querySelector("[data-profile-detail]");

  function selectProfile(name) {
    const profile = profiles[name];
    if (!profile || !title || !copy || !detail) return;

    for (const button of buttons) {
      button.setAttribute("aria-pressed", String(button.dataset.profile === name));
    }

    title.textContent = profile.title;
    copy.innerHTML = profile.copy;
    detail.textContent = profile.detail;
  }

  for (const button of buttons) {
    button.addEventListener("click", () => selectProfile(button.dataset.profile));
  }
}

/* ------------------------------------------------------------- lightbox -- */

const lightbox = document.querySelector("[data-lightbox]");

if (lightbox) {
  const lightboxImage = lightbox.querySelector("[data-lightbox-image]");
  const lightboxCaption = lightbox.querySelector("[data-lightbox-caption]");
  const lightboxClose = lightbox.querySelector("[data-lightbox-close]");

  function closeLightbox() {
    if (lightbox.open) lightbox.close();
  }

  for (const shot of document.querySelectorAll("[data-shot]")) {
    shot.addEventListener("click", () => {
      const image = shot.querySelector("img.is-active") || shot.querySelector("img");
      if (!image || !lightboxImage) return;

      lightboxImage.src = image.currentSrc || image.src;
      lightboxImage.alt = image.alt;
      if (lightboxCaption) lightboxCaption.textContent = shot.dataset.caption || "";
      lightbox.classList.toggle("lightbox--fullscreen", shot.hasAttribute("data-showcase-app"));
      if (!lightbox.open) lightbox.showModal();
      document.body.classList.add("is-locked");
    });
  }

  lightboxClose?.addEventListener("click", closeLightbox);
  lightbox.addEventListener("click", (event) => {
    if (event.target === lightbox) closeLightbox();
  });
  lightbox.addEventListener("close", () => {
    document.body.classList.remove("is-locked");
    if (lightboxImage) lightboxImage.src = "";
  });
}

/* ----------------------------------------------------- 7-workspace orbit -- */

const orbitSection = document.querySelector("[data-orrery-section]");

function initOrrery() {
  if (!orbitSection) return;

  const cards = Array.from(orbitSection.querySelectorAll("[data-world]"));
  const path = orbitSection.querySelector(".orrery__path");
  const titleEl = orbitSection.querySelector("[data-orrery-title]");
  const copyEl = orbitSection.querySelector("[data-orrery-copy]");
  const techEl = orbitSection.querySelector("[data-orrery-tech]");
  const providersEl = orbitSection.querySelector("[data-orrery-providers]");
  const jumpEl = orbitSection.querySelector("[data-orrery-jump]");
  const plateEl = orbitSection.querySelector("[data-orrery-plate]");
  const count = cards.length;
  const WS_KEYS = ["create", "canvas", "motion", "models", "library", "training", "system"];

  if (!count || !path) return;

  let active = -1;
  let inView = true;
  let frame = 0;
  let radiusX = 0;
  let radiusY = 0;

  const easeOutCubic = (t) => 1 - Math.pow(1 - t, 3);

  function setMode() {
    const stack = mobileView.matches;
    orbitSection.classList.toggle("is-stack", stack);
    orbitSection.classList.toggle("is-orbit", !stack);
    for (const card of cards) {
      card.style.transform = "";
      card.style.opacity = "";
      card.style.zIndex = "";
    }
    radiusX = (path.offsetWidth / 2) * 1.08;
    radiusY = path.offsetHeight / 2;
  }

  function setActive(index) {
    if (index === active) return;
    active = index;

    const card = cards[index];
    if (!card) return;

    if (titleEl) titleEl.textContent = card.dataset.title || "";
    if (copyEl) copyEl.textContent = card.dataset.copy || "";
    if (jumpEl) {
      const wsKey = WS_KEYS[index] || "create";
      jumpEl.dataset.orreryJump = wsKey;
      jumpEl.innerHTML = `Try ${card.dataset.title || "Create"} live <span aria-hidden="true">→</span>`;
    }
    const showProviders = Boolean(providersEl && card.hasAttribute("data-model-hub"));
    if (techEl) {
      techEl.textContent = card.dataset.tech || "";
      techEl.hidden = showProviders;
    }
    if (providersEl) providersEl.hidden = !showProviders;

    for (const [i, item] of cards.entries()) {
      item.classList.toggle("is-active", i === index);
    }

    if (plateEl) {
      plateEl.classList.remove("is-swapping");
      void plateEl.offsetWidth;
      plateEl.classList.add("is-swapping");
    }
  }

  function update() {
    frame = 0;
    if (!inView) return;

    const raw = Number.parseFloat(orbitSection.style.getPropertyValue("--sc-p"));
    const p = Number.isFinite(raw) ? Math.min(1, Math.max(0, raw)) : 0;
    const t = p * (count - 1);
    const index = Math.min(count - 1, Math.round(t));

    setActive(index);

    if (orbitSection.classList.contains("is-stack")) {
      for (const card of cards) card.style.transform = "";
      orbitSection.dataset.scVerifyState = `${index}:${Math.round(p * 100)}`;
      return;
    }

    const reduced = reducedMotion.matches;
    const step = Math.min(count - 1, Math.floor(t));
    const fraction = t - step;
    const rotation = reduced ? 0 : step + easeOutCubic(fraction);

    for (let i = 0; i < count; i += 1) {
      const card = cards[i];
      const theta = -Math.PI / 2 + ((i - rotation) * (Math.PI * 2)) / count;
      const x = Math.cos(theta);
      const y = Math.sin(theta);
      const front = (1 - y) / 2;
      const scale = reduced ? (i === index ? 1.06 : 0.92) : 0.64 + 0.36 * front + 0.62 * front ** 4;
      const opacity = reduced ? (i === index ? 1 : 0.55) : 0.3 + 0.7 * front;
      const depth = reduced ? (i === index ? 110 : 30 + Math.round(front * 40)) : 10 + Math.round(front * 100);
      const tilt = x * -12;

      card.style.transform =
        `translate(-50%, -50%) translate3d(${(x * radiusX).toFixed(1)}px, ${(y * radiusY).toFixed(1)}px, 0) ` +
        `perspective(900px) scale(${scale.toFixed(3)}) rotateY(${tilt.toFixed(2)}deg)`;
      card.style.opacity = opacity.toFixed(3);
      card.style.zIndex = String(depth);
    }

    orbitSection.dataset.scVerifyState = `${index}:${Math.round(rotation * 100)}`;
  }

  function request() {
    if (!frame) frame = window.requestAnimationFrame(update);
  }

  setMode();
  setActive(0);

  jumpEl?.addEventListener("click", () => {
    const ws = jumpEl.dataset.orreryJump || "create";
    window.dispatchEvent(new CustomEvent("kirea:select-workspace", { detail: ws }));
  });

  const observer = new IntersectionObserver(
    (entries) => {
      inView = entries.some((entry) => entry.isIntersecting);
      if (inView) request();
    },
    { threshold: 0.01 }
  );

  observer.observe(orbitSection);
  window.addEventListener("scroll", request, { passive: true });
  window.addEventListener("resize", () => {
    setMode();
    request();
  });
  reducedMotion.addEventListener?.("change", request);
  mobileView.addEventListener?.("change", () => {
    setMode();
    request();
  });

  request();
}

const clamp01 = (value) => Math.min(1, Math.max(0, value));
const smoothstep = (start, end, value) => {
  const t = clamp01((value - start) / (end - start));
  return t * t * (3 - 2 * t);
};
const staticLayout = () => mobileView.matches || reducedMotion.matches;

/* ---------------------------------------------------- hero transformation -- */

function initHero(acts) {
  const heroAct = acts.find(({ el }) => el.hasAttribute("data-hero"));
  if (!heroAct) return;

  const act = heroAct.el;
  const nextAct = acts.find(({ el }) => el === act.nextElementSibling);
  const video = act.querySelector(".hero__video");
  let frame = 0;
  let shouldPlay = false;

  function syncVideo(visible) {
    if (!video) return;
    const play = visible && !reducedMotion.matches && !document.hidden;
    if (play === shouldPlay) return;
    shouldPlay = play;
    if (play) video.play().catch(() => {});
    else video.pause();
  }

  function update() {
    frame = 0;
    const inView = window.scrollY < heroAct.top + heroAct.height;
    if (staticLayout()) {
      syncVideo(inView);
      return;
    }

    const nextTop = nextAct?.top ?? heroAct.top + heroAct.height;
    const end = nextTop - window.innerHeight * 0.45;
    const progress = clamp01((window.scrollY - heroAct.top) / Math.max(1, end - heroAct.top));
    const visibility = 1 - smoothstep(0, 1, progress ** 2);

    act.style.setProperty("--hero-art", progress.toFixed(4));
    act.style.setProperty("--hero-visibility", visibility.toFixed(4));
    act.style.setProperty("--hero-stage-visibility", progress === 1 ? "hidden" : "visible");
    act.dataset.scVerifyState = `${Math.round(progress * 100)}:${Math.round(visibility * 100)}`;
    syncVideo(inView && progress < 1);
  }

  function request() {
    if (!frame) frame = window.requestAnimationFrame(update);
  }

  if (video) {
    video.addEventListener("playing", () => act.classList.add("is-video-ready"));
    video.addEventListener("error", () => act.classList.remove("is-video-ready"));
    document.addEventListener("visibilitychange", () => {
      if (document.hidden) syncVideo(false);
      else request();
    });
  }

  window.addEventListener("scroll", request, { passive: true });
  window.addEventListener("resize", request);
  reducedMotion.addEventListener?.("change", request);
  mobileView.addEventListener?.("change", request);
  request();
}

/* ------------------------------------------- scroll-linked word fill -- */

function initWordFill() {
  const el = document.querySelector("[data-word-fill]");
  if (!el) return;

  const words = (el.textContent || "").trim().split(/\s+/).filter(Boolean);
  el.textContent = "";
  const spans = words.map((word) => {
    const span = document.createElement("span");
    span.className = "word-fill__word";
    span.textContent = word;
    el.append(span, document.createTextNode(" "));
    return span;
  });

  if (reducedMotion.matches) {
    for (const s of spans) s.style.opacity = "1";
    return;
  }

  let frame = 0;
  function update() {
    frame = 0;
    const rect = el.getBoundingClientRect();
    const start = window.innerHeight * 0.88;
    const end = window.innerHeight * 0.34;
    const p = clamp01((start - rect.top) / Math.max(1, start - end));
    const head = p * (spans.length + 3);
    for (let i = 0; i < spans.length; i += 1) {
      const lit = clamp01((head - i) / 3);
      spans[i].style.opacity = (0.34 + lit * 0.66).toFixed(3);
    }
  }

  function request() {
    if (!frame) frame = window.requestAnimationFrame(update);
  }

  window.addEventListener("scroll", request, { passive: true });
  window.addEventListener("resize", request);
  update();
}

/* ---------------------------------------------------- count-up metrics -- */

function initCountUps() {
  const nodes = Array.from(document.querySelectorAll("[data-count-up]"));
  if (!nodes.length) return;

  const run = (el) => {
    const target = Number(el.dataset.countUp);
    const decimals = Number(el.dataset.decimals || 0);
    const prefix = el.dataset.prefix || "";
    const suffix = el.dataset.suffix || "";
    if (!Number.isFinite(target)) return;

    if (reducedMotion.matches) {
      el.textContent = `${prefix}${target.toFixed(decimals)}${suffix}`;
      return;
    }

    const t0 = performance.now();
    const duration = 1200;
    function tick(now) {
      const p = Math.min(1, (now - t0) / duration);
      const eased = 1 - Math.pow(1 - p, 3);
      el.textContent = `${prefix}${(target * eased).toFixed(decimals)}${suffix}`;
      if (p < 1) window.requestAnimationFrame(tick);
    }
    window.requestAnimationFrame(tick);
  };

  const io = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        run(entry.target);
        io.unobserve(entry.target);
      }
    },
    { threshold: 0.35 }
  );

  for (const node of nodes) io.observe(node);
}

/* -------------------------------------------------------- local 3D tilt -- */

function initLocalTilt() {
  const frame = document.querySelector(".local__frame");
  if (!frame) return;

  let currentTilt = 0;
  let targetTilt = 0;
  let tiltFrame = 0;
  let tiltRequest = 0;

  function animateTilt() {
    currentTilt += (targetTilt - currentTilt) * 0.14;
    frame.style.setProperty("--local-tilt", `${currentTilt.toFixed(2)}deg`);

    if (Math.abs(targetTilt - currentTilt) > 0.02) {
      tiltFrame = window.requestAnimationFrame(animateTilt);
      return;
    }

    currentTilt = targetTilt;
    frame.style.setProperty("--local-tilt", `${currentTilt.toFixed(2)}deg`);
    tiltFrame = 0;
  }

  function updateTilt() {
    tiltRequest = 0;
    if (reducedMotion.matches || mobileView.matches) {
      currentTilt = 0;
      targetTilt = 0;
      frame.style.setProperty("--local-tilt", "0deg");
      if (tiltFrame) window.cancelAnimationFrame(tiltFrame);
      tiltFrame = 0;
      return;
    }

    const rect = frame.getBoundingClientRect();
    const start = window.innerHeight * 0.9;
    const finish = window.innerHeight * 0.3;
    const progress = clamp01((start - rect.top) / (start - finish));
    targetTilt = (1 - progress) * 12;
    if (!tiltFrame) tiltFrame = window.requestAnimationFrame(animateTilt);
  }

  function requestTilt() {
    if (!tiltRequest) tiltRequest = window.requestAnimationFrame(updateTilt);
  }

  window.addEventListener("scroll", requestTilt, { passive: true });
  window.addEventListener("resize", requestTilt);
  reducedMotion.addEventListener?.("change", requestTilt);
  mobileView.addEventListener?.("change", requestTilt);
  updateTilt();
}

/* ----------------------------------------------------------- navigation -- */

function initNavigation() {
  const progress = document.querySelector("[data-progress]");
  const backToTop = document.querySelector(".back-to-top");

  function updateNav() {
    if (progress) {
      const max = document.documentElement.scrollHeight - window.innerHeight;
      const ratio = max > 0 ? clamp01(window.scrollY / max) : 0;
      progress.style.transform = `scaleX(${ratio.toFixed(4)})`;
    }
    backToTop?.classList.toggle("is-visible", window.scrollY > 600);
  }

  let navFrame = 0;
  function requestNav() {
    if (!navFrame) {
      navFrame = window.requestAnimationFrame(() => {
        navFrame = 0;
        updateNav();
      });
    }
  }

  window.addEventListener("scroll", requestNav, { passive: true });
  window.addEventListener("resize", requestNav);
  updateNav();
}

initAppearMotion();
initHeroMiniDemo();
initStudioDemos();
initCompareLab();
initWordFill();
initCountUps();

// Seamless infinite architecture marquee (duplicate group + constant speed)
(() => {
  const marquee = document.querySelector("[data-arch-marquee]");
  if (!marquee) return;
  const track = marquee.querySelector(".arch-marquee__track");
  const group = track?.querySelector(".arch-marquee__group");
  if (!track || !group) return;
  const clone = group.cloneNode(true);
  clone.setAttribute("aria-hidden", "true");
  track.append(clone);
  const dur = Math.max(18, group.scrollWidth / 48);
  track.style.setProperty("--dur", `${dur.toFixed(1)}s`);
})();

// Scroll-reveal Engineering comparison bars
(() => {
  const panel = document.querySelector(".compare-panel");
  if (!panel) return;
  if (reducedMotion.matches) {
    panel.classList.add("is-revealed");
    return;
  }
  const io = new IntersectionObserver(
    (entries) => {
      if (entries.some((e) => e.isIntersecting)) {
        panel.classList.add("is-revealed");
        io.disconnect();
      }
    },
    { threshold: 0.2 }
  );
  io.observe(panel);
})();

// Hero subtle pointer parallax (desktop fine pointer only)
(() => {
  const frame = document.querySelector(".hero__frame");
  const preview = document.querySelector(".hero__preview");
  if (!frame || !window.matchMedia("(hover: hover) and (pointer: fine)").matches || reducedMotion.matches) return;
  let tx = 0, ty = 0, sx = 0, sy = 0, raf = 0;
  const tick = () => {
    sx += (tx - sx) * 0.12;
    sy += (ty - sy) * 0.12;
    frame.style.setProperty("--px", `${sx.toFixed(2)}px`);
    frame.style.setProperty("--py", `${sy.toFixed(2)}px`);
    if (preview) {
      preview.style.setProperty("--px", `${sx.toFixed(2)}px`);
      preview.style.setProperty("--py", `${sy.toFixed(2)}px`);
    }
    raf = Math.abs(tx - sx) > 0.05 || Math.abs(ty - sy) > 0.05 ? window.requestAnimationFrame(tick) : 0;
  };
  document.querySelector(".hero")?.addEventListener(
    "pointermove",
    (e) => {
      tx = (e.clientX / window.innerWidth - 0.5) * -14;
      ty = (e.clientY / window.innerHeight - 0.5) * -10;
      if (!raf) raf = window.requestAnimationFrame(tick);
    },
    { passive: true }
  );
})();

const scrollCraft = window.ScrollCraft;

if (scrollCraft) {
  try {
    const scrollEngine = scrollCraft.mount(document.body);
    reducedMotion.addEventListener?.("change", scrollEngine.layout);
    initOrrery();
    initHero(scrollEngine.acts);
    initLocalTilt();
    initNavigation();
  } catch (error) {
    console.error("[kirea] scroll engine failed to mount", error);
    document.documentElement.classList.add("no-js");
  }
} else {
  document.documentElement.classList.add("no-js");
}
