import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  Clock,
  Copy,
  Cpu,
  Database,
  FolderOpen,
  HardDrive,
  ImagePlus,
  Layers,
  PackagePlus,
  Pause,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  Sparkles,
  StopCircle,
  Terminal,
  Trash2,
  Wand2,
} from "lucide-react";
import type { TrainingDatasetSummary } from "../../shared/api";
import {
  ANIMA_CHARACTER_PRESET,
  TRAINING_HARDWARE_PRESETS,
  applyAnimaCharacterPreset,
  applyTrainingPreset,
  isRiskyFp16CheckpointName,
  recommendTrainingPresetId,
  validateTrainingDatasetItems,
} from "../../shared/training-presets";
import type {
  CharacterAdapter,
  CharacterReference,
  CharacterTrainingConfig,
  CharacterTrainingJob,
  CharacterTrainingTelemetry,
  GeneratedImageRecord,
  GpuStats,
  ModelRecord,
  TrainingCheckpointSummary,
  TrainingPreflightResult,
} from "../../shared/types";
import { formatFileSize } from "../../shared/video-utils";
import {
  Badge,
  Button,
  Card,
  ConfirmDialog,
  Input,
  Modal,
  SectionHeader,
  Select,
  Textarea,
} from "../components/ui/Primitives";
import { toMediaUrl } from "../utils/format";

const MAX_TRAIN_LOG_LINES = 1000;

type TrainingTab = "datasets" | "configure" | "monitor" | "checkpoints";

function formatRemainingMs(ms?: number | null): string {
  if (ms === undefined || ms === null || Number.isNaN(ms) || ms <= 0) {
    return "Calculating…";
  }
  const totalSeconds = Math.round(ms / 1000);
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  return minutes === 0 ? `${seconds}s` : `${minutes}m ${seconds}s`;
}

function LiveLossGraph({
  telemetry,
  activeJob,
}: {
  telemetry: CharacterTrainingTelemetry | null;
  activeJob: CharacterTrainingJob | null;
}) {
  const history = telemetry?.lossHistory ?? [];
  const totalSteps =
    telemetry?.totalSteps || activeJob?.progressMax || Math.max(history.length, 1);

  if (history.length === 0) {
    return (
      <div className="w-full h-48 border border-border rounded-lg bg-well flex flex-col items-center justify-center text-fg-subtle font-mono text-xs space-y-1.5 p-4">
        <Activity className="w-6 h-6 text-accent/50" />
        <span className="text-fg font-semibold">Live Loss & EMA Telemetry</span>
        <span className="text-[11px] text-fg-subtle text-center">
          Step loss and smoothed EMA curves plot automatically as training steps execute.
        </span>
      </div>
    );
  }

  const rawLosses = history
    .map((h) => h.loss)
    .filter((l) => typeof l === "number" && Number.isFinite(l));
  const minLoss = Math.max(0, Math.min(...rawLosses, 0.01));
  const maxLoss = Math.max(...rawLosses, minLoss + 0.1);
  const lossRange = Math.max(0.01, maxLoss - minLoss);
  const width = 640;
  const height = 200;
  const padLeft = 48;
  const padRight = 16;
  const padTop = 16;
  const padBottom = 26;
  const chartW = width - padLeft - padRight;
  const chartH = height - padTop - padBottom;
  const getX = (step: number) => padLeft + (step / Math.max(1, totalSteps)) * chartW;
  const getY = (loss: number) => padTop + chartH - ((loss - minLoss) / lossRange) * chartH;

  const rawPath = history
    .map((pt, i) => `${i === 0 ? "M" : "L"} ${getX(pt.step).toFixed(1)} ${getY(pt.loss).toFixed(1)}`)
    .join(" ");
  let ema = history[0]?.loss ?? 0;
  const smoothedPath = history
    .map((pt, i) => {
      ema = 0.1 * pt.loss + 0.9 * ema;
      return `${i === 0 ? "M" : "L"} ${getX(pt.step).toFixed(1)} ${getY(ema).toFixed(1)}`;
    })
    .join(" ");

  return (
    <div className="border border-border rounded-lg bg-well p-3 space-y-2">
      <div className="flex items-center justify-between text-xs font-mono border-b border-border/40 pb-2">
        <span className="flex items-center gap-1.5 font-bold text-fg">
          <Activity className="w-3.5 h-3.5 text-accent" /> Loss Curve
        </span>
        <span className="text-[11px] text-fg-muted">
          Latest: <b className="text-fg">{history[history.length - 1]?.loss.toFixed(4)}</b> · EMA:{" "}
          <b className="text-accent">{ema.toFixed(4)}</b>
        </span>
      </div>
      <svg viewBox={`0 0 ${width} ${height}`} className="w-full h-44">
        <text x={8} y={padTop + 8} fill="currentColor" fontSize="10" className="text-fg-subtle opacity-60">
          {maxLoss.toFixed(3)}
        </text>
        <text x={8} y={height - padBottom} fill="currentColor" fontSize="10" className="text-fg-subtle opacity-60">
          {minLoss.toFixed(3)}
        </text>
        <path d={rawPath} fill="none" stroke="rgba(120,160,255,0.45)" strokeWidth="1.5" />
        <path d={smoothedPath} fill="none" stroke="var(--accent)" strokeWidth="2.2" />
      </svg>
    </div>
  );
}

interface TrainingPageProps {
  models?: ModelRecord[];
  images?: GeneratedImageRecord[];
  hardware?: GpuStats | null;
  onModelsChanged?: (models: ModelRecord[]) => void;
  onUseLoraInCreate?: (relativePath: string, triggerToken?: string) => void;
  onToast: (message: string, tone?: "info" | "error") => void;
}

export const TrainingPage: React.FC<TrainingPageProps> = ({
  models = [],
  images = [],
  hardware = null,
  onModelsChanged,
  onUseLoraInCreate,
  onToast,
}) => {
  const [tab, setTab] = useState<TrainingTab>("datasets");
  const [datasets, setDatasets] = useState<TrainingDatasetSummary[]>([]);
  const [selectedDatasetId, setSelectedDatasetId] = useState<string>("");
  const [adapters, setAdapters] = useState<CharacterAdapter[]>([]);
  const [checkpoints, setCheckpoints] = useState<TrainingCheckpointSummary[]>([]);
  const [jobs, setJobs] = useState<CharacterTrainingJob[]>([]);
  const [preflight, setPreflight] = useState<TrainingPreflightResult | null>(null);
  const [checkingPreflight, setCheckingPreflight] = useState(false);
  const [startingTraining, setStartingTraining] = useState(false);
  const [installingPath, setInstallingPath] = useState<string | null>(null);
  const [telemetry, setTelemetry] = useState<CharacterTrainingTelemetry | null>(null);
  const [liveHardware, setLiveHardware] = useState<GpuStats | null>(hardware);
  const [previewModalCkpt, setPreviewModalCkpt] = useState<TrainingCheckpointSummary | null>(null);
  const [trainLogs, setTrainLogs] = useState<string[]>([]);
  const logsEndRef = useRef<HTMLDivElement | null>(null);

  // Dataset creation modal
  const [createOpen, setCreateOpen] = useState(false);
  const [newDsName, setNewDsName] = useState("");
  const [newDsTrigger, setNewDsTrigger] = useState("");
  const [newDsArch, setNewDsArch] = useState<"illustrious" | "sdxl" | "pony" | "anima">("illustrious");
  const [newDsCheckpoint, setNewDsCheckpoint] = useState("");

  // Library multi-picker modal
  const [libraryPickerOpen, setLibraryPickerOpen] = useState(false);
  const [pickedImageIds, setPickedImageIds] = useState<Set<string>>(new Set());

  // Bulk caption bar
  const [bulkMode, setBulkMode] = useState<"prefix_trigger" | "append_tag" | "replace" | "clean">("prefix_trigger");
  const [bulkText, setBulkText] = useState("");
  const [bulkReplace, setBulkReplace] = useState("");

  // Delete confirmations
  const [pendingDeleteDs, setPendingDeleteDs] = useState<TrainingDatasetSummary | null>(null);
  const [pendingDeleteCkpt, setPendingDeleteCkpt] = useState<TrainingCheckpointSummary | null>(null);

  // Editable captions cache
  const [captionDrafts, setCaptionDrafts] = useState<Record<string, string>>({});

  const trainableCheckpoints = useMemo(
    () =>
      models.filter(
        (m) =>
          m.installed &&
          !m.isIncomplete &&
          ((m.category === "checkpoint" &&
            (m.architecture === "illustrious" ||
              m.architecture === "sdxl" ||
              m.architecture === "pony")) ||
            ((m.category === "checkpoint" || m.category === "diffusion_model") &&
              m.architecture === "anima"))
      ),
    [models]
  );

  const recommendedPresetId = recommendTrainingPresetId(hardware?.vramTotalMB ?? 16384);

  const [trainConfig, setTrainConfig] = useState<CharacterTrainingConfig>({
    baseModelFamily: "illustrious",
    baseCheckpointPath: "",
    triggerToken: "",
    epochs: 10,
    repeats: 4,
    rank: 16,
    alpha: 16,
    resolution: 1024,
    learningRate: 0.0001,
    batchSize: 1,
    precision: "bf16",
    saveEveryNEpochs: 2,
    gradientAccumulationSteps: 1,
    gradientCheckpointing: true,
  });

  const activeJob =
    jobs.find((j) => j.status === "RUNNING" || j.status === "QUEUED") ?? jobs[0] ?? null;
  const isRunning = activeJob?.status === "RUNNING" || activeJob?.status === "QUEUED";
  const activeJobIdRef = useRef<string | null>(null);
  activeJobIdRef.current = activeJob?.id ?? null;

  const selectedDataset = datasets.find((d) => d.id === selectedDatasetId) ?? null;

  const refreshData = async (): Promise<void> => {
    try {
      const [loadedDatasets, loadedJobs, loadedAdapters, loadedCheckpoints] = await Promise.all([
        window.kirea.listTrainingDatasets(),
        window.kirea.listTrainingJobs(),
        window.kirea.listTrainingAdapters(),
        window.kirea.listTrainingCheckpoints(),
      ]);
      setDatasets(loadedDatasets);
      setJobs(loadedJobs);
      setAdapters(loadedAdapters);
      setCheckpoints(loadedCheckpoints);
      setSelectedDatasetId((prev) =>
        loadedDatasets.some((d) => d.id === prev) ? prev : loadedDatasets[0]?.id ?? ""
      );
    } catch (error) {
      onToast(error instanceof Error ? error.message : String(error), "error");
    }
  };

  useEffect(() => {
    void refreshData();
    const unsubProgress = window.kirea.onTrainingProgress((payload) => {
      if (payload.jobId !== activeJobIdRef.current) return;
      setJobs((prev) =>
        prev.map((j) =>
          j.id === payload.jobId
            ? {
                ...j,
                status: "RUNNING",
                progressStep: payload.step,
                progressMax: payload.maxSteps,
                currentEpoch: payload.epoch ?? j.currentEpoch,
                loss: payload.loss ?? j.loss,
              }
            : j
        )
      );
    });
    const unsubTelemetry = window.kirea.onTrainingTelemetry((tel) => {
      if (tel.trainingId !== activeJobIdRef.current) return;
      setTelemetry(tel);
    });
    const unsubLog = window.kirea.onTrainingLog((payload) => {
      if (payload.jobId !== activeJobIdRef.current) return;
      setTrainLogs((prev) => [...prev, payload.line].slice(-MAX_TRAIN_LOG_LINES));
    });
    const unsubDone = window.kirea.onTrainingCompleted((payload) => {
      if (payload.jobId === activeJobIdRef.current) {
        if (payload.status === "COMPLETED") {
          onToast("LoRA training completed. Ready to install into Model Hub.");
        } else if (payload.error) {
          onToast(payload.error, "error");
        }
      }
      void refreshData();
    });
    return () => {
      unsubProgress();
      unsubTelemetry();
      unsubLog();
      unsubDone();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    setLiveHardware(hardware);
  }, [hardware]);

  useEffect(() => {
    if (!isRunning && tab !== "monitor") return;
    let active = true;
    const poll = async () => {
      try {
        const stats = await window.kirea.getHardwareStats();
        if (active) setLiveHardware(stats);
      } catch {
        // Ignore transient telemetry errors while training
      }
    };
    void poll();
    const timer = window.setInterval(() => void poll(), 2500);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [isRunning, tab]);

  useEffect(() => {
    logsEndRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [trainLogs.length]);

  useEffect(() => {
    if (!selectedDataset) return;
    setTrainConfig((prev) => ({
      ...prev,
      triggerToken: selectedDataset.triggerToken || selectedDataset.triggerWords[0] || prev.triggerToken,
      baseModelFamily:
        selectedDataset.architecture === "sdxl" ||
        selectedDataset.architecture === "pony" ||
        selectedDataset.architecture === "illustrious" ||
        selectedDataset.architecture === "anima"
          ? selectedDataset.architecture
          : prev.baseModelFamily,
      baseCheckpointPath:
        selectedDataset.checkpointPath || prev.baseCheckpointPath || trainableCheckpoints[0]?.filePath || "",
    }));
    const drafts: Record<string, string> = {};
    for (const ref of selectedDataset.references) {
      drafts[ref.id] = ref.caption ?? "";
    }
    setCaptionDrafts(drafts);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedDatasetId, selectedDataset?.updatedAt]);

  useEffect(() => {
    const first = trainableCheckpoints[0];
    if (!trainConfig.baseCheckpointPath && first) {
      setTrainConfig((p) => ({
        ...p,
        baseCheckpointPath: first.filePath,
      }));
    }
  }, [trainConfig.baseCheckpointPath, trainableCheckpoints]);

  const approvedCount = useMemo(
    () =>
      (selectedDataset?.references ?? []).filter(
        (r) => r.approvalStatus === "approved" && r.includedInTraining !== false
      ).length,
    [selectedDataset]
  );

  const datasetValidation = useMemo(
    () =>
      validateTrainingDatasetItems(
        (selectedDataset?.references ?? []).map((r) => ({
          filePath: r.filePath,
          caption: captionDrafts[r.id] ?? r.caption,
          width: r.width,
          height: r.height,
          selected: r.approvalStatus === "approved" && r.includedInTraining !== false,
        })),
        trainConfig.triggerToken || selectedDataset?.triggerToken || "",
        trainConfig.baseModelFamily
      ),
    [selectedDataset, captionDrafts, trainConfig.triggerToken, trainConfig.baseModelFamily]
  );

  const selectedCheckpointIsFp16 = isRiskyFp16CheckpointName(trainConfig.baseCheckpointPath);

  const recoverableCheckpoint = useMemo(() => {
    if (
      !activeJob ||
      (activeJob.status !== "FAILED" &&
        activeJob.status !== "CANCELLED" &&
        activeJob.status !== "PAUSED")
    ) {
      return null;
    }
    return checkpoints[0] ?? null;
  }, [activeJob, checkpoints]);

  const handleCreateDataset = async (): Promise<void> => {
    if (!newDsName.trim()) {
      onToast("Enter a dataset name.", "error");
      return;
    }
    try {
      const ckpt = trainableCheckpoints.find((m) => m.filePath === newDsCheckpoint);
      const created = await window.kirea.createTrainingDataset({
        name: newDsName.trim(),
        triggerToken: newDsTrigger.trim(),
        architecture: newDsArch,
        checkpointPath: ckpt?.filePath ?? null,
        checkpointName: ckpt?.name ?? null,
      });
      await refreshData();
      setSelectedDatasetId(created.id);
      setCreateOpen(false);
      setNewDsName("");
      setNewDsTrigger("");
      onToast(`Created dataset "${created.name}".`);
    } catch (error) {
      onToast(error instanceof Error ? error.message : String(error), "error");
    }
  };

  const handleDeleteDataset = async (ds: TrainingDatasetSummary): Promise<void> => {
    try {
      await window.kirea.deleteTrainingDataset(ds.id);
      await refreshData();
      onToast(`Deleted dataset "${ds.name}".`);
    } catch (error) {
      onToast(error instanceof Error ? error.message : String(error), "error");
    }
  };

  const handleAddFromDisk = async (): Promise<void> => {
    if (!selectedDatasetId) return;
    const picked = await window.kirea.pickImage();
    if (!picked) return;
    try {
      await window.kirea.addTrainingDatasetImages({
        datasetId: selectedDatasetId,
        filePaths: [picked],
        approved: true,
      });
      await refreshData();
      onToast("Added image to training dataset.");
    } catch (error) {
      onToast(error instanceof Error ? error.message : String(error), "error");
    }
  };

  const handleImportFolder = async (): Promise<void> => {
    if (!selectedDatasetId) return;
    const folder = await window.kirea.pickDirectory(
      "Select dataset folder (images + .txt captions)"
    );
    if (!folder) return;
    try {
      const result = await window.kirea.importTrainingDatasetFolder({
        datasetId: selectedDatasetId,
        folderPath: folder,
        approved: true,
      });
      await refreshData();
      onToast(
        `Imported ${result.addedCount} image${result.addedCount === 1 ? "" : "s"} (${result.captionedCount} with sidecar captions).`
      );
    } catch (error) {
      onToast(error instanceof Error ? error.message : String(error), "error");
    }
  };

  const handleAddFromLibrary = async (): Promise<void> => {
    if (!selectedDatasetId || pickedImageIds.size === 0) return;
    const paths = images
      .filter((img) => pickedImageIds.has(img.id))
      .map((img) => img.filePath);
    try {
      await window.kirea.addTrainingDatasetImages({
        datasetId: selectedDatasetId,
        filePaths: paths,
        approved: true,
      });
      setPickedImageIds(new Set());
      setLibraryPickerOpen(false);
      await refreshData();
      onToast(`Added ${paths.length} Library image${paths.length === 1 ? "" : "s"} with prompt captions.`);
    } catch (error) {
      onToast(error instanceof Error ? error.message : String(error), "error");
    }
  };

  const handleSaveItem = async (
    item: CharacterReference,
    patch: { caption?: string; approvalStatus?: string; includedInTraining?: boolean; category?: string }
  ): Promise<void> => {
    if (!selectedDatasetId) return;
    try {
      await window.kirea.updateTrainingDatasetItem({
        datasetId: selectedDatasetId,
        itemId: item.id,
        ...patch,
      });
      await refreshData();
    } catch (error) {
      onToast(error instanceof Error ? error.message : String(error), "error");
    }
  };

  const handleRemoveItem = async (itemId: string): Promise<void> => {
    if (!selectedDatasetId) return;
    try {
      await window.kirea.removeTrainingDatasetItem(selectedDatasetId, itemId);
      await refreshData();
    } catch (error) {
      onToast(error instanceof Error ? error.message : String(error), "error");
    }
  };

  const handleBulkCaption = async (): Promise<void> => {
    if (!selectedDatasetId) return;
    const text =
      bulkMode === "prefix_trigger"
        ? bulkText.trim() || selectedDataset?.triggerToken || selectedDataset?.triggerWords[0] || ""
        : bulkText.trim();
    if (bulkMode !== "clean" && !text) {
      onToast("Enter text or trigger token first.", "error");
      return;
    }
    try {
      const updated = await window.kirea.bulkUpdateTrainingCaptions({
        datasetId: selectedDatasetId,
        mode: bulkMode,
        text,
        replaceWith: bulkReplace,
        onlyIncluded: true,
      });
      await refreshData();
      onToast(`Updated ${updated} caption${updated === 1 ? "" : "s"}.`);
    } catch (error) {
      onToast(error instanceof Error ? error.message : String(error), "error");
    }
  };

  const handleRunPreflight = async (): Promise<void> => {
    if (!selectedDatasetId) {
      onToast("Select or create a training dataset first.", "error");
      return;
    }
    setCheckingPreflight(true);
    try {
      const result = await window.kirea.preflightCharacterTraining(selectedDatasetId, trainConfig);
      setPreflight(result);
    } catch (error) {
      onToast(error instanceof Error ? error.message : String(error), "error");
    } finally {
      setCheckingPreflight(false);
    }
  };

  useEffect(() => {
    if (tab !== "configure" || !selectedDatasetId || approvedCount < 2 || preflight || checkingPreflight) {
      return;
    }
    void handleRunPreflight();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tab, selectedDatasetId, approvedCount]);

  const handleStartTraining = async (resumePath?: string): Promise<void> => {
    if (!selectedDatasetId) return;
    setStartingTraining(true);
    setTrainLogs([]);
    setTelemetry(null);
    const configToSend: CharacterTrainingConfig = {
      ...trainConfig,
      resumeFromCheckpoint: resumePath || trainConfig.resumeFromCheckpoint || undefined,
    };
    try {
      const created = await window.kirea.startCharacterTraining(selectedDatasetId, configToSend);
      setJobs((prev) => [created, ...prev.filter((j) => j.id !== created.id)]);
      activeJobIdRef.current = created.id;
      setTab("monitor");
      onToast("Started local LoRA training (Resource Engine unloaded idle ComfyUI VRAM).");
    } catch (error) {
      onToast(error instanceof Error ? error.message : String(error), "error");
    } finally {
      setStartingTraining(false);
    }
  };

  const handlePauseTraining = async (): Promise<void> => {
    if (!activeJob) return;
    try {
      const paused = await window.kirea.pauseCharacterTraining(activeJob.id);
      if (paused) {
        setJobs((prev) => prev.map((j) => (j.id === paused.id ? paused : j)));
        onToast("Training paused and GPU VRAM released. Resume anytime.");
      }
      await refreshData();
    } catch (error) {
      onToast(error instanceof Error ? error.message : String(error), "error");
    }
  };

  const handleCancelTraining = async (): Promise<void> => {
    if (!activeJob) return;
    try {
      await window.kirea.cancelCharacterTraining(activeJob.id);
      onToast("Cancellation requested.");
    } catch (error) {
      onToast(error instanceof Error ? error.message : String(error), "error");
    }
  };

  const handleInstallToVault = async (
    sourcePath: string,
    displayName?: string,
    triggerToken?: string,
    baseModelFamily?: string
  ): Promise<void> => {
    setInstallingPath(sourcePath);
    try {
      const result = await window.kirea.installTrainedAdapterToVault({
        sourcePath,
        displayName,
        characterId: selectedDatasetId || undefined,
        triggerToken,
        baseModelFamily,
      });
      const freshModels = await window.kirea.listModels();
      onModelsChanged?.(freshModels);
      onToast(`Installed "${result.fileName}" to Model Hub (${result.relativePath}).`);
    } catch (error) {
      onToast(error instanceof Error ? error.message : String(error), "error");
    } finally {
      setInstallingPath(null);
    }
  };

  const handleDeleteCheckpoint = async (ckpt: TrainingCheckpointSummary): Promise<void> => {
    try {
      await window.kirea.deleteTrainingCheckpoint(ckpt.path);
      await refreshData();
      onToast(`Deleted checkpoint "${ckpt.fileName}".`);
    } catch (error) {
      onToast(error instanceof Error ? error.message : String(error), "error");
    }
  };

  const handleDeleteAdapter = async (characterId: string, adapterId: string): Promise<void> => {
    try {
      await window.kirea.deleteTrainingAdapter(characterId, adapterId);
      setAdapters((prev) => prev.filter((a) => a.id !== adapterId));
      onToast("Removed adapter record.");
    } catch (error) {
      onToast(error instanceof Error ? error.message : String(error), "error");
    }
  };

  const progressPercent =
    activeJob && activeJob.progressMax > 0
      ? Math.min(100, (activeJob.progressStep / activeJob.progressMax) * 100)
      : 0;

  return (
    <div className="space-y-4">
      <SectionHeader
        sticky
        compact
        title="Training"
        subtitle="LoRA production studio with dataset preparation, captioning, hardware presets, checkpoint recovery, and Model Hub install."
        actions={
          <div className="flex items-center gap-2">
            {hardware?.available && (
              <Badge tone="neutral">
                {Math.round(hardware.vramTotalMB / 1024)} GB VRAM
              </Badge>
            )}
            <Button
              size="sm"
              variant="secondary"
              loading={checkingPreflight}
              onClick={() => void handleRunPreflight()}
            >
              <RefreshCw className="w-3.5 h-3.5" />
              Preflight
            </Button>
            <Button size="sm" variant="primary" onClick={() => setCreateOpen(true)}>
              <Plus className="w-3.5 h-3.5" />
              New dataset
            </Button>
          </div>
        }
      />

      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="atelier-segmented" role="tablist" aria-label="Training workspace sections">
          {(
            [
              { id: "datasets" as TrainingTab, label: `Datasets (${datasets.length})` },
              { id: "configure" as TrainingTab, label: "Configure & Train" },
              { id: "monitor" as TrainingTab, label: isRunning ? "Monitor (Live)" : "Monitor & Logs" },
              { id: "checkpoints" as TrainingTab, label: `Checkpoints (${checkpoints.length})` },
            ]
          ).map((item) => (
            <button
              key={item.id}
              type="button"
              role="tab"
              aria-selected={tab === item.id}
              data-active={tab === item.id}
              onClick={() => setTab(item.id)}
              className="atelier-seg-item"
            >
              {item.label}
            </button>
          ))}
        </div>

        <div className="flex items-center gap-2 text-[11px] font-mono text-fg-subtle">
          <HardDrive className="w-3.5 h-3.5" />
          Resource Engine automatically unloads ComfyUI before LoRA training starts.
        </div>
      </div>

      {/* Dataset selector strip */}
      <Card className="studio-surface p-3 flex flex-wrap items-center gap-3">
        <Database className="w-4 h-4 text-accent shrink-0" />
        <div className="min-w-[240px] flex-1">
          {datasets.length === 0 ? (
            <span className="text-small text-fg-muted">
              No training datasets yet. Click <b>New dataset</b> to start preparing images and captions.
            </span>
          ) : (
            <Select
              value={selectedDatasetId}
              onChange={(e) => setSelectedDatasetId(e.target.value)}
              aria-label="Active training dataset"
            >
              {datasets.map((ds) => (
                <option key={ds.id} value={ds.id}>
                  {ds.name} · {ds.referenceCount} images ({ds.approvedCount ?? 0} approved) · {ds.architecture}
                </option>
              ))}
            </Select>
          )}
        </div>
        {selectedDataset && (
          <div className="flex items-center gap-2">
            <Badge tone="neutral">
              trigger: {selectedDataset.triggerToken || selectedDataset.triggerWords[0] || "auto"}
            </Badge>
            {tab === "datasets" && approvedCount >= 2 && (
              <Button
                size="sm"
                variant="accent"
                onClick={() => setTab("configure")}
              >
                Configure &amp; Train →
              </Button>
            )}
            <Button
              size="sm"
              variant="ghost"
              onClick={() => setPendingDeleteDs(selectedDataset)}
              title="Delete dataset"
            >
              <Trash2 className="w-3.5 h-3.5 text-danger" />
            </Button>
          </div>
        )}
      </Card>

      {/* TAB 1: DATASETS & CAPTIONS */}
      {tab === "datasets" && (
        <div className="space-y-4">
          <Card className="studio-surface p-4 space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="space-y-0.5">
                <div className="label-mono text-label">Dataset images</div>
                <p className="text-[11px] text-fg-subtle">
                  {selectedDataset
                    ? `${approvedCount} approved image${approvedCount === 1 ? "" : "s"} ready (${
                        trainConfig.baseModelFamily === "anima"
                          ? "at least 2 required; 12–50 recommended for Anima"
                          : "at least 2 required; 6–15 recommended"
                      }).`
                    : "Create or select a dataset to add images and edit captions."}
                </p>
              </div>
              <div className="flex flex-wrap items-center gap-2">
                {selectedDataset && selectedDataset.references.length > 0 && (
                  <div className="flex flex-wrap items-center gap-1.5 mr-1">
                    <Badge tone={datasetValidation.valid ? "success" : "danger"}>
                      {datasetValidation.selectedCount} ready
                    </Badge>
                    {datasetValidation.emptyCaptionCount > 0 && (
                      <Badge tone="warning">
                        {datasetValidation.emptyCaptionCount} empty caption
                      </Badge>
                    )}
                    {datasetValidation.missingTriggerCount > 0 && (
                      <Badge tone="warning">
                        {datasetValidation.missingTriggerCount} missing trigger
                      </Badge>
                    )}
                    {datasetValidation.lowResCount > 0 && (
                      <Badge tone="warning">{datasetValidation.lowResCount} &lt;512px</Badge>
                    )}
                  </div>
                )}
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={!selectedDataset}
                  onClick={() => void handleImportFolder()}
                >
                  <FolderOpen className="w-3.5 h-3.5" />
                  Import folder
                </Button>
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={!selectedDataset}
                  onClick={() => void handleAddFromDisk()}
                >
                  <ImagePlus className="w-3.5 h-3.5" />
                  Add from disk
                </Button>
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={!selectedDataset || images.length === 0}
                  onClick={() => setLibraryPickerOpen(true)}
                >
                  <Layers className="w-3.5 h-3.5" />
                  Add from Library
                </Button>
              </div>
            </div>

            {selectedDataset && selectedDataset.references.length > 0 && (
              <div className="flex flex-wrap items-center gap-2 border-t border-border pt-3">
                <Select
                  value={bulkMode}
                  onChange={(e) =>
                    setBulkMode(
                      e.target.value as "prefix_trigger" | "append_tag" | "replace" | "clean"
                    )
                  }
                  className="w-40"
                  aria-label="Bulk caption mode"
                >
                  <option value="prefix_trigger">Prefix trigger</option>
                  <option value="append_tag">Append tag</option>
                  <option value="replace">Find & replace</option>
                  <option value="clean">Clean duplicates</option>
                </Select>
                {bulkMode !== "clean" && (
                  <Input
                    value={bulkText}
                    onChange={(e) => setBulkText(e.target.value)}
                    placeholder={
                      bulkMode === "prefix_trigger"
                        ? selectedDataset.triggerToken || "trigger token"
                        : bulkMode === "append_tag"
                          ? "e.g. crisp lighting"
                          : "Text to find"
                    }
                    className="max-w-xs"
                  />
                )}
                {bulkMode === "replace" && (
                  <Input
                    value={bulkReplace}
                    onChange={(e) => setBulkReplace(e.target.value)}
                    placeholder="Replace with"
                    className="max-w-xs"
                  />
                )}
                <Button size="sm" variant="secondary" onClick={() => void handleBulkCaption()}>
                  <Wand2 className="w-3.5 h-3.5" />
                  Apply bulk edit
                </Button>
              </div>
            )}

            {selectedDataset && selectedDataset.references.length > 0 ? (
              <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-3 pt-2">
                {selectedDataset.references.map((item) => (
                  <div
                    key={item.id}
                    className="rounded-lg border border-border bg-bg p-2.5 space-y-2"
                  >
                    <div className="flex gap-2.5">
                      <img
                        src={toMediaUrl(item.filePath)}
                        alt={item.caption || "Dataset reference"}
                        className="w-20 h-20 rounded-md object-cover bg-surface-subtle shrink-0"
                        loading="lazy"
                      />
                      <div className="min-w-0 flex-1 space-y-1">
                        <div className="flex items-center justify-between gap-1">
                          <Badge
                            tone={
                              item.approvalStatus === "approved"
                                ? "success"
                                : item.approvalStatus === "rejected"
                                  ? "danger"
                                  : "warning"
                            }
                          >
                            {item.approvalStatus ?? "pending"}
                          </Badge>
                          <button
                            type="button"
                            onClick={() => void handleRemoveItem(item.id)}
                            className="p-1 text-fg-subtle hover:text-danger cursor-pointer"
                            title="Remove from dataset"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </div>
                        <div className="font-mono text-[10px] text-fg-subtle truncate">
                          {item.aspectRatio ?? "—"} · {item.filePath.split(/[\\/]/).pop()}
                        </div>
                        <div className="flex items-center gap-1.5">
                          <button
                            type="button"
                            onClick={() =>
                              void handleSaveItem(item, {
                                approvalStatus:
                                  item.approvalStatus === "approved" ? "pending" : "approved",
                              })
                            }
                            className="text-[10px] font-mono px-1.5 py-0.5 rounded border border-border hover:border-accent text-fg-muted hover:text-fg cursor-pointer"
                          >
                            {item.approvalStatus === "approved" ? "Approved" : "Approve"}
                          </button>
                          <label className="inline-flex items-center gap-1 text-[10px] font-mono text-fg-muted cursor-pointer">
                            <input
                              type="checkbox"
                              checked={item.includedInTraining !== false}
                              onChange={(e) =>
                                void handleSaveItem(item, {
                                  includedInTraining: e.target.checked,
                                })
                              }
                            />
                            Include
                          </label>
                        </div>
                      </div>
                    </div>
                    <Textarea
                      rows={2}
                      value={captionDrafts[item.id] ?? item.caption}
                      onChange={(e) =>
                        setCaptionDrafts((prev) => ({ ...prev, [item.id]: e.target.value }))
                      }
                      onBlur={() => {
                        const next = captionDrafts[item.id] ?? item.caption;
                        if (next !== item.caption) {
                          void handleSaveItem(item, { caption: next });
                        }
                      }}
                      placeholder="Caption tags (saved on blur)…"
                      className="text-[11px]"
                    />
                  </div>
                ))}
              </div>
            ) : (
              <div className="py-10 text-center text-small text-fg-subtle border border-dashed border-border rounded-lg">
                {selectedDataset
                  ? "No images in this dataset yet. Add files from disk or pick directly from your Library."
                  : "Create a dataset above to begin curating images and captions."}
              </div>
            )}
          </Card>
        </div>
      )}

      {/* TAB 2: CONFIGURE & TRAIN */}
      {tab === "configure" && (
        <div className="space-y-4">
          {recoverableCheckpoint && (
            <Card className="p-3.5 border-warning/40 bg-warning-soft flex flex-wrap items-center justify-between gap-3">
              <div className="flex items-start gap-2.5">
                <RotateCcw className="w-4 h-4 text-warning mt-0.5 shrink-0" />
                <div>
                  <div className="text-small font-semibold text-fg">
                    Interrupted run detected ({activeJob?.status})
                  </div>
                  <p className="text-[11px] text-fg-muted">
                    Latest saved checkpoint: <span className="font-mono">{recoverableCheckpoint.fileName}</span>
                  </p>
                </div>
              </div>
              <Button
                size="sm"
                variant="secondary"
                disabled={isRunning || !selectedDataset}
                onClick={() => void handleStartTraining(recoverableCheckpoint.path)}
              >
                Resume from checkpoint
              </Button>
            </Card>
          )}

          <Card className="studio-surface p-4 space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="label-mono text-label">Hardware presets</div>
              <Badge tone="accent">Recommended: {recommendedPresetId.replace("vram_", "")} GB</Badge>
            </div>
            <div className="grid grid-cols-2 lg:grid-cols-5 gap-2.5">
              <button
                type="button"
                onClick={() => {
                  const preferredAnima =
                    trainableCheckpoints.find(
                      (m) =>
                        m.architecture === "anima" &&
                        m.relativePath.toLowerCase().includes("anima-aesthetic-v1.1")
                    ) ?? trainableCheckpoints.find((m) => m.architecture === "anima");
                  setTrainConfig((prev) => {
                    const next = applyAnimaCharacterPreset(prev, hardware?.vramTotalMB);
                    if (preferredAnima) {
                      next.baseCheckpointPath = preferredAnima.filePath;
                    }
                    if (!next.samplePrompt && next.triggerToken.trim()) {
                      next.samplePrompt = `${next.triggerToken.trim()}, 1girl, solo, upper body portrait, looking at viewer, masterpiece, best quality`;
                    }
                    return next;
                  });
                  onToast(
                    `Applied "${ANIMA_CHARACTER_PRESET.label}" baseline${
                      preferredAnima ? ` (${preferredAnima.name})` : ""
                    }.`
                  );
                }}
                className={`text-left rounded-lg border p-3 transition-colors cursor-pointer ${
                  trainConfig.baseModelFamily === "anima"
                    ? "border-accent bg-accent-soft/60 hover:bg-accent-soft/80"
                    : "border-border bg-bg hover:border-border-strong"
                }`}
              >
                <div className="flex items-center justify-between gap-1">
                  <span className="text-small font-semibold text-fg">
                    {ANIMA_CHARACTER_PRESET.label}
                  </span>
                  <Badge tone="accent">Anima</Badge>
                </div>
                <p className="text-[11px] text-fg-muted mt-1 leading-snug">
                  {ANIMA_CHARACTER_PRESET.summary}
                </p>
                <div className="font-mono text-[10px] text-fg-subtle mt-1.5">
                  r32/a16 · 24ep · bf16 · 8.5GB
                </div>
              </button>
              {TRAINING_HARDWARE_PRESETS.map((preset) => {
                const isRec = preset.id === recommendedPresetId;
                return (
                  <button
                    key={preset.id}
                    type="button"
                    onClick={() => {
                      setTrainConfig((prev) => applyTrainingPreset(prev, preset.id));
                      onToast(`Applied "${preset.label}" training preset.`);
                    }}
                    className={`text-left rounded-lg border p-3 transition-colors cursor-pointer ${
                      isRec
                        ? "border-accent bg-accent-soft/40 hover:bg-accent-soft/70"
                        : "border-border bg-bg hover:border-border-strong"
                    }`}
                  >
                    <div className="flex items-center justify-between gap-1">
                      <span className="text-small font-semibold text-fg">{preset.label}</span>
                      {isRec && <Badge tone="accent">Best</Badge>}
                    </div>
                    <p className="text-[11px] text-fg-muted mt-1 leading-snug">{preset.summary}</p>
                    <div className="font-mono text-[10px] text-fg-subtle mt-1.5">
                      r{preset.rank}/a{preset.alpha} · {preset.resolution}px · {preset.precision}
                    </div>
                  </button>
                );
              })}
            </div>
          </Card>

          <Card className="studio-surface p-4 space-y-4">
            <div className="flex items-center gap-1.5 text-xs font-mono font-bold uppercase tracking-wider text-fg">
              <Cpu className="w-3.5 h-3.5 text-accent" /> Training configuration
            </div>

            {selectedCheckpointIsFp16 && (
              <div className="rounded-lg border border-warning/40 bg-warning-soft p-2.5 flex items-start gap-2 text-small text-fg">
                <AlertTriangle className="w-4 h-4 text-warning shrink-0 mt-0.5" />
                <span>
                  This base checkpoint appears to be <b>.fp16</b> weights. Use full-precision weights (e.g.{" "}
                  <span className="font-mono">NovaCartoonILV6.safetensors</span>) with <b>bf16</b> precision to avoid NaN latents during training.
                </span>
              </div>
            )}

            <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-3 text-xs">
              <div className="md:col-span-2 lg:col-span-3 space-y-1">
                <label className="text-[10px] font-mono uppercase text-fg-subtle">
                  Base checkpoint
                </label>
                {trainableCheckpoints.length > 0 ? (
                  <Select
                    value={trainConfig.baseCheckpointPath}
                    onChange={(e) =>
                      setTrainConfig((p) => ({ ...p, baseCheckpointPath: e.target.value }))
                    }
                    aria-label="Training base checkpoint"
                  >
                    {trainableCheckpoints.map((ckpt) => (
                      <option key={ckpt.id} value={ckpt.filePath}>
                        {ckpt.relativePath} ({ckpt.architecture})
                      </option>
                    ))}
                  </Select>
                ) : (
                  <Input
                    value={trainConfig.baseCheckpointPath}
                    onChange={(e) =>
                      setTrainConfig((p) => ({ ...p, baseCheckpointPath: e.target.value }))
                    }
                    placeholder="Full path to SDXL / Illustrious / Pony .safetensors"
                  />
                )}
              </div>

              <div className="space-y-1">
                <label className="text-[10px] font-mono uppercase text-fg-subtle">Architecture</label>
                <Select
                  value={trainConfig.baseModelFamily}
                  onChange={(e) =>
                    setTrainConfig((p) => ({ ...p, baseModelFamily: e.target.value }))
                  }
                >
                  <option value="illustrious">Illustrious XL</option>
                  <option value="sdxl">SDXL 1.0</option>
                  <option value="pony">Pony Diffusion</option>
                  <option value="anima">Anima (28-block DiT)</option>
                </Select>
              </div>
              <div className="space-y-1">
                <label className="text-[10px] font-mono uppercase text-fg-subtle">Trigger token</label>
                <Input
                  value={trainConfig.triggerToken}
                  onChange={(e) =>
                    setTrainConfig((p) => ({ ...p, triggerToken: e.target.value }))
                  }
                  placeholder="e.g. kirea_hero"
                />
              </div>
              <div className="space-y-1">
                <label className="text-[10px] font-mono uppercase text-fg-subtle">Precision</label>
                <Select
                  value={trainConfig.precision ?? "bf16"}
                  onChange={(e) =>
                    setTrainConfig((p) => ({
                      ...p,
                      precision: e.target.value as "fp16" | "bf16" | "fp32",
                    }))
                  }
                >
                  <option value="bf16">bf16 (recommended)</option>
                  <option value="fp16">fp16</option>
                  <option value="fp32">fp32</option>
                </Select>
              </div>

              <div className="space-y-1">
                <label className="text-[10px] font-mono uppercase text-fg-subtle">Epochs</label>
                <Input
                  type="number"
                  min={1}
                  max={1000}
                  value={trainConfig.epochs}
                  onChange={(e) =>
                    setTrainConfig((p) => ({ ...p, epochs: Number(e.target.value) || 1 }))
                  }
                />
              </div>
              <div className="space-y-1">
                <label className="text-[10px] font-mono uppercase text-fg-subtle">Repeats / image</label>
                <Input
                  type="number"
                  min={1}
                  max={50}
                  value={trainConfig.repeats ?? 4}
                  onChange={(e) =>
                    setTrainConfig((p) => ({ ...p, repeats: Number(e.target.value) || 1 }))
                  }
                />
              </div>
              <div className="space-y-1">
                <label className="text-[10px] font-mono uppercase text-fg-subtle">Save every N epochs</label>
                <Input
                  type="number"
                  min={0}
                  max={1000}
                  value={trainConfig.saveEveryNEpochs ?? 0}
                  onChange={(e) =>
                    setTrainConfig((p) => ({
                      ...p,
                      saveEveryNEpochs: Math.max(0, Number(e.target.value) || 0),
                    }))
                  }
                />
              </div>

              <div className="space-y-1">
                <label className="text-[10px] font-mono uppercase text-fg-subtle">LoRA Rank</label>
                <Input
                  type="number"
                  min={1}
                  max={256}
                  value={trainConfig.rank}
                  onChange={(e) =>
                    setTrainConfig((p) => ({ ...p, rank: Number(e.target.value) || 16 }))
                  }
                />
              </div>
              <div className="space-y-1">
                <label className="text-[10px] font-mono uppercase text-fg-subtle">LoRA Alpha</label>
                <Input
                  type="number"
                  min={1}
                  max={256}
                  value={trainConfig.alpha}
                  onChange={(e) =>
                    setTrainConfig((p) => ({ ...p, alpha: Number(e.target.value) || 16 }))
                  }
                />
              </div>
              <div className="space-y-1">
                <label className="text-[10px] font-mono uppercase text-fg-subtle">Learning rate</label>
                <Input
                  type="number"
                  step="0.00001"
                  value={trainConfig.learningRate}
                  onChange={(e) =>
                    setTrainConfig((p) => ({
                      ...p,
                      learningRate: Number(e.target.value) || 0.0001,
                    }))
                  }
                />
              </div>

              <div className="space-y-1">
                <label className="text-[10px] font-mono uppercase text-fg-subtle">Resolution</label>
                <Select
                  value={trainConfig.resolution}
                  onChange={(e) =>
                    setTrainConfig((p) => ({ ...p, resolution: Number(e.target.value) }))
                  }
                >
                  <option value={512}>512 × 512</option>
                  <option value={768}>768 × 768</option>
                  <option value={1024}>1024 × 1024</option>
                </Select>
              </div>
              <div className="space-y-1">
                <label className="text-[10px] font-mono uppercase text-fg-subtle">Batch size / Grad accum</label>
                <div className="grid grid-cols-2 gap-1.5">
                  <Input
                    type="number"
                    min={1}
                    max={32}
                    value={trainConfig.batchSize}
                    onChange={(e) =>
                      setTrainConfig((p) => ({ ...p, batchSize: Number(e.target.value) || 1 }))
                    }
                  />
                  <Input
                    type="number"
                    min={1}
                    max={64}
                    value={trainConfig.gradientAccumulationSteps ?? 1}
                    onChange={(e) =>
                      setTrainConfig((p) => ({
                        ...p,
                        gradientAccumulationSteps: Number(e.target.value) || 1,
                      }))
                    }
                  />
                </div>
              </div>
              <div className="space-y-1">
                <label className="text-[10px] font-mono uppercase text-fg-subtle">Resume checkpoint</label>
                <Select
                  value={trainConfig.resumeFromCheckpoint ?? ""}
                  onChange={(e) =>
                    setTrainConfig((p) => ({
                      ...p,
                      resumeFromCheckpoint: e.target.value || undefined,
                    }))
                  }
                >
                  <option value="">Start fresh</option>
                  {checkpoints.map((ckpt) => (
                    <option key={ckpt.path} value={ckpt.path}>
                      {ckpt.fileName}
                    </option>
                  ))}
                </Select>
              </div>
              <div className="md:col-span-2 lg:col-span-3 space-y-1">
                <label className="text-[10px] font-mono uppercase text-fg-subtle">
                  Checkpoint preview prompt (optional — renders sample PNG each save interval)
                </label>
                <Input
                  value={trainConfig.samplePrompt ?? ""}
                  onChange={(e) =>
                    setTrainConfig((p) => ({
                      ...p,
                      samplePrompt: e.target.value || undefined,
                    }))
                  }
                  placeholder={
                    trainConfig.triggerToken
                      ? `${trainConfig.triggerToken}, 1girl, solo, upper body portrait, masterpiece, best quality`
                      : "Leave empty to skip in-training preview renders"
                  }
                />
              </div>
            </div>

            {preflight && (
              <div className="p-3 rounded-lg border border-border bg-surface-subtle font-mono text-[11px] space-y-1.5">
                <div className="flex flex-wrap items-center gap-3">
                  <span className="flex items-center gap-1">
                    {preflight.ready ? (
                      <CheckCircle2 className="w-3.5 h-3.5 text-success" />
                    ) : (
                      <AlertTriangle className="w-3.5 h-3.5 text-danger" />
                    )}
                    <b>{preflight.ready ? "Preflight ready" : "Blocked"}</b>
                  </span>
                  <span>GPU: {preflight.gpuName}</span>
                  <span>Disk: {preflight.diskFreeGB} GB free</span>
                  <span>PyTorch: {preflight.torchVersion ?? "missing"}</span>
                </div>
                {preflight.blockers.map((msg) => (
                  <div key={msg} className="text-danger">{msg}</div>
                ))}
                {preflight.advisories.map((msg) => (
                  <div key={msg} className="text-warning">{msg}</div>
                ))}
              </div>
            )}

            <div className="flex flex-wrap items-center justify-between border-t border-border pt-3 gap-2">
              <div className="flex items-center gap-3">
                <label className="inline-flex items-center gap-2 text-xs text-fg-muted cursor-pointer">
                  <input
                    type="checkbox"
                    checked={trainConfig.gradientCheckpointing !== false}
                    onChange={(e) =>
                      setTrainConfig((p) => ({ ...p, gradientCheckpointing: e.target.checked }))
                    }
                  />
                  Gradient checkpointing
                </label>
              </div>
              <div className="flex items-center gap-2">
                {isRunning ? (
                  <>
                    <Button variant="secondary" onClick={() => void handlePauseTraining()}>
                      <Pause className="w-4 h-4" />
                      Pause
                    </Button>
                    <Button variant="danger" onClick={() => void handleCancelTraining()}>
                      <StopCircle className="w-4 h-4" />
                      Cancel training
                    </Button>
                  </>
                ) : (
                  <Button
                    variant="accent"
                    className="studio-generate"
                    loading={startingTraining}
                    disabled={!selectedDataset || approvedCount < 2 || !trainConfig.baseCheckpointPath}
                    onClick={() => void handleStartTraining()}
                  >
                    <Sparkles className="w-4 h-4" />
                    Start LoRA training
                  </Button>
                )}
              </div>
            </div>
          </Card>
        </div>
      )}

      {/* TAB 3: MONITOR & LOGS */}
      {tab === "monitor" && (
        <div className="space-y-4">
          {activeJob && (
            <Card className="studio-surface p-4 space-y-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <Badge
                    tone={
                      activeJob.status === "COMPLETED"
                        ? "success"
                        : activeJob.status === "FAILED"
                          ? "danger"
                          : "accent"
                    }
                  >
                    {activeJob.status}
                  </Badge>
                  <span className="font-mono text-xs text-fg-muted">
                    {activeJob.id} · epoch {activeJob.currentEpoch ?? 0}/{activeJob.totalEpochs ?? 0}
                  </span>
                </div>
                <div className="flex items-center gap-3">
                  {telemetry?.estimatedRemainingMs ? (
                    <span className="text-[11px] font-mono text-fg-subtle flex items-center gap-1">
                      <Clock className="w-3 h-3" />
                      ETA {formatRemainingMs(telemetry.estimatedRemainingMs)}
                    </span>
                  ) : null}
                  {isRunning && (
                    <>
                      <Button size="sm" variant="secondary" onClick={() => void handlePauseTraining()}>
                        <Pause className="w-3.5 h-3.5" />
                        Pause
                      </Button>
                      <Button size="sm" variant="danger" onClick={() => void handleCancelTraining()}>
                        <StopCircle className="w-3.5 h-3.5" />
                        Cancel
                      </Button>
                    </>
                  )}
                  {activeJob.status === "PAUSED" && (
                    <Button
                      size="sm"
                      variant="accent"
                      loading={startingTraining}
                      onClick={() =>
                        void handleStartTraining(
                          activeJob.outputAdapterPath || recoverableCheckpoint?.path
                        )
                      }
                    >
                      <Play className="w-3.5 h-3.5" />
                      Resume
                    </Button>
                  )}
                  {activeJob.status === "COMPLETED" && activeJob.outputAdapterPath && onUseLoraInCreate && (
                    <Button
                      size="sm"
                      variant="accent"
                      loading={installingPath === activeJob.outputAdapterPath}
                      onClick={async () => {
                        const src = activeJob.outputAdapterPath!;
                        setInstallingPath(src);
                        try {
                          const name = (src.split(/[\\/]/).pop() ?? "trained_lora").replace(/\.safetensors$/i, "");
                          const res = await window.kirea.installTrainedAdapterToVault({
                            sourcePath: src,
                            displayName: name,
                            characterId: activeJob.characterId,
                            triggerToken: activeJob.config?.triggerToken,
                            baseModelFamily: activeJob.baseModelFamily,
                          });
                          const freshModels = await window.kirea.listModels();
                          onModelsChanged?.(freshModels);
                          onUseLoraInCreate(res.relativePath, activeJob.config?.triggerToken);
                        } catch (err) {
                          onToast(err instanceof Error ? err.message : String(err), "error");
                        } finally {
                          setInstallingPath(null);
                        }
                      }}
                    >
                      <Sparkles className="w-3.5 h-3.5" />
                      Install &amp; Use in Create
                    </Button>
                  )}
                </div>
              </div>
              <div className="h-2 bg-surface-subtle rounded-full overflow-hidden">
                <div
                  className="h-full bg-accent rounded-full transition-[width] duration-300"
                  style={{ width: `${progressPercent}%` }}
                />
              </div>
              <div className="flex items-center justify-between font-mono text-[11px] text-fg-subtle">
                <span>
                  Step {activeJob.progressStep}/{activeJob.progressMax}
                </span>
                <span>
                  Loss {typeof activeJob.loss === "number" ? activeJob.loss.toFixed(4) : "—"}
                </span>
              </div>
              {liveHardware?.available && (
                <div className="rounded-md border border-border bg-bg p-2 space-y-1.5 font-mono text-[10px]">
                  <div className="flex flex-wrap items-center justify-between gap-2 text-fg-muted">
                    <span>{liveHardware.name}</span>
                    <span>
                      VRAM {(liveHardware.vramUsedMB / 1024).toFixed(1)} /{" "}
                      {(liveHardware.vramTotalMB / 1024).toFixed(1)} GB (
                      {(liveHardware.vramFreeMB / 1024).toFixed(1)} GB free)
                      {typeof liveHardware.gpuUtilizationPct === "number"
                        ? ` · GPU ${Math.round(liveHardware.gpuUtilizationPct)}%`
                        : ""}
                      {typeof liveHardware.gpuTempC === "number"
                        ? ` · ${Math.round(liveHardware.gpuTempC)}°C`
                        : ""}
                    </span>
                  </div>
                  <div className="h-1.5 bg-surface-subtle rounded-full overflow-hidden">
                    <div
                      className="h-full bg-accent/80 rounded-full transition-[width] duration-300"
                      style={{
                        width: `${Math.min(
                          100,
                          Math.round(
                            (liveHardware.vramUsedMB / Math.max(1, liveHardware.vramTotalMB)) * 100
                          )
                        )}%`,
                      }}
                    />
                  </div>
                </div>
              )}
              {activeJob.errorMessage && (
                <p className="text-small text-danger">{activeJob.errorMessage}</p>
              )}
            </Card>
          )}

          <LiveLossGraph telemetry={telemetry} activeJob={activeJob} />

          <div className="rounded-lg border border-border bg-well p-3 space-y-2">
            <div className="flex items-center justify-between text-xs font-mono text-fg-muted border-b border-border pb-1.5">
              <span className="flex items-center gap-1.5">
                <Terminal className="w-3.5 h-3.5 text-accent" /> Training logs (UTF-8)
              </span>
              <div className="flex items-center gap-2">
                <span className="text-[10px]">{trainLogs.length} lines</span>
                <button
                  type="button"
                  onClick={() => {
                    void navigator.clipboard?.writeText(trainLogs.join("\n"));
                    onToast("Copied training logs.");
                  }}
                  className="text-fg-subtle hover:text-fg cursor-pointer"
                  title="Copy logs"
                >
                  <Copy className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>
            <div className="h-56 overflow-y-auto font-mono text-[11px] text-fg space-y-0.5 leading-relaxed">
              {trainLogs.length === 0 ? (
                <span className="text-fg-subtle italic">
                  {activeJob?.logsText ? activeJob.logsText : "No live logs yet."}
                </span>
              ) : (
                trainLogs.map((line, idx) => (
                  <div key={idx} className="break-all">
                    {line}
                  </div>
                ))
              )}
              <div ref={logsEndRef} />
            </div>
          </div>

          {jobs.length > 0 && (
            <Card className="studio-surface p-4 space-y-2">
              <div className="label-mono text-label">Run history</div>
              <div className="space-y-1.5 max-h-56 overflow-y-auto">
                {jobs.map((job) => (
                  <div
                    key={job.id}
                    className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-bg p-2 text-xs font-mono"
                  >
                    <div className="flex items-center gap-2 min-w-0">
                      <Badge
                        tone={
                          job.status === "COMPLETED"
                            ? "success"
                            : job.status === "FAILED"
                              ? "danger"
                              : "warning"
                        }
                      >
                        {job.status}
                      </Badge>
                      <span className="truncate">{job.id}</span>
                    </div>
                    <span className="text-[11px] text-fg-subtle">
                      {job.progressStep}/{job.progressMax} steps · ep {job.currentEpoch ?? 0}/{job.totalEpochs ?? 0}
                    </span>
                  </div>
                ))}
              </div>
            </Card>
          )}
        </div>
      )}

      {/* TAB 4: CHECKPOINTS & ADAPTERS */}
      {tab === "checkpoints" && (
        <div className="grid grid-cols-1 xl:grid-cols-2 gap-4">
          <Card className="studio-surface p-4 space-y-3">
            <div className="flex items-center justify-between">
              <div className="label-mono text-label">Saved checkpoints ({checkpoints.length})</div>
              <Button size="sm" variant="ghost" onClick={() => void refreshData()}>
                <RefreshCw className="w-3.5 h-3.5" />
              </Button>
            </div>
            {checkpoints.length === 0 ? (
              <p className="text-small text-fg-subtle">
                No LoRA checkpoints saved yet. Set <b>Save every N epochs</b> above 0 to keep resumable epoch snapshots.
              </p>
            ) : (
              <div className="space-y-2 max-h-96 overflow-y-auto">
                {checkpoints.map((ckpt) => (
                  <div
                    key={ckpt.path}
                    className="rounded-lg border border-border bg-bg p-3 space-y-2"
                  >
                    <div className="flex items-start justify-between gap-2">
                      <div className="flex items-start gap-2.5 min-w-0">
                        {ckpt.previewImagePath && (
                          <button
                            type="button"
                            onClick={() => setPreviewModalCkpt(ckpt)}
                            className="shrink-0 rounded-md overflow-hidden border border-border hover:border-accent cursor-pointer"
                            title="View checkpoint preview"
                          >
                            <img
                              src={toMediaUrl(ckpt.previewImagePath)}
                              alt={`Preview for ${ckpt.fileName}`}
                              className="w-12 h-14 object-cover bg-surface-subtle"
                              loading="lazy"
                            />
                          </button>
                        )}
                        <div className="min-w-0">
                          <div className="font-mono text-xs font-semibold text-fg truncate">
                            {ckpt.fileName}
                          </div>
                          <div className="font-mono text-[10px] text-fg-subtle">
                            {ckpt.datasetSlug} · {formatFileSize(ckpt.sizeBytes)}
                            {ckpt.epochNumber !== null ? ` · epoch ${ckpt.epochNumber}` : " · final"}
                          </div>
                        </div>
                      </div>
                      <button
                        type="button"
                        onClick={() => setPendingDeleteCkpt(ckpt)}
                        className="p-1 text-fg-subtle hover:text-danger cursor-pointer"
                        title="Delete checkpoint"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                    <div className="flex flex-wrap gap-1.5">
                      <Button
                        size="sm"
                        variant="secondary"
                        onClick={() => {
                          setTrainConfig((p) => ({ ...p, resumeFromCheckpoint: ckpt.path }));
                          setTab("configure");
                          onToast(`Selected ${ckpt.fileName} to resume.`);
                        }}
                      >
                        <RotateCcw className="w-3 h-3" />
                        Resume
                      </Button>
                      <Button
                        size="sm"
                        variant="primary"
                        loading={installingPath === ckpt.path}
                        onClick={() => {
                          const inferredFamily = ckpt.fileName.toLowerCase().includes("_anima_")
                            ? "anima"
                            : activeJob?.baseModelFamily || trainConfig.baseModelFamily;
                          void handleInstallToVault(
                            ckpt.path,
                            ckpt.fileName.replace(/\.safetensors$/i, ""),
                            selectedDataset?.triggerToken,
                            inferredFamily
                          );
                        }}
                      >
                        <PackagePlus className="w-3 h-3" />
                        Install to Model Hub
                      </Button>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </Card>

          <Card className="studio-surface p-4 space-y-3">
            <div className="label-mono text-label">Completed adapters ({adapters.length})</div>
            {adapters.length === 0 ? (
              <p className="text-small text-fg-subtle">
                Completed LoRA runs register here automatically with one-click Model Hub install and Create handoff.
              </p>
            ) : (
              <div className="space-y-2 max-h-96 overflow-y-auto">
                {adapters.map((adapter) => {
                  const fileName = adapter.fileLocation.split(/[\\/]/).pop() ?? adapter.triggerToken;
                  return (
                    <div
                      key={adapter.id}
                      className="rounded-lg border border-border bg-bg p-3 space-y-2"
                    >
                      <div className="flex items-start justify-between gap-2">
                        <div className="min-w-0">
                          <div className="flex items-center gap-1.5">
                            <Badge tone="accent">{adapter.baseModelFamily.toUpperCase()}</Badge>
                            <span className="font-mono text-xs font-semibold text-fg truncate">
                              {adapter.triggerToken}
                            </span>
                          </div>
                          <div className="font-mono text-[10px] text-fg-subtle truncate mt-0.5">
                            r{adapter.rank}/a{adapter.alpha} · {adapter.fileLocation}
                          </div>
                        </div>
                        <button
                          type="button"
                          onClick={() => void handleDeleteAdapter(adapter.characterId, adapter.id)}
                          className="p-1 text-fg-subtle hover:text-danger cursor-pointer"
                          title="Delete adapter record"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      </div>
                      <div className="flex flex-wrap gap-1.5">
                        <Button
                          size="sm"
                          variant="primary"
                          loading={installingPath === adapter.fileLocation}
                          onClick={() =>
                            void handleInstallToVault(
                              adapter.fileLocation,
                              fileName.replace(/\.safetensors$/i, ""),
                              adapter.triggerToken,
                              adapter.baseModelFamily
                            )
                          }
                        >
                          <PackagePlus className="w-3 h-3" />
                          Install to Model Hub
                        </Button>
                        {onUseLoraInCreate && (
                          <Button
                            size="sm"
                            variant="secondary"
                            onClick={async () => {
                              try {
                                const res = await window.kirea.installTrainedAdapterToVault({
                                  sourcePath: adapter.fileLocation,
                                  displayName: fileName.replace(/\.safetensors$/i, ""),
                                  characterId: adapter.characterId,
                                  triggerToken: adapter.triggerToken,
                                  baseModelFamily: adapter.baseModelFamily,
                                });
                                const freshModels = await window.kirea.listModels();
                                onModelsChanged?.(freshModels);
                                onUseLoraInCreate(res.relativePath, adapter.triggerToken);
                              } catch (err) {
                                onToast(
                                  err instanceof Error ? err.message : String(err),
                                  "error"
                                );
                              }
                            }}
                          >
                            <Sparkles className="w-3 h-3" />
                            Use in Create
                          </Button>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </Card>
        </div>
      )}

      {/* Create Dataset Modal */}
      <Modal
        open={createOpen}
        onClose={() => setCreateOpen(false)}
        title="New LoRA training dataset"
        maxWidthClass="max-w-lg"
      >
        <div className="space-y-3">
          <div className="space-y-1">
            <label className="text-[10px] font-mono uppercase text-fg-subtle">Dataset name</label>
            <Input
              value={newDsName}
              onChange={(e) => setNewDsName(e.target.value)}
              placeholder="e.g. Atelier Style Study"
            />
          </div>
          <div className="space-y-1">
            <label className="text-[10px] font-mono uppercase text-fg-subtle">Trigger token</label>
            <Input
              value={newDsTrigger}
              onChange={(e) => setNewDsTrigger(e.target.value)}
              placeholder="e.g. atelier_style"
            />
          </div>
          <div className="space-y-1">
            <label className="text-[10px] font-mono uppercase text-fg-subtle">Base architecture</label>
            <Select
              value={newDsArch}
              onChange={(e) =>
                setNewDsArch(e.target.value as "illustrious" | "sdxl" | "pony" | "anima")
              }
            >
              <option value="illustrious">Illustrious XL</option>
              <option value="sdxl">SDXL 1.0</option>
              <option value="pony">Pony Diffusion</option>
              <option value="anima">Anima (28-block DiT)</option>
            </Select>
          </div>
          {trainableCheckpoints.length > 0 && (
            <div className="space-y-1">
              <label className="text-[10px] font-mono uppercase text-fg-subtle">
                Preferred base checkpoint (optional)
              </label>
              <Select
                value={newDsCheckpoint}
                onChange={(e) => setNewDsCheckpoint(e.target.value)}
              >
                <option value="">Choose later</option>
                {trainableCheckpoints.map((ckpt) => (
                  <option key={ckpt.id} value={ckpt.filePath}>
                    {ckpt.relativePath}
                  </option>
                ))}
              </Select>
            </div>
          )}
          <div className="flex justify-end gap-2 pt-2">
            <Button variant="secondary" onClick={() => setCreateOpen(false)}>
              Cancel
            </Button>
            <Button variant="accent" onClick={() => void handleCreateDataset()}>
              Create dataset
            </Button>
          </div>
        </div>
      </Modal>

      {/* Library Multi-Picker Modal */}
      <Modal
        open={libraryPickerOpen}
        onClose={() => setLibraryPickerOpen(false)}
        title={`Add Library images (${pickedImageIds.size} selected)`}
        maxWidthClass="max-w-3xl"
      >
        <div className="space-y-3">
          <p className="text-[11px] text-fg-muted">
            Selected images automatically inherit their saved generation prompt as an editable starting caption.
          </p>
          <div className="grid grid-cols-3 sm:grid-cols-4 gap-2 max-h-[55vh] overflow-y-auto pr-1">
            {images.slice(0, 80).map((img) => {
              const selected = pickedImageIds.has(img.id);
              return (
                <button
                  key={img.id}
                  type="button"
                  onClick={() => {
                    setPickedImageIds((prev) => {
                      const next = new Set(prev);
                      if (next.has(img.id)) next.delete(img.id);
                      else next.add(img.id);
                      return next;
                    });
                  }}
                  className={`relative rounded-lg overflow-hidden border aspect-square cursor-pointer ${
                    selected ? "border-accent ring-2 ring-accent/40" : "border-border hover:border-border-strong"
                  }`}
                >
                  <img
                    src={toMediaUrl(img.filePath)}
                    alt={img.prompt || img.fileName}
                    className="w-full h-full object-cover"
                    loading="lazy"
                  />
                  {selected && (
                    <div className="absolute top-1 right-1 w-5 h-5 rounded-full bg-accent text-accent-fg flex items-center justify-center">
                      <CheckCircle2 className="w-3.5 h-3.5" />
                    </div>
                  )}
                </button>
              );
            })}
          </div>
          <div className="flex justify-end gap-2">
            <Button variant="secondary" onClick={() => setLibraryPickerOpen(false)}>
              Cancel
            </Button>
            <Button
              variant="accent"
              disabled={pickedImageIds.size === 0}
              onClick={() => void handleAddFromLibrary()}
            >
              Add {pickedImageIds.size} image{pickedImageIds.size === 1 ? "" : "s"}
            </Button>
          </div>
        </div>
      </Modal>

      <Modal
        open={Boolean(previewModalCkpt?.previewImagePath)}
        onClose={() => setPreviewModalCkpt(null)}
        title={previewModalCkpt?.fileName ?? "Checkpoint preview"}
        maxWidthClass="max-w-xl"
      >
        {previewModalCkpt?.previewImagePath && (
          <div className="space-y-2">
            <img
              src={toMediaUrl(previewModalCkpt.previewImagePath)}
              alt={`Preview for ${previewModalCkpt.fileName}`}
              className="w-full max-h-[70vh] object-contain rounded-lg border border-border bg-well"
            />
            <div className="font-mono text-[11px] text-fg-subtle flex items-center justify-between">
              <span>
                {previewModalCkpt.epochNumber !== null
                  ? `Epoch ${previewModalCkpt.epochNumber}`
                  : "Final checkpoint"}
              </span>
              <span>{formatFileSize(previewModalCkpt.sizeBytes)}</span>
            </div>
          </div>
        )}
      </Modal>

      <ConfirmDialog
        open={Boolean(pendingDeleteDs)}
        onClose={() => setPendingDeleteDs(null)}
        onConfirm={() => {
          if (pendingDeleteDs) void handleDeleteDataset(pendingDeleteDs);
        }}
        title="Delete training dataset"
        description="Removes the dataset record and its reference links. Original images on disk and trained checkpoints are preserved."
        confirmLabel="Delete dataset"
      />

      <ConfirmDialog
        open={Boolean(pendingDeleteCkpt)}
        onClose={() => setPendingDeleteCkpt(null)}
        onConfirm={() => {
          if (pendingDeleteCkpt) void handleDeleteCheckpoint(pendingDeleteCkpt);
        }}
        title="Delete LoRA checkpoint"
        description="Permanently deletes this .safetensors checkpoint file from the managed training directory."
        confirmLabel="Delete checkpoint"
      />
    </div>
  );
};
