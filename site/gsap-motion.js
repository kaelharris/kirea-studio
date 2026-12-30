import gsap from "gsap";
import { ScrollTrigger } from "gsap/ScrollTrigger";
import "./gsap-motion.css";

gsap.registerPlugin(ScrollTrigger);
ScrollTrigger.config({ ignoreMobileResize: true });

const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
const finePointer = window.matchMedia("(hover: hover) and (pointer: fine)");

// Set before first paint so the hero's CSS appear animations never race GSAP.
if (!reducedMotion.matches) {
  document.documentElement.classList.add("gsap-motion");
}

function createRevealGroup(selector, options = {}) {
  const elements = gsap.utils.toArray(selector);
  if (!elements.length) return;

  const {
    trigger = elements[0],
    start = "top 86%",
    from = { y: 26, autoAlpha: 0 },
    duration = 0.85,
    stagger = 0.08,
    ease = "power3.out",
    clearProps = "transform,opacity,visibility",
  } = options;

  const triggerEl = typeof trigger === "string" ? document.querySelector(trigger) || elements[0] : trigger;

  gsap.from(elements, {
    ...from,
    duration,
    stagger,
    ease,
    clearProps,
    scrollTrigger: {
      trigger: triggerEl,
      start,
      once: true,
    },
  });
}

function initHeroIntro() {
  const tl = gsap.timeline({ defaults: { ease: "power3.out" } });

  tl.from(".site-header__nav--left a", { y: -10, autoAlpha: 0, duration: 0.5, stagger: 0.05 }, 0)
    .from(".site-header__center .brand", { y: -12, autoAlpha: 0, duration: 0.55 }, 0.04)
    .from(".site-header__tools > *", { y: -10, autoAlpha: 0, duration: 0.5, stagger: 0.06 }, 0.08)
    .from(".hero__layer--bg", { autoAlpha: 0, duration: 1.15, ease: "power2.out" }, 0.04)
    .from(".hero__kinetic", { autoAlpha: 0, duration: 1.2, ease: "power2.out" }, 0.28)
    .from(".hero__layer--figures", { autoAlpha: 0, duration: 1.1, ease: "power2.out" }, 0.46);

  // Quiet ambient beat that keeps the first viewport alive.
  gsap.to(".orrery__character", {
    y: -7,
    duration: 3.4,
    ease: "sine.inOut",
    yoyo: true,
    repeat: -1,
  });

  return () => {
    tl.kill();
  };
}

function initHeroLayers() {
  const hero = document.querySelector(".hero");
  const scene = hero?.querySelector(".hero-scene");
  if (!hero || !scene) return;

  const tl = gsap.timeline({
    defaults: { ease: "none", force3D: true },
    scrollTrigger: {
      trigger: hero,
      start: "top top",
      end: "bottom top",
      scrub: true,
    },
  });

  tl.fromTo(
    ".hero__layer--bg img",
    { scale: 1.07, xPercent: -2.2, yPercent: 1.5 },
    { scale: 1.24, xPercent: 2.2, yPercent: -7, ease: "none" },
    0
  )
    .fromTo(".hero__kinetic-row--a", { xPercent: -4 }, { xPercent: -32, ease: "none" }, 0)
    .fromTo(".hero__kinetic-row--b", { xPercent: 5 }, { xPercent: 30, ease: "none" }, 0)
    .fromTo(
      ".hero__layer--figures img",
      { scale: 1.015, yPercent: 0.5 },
      { scale: 1.12, yPercent: -7, ease: "none" },
      0
    )
    .fromTo(".hero__haze", { opacity: 0.95 }, { opacity: 0.35, ease: "none" }, 0)
    .fromTo(".hero__mist", { opacity: 0.62 }, { opacity: 0.3, ease: "none" }, 0)
    .fromTo(".hero__layer--fg", { opacity: 1 }, { opacity: 0.62, ease: "none" }, 0);
}

function initScrollReveals() {
  // Studios (pinned stage: reveal the heading as the section arrives).
  createRevealGroup(".studios__head", {
    trigger: "#studios",
    start: "top 62%",
    from: { y: 28, autoAlpha: 0 },
    duration: 0.9,
  });

  // Interactive product showcase controls and stage.
  createRevealGroup(".demo-controls", {
    start: "top 86%",
    from: { y: 18, autoAlpha: 0 },
    duration: 0.75,
  });
  createRevealGroup(".atelier-sim", {
    start: "top 84%",
    from: { y: 30, scale: 0.985, autoAlpha: 0, force3D: true },
    duration: 0.95,
    ease: "power3.out",
    clearProps: "transform,opacity,visibility",
  });
  createRevealGroup(".demo-mobile-nav", {
    start: "top 88%",
    from: { y: 14, autoAlpha: 0 },
    duration: 0.65,
  });

  // Engineering manifesto and metrics.
  createRevealGroup(".evolution__head", {
    start: "top 84%",
    from: { y: 22, autoAlpha: 0 },
    duration: 0.85,
  });
  createRevealGroup(".metric-card__value", {
    trigger: ".metrics-grid",
    start: "top 82%",
    from: { y: 20, autoAlpha: 0 },
    duration: 0.8,
    stagger: 0.08,
  });
  createRevealGroup(".metric-card__delta", {
    trigger: ".metrics-grid",
    start: "top 80%",
    from: { y: 12, autoAlpha: 0 },
    duration: 0.65,
    stagger: 0.06,
  });
  createRevealGroup(".compare-row", {
    trigger: ".compare-panel",
    start: "top 78%",
    from: { x: -22, autoAlpha: 0 },
    duration: 0.75,
    stagger: 0.09,
  });

  // Local-first editorial block.
  createRevealGroup(".local__copy .sc-label, .local__line", {
    trigger: ".local__copy",
    start: "top 80%",
    from: { y: 30, autoAlpha: 0 },
    duration: 0.9,
    stagger: 0.09,
  });
  createRevealGroup(".local__lede, .principles li, .local__loop, .local__copy > .text-link", {
    trigger: ".local__copy",
    start: "top 74%",
    from: { y: 18, autoAlpha: 0 },
    duration: 0.7,
    stagger: 0.07,
  });
  createRevealGroup(".local__visual", {
    trigger: ".local__visual",
    start: "top 84%",
    from: { y: 26, scale: 0.982, autoAlpha: 0, force3D: true },
    duration: 0.95,
    clearProps: "transform,opacity,visibility",
  });

  // Requirements and Resource Engine profiles.
  createRevealGroup(".spec", {
    trigger: ".setup__grid",
    start: "top 82%",
    from: { y: 16, autoAlpha: 0 },
    duration: 0.65,
    stagger: 0.06,
  });
  createRevealGroup(".profile__switch button", {
    trigger: ".setup__grid",
    start: "top 82%",
    from: { y: 12, autoAlpha: 0 },
    duration: 0.5,
    ease: "back.out(1.7)",
    stagger: 0.05,
  });

  // Smooth reversible entrance for the download card & CTA button (replaces hard-snap ScrollCraft cue).
  const downloadItems = gsap.utils.toArray(".download-card > *");
  if (downloadItems.length) {
    gsap.fromTo(
      downloadItems,
      { y: 22, autoAlpha: 0, force3D: true },
      {
        y: 0,
        autoAlpha: 1,
        duration: 0.72,
        stagger: 0.075,
        ease: "power3.out",
        overwrite: "auto",
        clearProps: "transform",
        scrollTrigger: {
          trigger: "#download",
          start: "top 86%",
          end: "bottom 12%",
          toggleActions: "play reverse play reverse",
        },
      }
    );
  }

  // Footer.
  createRevealGroup(".site-footer__brand, .site-footer__column", {
    trigger: ".site-footer",
    start: "top 86%",
    from: { y: 24, autoAlpha: 0 },
    duration: 0.8,
    stagger: 0.08,
  });
  createRevealGroup(".site-footer__bottom-row", {
    trigger: ".site-footer__bottom",
    start: "top bottom",
    from: { y: 12, autoAlpha: 0 },
    duration: 0.6,
  });

  // Gentle depth on the local artwork while the section scrolls.
  const localArt = document.querySelector(".local__frame img");
  if (localArt) {
    gsap.fromTo(
      localArt,
      { scale: 1.1, force3D: true },
      {
        scale: 1,
        ease: "none",
        force3D: true,
        scrollTrigger: {
          trigger: ".local__visual",
          start: "top bottom",
          end: "bottom top",
          scrub: true,
        },
      }
    );
  }
}

function initMagneticButtons() {
  if (!finePointer.matches) return;

  const buttons = gsap.utils.toArray(
    ".hero__actions .button, .download-card__button, .site-footer .button--primary, .site-footer .button--quiet"
  );

  const cleanups = [];
  for (const button of buttons) {
    button.classList.add("gm-magnetic");
    const xTo = gsap.quickTo(button, "x", { duration: 0.45, ease: "power3.out" });
    const yTo = gsap.quickTo(button, "y", { duration: 0.45, ease: "power3.out" });

    const onMove = (event) => {
      const rect = button.getBoundingClientRect();
      const dx = event.clientX - (rect.left + rect.width / 2);
      const dy = event.clientY - (rect.top + rect.height / 2);
      xTo(gsap.utils.clamp(-5, 5, dx * 0.22));
      yTo(gsap.utils.clamp(-3.5, 3.5, dy * 0.26));
    };
    const onLeave = () => {
      xTo(0);
      yTo(0);
    };

    button.addEventListener("pointermove", onMove, { passive: true });
    button.addEventListener("pointerleave", onLeave);
    button.addEventListener("blur", onLeave);
    cleanups.push(() => {
      button.removeEventListener("pointermove", onMove);
      button.removeEventListener("pointerleave", onLeave);
      button.removeEventListener("blur", onLeave);
      gsap.killTweensOf(button);
      gsap.set(button, { clearProps: "transform" });
      button.classList.remove("gm-magnetic");
    });
  }
  return () => cleanups.forEach((fn) => fn());
}

function initInteractionMotion() {
  // Workspace tab changes (auto-tour or manual).
  const tabs = document.querySelector(".demo-tabs");
  if (tabs) {
    let lastActive = tabs.querySelector('[aria-selected="true"]');
    const observer = new MutationObserver(() => {
      const active = tabs.querySelector('[aria-selected="true"]');
      if (!active || active === lastActive) return;
      lastActive = active;

      gsap.fromTo(
        active,
        { y: 1 },
        { y: 0, duration: 0.32, ease: "back.out(2)", clearProps: "transform" }
      );

      const caption = document.querySelector(".demo-scene-caption");
      if (caption) {
        gsap.fromTo(
          caption,
          { y: 6, opacity: 0.55 },
          {
            y: 0,
            opacity: 1,
            duration: 0.42,
            ease: "power2.out",
            overwrite: "auto",
            clearProps: "transform,opacity",
          }
        );
      }
    });
    observer.observe(tabs, {
      attributes: true,
      attributeFilter: ["aria-selected"],
      subtree: true,
    });
  }

  // Resource profile switches: responsive panel content and press feedback.
  document.querySelectorAll("[data-profile]").forEach((button) => {
    button.addEventListener("click", () => {
      const panel = document.querySelector(".profile__panel");
      if (panel) {
        gsap.fromTo(
          panel.children,
          { y: 8, opacity: 0.35 },
          {
            y: 0,
            opacity: 1,
            duration: 0.4,
            stagger: 0.04,
            ease: "power2.out",
            overwrite: "auto",
            clearProps: "transform,opacity",
          }
        );
      }
      gsap.fromTo(
        button,
        { scale: 0.96 },
        { scale: 1, duration: 0.34, ease: "back.out(2)", clearProps: "transform" }
      );
    });
  });
}

function initDemoScrollPin() {
  const tour = document.querySelector("#tour");
  if (!tour) return;

  const WS_KEYS = ["create", "canvas", "motion", "models", "library", "training", "system"];
  const mm = gsap.matchMedia();

  mm.add("(min-width: 861px) and (prefers-reduced-motion: no-preference)", () => {
    tour.classList.add("is-scroll-pinned");
    let lastIdx = -1;

    const st = ScrollTrigger.create({
      trigger: tour,
      start: "top top",
      end: () => `+=${Math.round(window.innerHeight * 4.2)}`,
      pin: true,
      pinSpacing: true,
      anticipatePin: 1,
      invalidateOnRefresh: true,
      onUpdate(self) {
        tour.style.setProperty("--tour-scroll-p", self.progress.toFixed(4));
        const idx = Math.min(WS_KEYS.length - 1, Math.floor(self.progress * WS_KEYS.length));
        if (idx !== lastIdx) {
          lastIdx = idx;
          window.dispatchEvent(
            new CustomEvent("kirea:scroll-workspace", {
              detail: { workspace: WS_KEYS[idx], index: idx },
            })
          );
        }
      },
      onEnter() {
        const idx = Math.max(0, lastIdx);
        window.dispatchEvent(
          new CustomEvent("kirea:scroll-workspace", {
            detail: { workspace: WS_KEYS[idx], index: idx },
          })
        );
      },
    });

    return () => {
      st.kill();
      tour.classList.remove("is-scroll-pinned");
      tour.style.removeProperty("--tour-scroll-p");
    };
  });

  return () => mm.revert();
}

function initDreamsScrollPin() {
  const dreams = document.querySelector("#dreams");
  if (!dreams) return;

  const TAPE_COUNT = 7;
  const mm = gsap.matchMedia();

  mm.add("(min-width: 861px) and (prefers-reduced-motion: no-preference)", () => {
    dreams.classList.add("is-scroll-pinned");
    let lastIdx = -1;

    const st = ScrollTrigger.create({
      trigger: dreams,
      start: "top top",
      end: () => `+=${Math.round(window.innerHeight * 4.2)}`,
      pin: true,
      pinSpacing: true,
      anticipatePin: 1,
      invalidateOnRefresh: true,
      onUpdate(self) {
        dreams.style.setProperty("--dreams-scroll-p", self.progress.toFixed(4));
        const idx = Math.min(TAPE_COUNT - 1, Math.floor(self.progress * TAPE_COUNT));
        if (idx !== lastIdx) {
          lastIdx = idx;
          window.__kireaDreamScrollIdx = idx;
          window.dispatchEvent(new CustomEvent("kirea:scroll-dream", { detail: { index: idx } }));
        }
      },
      onEnter() {
        const idx = Math.max(0, lastIdx);
        window.__kireaDreamScrollIdx = idx;
        window.dispatchEvent(new CustomEvent("kirea:scroll-dream", { detail: { index: idx } }));
      },
    });

    return () => {
      st.kill();
      dreams.classList.remove("is-scroll-pinned");
      dreams.style.removeProperty("--dreams-scroll-p");
      delete window.__kireaDreamScrollIdx;
    };
  });

  return () => mm.revert();
}

export function initGsapMotion() {
  if (reducedMotion.matches) return;

  const mm = gsap.matchMedia();
  mm.add("(prefers-reduced-motion: no-preference)", () => {
    document.documentElement.classList.add("gsap-motion");

    const cleanups = [
      initHeroIntro(),
      initMagneticButtons(),
      initDemoScrollPin(),
      initDreamsScrollPin(),
    ];
    initHeroLayers();
    initScrollReveals();
    initInteractionMotion();

    const refresh = () => ScrollTrigger.refresh();
    if (document.fonts?.ready) document.fonts.ready.then(refresh);
    window.addEventListener("load", refresh, { once: true });

    return () => {
      cleanups.forEach((cleanup) => typeof cleanup === "function" && cleanup());
      document.documentElement.classList.remove("gsap-motion");
    };
  });
}
