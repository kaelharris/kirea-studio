import { describe, expect, it } from "vitest";
import {
  addLayer,
  computeOutpaintGeometry,
  createAnnotationLayer,
  createBlankCanvasDocument,
  createDefaultMaskLayer,
  createDocumentFromImages,
  createHistoryState,
  duplicateLayer,
  jumpToHistory,
  pushHistory,
  redoHistory,
  removeLayer,
  reorderLayer,
  undoHistory,
  updateLayer,
} from "../../src/shared/canvas-studio";

describe("canvas-studio shared model", () => {
  it("creates layered documents from images with base + reference roles", () => {
    const doc = createDocumentFromImages([
      { id: "img_1", filePath: "C:/out/a.png", fileName: "hero.png", width: 832, height: 1216 },
      { id: "img_2", filePath: "C:/out/b.png", fileName: "ref.png", width: 512, height: 512 },
    ]);
    expect(doc.width).toBe(832);
    expect(doc.height).toBe(1216);
    expect(doc.layers).toHaveLength(2);
    expect(doc.layers[0]?.kind).toBe("image");
    expect(doc.layers[1]?.kind).toBe("reference");
    expect(doc.layers[1]?.opacity).toBeLessThan(1);
  });

  it("supports add, update, duplicate, reorder, and remove layer operations", () => {
    let doc = createBlankCanvasDocument({ width: 1024, height: 768 });
    const mask = createDefaultMaskLayer(doc.width, doc.height);
    const note = createAnnotationLayer(doc.width, doc.height, "Lighting pass");
    doc = addLayer(doc, mask);
    doc = addLayer(doc, note);
    expect(doc.layers.map((l) => l.id)).toEqual([mask.id, note.id]);

    doc = updateLayer(doc, note.id, { opacity: 0.5, text: "Updated note" });
    expect(doc.layers[1]?.opacity).toBe(0.5);
    expect(doc.layers[1]?.text).toBe("Updated note");

    doc = reorderLayer(doc, note.id, -1);
    expect(doc.layers[0]?.id).toBe(note.id);

    doc = duplicateLayer(doc, note.id);
    expect(doc.layers).toHaveLength(3);
    expect(doc.layers[1]?.name).toContain("copy");

    doc = removeLayer(doc, mask.id);
    expect(doc.layers.some((l) => l.id === mask.id)).toBe(false);
  });

  it("computes clamped outpaint geometry cleanly", () => {
    const base = computeOutpaintGeometry(1024, 1024, { top: 0, right: 0, bottom: 0, left: 0 });
    expect(base).toEqual({
      totalWidth: 1024,
      totalHeight: 1024,
      offsetX: 0,
      offsetY: 0,
      hasExpansion: false,
    });

    const exp = computeOutpaintGeometry(832, 1216, { top: 64, right: 128, bottom: 0, left: 999 });
    expect(exp).toEqual({
      totalWidth: 832 + 512 + 128,
      totalHeight: 1216 + 64,
      offsetX: 512,
      offsetY: 64,
      hasExpansion: true,
    });
  });

  it("maintains bounded immutable undo, redo, and jump history", () => {
    const initial = createBlankCanvasDocument({ name: "Start" });
    let state = createHistoryState(initial);
    for (let i = 1; i <= 5; i++) {
      state = pushHistory(state, { ...state.present, name: `Step ${i}` }, `Rename ${i}`, 4);
    }
    expect(state.past).toHaveLength(4);
    expect(state.present.name).toBe("Step 5");

    state = undoHistory(state);
    expect(state.present.name).toBe("Step 4");
    expect(state.future).toHaveLength(1);

    state = redoHistory(state);
    expect(state.present.name).toBe("Step 5");

    state = jumpToHistory(state, 0);
    expect(state.present.name).toBe("Step 1");
    expect(state.future.length).toBeGreaterThanOrEqual(3);
  });
});
