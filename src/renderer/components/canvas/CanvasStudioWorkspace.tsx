import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  Brush,
  Copy,
  Download,
  Eraser,
  Expand,
  Eye,
  EyeOff,
  FileText,
  History,
  Image as ImageIcon,
  Layers,
  Lock,
  MousePointer2,
  Plus,
  Redo2,
  RotateCcw,
  Save,
  Sliders,
  Sparkles,
  Trash2,
  Type,
  Undo2,
  Unlock,
  Upload,
  Wand2,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import {
  addLayer,
  computeOutpaintGeometry,
  createAnnotationLayer,
  createBlankCanvasDocument,
  createDefaultMaskLayer,
  createDocumentFromImages,
  createHistoryState,
  duplicateLayer,
  EMPTY_OUTPAINT_PADDING,
  jumpToHistory,
  pushHistory,
  redoHistory,
  removeLayer,
  reorderLayer,
  undoHistory,
  updateLayer,
  type CanvasAnnotationKind,
  type CanvasBlendMode,
  type CanvasHistoryState,
  type CanvasLayer,
  type CanvasLayerFit,
  type CanvasOutpaintPadding,
  type CanvasStudioDocument,
} from "../../../shared/canvas-studio";
import type { GeneratedImageRecord, Story } from "../../../shared/types";
import { toMediaUrl } from "../../utils/format";
import {
  Badge,
  Button,
  ConfirmDialog,
  Input,
  Modal,
  Select,
  SliderField,
  Textarea,
} from "../ui/Primitives";

type StudioTool = "select" | "brush" | "eraser" | "outpaint";
type InspectorTab = "layers" | "properties" | "history";

export interface CanvasToCreatePayload {
  imagePath: string;
  maskDataUrl?: string | null;
  outpaintPadding?: CanvasOutpaintPadding;
  mode: "inpaint" | "outpaint" | "edit";
  prompt?: string;
  projectId?: string | null;
}

interface CanvasStudioWorkspaceProps {
  stories: Story[];
  images: GeneratedImageRecord[];
  activeProjectId: string | null;
  pendingImages: GeneratedImageRecord[] | null;
  onConsumePendingImages: () => void;
  onSendToCreate: (payload: CanvasToCreatePayload) => void;
  onToast: (message: string, tone?: "info" | "error") => void;
}

function loadHtmlImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error("Could not load canvas image."));
    img.src = src;
  });
}

function layerMediaSrc(layer: CanvasLayer): string | null {
  if (layer.kind === "mask") {
    if (layer.maskDataUrl) return layer.maskDataUrl;
    if (layer.maskFilePath) return toMediaUrl(layer.maskFilePath);
    return null;
  }
  if (layer.imagePath) return toMediaUrl(layer.imagePath);
  return null;
}

function blendToComposite(mode: CanvasBlendMode): GlobalCompositeOperation {
  switch (mode) {
    case "multiply":
      return "multiply";
    case "screen":
      return "screen";
    case "overlay":
      return "overlay";
    default:
      return "source-over";
  }
}

function drawImageFitted(
  ctx: CanvasRenderingContext2D,
  img: HTMLImageElement,
  layer: CanvasLayer,
  offsetX: number,
  offsetY: number
) {
  const dx = layer.x + offsetX;
  const dy = layer.y + offsetY;
  const dw = Math.max(1, layer.width);
  const dh = Math.max(1, layer.height);
  if (layer.fit === "free") {
    ctx.drawImage(img, dx, dy, dw, dh);
    return;
  }
  const srcRatio = img.naturalWidth / Math.max(1, img.naturalHeight);
  const dstRatio = dw / dh;
  if (layer.fit === "cover") {
    let sx = 0;
    let sy = 0;
    let sw = img.naturalWidth;
    let sh = img.naturalHeight;
    if (srcRatio > dstRatio) {
      sw = img.naturalHeight * dstRatio;
      sx = (img.naturalWidth - sw) / 2;
    } else {
      sh = img.naturalWidth / dstRatio;
      sy = (img.naturalHeight - sh) / 2;
    }
    ctx.drawImage(img, sx, sy, sw, sh, dx, dy, dw, dh);
  } else {
    let rw = dw;
    let rh = dh;
    if (srcRatio > dstRatio) {
      rh = dw / srcRatio;
    } else {
      rw = dh * srcRatio;
    }
    ctx.drawImage(img, dx + (dw - rw) / 2, dy + (dh - rh) / 2, rw, rh);
  }
}

function drawAnnotation(
  ctx: CanvasRenderingContext2D,
  layer: CanvasLayer,
  offsetX: number,
  offsetY: number
) {
  const x = layer.x + offsetX;
  const y = layer.y + offsetY;
  const w = Math.max(80, layer.width);
  const h = Math.max(36, layer.height);
  const kind: CanvasAnnotationKind = layer.annotationKind ?? "note";
  ctx.save();
  ctx.beginPath();
  if (kind === "speech") {
    ctx.fillStyle = "rgba(255,255,255,0.94)";
    ctx.strokeStyle = "#16161a";
    ctx.lineWidth = 2;
    ctx.roundRect(x, y, w, h, 14);
    ctx.fill();
    ctx.stroke();
  } else if (kind === "caption") {
    ctx.fillStyle = "rgba(11,11,15,0.82)";
    ctx.roundRect(x, y, w, h, 6);
    ctx.fill();
  } else {
    ctx.fillStyle = "rgba(217,119,6,0.16)";
    ctx.strokeStyle = "rgba(217,119,6,0.75)";
    ctx.lineWidth = 2;
    ctx.roundRect(x, y, w, h, 8);
    ctx.fill();
    ctx.stroke();
  }
  const fontSize = Math.max(12, layer.fontSize ?? 20);
  ctx.font = `600 ${fontSize}px system-ui, -apple-system, sans-serif`;
  ctx.fillStyle = kind === "speech" ? "#16161a" : layer.color ?? "#f4f1ea";
  ctx.textBaseline = "middle";
  const text = (layer.text ?? "").trim() || "Note";
  ctx.fillText(text, x + 12, y + h / 2, w - 24);
  ctx.restore();
}

export function renderFlattenedComposite(
  doc: CanvasStudioDocument,
  loadedImages: Map<string, HTMLImageElement>,
  includeAnnotations: boolean
): string {
  const geo = computeOutpaintGeometry(doc.width, doc.height, doc.outpaintPadding);
  const off = document.createElement("canvas");
  off.width = geo.totalWidth;
  off.height = geo.totalHeight;
  const ctx = off.getContext("2d");
  if (!ctx) return "";

  ctx.fillStyle = doc.background || "#141418";
  ctx.fillRect(0, 0, off.width, off.height);

  for (const layer of doc.layers) {
    if (!layer.visible || layer.kind === "mask") continue;
    if (layer.kind === "annotation" && !includeAnnotations) continue;
    ctx.save();
    ctx.globalAlpha = Math.max(0, Math.min(1, layer.opacity));
    ctx.globalCompositeOperation = blendToComposite(layer.blendMode);
    if (layer.kind === "annotation") {
      drawAnnotation(ctx, layer, geo.offsetX, geo.offsetY);
    } else {
      const img = loadedImages.get(layer.id);
      if (img) drawImageFitted(ctx, img, layer, geo.offsetX, geo.offsetY);
    }
    ctx.restore();
  }

  const dataUrl = off.toDataURL("image/png");
  // Release GPU/CPU backing store immediately to keep memory minimal.
  off.width = 0;
  off.height = 0;
  return dataUrl;
}

export function renderCombinedBinaryMask(
  doc: CanvasStudioDocument,
  loadedImages: Map<string, HTMLImageElement>,
  liveMaskCanvas: HTMLCanvasElement | null,
  activeMaskLayerId: string | null,
  includeOutpaintBorder: boolean
): { dataUrl: string; hasMaskPixels: boolean } {
  const geo = computeOutpaintGeometry(doc.width, doc.height, doc.outpaintPadding);
  const off = document.createElement("canvas");
  off.width = geo.totalWidth;
  off.height = geo.totalHeight;
  const ctx = off.getContext("2d");
  if (!ctx) return { dataUrl: "", hasMaskPixels: false };

  ctx.fillStyle = "#000000";
  ctx.fillRect(0, 0, off.width, off.height);

  let hasMaskPixels = false;
  if (includeOutpaintBorder && geo.hasExpansion) {
    ctx.fillStyle = "#ffffff";
    if (geo.offsetY > 0) ctx.fillRect(0, 0, geo.totalWidth, geo.offsetY);
    if (geo.offsetX > 0) ctx.fillRect(0, 0, geo.offsetX, geo.totalHeight);
    const rightStart = geo.offsetX + doc.width;
    if (rightStart < geo.totalWidth) ctx.fillRect(rightStart, 0, geo.totalWidth - rightStart, geo.totalHeight);
    const bottomStart = geo.offsetY + doc.height;
    if (bottomStart < geo.totalHeight) ctx.fillRect(0, bottomStart, geo.totalWidth, geo.totalHeight - bottomStart);
    hasMaskPixels = true;
  }

  const temp = document.createElement("canvas");
  temp.width = doc.width;
  temp.height = doc.height;
  const tctx = temp.getContext("2d");
  if (tctx) {
    for (const layer of doc.layers) {
      if (!layer.visible || layer.kind !== "mask") continue;
      if (layer.id === activeMaskLayerId && liveMaskCanvas) {
        tctx.drawImage(liveMaskCanvas, 0, 0, doc.width, doc.height);
      } else {
        const img = loadedImages.get(layer.id);
        if (img) tctx.drawImage(img, 0, 0, doc.width, doc.height);
      }
    }
    const imgData = tctx.getImageData(0, 0, doc.width, doc.height);
    const d = imgData.data;
    for (let i = 0; i < d.length; i += 4) {
      const alpha = d[i + 3] ?? 0;
      const lum = Math.max(d[i] ?? 0, d[i + 1] ?? 0, d[i + 2] ?? 0);
      if (alpha > 20 && lum > 20) {
        hasMaskPixels = true;
        d[i] = 255;
        d[i + 1] = 255;
        d[i + 2] = 255;
        d[i + 3] = 255;
      } else {
        d[i] = 0;
        d[i + 1] = 0;
        d[i + 2] = 0;
        d[i + 3] = 0;
      }
    }
    tctx.putImageData(imgData, 0, 0);
    ctx.drawImage(temp, geo.offsetX, geo.offsetY);
  }

  const dataUrl = off.toDataURL("image/png");
  temp.width = 0;
  temp.height = 0;
  off.width = 0;
  off.height = 0;
  return { dataUrl, hasMaskPixels };
}

export const CanvasStudioWorkspace: React.FC<CanvasStudioWorkspaceProps> = ({
  stories,
  images,
  activeProjectId,
  pendingImages,
  onConsumePendingImages,
  onSendToCreate,
  onToast,
}) => {
  const [docs, setDocs] = useState<CanvasStudioDocument[]>([]);
  const [loadingDocs, setLoadingDocs] = useState(true);
  const [history, setHistory] = useState<CanvasHistoryState>(() =>
    createHistoryState(createBlankCanvasDocument({ projectId: activeProjectId }))
  );
  const [selectedLayerId, setSelectedLayerId] = useState<string | null>(null);
  const [tool, setTool] = useState<StudioTool>("select");
  const [inspectorTab, setInspectorTab] = useState<InspectorTab>("layers");
  const [brushSize, setBrushSize] = useState(36);
  const [zoom, setZoom] = useState(1);
  const [pan, setPan] = useState({ x: 0, y: 0 });
  const [saving, setSaving] = useState(false);
  const [dirty, setDirty] = useState(false);
  const [exporting, setExporting] = useState<"png" | "pdf" | "handoff" | null>(null);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [libraryPickerOpen, setLibraryPickerOpen] = useState(false);
  const [pickerKind, setPickerKind] = useState<"image" | "reference">("image");
  const [pickerSearch, setPickerSearch] = useState("");
  const [newDocOpen, setNewDocOpen] = useState(false);
  const [newDocName, setNewDocName] = useState("Untitled Canvas");
  const [newDocWidth, setNewDocWidth] = useState("1024");
  const [newDocHeight, setNewDocHeight] = useState("1024");

  const doc = history.present;
  const geo = useMemo(
    () => computeOutpaintGeometry(doc.width, doc.height, doc.outpaintPadding),
    [doc.width, doc.height, doc.outpaintPadding]
  );
  const selectedLayer = useMemo(
    () => doc.layers.find((l) => l.id === selectedLayerId) ?? null,
    [doc.layers, selectedLayerId]
  );

  const stageCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const maskCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const loadedImagesRef = useRef<Map<string, HTMLImageElement>>(new Map());
  const [imagesVersion, setImagesVersion] = useState(0);
  const dragStateRef = useRef<{
    kind: "pan" | "layer" | "paint";
    startX: number;
    startY: number;
    origX: number;
    origY: number;
    layerId?: string;
    moved?: boolean;
  } | null>(null);
  const saveTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const activeMaskLayer = useMemo(() => {
    if (selectedLayer?.kind === "mask") return selectedLayer;
    return doc.layers.find((l) => l.kind === "mask") ?? null;
  }, [selectedLayer, doc.layers]);

  const commitDoc = useCallback((nextDoc: CanvasStudioDocument, label: string) => {
    setHistory((prev) => pushHistory(prev, nextDoc, label));
    setDirty(true);
  }, []);

  const persistDocument = useCallback(
    async (targetDoc: CanvasStudioDocument, silent = true): Promise<CanvasStudioDocument> => {
      setSaving(true);
      try {
        const saved = await window.kirea.saveCanvasDocument(targetDoc);
        setDocs((prev) => {
          const filtered = prev.filter((d) => d.id !== saved.id);
          return [saved, ...filtered];
        });
        setDirty(false);
        return saved;
      } catch (err) {
        if (!silent) {
          onToast(err instanceof Error ? err.message : "Could not save canvas.", "error");
        }
        throw err;
      } finally {
        setSaving(false);
      }
    },
    [onToast]
  );

  // Initial load from Rust canvas-studio store
  useEffect(() => {
    let active = true;
    setLoadingDocs(true);
    window.kirea
      .listCanvasDocuments()
      .then((list) => {
        if (!active) return;
        setDocs(list);
        if (list.length > 0 && !pendingImages?.length) {
          const first = list[0]!;
          setHistory(createHistoryState(first));
          setSelectedLayerId(first.layers[first.layers.length - 1]?.id ?? null);
        }
      })
      .catch((err: unknown) => {
        if (active) {
          onToast(err instanceof Error ? err.message : "Could not load canvas documents.", "error");
        }
      })
      .finally(() => {
        if (active) setLoadingDocs(false);
      });
    return () => {
      active = false;
      loadedImagesRef.current.clear();
    };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  // Handle incoming images handed off from Library / Preview / Storyboard
  useEffect(() => {
    if (!pendingImages || pendingImages.length === 0) return;
    const created = createDocumentFromImages(pendingImages, {
      projectId: activeProjectId,
    });
    setHistory(createHistoryState(created));
    setSelectedLayerId(created.layers[created.layers.length - 1]?.id ?? null);
    setDirty(true);
    setPan({ x: 0, y: 0 });
    setZoom(1);
    onConsumePendingImages();
    void persistDocument(created, true).catch(() => undefined);
    onToast(`Opened ${pendingImages.length} image${pendingImages.length === 1 ? "" : "s"} in Canvas Studio.`);
  }, [pendingImages, activeProjectId, onConsumePendingImages, persistDocument, onToast]);

  // Debounced autosave
  useEffect(() => {
    if (!dirty || loadingDocs) return;
    if (saveTimerRef.current) clearTimeout(saveTimerRef.current);
    saveTimerRef.current = setTimeout(() => {
      void persistDocument(history.present, true).catch(() => undefined);
    }, 500);
    return () => {
      if (saveTimerRef.current) clearTimeout(saveTimerRef.current);
    };
  }, [dirty, history.present, loadingDocs, persistDocument]);

  // Load image elements for current document layers and release stale refs
  useEffect(() => {
    let cancelled = false;
    const activeIds = new Set(doc.layers.map((l) => l.id));
    for (const key of Array.from(loadedImagesRef.current.keys())) {
      if (!activeIds.has(key)) loadedImagesRef.current.delete(key);
    }

    const tasks = doc.layers
      .filter((l) => l.kind !== "annotation")
      .map(async (layer) => {
        const src = layerMediaSrc(layer);
        if (!src) return;
        const existing = loadedImagesRef.current.get(layer.id);
        if (existing && existing.dataset.kireaSrc === src) return;
        try {
          const img = await loadHtmlImage(src);
          img.dataset.kireaSrc = src;
          if (!cancelled) {
            loadedImagesRef.current.set(layer.id, img);
            setImagesVersion((v) => v + 1);
          }
        } catch {
          // Ignore missing files silently in preview render
        }
      });

    void Promise.all(tasks);
    return () => {
      cancelled = true;
    };
  }, [doc.layers]);

  // Sync offscreen mask canvas whenever active mask layer or doc dims change
  useEffect(() => {
    const maskCanvas = maskCanvasRef.current;
    if (!maskCanvas) return;
    if (maskCanvas.width !== doc.width || maskCanvas.height !== doc.height) {
      maskCanvas.width = doc.width;
      maskCanvas.height = doc.height;
    }
    const ctx = maskCanvas.getContext("2d");
    if (!ctx) return;
    ctx.clearRect(0, 0, doc.width, doc.height);
    if (!activeMaskLayer) return;
    const src = layerMediaSrc(activeMaskLayer);
    if (!src) return;
    const cached = loadedImagesRef.current.get(activeMaskLayer.id);
    if (cached && cached.dataset.kireaSrc === src) {
      ctx.drawImage(cached, 0, 0, doc.width, doc.height);
    } else {
      void loadHtmlImage(src)
        .then((img) => {
          img.dataset.kireaSrc = src;
          loadedImagesRef.current.set(activeMaskLayer.id, img);
          ctx.clearRect(0, 0, doc.width, doc.height);
          ctx.drawImage(img, 0, 0, doc.width, doc.height);
          setImagesVersion((v) => v + 1);
        })
        .catch(() => undefined);
    }
  }, [activeMaskLayer?.id, doc.width, doc.height, imagesVersion]); // eslint-disable-line react-hooks/exhaustive-deps

  // Repaint main preview stage canvas
  const repaintStage = useCallback(() => {
    const canvas = stageCanvasRef.current;
    if (!canvas) return;
    if (canvas.width !== geo.totalWidth || canvas.height !== geo.totalHeight) {
      canvas.width = geo.totalWidth;
      canvas.height = geo.totalHeight;
    }
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.clearRect(0, 0, canvas.width, canvas.height);

    // Subtle transparency / outpaint margin backdrop
    ctx.fillStyle = "#18181f";
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    if (geo.hasExpansion) {
      ctx.strokeStyle = "rgba(217,119,6,0.65)";
      ctx.setLineDash([8, 6]);
      ctx.lineWidth = 2;
      ctx.strokeRect(1, 1, canvas.width - 2, canvas.height - 2);
      ctx.setLineDash([]);
    }

    // Core canvas surface
    ctx.fillStyle = doc.background || "#141418";
    ctx.fillRect(geo.offsetX, geo.offsetY, doc.width, doc.height);

    for (const layer of doc.layers) {
      if (!layer.visible) continue;
      ctx.save();
      ctx.globalAlpha = Math.max(0, Math.min(1, layer.opacity));
      ctx.globalCompositeOperation = blendToComposite(layer.blendMode);
      if (layer.kind === "annotation") {
        drawAnnotation(ctx, layer, geo.offsetX, geo.offsetY);
      } else if (layer.kind === "mask") {
        const mc = maskCanvasRef.current;
        if (mc && activeMaskLayer?.id === layer.id) {
          ctx.drawImage(mc, geo.offsetX, geo.offsetY, doc.width, doc.height);
        } else {
          const img = loadedImagesRef.current.get(layer.id);
          if (img) ctx.drawImage(img, geo.offsetX, geo.offsetY, doc.width, doc.height);
        }
      } else {
        const img = loadedImagesRef.current.get(layer.id);
        if (img) drawImageFitted(ctx, img, layer, geo.offsetX, geo.offsetY);
      }
      ctx.restore();
    }

    if (selectedLayer && selectedLayer.kind !== "mask" && tool === "select") {
      ctx.save();
      ctx.strokeStyle = "#e07a5f";
      ctx.lineWidth = Math.max(2, geo.totalWidth / 400);
      ctx.setLineDash([6, 4]);
      ctx.strokeRect(
        selectedLayer.x + geo.offsetX,
        selectedLayer.y + geo.offsetY,
        selectedLayer.width,
        selectedLayer.height
      );
      ctx.restore();
    }
  }, [doc, geo, selectedLayer, tool, activeMaskLayer?.id]);

  useEffect(() => {
    repaintStage();
  }, [repaintStage, imagesVersion]);

  // Keyboard Undo / Redo shortcuts
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const tag = target?.tagName?.toLowerCase();
      if (tag === "input" || tag === "textarea" || target?.isContentEditable) return;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z" && !e.shiftKey) {
        e.preventDefault();
        setHistory((prev) => undoHistory(prev));
        setDirty(true);
      } else if (
        (e.ctrlKey || e.metaKey) &&
        (e.key.toLowerCase() === "y" || (e.key.toLowerCase() === "z" && e.shiftKey))
      ) {
        e.preventDefault();
        setHistory((prev) => redoHistory(prev));
        setDirty(true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const ensureMaskLayer = useCallback((): CanvasLayer => {
    if (activeMaskLayer) return activeMaskLayer;
    const created = createDefaultMaskLayer(doc.width, doc.height);
    const next = addLayer(doc, created);
    commitDoc(next, "Add mask layer");
    setSelectedLayerId(created.id);
    return created;
  }, [activeMaskLayer, doc, commitDoc]);

  const toCanvasCoords = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const canvas = stageCanvasRef.current;
    if (!canvas) return { x: 0, y: 0 };
    const rect = canvas.getBoundingClientRect();
    const scaleX = canvas.width / Math.max(1, rect.width);
    const scaleY = canvas.height / Math.max(1, rect.height);
    return {
      x: (e.clientX - rect.left) * scaleX - geo.offsetX,
      y: (e.clientY - rect.top) * scaleY - geo.offsetY,
    };
  };

  const paintDot = (x: number, y: number, mode: "brush" | "eraser") => {
    const mc = maskCanvasRef.current;
    if (!mc) return;
    const ctx = mc.getContext("2d");
    if (!ctx) return;
    ctx.save();
    ctx.globalCompositeOperation = mode === "eraser" ? "destination-out" : "source-over";
    ctx.fillStyle = "rgba(224, 90, 71, 0.85)";
    ctx.beginPath();
    ctx.arc(x, y, brushSize / 2, 0, Math.PI * 2);
    ctx.fill();
    ctx.restore();
    repaintStage();
  };

  const handlePointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (e.button === 1 || (e.button === 0 && e.altKey)) {
      dragStateRef.current = {
        kind: "pan",
        startX: e.clientX - pan.x,
        startY: e.clientY - pan.y,
        origX: 0,
        origY: 0,
      };
      e.currentTarget.setPointerCapture(e.pointerId);
      return;
    }
    if (e.button !== 0) return;

    if (tool === "brush" || tool === "eraser") {
      const maskLayer = ensureMaskLayer();
      if (maskLayer.locked) {
        onToast("Unlock the mask layer before painting.", "error");
        return;
      }
      const pt = toCanvasCoords(e);
      dragStateRef.current = {
        kind: "paint",
        startX: pt.x,
        startY: pt.y,
        origX: 0,
        origY: 0,
        layerId: maskLayer.id,
      };
      paintDot(pt.x, pt.y, tool);
      e.currentTarget.setPointerCapture(e.pointerId);
      return;
    }

    if (tool === "select" && selectedLayer && !selectedLayer.locked && selectedLayer.kind !== "mask") {
      const pt = toCanvasCoords(e);
      dragStateRef.current = {
        kind: "layer",
        startX: pt.x,
        startY: pt.y,
        origX: selectedLayer.x,
        origY: selectedLayer.y,
        layerId: selectedLayer.id,
        moved: false,
      };
      e.currentTarget.setPointerCapture(e.pointerId);
    }
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const drag = dragStateRef.current;
    if (!drag) return;
    if (drag.kind === "pan") {
      setPan({ x: e.clientX - drag.startX, y: e.clientY - drag.startY });
      return;
    }
    if (drag.kind === "paint" && (tool === "brush" || tool === "eraser")) {
      const pt = toCanvasCoords(e);
      paintDot(pt.x, pt.y, tool);
      return;
    }
    if (drag.kind === "layer" && drag.layerId) {
      const pt = toCanvasCoords(e);
      const dx = Math.round(pt.x - drag.startX);
      const dy = Math.round(pt.y - drag.startY);
      if (dx !== 0 || dy !== 0) {
        drag.moved = true;
        setHistory((prev) => ({
          ...prev,
          present: updateLayer(prev.present, drag.layerId!, {
            x: drag.origX + dx,
            y: drag.origY + dy,
          }),
        }));
      }
    }
  };

  const handlePointerUp = () => {
    const drag = dragStateRef.current;
    dragStateRef.current = null;
    if (!drag) return;
    if (drag.kind === "paint" && drag.layerId && maskCanvasRef.current) {
      const dataUrl = maskCanvasRef.current.toDataURL("image/png");
      const next = updateLayer(doc, drag.layerId, { maskDataUrl: dataUrl });
      commitDoc(next, tool === "eraser" ? "Erase mask stroke" : "Paint mask stroke");
    } else if (drag.kind === "layer" && drag.moved) {
      setDirty(true);
    }
  };

  const handleInvertMask = () => {
    const maskLayer = ensureMaskLayer();
    const mc = maskCanvasRef.current;
    if (!mc) return;
    const ctx = mc.getContext("2d");
    if (!ctx) return;
    const data = ctx.getImageData(0, 0, mc.width, mc.height);
    const px = data.data;
    for (let i = 0; i < px.length; i += 4) {
      const painted = (px[i + 3] ?? 0) > 20;
      if (painted) {
        px[i] = 0;
        px[i + 1] = 0;
        px[i + 2] = 0;
        px[i + 3] = 0;
      } else {
        px[i] = 224;
        px[i + 1] = 90;
        px[i + 2] = 71;
        px[i + 3] = 216;
      }
    }
    ctx.putImageData(data, 0, 0);
    commitDoc(
      updateLayer(doc, maskLayer.id, { maskDataUrl: mc.toDataURL("image/png") }),
      "Invert mask"
    );
  };

  const handleClearMask = () => {
    if (!activeMaskLayer || !maskCanvasRef.current) return;
    const ctx = maskCanvasRef.current.getContext("2d");
    ctx?.clearRect(0, 0, maskCanvasRef.current.width, maskCanvasRef.current.height);
    commitDoc(
      updateLayer(doc, activeMaskLayer.id, { maskDataUrl: null, maskFilePath: null }),
      "Clear mask"
    );
  };

  const handleAddFromLibrary = (img: GeneratedImageRecord) => {
    const scale = pickerKind === "reference" ? 0.5 : 1;
    const lw = Math.round(doc.width * scale);
    const lh = Math.round(doc.height * scale);
    const layer: CanvasLayer = {
      id: `lyr_${Date.now().toString(36)}`,
      kind: pickerKind,
      name: img.fileName.replace(/\.[^.]+$/, ""),
      visible: true,
      locked: false,
      opacity: pickerKind === "reference" ? 0.85 : 1,
      blendMode: "normal",
      fit: pickerKind === "reference" ? "contain" : "cover",
      x: pickerKind === "reference" ? Math.round((doc.width - lw) / 2) : 0,
      y: pickerKind === "reference" ? Math.round((doc.height - lh) / 2) : 0,
      width: lw,
      height: lh,
      imagePath: img.filePath,
      imageId: img.id,
    };
    commitDoc(addLayer(doc, layer), `Add ${pickerKind} layer`);
    setSelectedLayerId(layer.id);
    setLibraryPickerOpen(false);
  };

  const handleImportNativeImage = async (kind: "image" | "reference") => {
    try {
      const picked = await window.kirea.pickImage();
      if (!picked) return;
      const baseName = picked.split(/[/\\]/).pop()?.replace(/\.[^.]+$/, "") || "Imported";
      const layer: CanvasLayer = {
        id: `lyr_${Date.now().toString(36)}`,
        kind,
        name: baseName,
        visible: true,
        locked: false,
        opacity: kind === "reference" ? 0.85 : 1,
        blendMode: "normal",
        fit: "contain",
        x: 0,
        y: 0,
        width: kind === "reference" ? Math.round(doc.width * 0.5) : doc.width,
        height: kind === "reference" ? Math.round(doc.height * 0.5) : doc.height,
        imagePath: picked,
        imageId: null,
      };
      commitDoc(addLayer(doc, layer), `Import ${kind}`);
      setSelectedLayerId(layer.id);
    } catch (err) {
      onToast(err instanceof Error ? err.message : "Could not import image.", "error");
    }
  };

  const handleAdjustOutpaint = (side: keyof CanvasOutpaintPadding, delta: number) => {
    const nextVal = Math.max(0, Math.min(512, (doc.outpaintPadding[side] || 0) + delta));
    commitDoc(
      {
        ...doc,
        outpaintPadding: { ...doc.outpaintPadding, [side]: nextVal },
      },
      `Outpaint ${side} ${delta >= 0 ? "+" : ""}${delta}`
    );
  };

  const handleExport = async (kind: "png" | "pdf") => {
    if (doc.layers.length === 0) {
      onToast("Add at least one layer before exporting.", "error");
      return;
    }
    setExporting(kind);
    try {
      const pngDataUrl = renderFlattenedComposite(doc, loadedImagesRef.current, true);
      const safeName = doc.name.replace(/[^a-zA-Z0-9_-]+/g, "_").slice(0, 60) || "canvas";
      const result =
        kind === "png"
          ? await window.kirea.exportCanvasStudioPng(pngDataUrl, `${safeName}.png`)
          : await window.kirea.exportCanvasStudioPdf(
              pngDataUrl,
              doc.name,
              geo.totalWidth,
              geo.totalHeight,
              `${safeName}.pdf`
            );
      if (result) onToast(`Exported ${kind.toUpperCase()} to ${result}`);
      else onToast("Export cancelled.");
    } catch (err) {
      onToast(err instanceof Error ? err.message : `Could not export ${kind.toUpperCase()}.`, "error");
    } finally {
      setExporting(null);
    }
  };

  const handleSendToCreate = async (mode: "inpaint" | "outpaint" | "edit") => {
    if (doc.layers.length === 0) {
      onToast("Add a layer to compose before sending to Create.", "error");
      return;
    }
    setExporting("handoff");
    try {
      await persistDocument(doc, true).catch(() => undefined);
      const compUrl = renderFlattenedComposite(doc, loadedImagesRef.current, false);
      const maskResult =
        mode === "inpaint" || mode === "outpaint"
          ? renderCombinedBinaryMask(
              doc,
              loadedImagesRef.current,
              maskCanvasRef.current,
              activeMaskLayer?.id ?? null,
              mode === "outpaint"
            )
          : { dataUrl: "", hasMaskPixels: false };
      const handoff = await window.kirea.prepareCanvasHandoff(
        compUrl,
        maskResult.hasMaskPixels ? maskResult.dataUrl : null,
        doc.id
      );
      onSendToCreate({
        imagePath: handoff.inputImagePath || handoff.imagePath,
        maskDataUrl: maskResult.hasMaskPixels ? maskResult.dataUrl : null,
        outpaintPadding: mode === "outpaint" ? { ...doc.outpaintPadding } : undefined,
        mode,
        projectId: doc.projectId ?? null,
      });
    } catch (err) {
      onToast(err instanceof Error ? err.message : "Canvas handoff failed.", "error");
    } finally {
      setExporting(null);
    }
  };

  const handleCreateNewDoc = () => {
    const w = Math.max(64, Math.min(8192, Number(newDocWidth) || 1024));
    const h = Math.max(64, Math.min(8192, Number(newDocHeight) || 1024));
    const next = createBlankCanvasDocument({
      name: newDocName.trim() || "Untitled Canvas",
      width: w,
      height: h,
      projectId: activeProjectId,
    });
    setHistory(createHistoryState(next));
    setSelectedLayerId(null);
    setDirty(true);
    setNewDocOpen(false);
    void persistDocument(next, true).catch(() => undefined);
  };

  const handleDeleteCurrentDoc = async () => {
    try {
      await window.kirea.deleteCanvasDocument(doc.id);
      const remaining = docs.filter((d) => d.id !== doc.id);
      setDocs(remaining);
      const fallback = remaining[0] ?? createBlankCanvasDocument({ projectId: activeProjectId });
      setHistory(createHistoryState(fallback));
      setSelectedLayerId(fallback.layers[fallback.layers.length - 1]?.id ?? null);
      setDirty(false);
      setDeleteOpen(false);
      onToast("Deleted canvas document.");
    } catch (err) {
      onToast(err instanceof Error ? err.message : "Could not delete canvas.", "error");
    }
  };

  const filteredPickerImages = useMemo(() => {
    const q = pickerSearch.trim().toLowerCase();
    return images
      .filter((img) => {
        if (!q) return true;
        return (
          img.prompt.toLowerCase().includes(q) ||
          img.fileName.toLowerCase().includes(q) ||
          img.checkpoint.toLowerCase().includes(q)
        );
      })
      .slice(0, 60);
  }, [images, pickerSearch]);

  // Single-key tool shortcuts (V/B/E/O) + Ctrl+S save for Canvas Studio.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (document.querySelector('[role="dialog"]')) return;
      const target = event.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable)
      ) {
        return;
      }
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
        event.preventDefault();
        void persistDocument(doc, false)
          .then(() => onToast("Canvas saved."))
          .catch(() => undefined);
        return;
      }
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      switch (event.key.toLowerCase()) {
        case "v":
          setTool("select");
          break;
        case "b":
          setTool("brush");
          break;
        case "e":
          setTool("eraser");
          break;
        case "o":
          setTool("outpaint");
          break;
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [doc, onToast, persistDocument]);

  const orderedLayersForDisplay = useMemo(
    () => [...doc.layers].reverse(),
    [doc.layers]
  );

  return (
    <div className="space-y-2.5">
      {/* Offscreen live mask canvas */}
      <canvas ref={maskCanvasRef} className="hidden" aria-hidden="true" />

      {/* Top Studio Bar */}
      <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-border bg-surface px-3 py-2">
        <div className="flex flex-wrap items-center gap-2 min-w-0">
          <Select
            aria-label="Active canvas document"
            value={docs.some((d) => d.id === doc.id) ? doc.id : ""}
            onChange={(e) => {
              const target = docs.find((d) => d.id === e.target.value);
              if (target) {
                setHistory(createHistoryState(target));
                setSelectedLayerId(target.layers[target.layers.length - 1]?.id ?? null);
                setDirty(false);
                setPan({ x: 0, y: 0 });
                setZoom(1);
              }
            }}
            className="h-8 w-48 text-xs"
          >
            {!docs.some((d) => d.id === doc.id) && (
              <option value="">{doc.name} (unsaved)</option>
            )}
            {docs.map((item) => (
              <option key={item.id} value={item.id}>
                {item.name} ({item.layers.length})
              </option>
            ))}
          </Select>
          <Button size="sm" variant="secondary" onClick={() => setNewDocOpen(true)}>
            <Plus className="h-3.5 w-3.5" />
            New
          </Button>
          <Button
            size="sm"
            variant="ghost"
            title="Save canvas now"
            loading={saving}
            onClick={() =>
              void persistDocument(doc, false)
                .then(() => onToast("Canvas saved."))
                .catch(() => undefined)
            }
          >
            <Save className="h-3.5 w-3.5" />
            {dirty ? "Save*" : "Saved"}
          </Button>
          {docs.some((d) => d.id === doc.id) && (
            <Button
              size="sm"
              variant="ghost"
              aria-label="Delete canvas document"
              onClick={() => setDeleteOpen(true)}
            >
              <Trash2 className="h-3.5 w-3.5 text-fg-muted hover:text-danger" />
            </Button>
          )}
          <div className="h-4 w-px bg-border mx-0.5 hidden sm:block" />
          <Select
            aria-label="Link canvas to project"
            value={doc.projectId ?? ""}
            onChange={(e) =>
              commitDoc({ ...doc, projectId: e.target.value || null }, "Link project")
            }
            className="h-8 w-36 text-xs"
          >
            <option value="">No project</option>
            {stories.map((s) => (
              <option key={s.id} value={s.id}>
                {s.title}
              </option>
            ))}
          </Select>
          <Badge tone="neutral">
            <span className="font-mono tabular-nums text-[10px]">
              {geo.totalWidth}×{geo.totalHeight}
              {geo.hasExpansion ? " (exp)" : ""}
            </span>
          </Badge>
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          <Button
            size="sm"
            variant="ghost"
            disabled={history.past.length === 0}
            title="Undo (Ctrl+Z)"
            aria-label="Undo"
            onClick={() => {
              setHistory((prev) => undoHistory(prev));
              setDirty(true);
            }}
          >
            <Undo2 className="h-3.5 w-3.5" />
          </Button>
          <Button
            size="sm"
            variant="ghost"
            disabled={history.future.length === 0}
            title="Redo (Ctrl+Y)"
            aria-label="Redo"
            onClick={() => {
              setHistory((prev) => redoHistory(prev));
              setDirty(true);
            }}
          >
            <Redo2 className="h-3.5 w-3.5" />
          </Button>
          <div className="h-4 w-px bg-border mx-0.5" />
          <Button
            size="sm"
            variant="secondary"
            loading={exporting === "png"}
            disabled={Boolean(exporting)}
            onClick={() => void handleExport("png")}
          >
            <Download className="h-3.5 w-3.5" />
            PNG
          </Button>
          <Button
            size="sm"
            variant="secondary"
            loading={exporting === "pdf"}
            disabled={Boolean(exporting)}
            onClick={() => void handleExport("pdf")}
          >
            <FileText className="h-3.5 w-3.5" />
            PDF
          </Button>
          <Button
            size="sm"
            variant="primary"
            loading={exporting === "handoff"}
            disabled={Boolean(exporting)}
            onClick={() =>
              void handleSendToCreate(
                geo.hasExpansion
                  ? "outpaint"
                  : activeMaskLayer
                    ? "inpaint"
                    : "edit"
              )
            }
          >
            <Wand2 className="h-3.5 w-3.5" />
            {geo.hasExpansion
              ? "Outpaint in Create"
              : activeMaskLayer
                ? "Inpaint in Create"
                : "Send to Create"}
          </Button>
        </div>
      </div>

      {/* Tool Strip */}
      <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-surface px-2.5 py-1.5">
        <div className="flex flex-wrap items-center gap-1">
          {(
            [
              { id: "select", label: "Move", icon: MousePointer2 },
              { id: "brush", label: "Mask Brush", icon: Brush },
              { id: "eraser", label: "Eraser", icon: Eraser },
              { id: "outpaint", label: "Outpaint", icon: Expand },
            ] as const
          ).map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              type="button"
              aria-pressed={tool === id}
              onClick={() => {
                setTool(id);
                if (id === "outpaint") setInspectorTab("properties");
              }}
              className={`inline-flex items-center gap-1.5 rounded-md border px-2.5 py-1 text-xs font-medium transition-colors cursor-pointer ${
                tool === id
                  ? "border-terracotta/40 bg-accent-soft text-terracotta"
                  : "border-transparent text-fg-muted hover:bg-surface-subtle hover:text-fg"
              }`}
            >
              <Icon className="h-3.5 w-3.5" />
              {label}
            </button>
          ))}
          {(tool === "brush" || tool === "eraser") && (
            <div className="ml-2 flex items-center gap-2 text-[11px] text-fg-muted">
              <span>Size</span>
              <input
                type="range"
                min={6}
                max={140}
                value={brushSize}
                onChange={(e) => setBrushSize(Number(e.target.value))}
                className="w-24 accent-[#e07a5f]"
              />
              <span className="font-mono tabular-nums w-8">{brushSize}px</span>
            </div>
          )}
        </div>

        <div className="flex items-center gap-1">
          <Button
            size="sm"
            variant="ghost"
            aria-label="Zoom out"
            onClick={() => setZoom((z) => Math.max(0.25, Math.round((z - 0.15) * 100) / 100))}
          >
            <ZoomOut className="h-3.5 w-3.5" />
          </Button>
          <span className="font-mono text-[11px] text-fg-muted w-11 text-center tabular-nums">
            {Math.round(zoom * 100)}%
          </span>
          <Button
            size="sm"
            variant="ghost"
            aria-label="Zoom in"
            onClick={() => setZoom((z) => Math.min(4, Math.round((z + 0.15) * 100) / 100))}
          >
            <ZoomIn className="h-3.5 w-3.5" />
          </Button>
          <Button
            size="sm"
            variant="ghost"
            aria-label="Reset view"
            onClick={() => {
              setZoom(1);
              setPan({ x: 0, y: 0 });
            }}
          >
            <RotateCcw className="h-3.5 w-3.5" />
          </Button>
        </div>
      </div>

      {/* Main 2-Zone Stage + Dock */}
      <div className="grid gap-3 xl:grid-cols-[minmax(0,1fr)_20rem]">
        {/* Interactive Canvas Stage */}
        <div
          className="relative min-h-[520px] max-h-[72vh] overflow-hidden rounded-xl border border-border bg-[#0e0e13] flex items-center justify-center p-4 select-none"
          onWheel={(e) => {
            if (e.ctrlKey || e.metaKey) {
              e.preventDefault();
              setZoom((z) =>
                Math.min(4, Math.max(0.25, Math.round((z + (e.deltaY < 0 ? 0.1 : -0.1)) * 100) / 100))
              );
            }
          }}
        >
          {doc.layers.length === 0 ? (
            <div className="text-center space-y-3 max-w-sm">
              <div className="mx-auto w-11 h-11 rounded-xl border border-border bg-surface flex items-center justify-center text-fg-subtle">
                <Layers className="w-5 h-5" />
              </div>
              <div>
                <h3 className="text-sm font-semibold text-fg">Empty layered canvas</h3>
                <p className="mt-1 text-xs text-fg-muted">
                  Compose images, reference overlays, non-destructive masks, and annotations. Export PNG/PDF or hand off directly to Create Inpaint &amp; Outpaint.
                </p>
              </div>
              <div className="flex flex-wrap justify-center gap-2">
                <Button
                  size="sm"
                  variant="primary"
                  onClick={() => {
                    setPickerKind("image");
                    setLibraryPickerOpen(true);
                  }}
                >
                  <ImageIcon className="h-3.5 w-3.5" />
                  Add from Library
                </Button>
                <Button
                  size="sm"
                  variant="secondary"
                  onClick={() => void handleImportNativeImage("image")}
                >
                  <Upload className="h-3.5 w-3.5" />
                  Import File
                </Button>
              </div>
            </div>
          ) : (
            <div
              className="flex items-center justify-center w-full h-full"
              style={{
                transform: `translate(${pan.x}px, ${pan.y}px) scale(${zoom})`,
                transformOrigin: "center center",
              }}
            >
              <canvas
                ref={stageCanvasRef}
                onPointerDown={handlePointerDown}
                onPointerMove={handlePointerMove}
                onPointerUp={handlePointerUp}
                onPointerCancel={handlePointerUp}
                className={`max-w-full max-h-[66vh] shadow-2xl rounded-sm ${
                  tool === "brush" || tool === "eraser"
                    ? "cursor-crosshair"
                    : tool === "select"
                      ? "cursor-move"
                      : "cursor-default"
                }`}
              />
            </div>
          )}
        </div>

        {/* Right Atelier Inspector Dock */}
        <aside className="flex flex-col rounded-xl border border-border bg-surface overflow-hidden max-h-[72vh]">
          <div className="grid grid-cols-3 border-b border-border text-[11px] font-medium">
            {(
              [
                { id: "layers", label: "Layers", icon: Layers },
                { id: "properties", label: "Props", icon: Sliders },
                { id: "history", label: "History", icon: History },
              ] as const
            ).map(({ id, label, icon: Icon }) => (
              <button
                key={id}
                type="button"
                onClick={() => setInspectorTab(id)}
                className={`flex items-center justify-center gap-1 py-2 border-b-2 transition-colors cursor-pointer ${
                  inspectorTab === id
                    ? "border-terracotta text-fg bg-surface-subtle/50"
                    : "border-transparent text-fg-muted hover:text-fg"
                }`}
              >
                <Icon className="h-3 w-3" />
                {label}
              </button>
            ))}
          </div>

          <div className="flex-1 overflow-y-auto p-3 space-y-3">
            {inspectorTab === "layers" && (
              <>
                <div className="grid grid-cols-2 gap-1.5">
                  <Button
                    size="sm"
                    variant="secondary"
                    onClick={() => {
                      setPickerKind("image");
                      setLibraryPickerOpen(true);
                    }}
                  >
                    <ImageIcon className="h-3 w-3" />
                    Image
                  </Button>
                  <Button
                    size="sm"
                    variant="secondary"
                    onClick={() => {
                      setPickerKind("reference");
                      setLibraryPickerOpen(true);
                    }}
                  >
                    <Sparkles className="h-3 w-3" />
                    Reference
                  </Button>
                  <Button
                    size="sm"
                    variant="secondary"
                    onClick={() => {
                      const mask = ensureMaskLayer();
                      setSelectedLayerId(mask.id);
                      setTool("brush");
                    }}
                  >
                    <Brush className="h-3 w-3" />
                    Mask
                  </Button>
                  <Button
                    size="sm"
                    variant="secondary"
                    onClick={() => {
                      const note = createAnnotationLayer(doc.width, doc.height);
                      commitDoc(addLayer(doc, note), "Add annotation");
                      setSelectedLayerId(note.id);
                      setInspectorTab("properties");
                    }}
                  >
                    <Type className="h-3 w-3" />
                    Note
                  </Button>
                </div>

                <Button
                  size="sm"
                  variant="ghost"
                  className="w-full justify-center"
                  onClick={() => void handleImportNativeImage("image")}
                >
                  <Upload className="h-3 w-3" />
                  Import image file from disk
                </Button>

                <div className="space-y-1.5">
                  {orderedLayersForDisplay.map((layer) => {
                    const isSelected = layer.id === selectedLayerId;
                    const badge =
                      layer.kind === "reference"
                        ? "REF"
                        : layer.kind === "mask"
                          ? "MSK"
                          : layer.kind === "annotation"
                            ? "TXT"
                            : "IMG";
                    return (
                      <div
                        key={layer.id}
                        onClick={() => setSelectedLayerId(layer.id)}
                        className={`flex items-center gap-1.5 rounded-lg border px-2 py-1.5 cursor-pointer transition-colors ${
                          isSelected
                            ? "border-terracotta/45 bg-accent-soft"
                            : "border-border bg-bg hover:border-border-strong"
                        }`}
                      >
                        <button
                          type="button"
                          aria-label={layer.visible ? "Hide layer" : "Show layer"}
                          onClick={(e) => {
                            e.stopPropagation();
                            commitDoc(
                              updateLayer(doc, layer.id, { visible: !layer.visible }),
                              layer.visible ? "Hide layer" : "Show layer"
                            );
                          }}
                          className="text-fg-muted hover:text-fg p-0.5 cursor-pointer"
                        >
                          {layer.visible ? (
                            <Eye className="h-3.5 w-3.5" />
                          ) : (
                            <EyeOff className="h-3.5 w-3.5 opacity-50" />
                          )}
                        </button>
                        <span className="font-mono text-[9px] font-semibold px-1 py-0.5 rounded bg-surface-subtle text-fg-subtle">
                          {badge}
                        </span>
                        <span className="flex-1 min-w-0 truncate text-xs text-fg">
                          {layer.name}
                        </span>
                        <button
                          type="button"
                          aria-label={layer.locked ? "Unlock layer" : "Lock layer"}
                          onClick={(e) => {
                            e.stopPropagation();
                            commitDoc(
                              updateLayer(doc, layer.id, { locked: !layer.locked }),
                              layer.locked ? "Unlock layer" : "Lock layer"
                            );
                          }}
                          className="text-fg-subtle hover:text-fg p-0.5 cursor-pointer"
                        >
                          {layer.locked ? (
                            <Lock className="h-3 w-3 text-warning" />
                          ) : (
                            <Unlock className="h-3 w-3 opacity-60" />
                          )}
                        </button>
                      </div>
                    );
                  })}
                </div>

                {selectedLayer && (
                  <div className="flex items-center gap-1 pt-2 border-t border-border">
                    <Button
                      size="sm"
                      variant="ghost"
                      aria-label="Move layer up"
                      onClick={() =>
                        commitDoc(reorderLayer(doc, selectedLayer.id, 1), "Raise layer")
                      }
                    >
                      <ArrowUp className="h-3.5 w-3.5" />
                    </Button>
                    <Button
                      size="sm"
                      variant="ghost"
                      aria-label="Move layer down"
                      onClick={() =>
                        commitDoc(reorderLayer(doc, selectedLayer.id, -1), "Lower layer")
                      }
                    >
                      <ArrowDown className="h-3.5 w-3.5" />
                    </Button>
                    <Button
                      size="sm"
                      variant="ghost"
                      aria-label="Duplicate layer"
                      onClick={() =>
                        commitDoc(duplicateLayer(doc, selectedLayer.id), "Duplicate layer")
                      }
                    >
                      <Copy className="h-3.5 w-3.5" />
                    </Button>
                    <div className="flex-1" />
                    <Button
                      size="sm"
                      variant="ghost"
                      aria-label="Delete layer"
                      onClick={() => {
                        const next = removeLayer(doc, selectedLayer.id);
                        commitDoc(next, "Delete layer");
                        setSelectedLayerId(next.layers[next.layers.length - 1]?.id ?? null);
                      }}
                    >
                      <Trash2 className="h-3.5 w-3.5 text-danger" />
                    </Button>
                  </div>
                )}
              </>
            )}

            {inspectorTab === "properties" && (
              <div className="space-y-3">
                {selectedLayer ? (
                  <>
                    <div>
                      <label className="text-[11px] font-medium text-fg-muted">Name</label>
                      <Input
                        value={selectedLayer.name}
                        onChange={(e) =>
                          commitDoc(
                            updateLayer(doc, selectedLayer.id, { name: e.target.value }),
                            "Rename layer"
                          )
                        }
                        className="mt-1 h-8 text-xs"
                      />
                    </div>
                    <SliderField
                      label="Opacity"
                      value={Math.round(selectedLayer.opacity * 100)}
                      min={0}
                      max={100}
                      step={1}
                      suffix="%"
                      onChange={(val) =>
                        commitDoc(
                          updateLayer(doc, selectedLayer.id, { opacity: val / 100 }),
                          "Change opacity"
                        )
                      }
                    />
                    <div className="grid grid-cols-2 gap-2">
                      <div>
                        <label className="text-[11px] font-medium text-fg-muted">Blend</label>
                        <Select
                          value={selectedLayer.blendMode}
                          onChange={(e) =>
                            commitDoc(
                              updateLayer(doc, selectedLayer.id, {
                                blendMode: e.target.value as CanvasBlendMode,
                              }),
                              "Change blend mode"
                            )
                          }
                          className="mt-1 h-8 text-xs"
                        >
                          <option value="normal">Normal</option>
                          <option value="multiply">Multiply</option>
                          <option value="screen">Screen</option>
                          <option value="overlay">Overlay</option>
                        </Select>
                      </div>
                      {selectedLayer.kind !== "mask" && selectedLayer.kind !== "annotation" && (
                        <div>
                          <label className="text-[11px] font-medium text-fg-muted">Fit</label>
                          <Select
                            value={selectedLayer.fit}
                            onChange={(e) =>
                              commitDoc(
                                updateLayer(doc, selectedLayer.id, {
                                  fit: e.target.value as CanvasLayerFit,
                                }),
                                "Change layer fit"
                              )
                            }
                            className="mt-1 h-8 text-xs"
                          >
                            <option value="cover">Cover</option>
                            <option value="contain">Contain</option>
                            <option value="free">Stretch</option>
                          </Select>
                        </div>
                      )}
                    </div>

                    {selectedLayer.kind === "mask" && (
                      <div className="flex items-center gap-2 pt-1">
                        <Button size="sm" variant="secondary" onClick={handleInvertMask}>
                          Invert Mask
                        </Button>
                        <Button size="sm" variant="ghost" onClick={handleClearMask}>
                          Clear Mask
                        </Button>
                      </div>
                    )}

                    {selectedLayer.kind === "annotation" && (
                      <div className="space-y-2 pt-1">
                        <div>
                          <label className="text-[11px] font-medium text-fg-muted">Style</label>
                          <Select
                            value={selectedLayer.annotationKind ?? "note"}
                            onChange={(e) =>
                              commitDoc(
                                updateLayer(doc, selectedLayer.id, {
                                  annotationKind: e.target.value as CanvasAnnotationKind,
                                }),
                                "Change annotation style"
                              )
                            }
                            className="mt-1 h-8 text-xs"
                          >
                            <option value="note">Note box</option>
                            <option value="speech">Speech bubble</option>
                            <option value="caption">Caption bar</option>
                          </Select>
                        </div>
                        <div>
                          <label className="text-[11px] font-medium text-fg-muted">Text</label>
                          <Textarea
                            rows={2}
                            value={selectedLayer.text ?? ""}
                            onChange={(e) =>
                              commitDoc(
                                updateLayer(doc, selectedLayer.id, { text: e.target.value }),
                                "Edit annotation"
                              )
                            }
                            className="mt-1 text-xs"
                          />
                        </div>
                      </div>
                    )}
                  </>
                ) : (
                  <p className="text-xs text-fg-subtle">Select a layer to adjust properties.</p>
                )}

                <div className="pt-3 border-t border-border space-y-2">
                  <div className="flex items-center justify-between">
                    <span className="text-[11px] font-semibold uppercase tracking-wide text-fg-muted">
                      Outpaint Frame
                    </span>
                    {geo.hasExpansion && (
                      <Button
                        size="sm"
                        variant="ghost"
                        onClick={() =>
                          commitDoc(
                            { ...doc, outpaintPadding: { ...EMPTY_OUTPAINT_PADDING } },
                            "Reset outpaint frame"
                          )
                        }
                      >
                        Reset
                      </Button>
                    )}
                  </div>
                  {(["top", "right", "bottom", "left"] as const).map((side) => (
                    <div key={side} className="flex items-center justify-between text-xs">
                      <span className="capitalize text-fg-muted w-14">{side}</span>
                      <div className="flex items-center gap-1">
                        <Button
                          size="sm"
                          variant="ghost"
                          onClick={() => handleAdjustOutpaint(side, -64)}
                        >
                          -64
                        </Button>
                        <span className="font-mono text-[11px] tabular-nums w-10 text-center">
                          {doc.outpaintPadding[side]}px
                        </span>
                        <Button
                          size="sm"
                          variant="secondary"
                          onClick={() => handleAdjustOutpaint(side, 64)}
                        >
                          +64
                        </Button>
                      </div>
                    </div>
                  ))}
                </div>
              </div>
            )}

            {inspectorTab === "history" && (
              <div className="space-y-1">
                {history.past.length === 0 && history.future.length === 0 && (
                  <p className="text-xs text-fg-subtle">
                    Edits appear here automatically. Use Ctrl+Z / Ctrl+Y to step through history.
                  </p>
                )}
                {history.past.map((entry, idx) => (
                  <button
                    key={entry.id}
                    type="button"
                    onClick={() => {
                      setHistory((prev) => jumpToHistory(prev, idx));
                      setDirty(true);
                    }}
                    className="w-full text-left px-2.5 py-1.5 rounded-md border border-border bg-bg hover:border-border-strong text-xs text-fg-muted hover:text-fg cursor-pointer flex items-center justify-between"
                  >
                    <span className="truncate">{entry.label}</span>
                    <span className="font-mono text-[9px] text-fg-subtle ml-2">#{idx + 1}</span>
                  </button>
                ))}
                <div className="px-2.5 py-1.5 rounded-md border border-terracotta/40 bg-accent-soft text-xs font-medium text-fg flex items-center justify-between">
                  <span>Current state</span>
                  <span className="font-mono text-[9px] text-terracotta">NOW</span>
                </div>
                {history.future.map((entry, idx) => (
                  <div
                    key={entry.id}
                    className="px-2.5 py-1.5 rounded-md border border-dashed border-border text-xs text-fg-subtle opacity-70 flex items-center justify-between"
                  >
                    <span className="truncate">{entry.label}</span>
                    <span className="font-mono text-[9px]">redo {idx + 1}</span>
                  </div>
                ))}
              </div>
            )}
          </div>
        </aside>
      </div>

      {/* Add from Library modal */}
      <Modal
        open={libraryPickerOpen}
        onClose={() => setLibraryPickerOpen(false)}
        title={pickerKind === "reference" ? "Add Reference Layer" : "Add Image Layer"}
        maxWidthClass="max-w-3xl"
      >
        <div className="space-y-3">
          <Input
            value={pickerSearch}
            onChange={(e) => setPickerSearch(e.target.value)}
            placeholder="Filter library images by prompt, filename, or model…"
          />
          <div className="grid grid-cols-3 sm:grid-cols-4 gap-2 max-h-[55vh] overflow-y-auto">
            {filteredPickerImages.map((img) => (
              <button
                key={img.id}
                type="button"
                onClick={() => handleAddFromLibrary(img)}
                className="group relative aspect-square overflow-hidden rounded-lg border border-border bg-bg hover:border-terracotta cursor-pointer"
              >
                <img
                  src={toMediaUrl(img.filePath)}
                  alt={img.fileName}
                  loading="lazy"
                  className="h-full w-full object-cover"
                />
                <span className="absolute inset-x-0 bottom-0 bg-black/70 px-1.5 py-0.5 text-[9px] text-white truncate">
                  {img.width}×{img.height}
                </span>
              </button>
            ))}
          </div>
        </div>
      </Modal>

      {/* New Canvas Modal */}
      <Modal
        open={newDocOpen}
        onClose={() => setNewDocOpen(false)}
        title="New Layered Canvas"
        maxWidthClass="max-w-sm"
      >
        <div className="space-y-3">
          <div>
            <label className="text-xs font-medium text-fg-muted">Canvas Name</label>
            <Input
              value={newDocName}
              onChange={(e) => setNewDocName(e.target.value)}
              className="mt-1"
            />
          </div>
          <div className="grid grid-cols-2 gap-2">
            <div>
              <label className="text-xs font-medium text-fg-muted">Width</label>
              <Input
                type="number"
                value={newDocWidth}
                onChange={(e) => setNewDocWidth(e.target.value)}
                className="mt-1"
              />
            </div>
            <div>
              <label className="text-xs font-medium text-fg-muted">Height</label>
              <Input
                type="number"
                value={newDocHeight}
                onChange={(e) => setNewDocHeight(e.target.value)}
                className="mt-1"
              />
            </div>
          </div>
          <div className="flex justify-end gap-2 pt-2">
            <Button variant="ghost" onClick={() => setNewDocOpen(false)}>
              Cancel
            </Button>
            <Button variant="primary" onClick={handleCreateNewDoc}>
              Create Canvas
            </Button>
          </div>
        </div>
      </Modal>

      <ConfirmDialog
        open={deleteOpen}
        onClose={() => setDeleteOpen(false)}
        onConfirm={() => void handleDeleteCurrentDoc()}
        title="Delete canvas document?"
        description={`Delete '${doc.name}' and its saved mask layers? Source library images remain untouched.`}
        confirmLabel="Delete canvas"
        danger
      />
    </div>
  );
};
