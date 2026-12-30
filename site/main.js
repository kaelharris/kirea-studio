import "./scrollcraft.js";
import { initGsapMotion } from "./gsap-motion.js";
import { initSmoothScroll, onScrollSync, onTickerStep, scrollToTarget } from "./smooth-scroll.js";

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

  const syncHeader = (scrollY = window.scrollY) => {
    header.classList.toggle("is-scrolled", scrollY > 14);
    const shouldCompact = scrollY > compactThreshold;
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
  onScrollSync(syncHeader);
  window.addEventListener("resize", measureHero, { passive: true });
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
      jumpEl.textContent = `Try ${card.dataset.title || "Create"} live`;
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
  onScrollSync(update);
  window.addEventListener("resize", () => {
    setMode();
    update();
  }, { passive: true });
  reducedMotion.addEventListener?.("change", update);
  mobileView.addEventListener?.("change", () => {
    setMode();
    update();
  });

  update();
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

    const nextTop = heroAct.top + heroAct.height;
    const end = nextTop;
    const progress = clamp01((window.scrollY - heroAct.top) / Math.max(1, end - heroAct.top));
    const visibility = 1 - smoothstep(0.25, 1, progress);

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

  onScrollSync(update);
  window.addEventListener("resize", update, { passive: true });
  reducedMotion.addEventListener?.("change", update);
  mobileView.addEventListener?.("change", update);
  update();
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
  let ticking = false;

  function stepTilt(dt) {
    const k = 1 - Math.exp(-dt * 10);
    currentTilt += (targetTilt - currentTilt) * k;
    frame.style.setProperty("--local-tilt", `${currentTilt.toFixed(2)}deg`);

    if (Math.abs(targetTilt - currentTilt) > 0.02) return true;

    currentTilt = targetTilt;
    frame.style.setProperty("--local-tilt", `${currentTilt.toFixed(2)}deg`);
    ticking = false;
    return false;
  }

  function updateTilt() {
    if (reducedMotion.matches || mobileView.matches) {
      currentTilt = 0;
      targetTilt = 0;
      ticking = false;
      frame.style.setProperty("--local-tilt", "0deg");
      return;
    }

    const rect = frame.getBoundingClientRect();
    const start = window.innerHeight * 0.9;
    const finish = window.innerHeight * 0.3;
    const progress = clamp01((start - rect.top) / (start - finish));
    targetTilt = (1 - progress) * 12;
    if (!ticking) {
      ticking = true;
      onTickerStep(stepTilt);
    }
  }

  onScrollSync(updateTilt);
  window.addEventListener("resize", updateTilt, { passive: true });
  reducedMotion.addEventListener?.("change", updateTilt);
  mobileView.addEventListener?.("change", updateTilt);
  updateTilt();
}

/* ----------------------------------------------------------- navigation -- */

function initNavigation() {
  const progress = document.querySelector("[data-progress]");
  const backToTop = document.querySelector(".back-to-top");
  let maxScroll = Math.max(0, document.documentElement.scrollHeight - window.innerHeight);

  function measureMax() {
    maxScroll = Math.max(0, document.documentElement.scrollHeight - window.innerHeight);
    updateNav(window.scrollY, maxScroll);
  }

  function updateNav(scrollY = window.scrollY, limit = maxScroll) {
    const denom = limit > 0 ? limit : maxScroll;
    if (progress) {
      const ratio = denom > 0 ? clamp01(scrollY / denom) : 0;
      progress.style.transform = `scaleX(${ratio.toFixed(4)})`;
    }
    backToTop?.classList.toggle("is-visible", scrollY > 600);
  }

  backToTop?.addEventListener("click", (event) => {
    event.preventDefault();
    scrollToTarget(0, { offset: 0 });
  });

  onScrollSync(updateNav);
  window.addEventListener("resize", measureMax, { passive: true });
  if ("ResizeObserver" in window) {
    const ro = new ResizeObserver(measureMax);
    ro.observe(document.body);
    window.addEventListener("pagehide", () => ro.disconnect(), { once: true });
  }
  updateNav();
}

initAppearMotion();
initWordFill();
initCountUps();

/* Below-the-fold interactive modules mount only as their sections approach the viewport. */
function lazyMount(sectionSelector, rootMargin, load) {
  const section = document.querySelector(sectionSelector);
  if (!section) return;
  const mount = () => {
    load().catch((error) => console.error("[kirea] deferred module failed to mount", error));
  };
  if ("IntersectionObserver" in window) {
    const io = new IntersectionObserver(
      (entries) => {
        if (!entries.some((entry) => entry.isIntersecting)) return;
        io.disconnect();
        mount();
      },
      { rootMargin: `${rootMargin}px 0px` }
    );
    io.observe(section);
  } else {
    mount();
  }
}

lazyMount("#tour", 900, () =>
  import("./demo-studio.js").then(({ initHeroMiniDemo, initStudioDemos }) => {
    initHeroMiniDemo();
    initStudioDemos();
  })
);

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
  if (!frame || !window.matchMedia("(hover: hover) and (pointer: fine)").matches || reducedMotion.matches) return;
  let tx = 0, ty = 0, sx = 0, sy = 0, raf = 0;
  const tick = () => {
    sx += (tx - sx) * 0.12;
    sy += (ty - sy) * 0.12;
    frame.style.setProperty("--px", `${sx.toFixed(2)}px`);
    frame.style.setProperty("--py", `${sy.toFixed(2)}px`);
    raf = Math.abs(tx - sx) > 0.05 || Math.abs(ty - sy) > 0.05 ? window.requestAnimationFrame(tick) : 0;
  };
  document.querySelector(".hero")?.addEventListener(
    "pointermove",
    (e) => {
      tx = (e.clientX / window.innerWidth - 0.5) * -24;
      ty = (e.clientY / window.innerHeight - 0.5) * -16;
      if (!raf) raf = window.requestAnimationFrame(tick);
    },
    { passive: true }
  );
})();

// Hero floating dust motes drifting through the volumetric light.
function initHeroParticles() {
  const canvas = document.querySelector("[data-hero-particles]");
  if (!canvas) return;
  const ctx = canvas.getContext("2d");
  const host = canvas.parentElement;
  if (!ctx || !host) return;

  const palette = [
    [255, 227, 174],
    [255, 240, 214],
    [202, 205, 246],
  ];
  const sprites = palette.map(([r, g, b]) => {
    const sprite = document.createElement("canvas");
    sprite.width = 64;
    sprite.height = 64;
    const sctx = sprite.getContext("2d");
    if (!sctx) return sprite;
    const grad = sctx.createRadialGradient(32, 32, 0, 32, 32, 32);
    grad.addColorStop(0, `rgba(${r},${g},${b},1)`);
    grad.addColorStop(0.18, `rgba(${r},${g},${b},0.72)`);
    grad.addColorStop(0.45, `rgba(${r},${g},${b},0.18)`);
    grad.addColorStop(1, `rgba(${r},${g},${b},0)`);
    sctx.fillStyle = grad;
    sctx.fillRect(0, 0, 64, 64);
    return sprite;
  });
  const heroSection = canvas.closest(".hero");
  let seedState = 0x9e3779b9;
  const rand = () => {
    seedState = (Math.imul(seedState, 1664525) + 1013904223) >>> 0;
    return seedState / 4294967296;
  };

  let W = 0;
  let H = 0;
  let particles = [];

  function spawn(count) {
    particles = Array.from({ length: count }, () => {
      const depth = 0.35 + rand() * 0.65;
      const nearBeam = rand() < 0.62;
      const x = nearBeam ? 0.5 + (rand() + rand() - 1) * 0.42 : 0.04 + rand() * 0.92;
      const roll = rand();
      return {
        x: Math.max(0.03, Math.min(0.97, x)),
        y: rand(),
        depth,
        r: (0.55 + rand() * 1.45) * (0.6 + depth * 0.7),
        vx: (rand() - 0.5) * 5 * depth,
        vy: -(5 + rand() * 14) * depth,
        sway: 4 + rand() * 14 * depth,
        swaySpeed: 0.25 + rand() * 0.5,
        phase: rand() * Math.PI * 2,
        twinkle: 0.5 + rand() * 1.2,
        alpha: 0.28 + rand() * 0.58 * depth,
        colorIdx: roll < 0.14 ? 2 : roll < 0.42 ? 1 : 0,
        spark: rand() > 0.86,
      };
    });
  }

  function resize() {
    const rect = host.getBoundingClientRect();
    W = Math.max(1, rect.width);
    H = Math.max(1, rect.height);
    const dpr = Math.min(1.5, window.devicePixelRatio || 1);
    canvas.width = Math.round(W * dpr);
    canvas.height = Math.round(H * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    const count = Math.max(30, Math.min(120, Math.round((W * H) / 9000)));
    if (particles.length !== count) spawn(count);
  }

  function draw(time, dt) {
    ctx.clearRect(0, 0, W, H);
    ctx.globalCompositeOperation = "lighter";
    for (const p of particles) {
      if (dt) {
        p.y += (p.vy * dt) / H;
        p.x += (p.vx * dt) / W;
        if (p.y < -0.04) {
          p.y = 1.04;
          p.x = 0.06 + rand() * 0.88;
        }
        if (p.x < -0.04) p.x = 1.04;
        else if (p.x > 1.04) p.x = -0.04;
      }
      const px = (p.x + Math.sin(time * p.swaySpeed + p.phase) * (p.sway / W)) * W;
      const py = p.y * H;
      const a = p.alpha * (0.62 + 0.38 * Math.sin(time * p.twinkle + p.phase));
      const sprite = sprites[p.colorIdx];
      const halo = p.r * (p.spark ? 5.4 : 3.6);
      ctx.globalAlpha = Math.min(1, a * 0.42);
      ctx.drawImage(sprite, px - halo, py - halo, halo * 2, halo * 2);
      const core = p.r * 2.4;
      ctx.globalAlpha = Math.min(1, a);
      ctx.drawImage(sprite, px - core, py - core, core * 2, core * 2);
    }
    ctx.globalAlpha = 1;
    ctx.globalCompositeOperation = "source-over";
  }

  let visible = true;
  let raf = 0;
  let last = performance.now();
  let elapsed = 0;

  function frame(now) {
    if (!visible) {
      raf = 0;
      return;
    }
    const dt = Math.min(0.05, (now - last) / 1000);
    last = now;
    elapsed += dt;
    draw(elapsed, dt);
    raf = window.requestAnimationFrame(frame);
  }

  function start() {
    if (reducedMotion.matches || raf || !visible) return;
    last = performance.now();
    raf = window.requestAnimationFrame(frame);
  }

  function stop() {
    if (raf) window.cancelAnimationFrame(raf);
    raf = 0;
  }

  resize();
  if (reducedMotion.matches) draw(0, 0);
  else start();

  let resizeRaf = 0;
  window.addEventListener("resize", () => {
    window.cancelAnimationFrame(resizeRaf);
    resizeRaf = window.requestAnimationFrame(() => {
      resize();
      draw(elapsed, 0);
    });
  });

  if ("IntersectionObserver" in window) {
    const io = new IntersectionObserver(
      (entries) => {
        visible = entries.some((entry) => entry.isIntersecting);
        heroSection?.classList.toggle("is-offscreen", !visible);
        if (visible) start();
        else stop();
      },
      { rootMargin: "80px 0px" }
    );
    io.observe(canvas);
  }

  reducedMotion.addEventListener?.("change", () => {
    if (reducedMotion.matches) {
      stop();
      draw(0, 0);
    } else {
      start();
    }
  });
}

initHeroParticles();

// Warm gallery track-light sheen following fine pointer over framed oil paintings
(() => {
  if (!window.matchMedia("(hover: hover) and (pointer: fine)").matches || reducedMotion.matches) return;
  const frames = document.querySelectorAll(".local__frame");
  for (const el of frames) {
    el.addEventListener(
      "pointermove",
      (e) => {
        const r = el.getBoundingClientRect();
        if (!r.width || !r.height) return;
        const x = (((e.clientX - r.left) / r.width) * 100).toFixed(1);
        const y = (((e.clientY - r.top) / r.height) * 100).toFixed(1);
        el.style.setProperty("--lx", `${x}%`);
        el.style.setProperty("--ly", `${y}%`);
      },
      { passive: true }
    );
  }
})();

const scrollCraft = window.ScrollCraft;

if (scrollCraft) {
  try {
    const scrollEngine = scrollCraft.mount(document.body);
    initSmoothScroll(scrollEngine);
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

(() => {
  const dreams = document.querySelector("[data-dreams]");
  if (!dreams) return;
  const mount = () =>
    import("./dream-shelf.js")
      .then(({ initDreamShelf }) => initDreamShelf())
      .catch((error) => console.error("[kirea] dream shelf failed to mount", error));
  if ("IntersectionObserver" in window) {
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          io.disconnect();
          mount();
        }
      },
      { rootMargin: "700px 0px" }
    );
    io.observe(dreams);
  } else {
    mount();
  }
})();

try {
  initGsapMotion();
} catch (error) {
  document.documentElement.classList.remove("gsap-motion");
  console.error("[kirea] gsap motion failed to mount", error);
}
