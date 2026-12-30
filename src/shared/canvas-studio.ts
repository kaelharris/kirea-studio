export type CanvasLayerKind = "image" | "reference" | "mask" | "annotation";
export type CanvasBlendMode = "normal" | "multiply" | "screen" | "overlay";
export type CanvasLayerFit = "cover" | "contain" | "free";
export type CanvasAnnotationKind = "note" | "speech" | "caption";

export interface CanvasOutpaintPadding {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

export interface CanvasLayer {
  id: string;
  kind: CanvasLayerKind;
  name: string;
  visible: boolean;
  locked: boolean;
  opacity: number;
  blendMode: CanvasBlendMode;
  fit: CanvasLayerFit;
  x: number;
  y: number;
  width: number;
  height: number;
  /** File path on disk for image/reference layers. */
  imagePath?: string | null;
  imageId?: string | null;
  /** Persisted binary/alpha mask PNG file path managed by Rust. */
  maskFilePath?: string | null;
  /** Ephemeral in-memory data URL when editing before save. */
  maskDataUrl?: string | null;
  /** Annotation fields when kind === "annotation". */
  text?: string;
  annotationKind?: CanvasAnnotationKind;
  fontSize?: number;
  color?: string;
}

export interface CanvasStudioDocument {
  id: string;
  name: string;
  width: number;
  height: number;
  background: string;
  projectId?: string | null;
  outpaintPadding: CanvasOutpaintPadding;
  layers: CanvasLayer[];
  createdAt: string;
  updatedAt: string;
}

export interface CanvasHistoryEntry {
  id: string;
  label: string;
  timestamp: string;
  snapshot: CanvasStudioDocument;
}

export interface CanvasHistoryState {
  past: CanvasHistoryEntry[];
  present: CanvasStudioDocument;
  future: CanvasHistoryEntry[];
}

export interface CanvasHandoffResult {
  /** Canonical composite PNG path matching GenerationRequest.inputImagePath. */
  inputImagePath: string;
  /** Backward-compatible alias for inputImagePath. */
  imagePath: string;
  maskPath: string | null;
}

export const EMPTY_OUTPAINT_PADDING: CanvasOutpaintPadding = {
  top: 0,
  right: 0,
  bottom: 0,
  left: 0,
};

let seq = 1;
export function createCanvasId(prefix: string): string {
  seq += 1;
  return `${prefix}_${Date.now().toString(36)}_${seq.toString(36)}`;
}

export function cloneDocument(doc: CanvasStudioDocument): CanvasStudioDocument {
  return {
    ...doc,
    outpaintPadding: { ...doc.outpaintPadding },
    layers: doc.layers.map((layer) => ({ ...layer })),
  };
}

export function createBlankCanvasDocument(opts?: {
  name?: string;
  width?: number;
  height?: number;
  projectId?: string | null;
  background?: string;
}): CanvasStudioDocument {
  const now = new Date().toISOString();
  return {
    id: createCanvasId("cdoc"),
    name: opts?.name?.trim() || "Untitled Canvas",
    width: Math.max(64, Math.min(8192, Math.round(opts?.width ?? 1024))),
    height: Math.max(64, Math.min(8192, Math.round(opts?.height ?? 1024))),
    background: opts?.background ?? "#141418",
    projectId: opts?.projectId ?? null,
    outpaintPadding: { ...EMPTY_OUTPAINT_PADDING },
    layers: [],
    createdAt: now,
    updatedAt: now,
  };
}

export function createDefaultMaskLayer(
  width: number,
  height: number,
  name = "Inpaint Mask"
): CanvasLayer {
  return {
    id: createCanvasId("lyr"),
    kind: "mask",
    name,
    visible: true,
    locked: false,
    opacity: 0.72,
    blendMode: "normal",
    fit: "free",
    x: 0,
    y: 0,
    width,
    height,
    maskFilePath: null,
    maskDataUrl: null,
  };
}

export function createImageLayer(
  opts: {
    name: string;
    imagePath: string;
    imageId?: string | null;
    kind?: "image" | "reference";
    x?: number;
    y?: number;
    width: number;
    height: number;
    fit?: CanvasLayerFit;
  }
): CanvasLayer {
  return {
    id: createCanvasId("lyr"),
    kind: opts.kind ?? "image",
    name: opts.name,
    visible: true,
    locked: false,
    opacity: opts.kind === "reference" ? 0.85 : 1,
    blendMode: "normal",
    fit: opts.fit ?? "contain",
    x: opts.x ?? 0,
    y: opts.y ?? 0,
    width: Math.max(16, Math.round(opts.width)),
    height: Math.max(16, Math.round(opts.height)),
    imagePath: opts.imagePath,
    imageId: opts.imageId ?? null,
  };
}

export function createAnnotationLayer(
  canvasWidth: number,
  canvasHeight: number,
  text = "Scene note"
): CanvasLayer {
  const w = Math.max(160, Math.round(canvasWidth * 0.36));
  const h = Math.max(64, Math.round(canvasHeight * 0.1));
  return {
    id: createCanvasId("lyr"),
    kind: "annotation",
    name: "Annotation",
    visible: true,
    locked: false,
    opacity: 1,
    blendMode: "normal",
    fit: "free",
    x: Math.round((canvasWidth - w) / 2),
    y: Math.round(canvasHeight * 0.08),
    width: w,
    height: h,
    text,
    annotationKind: "note",
    fontSize: Math.max(18, Math.round(canvasHeight * 0.028)),
    color: "#f4f1ea",
  };
}

export function createDocumentFromImages(
  images: Array<{
    id?: string | null;
    filePath: string;
    fileName?: string;
    width: number;
    height: number;
  }>,
  opts?: { name?: string; projectId?: string | null }
): CanvasStudioDocument {
  const first = images[0];
  const docWidth = first?.width && first.width >= 64 ? Math.min(4096, first.width) : 1024;
  const docHeight = first?.height && first.height >= 64 ? Math.min(4096, first.height) : 1024;
  const doc = createBlankCanvasDocument({
    name:
      opts?.name ??
      (first?.fileName
        ? `Canvas — ${first.fileName.replace(/\.[^.]+$/, "")}`
        : "Composition Canvas"),
    width: docWidth,
    height: docHeight,
    projectId: opts?.projectId ?? null,
  });

  doc.layers = images.map((img, idx) => {
    const isRef = idx > 0;
    const scale = isRef ? 0.45 : 1;
    const lw = Math.round(docWidth * scale);
    const lh = Math.round(docHeight * scale);
    const offset = isRef ? Math.min(docWidth - lw, 24 * idx) : 0;
    return createImageLayer({
      name: img.fileName ? img.fileName.replace(/\.[^.]+$/, "") : `Layer ${idx + 1}`,
      imagePath: img.filePath,
      imageId: img.id ?? null,
      kind: isRef ? "reference" : "image",
      x: offset,
      y: offset,
      width: lw,
      height: lh,
      fit: isRef ? "contain" : "cover",
    });
  });

  return doc;
}

export function addLayer(doc: CanvasStudioDocument, layer: CanvasLayer): CanvasStudioDocument {
  return {
    ...doc,
    updatedAt: new Date().toISOString(),
    layers: [...doc.layers, { ...layer }],
  };
}

export function updateLayer(
  doc: CanvasStudioDocument,
  layerId: string,
  patch: Partial<CanvasLayer>
): CanvasStudioDocument {
  return {
    ...doc,
    updatedAt: new Date().toISOString(),
    layers: doc.layers.map((layer) =>
      layer.id === layerId ? { ...layer, ...patch } : layer
    ),
  };
}

export function removeLayer(doc: CanvasStudioDocument, layerId: string): CanvasStudioDocument {
  return {
    ...doc,
    updatedAt: new Date().toISOString(),
    layers: doc.layers.filter((layer) => layer.id !== layerId),
  };
}

export function duplicateLayer(doc: CanvasStudioDocument, layerId: string): CanvasStudioDocument {
  const index = doc.layers.findIndex((layer) => layer.id === layerId);
  if (index < 0) return doc;
  const source = doc.layers[index]!;
  const copy: CanvasLayer = {
    ...source,
    id: createCanvasId("lyr"),
    name: `${source.name} copy`,
    x: source.x + (source.kind === "mask" ? 0 : 16),
    y: source.y + (source.kind === "mask" ? 0 : 16),
    maskFilePath: null,
  };
  const next = [...doc.layers];
  next.splice(index + 1, 0, copy);
  return { ...doc, updatedAt: new Date().toISOString(), layers: next };
}

export function reorderLayer(
  doc: CanvasStudioDocument,
  layerId: string,
  direction: -1 | 1
): CanvasStudioDocument {
  const idx = doc.layers.findIndex((layer) => layer.id === layerId);
  const target = idx + direction;
  if (idx < 0 || target < 0 || target >= doc.layers.length) return doc;
  const next = [...doc.layers];
  const [moved] = next.splice(idx, 1);
  if (!moved) return doc;
  next.splice(target, 0, moved);
  return { ...doc, updatedAt: new Date().toISOString(), layers: next };
}

export function computeOutpaintGeometry(
  width: number,
  height: number,
  padding: CanvasOutpaintPadding
): {
  totalWidth: number;
  totalHeight: number;
  offsetX: number;
  offsetY: number;
  hasExpansion: boolean;
} {
  const top = Math.max(0, Math.min(512, Math.round(padding.top || 0)));
  const right = Math.max(0, Math.min(512, Math.round(padding.right || 0)));
  const bottom = Math.max(0, Math.min(512, Math.round(padding.bottom || 0)));
  const left = Math.max(0, Math.min(512, Math.round(padding.left || 0)));
  return {
    totalWidth: width + left + right,
    totalHeight: height + top + bottom,
    offsetX: left,
    offsetY: top,
    hasExpansion: top > 0 || right > 0 || bottom > 0 || left > 0,
  };
}

export function createHistoryState(doc: CanvasStudioDocument): CanvasHistoryState {
  return {
    past: [],
    present: cloneDocument(doc),
    future: [],
  };
}

export function pushHistory(
  state: CanvasHistoryState,
  nextDoc: CanvasStudioDocument,
  label: string,
  maxEntries = 40
): CanvasHistoryState {
  const entry: CanvasHistoryEntry = {
    id: createCanvasId("hist"),
    label,
    timestamp: new Date().toISOString(),
    snapshot: cloneDocument(state.present),
  };
  const past = [...state.past, entry];
  const trimmedPast = past.length > maxEntries ? past.slice(past.length - maxEntries) : past;
  return {
    past: trimmedPast,
    present: cloneDocument(nextDoc),
    future: [],
  };
}

export function undoHistory(state: CanvasHistoryState): CanvasHistoryState {
  if (state.past.length === 0) return state;
  const previous = state.past[state.past.length - 1]!;
  const newPast = state.past.slice(0, -1);
  const currentEntry: CanvasHistoryEntry = {
    id: createCanvasId("hist"),
    label: previous.label,
    timestamp: new Date().toISOString(),
    snapshot: cloneDocument(state.present),
  };
  return {
    past: newPast,
    present: cloneDocument(previous.snapshot),
    future: [currentEntry, ...state.future],
  };
}

export function redoHistory(state: CanvasHistoryState): CanvasHistoryState {
  if (state.future.length === 0) return state;
  const next = state.future[0]!;
  const newFuture = state.future.slice(1);
  const currentEntry: CanvasHistoryEntry = {
    id: createCanvasId("hist"),
    label: next.label,
    timestamp: new Date().toISOString(),
    snapshot: cloneDocument(state.present),
  };
  return {
    past: [...state.past, currentEntry],
    present: cloneDocument(next.snapshot),
    future: newFuture,
  };
}

export function jumpToHistory(
  state: CanvasHistoryState,
  targetPastIndex: number
): CanvasHistoryState {
  if (targetPastIndex < 0 || targetPastIndex >= state.past.length) return state;
  const chosen = state.past[targetPastIndex]!;
  const newPast = state.past.slice(0, targetPastIndex);
  const displaced = state.past.slice(targetPastIndex + 1);
  const currentEntry: CanvasHistoryEntry = {
    id: createCanvasId("hist"),
    label: "Current state",
    timestamp: new Date().toISOString(),
    snapshot: cloneDocument(state.present),
  };
  return {
    past: newPast,
    present: cloneDocument(chosen.snapshot),
    future: [...displaced, currentEntry, ...state.future],
  };
}
