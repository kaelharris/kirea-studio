import { describe, expect, it } from "vitest";
import {
  BUILT_IN_SMART_COLLECTIONS,
  buildQueryForSmartCollection,
  describeSmartCollectionQuery,
  type SavedSmartCollection,
} from "../../src/shared/smart-collections";

describe("smart-collections", () => {
  const fixedNow = Date.parse("2026-12-24T20:00:00.000Z");
  const saved: SavedSmartCollection[] = [
    {
      id: "sc_portrait",
      name: "Portrait Favs",
      query: { favoriteOnly: true, aspectRatio: "portrait", minDimension: 1200 },
      createdAt: "2026-12-24T19:00:00.000Z",
    },
  ];

  it("exposes all built-in smart views including missing recovery", () => {
    expect(BUILT_IN_SMART_COLLECTIONS.map((s) => s.id)).toContain("missing");
    expect(BUILT_IN_SMART_COLLECTIONS.map((s) => s.id)).toContain("versioned");
    expect(BUILT_IN_SMART_COLLECTIONS.map((s) => s.id)).toContain("high_res");
  });

  it("builds accurate query predicates for each built-in smart collection", () => {
    const recent = buildQueryForSmartCollection("recent_7d", { limit: 60 }, saved, fixedNow);
    expect(recent.createdAfter).toBe("2026-12-17T20:00:00.000Z");

    const versioned = buildQueryForSmartCollection("versioned", { limit: 60 }, saved, fixedNow);
    expect(versioned.versionedOnly).toBe(true);
    expect(versioned.mediaType).toBe("image");

    const hires = buildQueryForSmartCollection("high_res", { limit: 60 }, saved, fixedNow);
    expect(hires.minDimension).toBe(1920);

    const missing = buildQueryForSmartCollection("missing", { limit: 60 }, saved, fixedNow);
    expect(missing.missingOnly).toBe(true);
  });

  it("applies custom saved smart collections while preserving pagination", () => {
    const custom = buildQueryForSmartCollection(
      "sc_portrait",
      { limit: 120, offset: 60 },
      saved,
      fixedNow
    );
    expect(custom.favoriteOnly).toBe(true);
    expect(custom.aspectRatio).toBe("portrait");
    expect(custom.minDimension).toBe(1200);
    expect(custom.limit).toBe(120);
    expect(custom.offset).toBe(60);
  });

  it("describes smart collection queries concisely", () => {
    expect(
      describeSmartCollectionQuery({
        mediaType: "image",
        favoriteOnly: true,
        minDimension: 1920,
        search: "neon",
      })
    ).toBe('Images · Favorites · ≥1920px · "neon"');
    expect(describeSmartCollectionQuery({})).toBe("All media");
  });
});
