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
  });

  it("frames hero media with a live mini-demo preview instead of a stale static screenshot", () => {
    const html = read("site/index.html");
    const css = read("site/styles.css");
    expect(html).toContain('class="hero__frame"');
    expect(html).toContain("data-hero-demo");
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

  it("presents verified Rust/Tauri 2 engineering evolution metrics and 4 resource profiles", () => {
    const html = read("site/index.html");
    const js = read("site/main.js");
    expect(html).toContain("data-word-fill");
    expect(html).toContain("9.48 MB");
    expect(html).toContain("93.5%");
    expect(html).toContain("467 ms");
    expect(html).toContain("4.1 ms");
    expect(html).toContain("+6.66 GB");
    expect(html).toContain("Kirea-Studio-Setup-1.1.1-win-x64.exe");
    for (const profile of ["eco", "adaptive", "performance", "custom"]) {
      expect(html).toContain(`data-profile="${profile}"`);
      expect(js).toContain(`${profile}: {`);
    }
    expect(js).toContain("initWordFill");
    expect(js).toContain("initCountUps");
    expect(js).toContain("initAppearMotion");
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

  it("includes the Model Intelligence Before/After Compare Lab, marquee, Text-Roll CTA, and enhanced simulator controls", () => {
    const html = read("site/index.html");
    const js = read("site/main.js");
    const compareJs = read("site/compare-lab.js");
    const compareCss = read("site/compare-lab.css");
    const demoJs = read("site/demo-studio.js");

    // Before/After Model Intelligence Compare Lab
    expect(html).toContain('id="quality"');
    expect(html).toContain("data-compare-lab");
    expect(html).toContain('data-compare-mode="split"');
    expect(html).toContain('data-compare-mode="spotlight"');
    expect(html).toContain("MSE = 0.0");
    expect(js).toContain("initCompareLab");
    expect(compareJs).toContain("initCompareLab");
    expect(compareCss).toContain("prefers-reduced-motion");

    // Hero Text-Roll CTA, brand logo marquee, and Orrery-to-Simulator jump hook
    expect(html).toContain("btn-roll");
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
