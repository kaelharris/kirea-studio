import Lenis from "lenis";
import "lenis/dist/lenis.css";
import gsap from "gsap";
import { ScrollTrigger } from "gsap/ScrollTrigger";

gsap.registerPlugin(ScrollTrigger);
ScrollTrigger.config({ ignoreMobileResize: true });

const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");

let lenisInstance = null;
let tickerFn = null;
let bodyObserver = null;
let refreshTimer = 0;

const scrollSubscribers = new Set();
const frameSubscribers = new Set();

function notifyScroll(scrollY, limit) {
  for (const fn of scrollSubscribers) fn(scrollY, limit);
}

/**
 * Subscribe to the unified Lenis scroll event (runs synchronously in the
 * GSAP ticker frame immediately after ScrollTrigger.update()).
 * Returns an unsubscribe function.
 */
export function onScrollSync(fn) {
  scrollSubscribers.add(fn);
  return () => scrollSubscribers.delete(fn);
}

/**
 * Subscribe to the single GSAP ticker frame (used for damped spring/tilt
 * settling without spawning extra requestAnimationFrame loops).
 * Callback receives (dtSeconds). Return `false` to auto-unsubscribe once settled.
 */
export function onTickerStep(fn) {
  frameSubscribers.add(fn);
  return () => frameSubscribers.delete(fn);
}

/**
 * Smoothly scroll to a selector, element, or numeric position using Lenis
 * (or jump instantaneously under prefers-reduced-motion).
 */
export function scrollToTarget(target, options = {}) {
  const opts = {
    offset: 0,
    immediate: reducedMotion.matches,
    ...options,
  };
  if (lenisInstance) {
    lenisInstance.scrollTo(target, opts);
    return;
  }
  if (typeof target === "number") {
    window.scrollTo({ top: target, behavior: opts.immediate ? "instant" : "smooth" });
    return;
  }
  const el = typeof target === "string" ? document.querySelector(target) : target;
  el?.scrollIntoView({ behavior: opts.immediate ? "instant" : "smooth", block: "start" });
}

export function getLenis() {
  return lenisInstance;
}

export function scheduleScrollRefresh(delay = 120) {
  window.clearTimeout(refreshTimer);
  refreshTimer = window.setTimeout(() => {
    lenisInstance?.resize();
    ScrollTrigger.refresh();
  }, delay);
}

export function initSmoothScroll(scrollCraftApi) {
  if (lenisInstance) return lenisInstance;

  const lenis = new Lenis({
    autoRaf: false, // Single loop: strictly driven by gsap.ticker
    lerp: 0.12, // Crisp Apple/Linear-grade inertia (frame-rate independent)
    smoothWheel: true, // Smooth mouse wheel & trackpad acceleration/deceleration
    syncTouch: false, // Preserve 100% native iOS/Android touch momentum scrolling
    wheelMultiplier: 0.95, // Controlled, non-twitchy scroll impulse
    touchMultiplier: 1,
    respectReducedMotion: true, // Live-syncs with prefers-reduced-motion
    anchors: true, // Respects CSS scroll-margin-top (76px) cleanly without double-offsetting
  });

  lenisInstance = lenis;

  // Keep ScrollCraft, ScrollTrigger, and page UI strictly in the same tick.
  lenis.on("scroll", (event) => {
    if (scrollCraftApi && typeof scrollCraftApi.read === "function") {
      scrollCraftApi.read();
    }
    ScrollTrigger.update();
    notifyScroll(event.scroll, event.limit);
  });

  // Single master animation loop (GSAP ticker passes seconds; Lenis wants ms).
  let lastTime = null;
  tickerFn = (time) => {
    const nowMs = time * 1000;
    const dt = lastTime === null ? 1 / 60 : Math.min(0.05, Math.max(0.001, (nowMs - lastTime) / 1000));
    lastTime = nowMs;

    lenis.raf(nowMs);

    if (frameSubscribers.size) {
      for (const fn of Array.from(frameSubscribers)) {
        const keep = fn(dt);
        if (keep === false) frameSubscribers.delete(fn);
      }
    }
  };
  gsap.ticker.add(tickerFn);
  gsap.ticker.lagSmoothing(0); // Prevent scrub lag/jumps after long frames

  // Automatically pause/resume Lenis when modals/dialogs lock document body.
  const syncLock = () => {
    if (document.body.classList.contains("is-locked")) lenis.stop();
    else lenis.start();
  };
  syncLock();
  bodyObserver = new MutationObserver(syncLock);
  bodyObserver.observe(document.body, { attributes: true, attributeFilter: ["class"] });

  // Refresh scroll bounds when layout stabilizes (fonts, lazy sections, window resize).
  const onResize = () => {
    if (scrollCraftApi && typeof scrollCraftApi.layout === "function") {
      scrollCraftApi.layout();
    }
    lenis.resize();
  };
  window.addEventListener("resize", onResize, { passive: true });
  if (document.fonts?.ready) {
    document.fonts.ready.then(() => scheduleScrollRefresh(60));
  }
  window.addEventListener("load", () => scheduleScrollRefresh(100), { once: true });

  // Keep ScrollTrigger in sync when ScrollCraft reads initial position.
  notifyScroll(window.scrollY, Math.max(0, document.documentElement.scrollHeight - window.innerHeight));

  // Teardown cleanly on bfcache/pagehide.
  window.addEventListener(
    "pagehide",
    () => {
      window.clearTimeout(refreshTimer);
      bodyObserver?.disconnect();
      if (tickerFn) gsap.ticker.remove(tickerFn);
      window.removeEventListener("resize", onResize);
      lenis.destroy();
      lenisInstance = null;
    },
    { once: true }
  );

  // Sync ScrollTrigger after DOM resize triggered by lazy-mounted content.
  if ("ResizeObserver" in window) {
    const ro = new ResizeObserver(() => scheduleScrollRefresh(150));
    ro.observe(document.body);
    window.addEventListener("pagehide", () => ro.disconnect(), { once: true });
  }

  return lenis;
}
