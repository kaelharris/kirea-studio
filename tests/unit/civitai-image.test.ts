import { describe, expect, it } from "vitest";
import {
  isCivitaiImageUsable,
  transformCivitaiImageUrl,
} from "../../src/shared/civitai-image";
import { buildLocalModelIndex, mapCivitaiModel } from "../../src/main/civitai/civitai-client";
import type { RawCivitaiModel } from "../../src/main/civitai/civitai-client";

const BASE = "https://image.civitai.com/xG1nkqKTMzGDvpLrqFT7WA";

describe("transformCivitaiImageUrl", () => {
  it("replaces original=true with a width/quality transform", () => {
    const url = `${BASE}/6f1c/width=1200/portrait.png`;
    const original = `${BASE}/6f1c/original=true/portrait.png`;
    expect(transformCivitaiImageUrl(url, { width: 450, quality: 80 })).toBe(
      `${BASE}/6f1c/width=450,quality=80/portrait.png`
    );
    expect(transformCivitaiImageUrl(original)).toBe(
      `${BASE}/6f1c/width=450,quality=80/portrait.png`
    );
  });

  it("replaces anim=true and existing width transforms", () => {
    expect(transformCivitaiImageUrl(`${BASE}/abc/anim=true/sample.jpeg`, { width: 768, quality: 80 })).toBe(
      `${BASE}/abc/width=768,quality=80/sample.jpeg`
    );
    expect(transformCivitaiImageUrl(`${BASE}/abc/width=256,blur=2/sample.jpeg`)).toBe(
      `${BASE}/abc/width=450,quality=80/sample.jpeg`
    );
  });

  it("clamps width and quality to sane bounds", () => {
    expect(transformCivitaiImageUrl(`${BASE}/abc/original=true/x.png`, { width: 10, quality: 5 })).toBe(
      `${BASE}/abc/width=64,quality=40/x.png`
    );
    expect(transformCivitaiImageUrl(`${BASE}/abc/original=true/x.png`, { width: 5000, quality: 300 })).toBe(
      `${BASE}/abc/width=5000,quality=100/x.png`
    );
  });

  it("leaves non-Civitai hosts and transform-less URLs untouched", () => {
    const other = "https://example.com/xG1nkq/original=true/photo.png";
    expect(transformCivitaiImageUrl(other)).toBe(other);
    const plain = "https://image.civitai.com/first.webp";
    expect(transformCivitaiImageUrl(plain)).toBe(plain);
    expect(transformCivitaiImageUrl("")).toBe("");
  });

  it("preserves query strings and hash fragments", () => {
    expect(
      transformCivitaiImageUrl(`${BASE}/abc/original=true/x.png?token=1&sig=2`, {
        width: 450,
        quality: 80,
      })
    ).toBe(`${BASE}/abc/width=450,quality=80/x.png?token=1&sig=2`);
  });
});

describe("isCivitaiImageUsable", () => {
  it("rejects video entries and video extensions", () => {
    expect(isCivitaiImageUsable({ url: `${BASE}/a/original=true/clip.mp4`, type: "image" })).toBe(false);
    expect(isCivitaiImageUsable({ url: `${BASE}/a/original=true/clip.webm`, type: "image" })).toBe(false);
    expect(isCivitaiImageUsable({ url: `${BASE}/a/original=true/x.jpg`, type: "video" })).toBe(false);
    expect(isCivitaiImageUsable({ url: null })).toBe(false);
    expect(isCivitaiImageUsable({ url: "" })).toBe(false);
  });

  it("accepts image entries regardless of case", () => {
    expect(isCivitaiImageUsable({ url: `${BASE}/a/original=true/x.JPG`, type: "Image" })).toBe(true);
    expect(isCivitaiImageUsable({ url: `${BASE}/a/original=true/x.webp` })).toBe(true);
  });
});

describe("Civitai mapping produces lightweight preview URLs", () => {
  const rawModel = {
    id: 42,
    name: "Test Model",
    type: "Checkpoint",
    nsfw: false,
    creator: { username: "tester" },
    stats: {},
    modelVersions: [
      {
        id: 7,
        name: "v1",
        baseModel: "Illustrious",
        trainedWords: [],
        files: [],
        images: [
          { url: `${BASE}/uuid-1/original=true/hero.png`, type: "image" },
          { url: `${BASE}/uuid-2/original=true/clip.mp4`, type: "video" },
          { url: `${BASE}/uuid-3/original=true/two.jpeg`, type: "image" },
        ],
      },
    ],
  } as unknown as RawCivitaiModel;

  it("uses resized hub thumbnails and sample URLs while skipping videos", () => {
    const mapped = mapCivitaiModel(rawModel, buildLocalModelIndex([]));
    expect(mapped).not.toBeNull();
    const version = mapped!.versions[0]!;
    expect(version.primaryPreviewUrl).toBe(`${BASE}/uuid-1/width=450,quality=80/hero.png`);
    expect(version.sampleImageUrls).toEqual([
      `${BASE}/uuid-1/width=768,quality=80/hero.png`,
      `${BASE}/uuid-3/width=768,quality=80/two.jpeg`,
    ]);
  });
});
