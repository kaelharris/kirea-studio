import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const read = (file: string) => readFileSync(file, "utf8");

describe("Kirea site design refinement", () => {
  it("centers the brand between left and right header controls without a Sections menu", () => {
    const html = read("site/index.html");
    const css = read("site/styles.css");
    expect(html).toContain("site-header__nav--left");
    expect(html).toContain("site-header__center");
    expect(html.indexOf("site-header__nav--left")).toBeLessThan(
      html.indexOf("site-header__center")
    );
    expect(html.indexOf("site-header__center")).toBeLessThan(
      html.indexOf("site-header__tools")
    );
    expect(html).not.toContain("site-header__where");
    expect(html).not.toContain("data-menu-toggle");
    expect(html).not.toContain('class="site-menu"');
    expect(css).not.toContain(".nav-toggle");
    expect(css).not.toContain(".site-menu");
    expect(html).toContain("brand__mark--asset");
    expect(html).toContain("./assets/brand/logoAsset-2.svg");
    const headerGithub = html.match(/class="site-header__github"[\s\S]*?<\/a>/)?.[0] || "";
    expect(headerGithub).toContain("GitHub");
    expect(headerGithub).not.toContain("↗");
  });

  it("delays a subtle header compact and mark-only logo transition until half the hero", () => {
    const css = read("site/styles.css");
    const js = read("site/main.js");
    expect(js).toContain("is-compact");
    expect(js).toContain("compactThreshold");
    expect(js).toContain("hero.offsetHeight * 0.5");
    expect(js).toContain("ResizeObserver");
    expect(js).toContain("window.setTimeout");
    expect(js).toContain("140");
    const compactHeader = css.match(/\.site-header\.is-compact\s*\{([^}]*)\}/)?.[1] || "";
    const headerWord = css.match(/\.site-header \.brand__word\s*\{([^}]*)\}/)?.[1] || "";
    const compactWord = css.match(/\.site-header\.is-compact \.brand__word\s*\{([^}]*)\}/)?.[1] || "";
    expect(compactHeader).toContain("height: calc(var(--header-height) - 8px);");
    expect(headerWord).toContain("transition:");
    expect(compactWord).toContain("max-width: 0;");
    expect(compactWord).toContain("opacity: 0;");
    const compactMark = css.match(/\.site-header\.is-compact \.brand__mark\s*\{([^}]*)\}/)?.[1] || "";
    expect(compactMark).toContain("scale(1.9);");
  });

  it("frames the hero as a clean full-bleed layered painting without copy or live demo", () => {
    const html = read("site/index.html");
    const css = read("site/styles.css");
    const dreamCss = read("site/dream.css");
    const js = read("site/main.js");
    expect(html).toContain('class="hero__frame"');
    expect(html).toContain("hero-last-supper-bg.webp");
    expect(html).toContain("hero-last-supper-figures.webp");
    expect(html).toContain("data-hero-kinetic");
    expect(html).not.toContain("data-hero-demo");
    expect(html).not.toContain("hero__preview");
    expect(html).not.toContain("hero__inner");
    expect(html).not.toContain("hero__copy");
    expect(dreamCss).toContain(".hero__media.hero-scene");
    expect(dreamCss).toMatch(/\.hero__shell\s*\{[^}]*padding-inline:\s*0;/);
    expect(dreamCss).toMatch(/\.hero__layer--figures img\s*\{[^}]*object-fit:\s*cover;/);
    expect(html).toContain('width="2560"');
    expect(html).toContain("data-hero-particles");
    expect(html.indexOf("data-hero-particles")).toBeLessThan(html.indexOf('class="hero__layer hero__layer--figures"'));
    expect(dreamCss).toContain(".hero__particles");
    expect(js).toContain("initHeroParticles");
    expect(js).toContain('querySelector("[data-hero-particles]")');
    expect(html).not.toContain("home-dark.webp");
    expect(html).toContain("https://kaellabsstudio.com/kirea/");
    expect(css).toContain("--header-height: 72px;");
    const header = css.match(/\.site-header\s*\{([^}]*)\}/)?.[1] || "";
    expect(header).toContain("height: var(--header-height);");
    expect(header).toContain("background: rgba(15, 16, 21, 0.96);");
  });

  it("retires obsolete Pixel Studio, Character Studio, and game-engine references", () => {
    const html = read("site/index.html");
    const js = read("site/main.js");
    const demoJs = read("site/demo-studio.js");
    for (const retired of [
      "Pixel Studio",
      "Pixelbolt",
      "Character Studio",
      "Character &amp; Animation",
      "godot.svg",
      "unity.svg",
      "phaser.svg",
      "data-engine-logos",
      "Memory Saver",
      "Balanced and Quality",
    ]) {
      expect(html).not.toContain(retired);
      expect(js).not.toContain(retired);
      expect(demoJs).not.toContain(retired);
    }
  });

  it("upgrades the orrery and interactive simulator to all seven Atelier workspaces", () => {
    const html = read("site/index.html");
    const demoJs = read("site/demo-studio.js");
    const demoCss = read("site/demo-studio.css");
    expect(html).toContain("Seven workspaces. One studio.");
    const orreryMatches = html.match(/data-world\b/g) || [];
    expect(orreryMatches.length).toBe(7);
    for (const ws of ["create", "canvas", "motion", "models", "library", "training", "system"]) {
      expect(html).toContain(`data-demo-workspace="${ws}"`);
      expect(demoJs).toContain(`data-sim-pane="${ws}"`);
    }
    expect(html).toContain("data-demo-stage");
    expect(demoJs).toContain("data-demo-cursor");
    expect(demoJs).toContain("data-sim-theme-toggle");
    expect(demoCss).toContain("demo-cursor");
    expect(demoCss).toContain("prefers-reduced-motion");
  });

  it("retires the engineering evolution section while keeping the four resource profiles", () => {
    const html = read("site/index.html");
    const js = read("site/main.js");
    expect(html).not.toContain('id="engineering"');
    expect(html).not.toContain('href="#engineering"');
    expect(html).not.toContain("data-word-fill");
    expect(html).not.toContain("9.48 MB");
    expect(html).not.toContain("data-count-up");
    expect(html).not.toContain("+6.66 GB");
    expect(html).toContain("Kirea-Studio-Setup-1.1.1-win-x64.exe");
    for (const profile of ["eco", "adaptive", "performance", "custom"]) {
      expect(html).toContain(`data-profile="${profile}"`);
      expect(js).toContain(`${profile}: {`);
    }
    expect(js).toContain("initAppearMotion");
    expect(html).not.toContain("site-header__cta");
  });

  it("renders the VHS selection with real existing model renders, titles inside each cover", () => {
    const html = read("site/index.html");
    const js = read("site/dream-shelf.js");
    const css = read("site/dream.css");
    expect(html).toContain("VHS selection · Painted dream archive");
    expect(html).toContain('aria-label="VHS selection shelf"');
    expect(js).toContain('from "./assets/dream/covers/create.webp"');
    expect(js).toContain('from "./assets/dream/covers/model-hub.webp"');
    expect(js).toContain('from "./assets/dream/covers/system.webp"');
    expect(js).not.toContain("./assets/demos/anima-cafe-turbo.webp");
    expect(js).toContain("dreams__case-title");
    expect(js).toContain("dreams__case-sub");
    expect(js).toContain("Zero-leak presets");
    expect(js).toContain("dreams__spine-label");
    expect(js).toContain("tp.sp.style.setProperty");
    expect(js).not.toContain("COPIES");
    expect(js).toContain("const TOT = N;");
    expect((js.match(/stage\.appendChild\(el\)/g) || []).length).toBe(1);
    expect(css).toContain(".dreams__case-label");
    expect(css).toContain(".dreams__shelf::before");
  });

  it("merges the download close section into the footer", () => {
    const html = read("site/index.html");
    const footerStart = html.indexOf('<footer class="site-footer">');
    expect(footerStart).toBeGreaterThan(-1);
    const footer = html.slice(footerStart);
    expect(footer).toContain('id="download"');
    expect(footer).toContain('id="download-title"');
    expect(html.indexOf('<section\n        class="close"')).toBeGreaterThan(footerStart);
    expect(html).toMatch(/<\/section>\s*<footer class="site-footer">/);
  });

  it("uses a consistent section spacing rhythm", () => {
    const css = read("site/styles.css");
    const demoCss = read("site/demo-studio.css");
    expect(css).toContain("--section-pad: clamp(56px, 6.5vw, 96px);");
    expect(css).toMatch(/\.setup\s*\{[^}]*padding-block:\s*var\(--section-pad\);/);
    expect(demoCss).toMatch(/\.demo-stage\s*\{[^}]*padding-block:\s*var\(--section-pad\);/);
  });

  it("keeps the wide orrery, local 3D tilt, and fail-safe motion", () => {
    const css = read("site/styles.css");
    const js = read("site/main.js");
    expect(css).toContain("width: 88%");
    expect(css).toContain("width: min(54vw, 820px");
    expect(css).toContain("z-index: 140");
    expect(js).toContain("radiusX = (path.offsetWidth / 2) * 1.08");
    expect(js).toContain("perspective(900px)");
    expect(css).toContain("perspective(1100px) rotateX");
    expect(js).toContain("initLocalTilt");
    expect(js).toContain("easeOutCubic");
    expect(js).toContain("currentTilt");
    expect(js).toContain("targetTilt");
  });

  it("includes the marquee, Orrery jump hook, and enhanced simulator controls without the retired compare lab", () => {
    const html = read("site/index.html");
    const js = read("site/main.js");
    const demoJs = read("site/demo-studio.js");

    // Retired Model Intelligence Compare Lab stays removed
    expect(html).not.toContain('id="quality"');
    expect(html).not.toContain("data-compare-lab");
    expect(js).not.toContain("initCompareLab");

    // Brand logo marquee and Orrery-to-Simulator jump hook
    expect(html).toContain("data-arch-marquee");
    expect(html).toContain("arch-logo__mark");
    const marqueeBlock = html.match(/<div class="arch-marquee"[\s\S]*?<\/div>\s*<\/div>\s*<\/div>/)?.[0] || "";
    expect(marqueeBlock).not.toContain("Anima 2.9B");
    for (const logo of [
      "comfyui-mark.svg",
      "nvidia-mark.svg",
      "hugging-face-mark.svg",
      "civitai-mark.svg",
      "pytorch-mark.svg",
      "rust-mark.svg",
      "tauri-mark.svg",
      "sqlite-mark.svg",
      "ffmpeg-mark.svg",
      "windows-mark.svg",
      "github-mark.svg",
    ]) {
      expect(marqueeBlock).toContain(`./assets/brand/${logo}`);
    }
    expect(html).toContain("data-orrery-jump");
    expect(js).toContain("kirea:select-workspace");

    // Enhanced simulator interactive controls
    expect(demoJs).toContain("data-sys-ext-gpu");
    expect(demoJs).toContain("data-canvas-undo");
    expect(demoJs).toContain("data-canvas-export");
    expect(demoJs).toContain("data-create-lora");
    expect(demoJs).toContain("data-create-inspect");
  });

  it("prevents scroll-triggered color shifts via uniform dark canvas and hero exit veil", () => {
    const html = read("site/index.html");
    const css = read("site/styles.css");
    expect(css).toContain("--sc-canvas: #0f1015;");
    expect(html).toContain('data-sc-drift="#0f1015"');
    const heroStage = css.match(/\.hero__stage\s*\{([^}]*)\}/)?.[1] || "";
    expect(heroStage).not.toContain("opacity: var(--hero-visibility");
    expect(css).toContain(".hero__stage::after");
    const heroVideoReady = css.match(/\.hero\.is-video-ready \.hero__video\s*\{([^}]*)\}/)?.[1] || "";
    expect(heroVideoReady).toContain("opacity: 0.94;");
    const header = css.match(/\.site-header\s*\{([^}]*)\}/)?.[1] || "";
    expect(header).not.toContain("saturate(140%)");
  });

  it("renders a taller standalone footer with bottom copyright and floating back-to-top", () => {
    const html = read("site/index.html");
    const css = read("site/styles.css");
    expect(html).toMatch(/<\/section>\s*<footer class="site-footer">/);
    expect(html).toContain("site-footer__grid");
    expect(html).toContain("site-footer__column");
    expect(html).toContain("site-footer__bottom");
    expect(html).toContain("site-footer__copyright");
    expect(html).not.toContain("site-footer__legal");
    expect(html).not.toContain("site-footer__download");
    expect(html).not.toContain("site-footer__studio-link");
    expect(html).not.toContain("A Kael Labs Studio product");
    expect(html).not.toContain("download-card__fine");
    expect(html).not.toContain("Unsigned installer");
    expect(html.match(/Windows 10\/11 · x64 · 9\.5 MB · Rust \+ Tauri 2/g)?.length).toBe(1);
    expect(html).toContain('class="back-to-top"');
    expect(html).not.toContain("ComfyUI is a separate GPL-3.0 project");
    expect(html).not.toContain("site-footer__hash");
    expect(css).toContain("min-height: 620px");
    expect(css).toContain("width: 44px;");
    const footerBrand = css.match(/\.site-footer__brand \.brand\s*\{([^}]*)\}/)?.[1] || "";
    const footerMark = css.match(/\.site-footer__brand \.brand__mark\s*\{([^}]*)\}/)?.[1] || "";
    expect(footerBrand).toContain("gap: 18px;");
    expect(footerMark).toContain("width: 56px;");
    expect(footerMark).toContain("height: 56px;");
    expect(css).toContain(".back-to-top");
  });
});
