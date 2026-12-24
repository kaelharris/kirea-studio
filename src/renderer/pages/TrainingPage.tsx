import React, { useEffect, useRef, useState } from "react";
import {
  Activity,
  Clock,
  Cpu,
  Database,
  Sparkles,
  StopCircle,
  Terminal,
  Trash2,
} from "lucide-react";
import type { TrainingDatasetSummary } from "../../shared/api";
import type {
  CharacterAdapter,
  CharacterTrainingConfig,
  CharacterTrainingJob,
  CharacterTrainingTelemetry,
  TrainingPreflightResult,
} from "../../shared/types";
import { Badge, Button, Input, Select } from "../components/ui/Primitives";

const MAX_TRAIN_LOG_LINES = 1000;

function formatRemainingMs(ms?: number | null): string {
  if (ms === undefined || ms === null || Number.isNaN(ms) || ms <= 0) {
    return "Calculating...";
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
      <div className="w-full h-44 border border-border rounded-lg bg-[#0B0C10] flex flex-col items-center justify-center text-fg-subtle font-mono text-xs space-y-1.5 p-4">
        <Activity className="w-6 h-6 text-accent/50 animate-pulse" />
        <span className="text-fg font-semibold">Live Training Telemetry Graph</span>
        <span className="text-[11px] text-fg-subtle text-center">
          Step loss and smoothed EMA curves plot as diffusion training steps execute.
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
  const width = 600;
  const height = 180;
  const padLeft = 45;
  const padRight = 15;
  const padTop = 15;
  const padBottom = 25;
  const chartW = width - padLeft - padRight;
  const chartH = height - padTop - padBottom;
  const getX = (step: number) => padLeft + (step / totalSteps) * chartW;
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
    <div className="border border-border rounded-lg bg-[#0B0C10] p-3 space-y-2">
      <div className="flex items-center justify-between text-xs font-mono border-b border-border/40 pb-2">
        <span className="flex items-center gap-1.5 font-bold text-fg">
          <Activity className="w-3.5 h-3.5 text-accent" /> Live Loss Curves
        </span>
        <span className="text-[11px] text-accent">
          EMA: <b>{ema.toFixed(4)}</b>
        </span>
      </div>
      <svg viewBox={`0 0 ${width} ${height}`} className="w-full h-40">
        <path d={rawPath} fill="none" stroke="rgba(120,160,255,0.4)" strokeWidth="1.5" />
        <path d={smoothedPath} fill="none" stroke="var(--accent)" strokeWidth="2" />
      </svg>
    </div>
  );
}

interface TrainingPageProps {
  onToast: (message: string, tone?: "info" | "error") => void;
}

export const TrainingPage: React.FC<TrainingPageProps> = ({ onToast }) => {
  const [datasets, setDatasets] = useState<TrainingDatasetSummary[]>([]);
  const [selectedDatasetId, setSelectedDatasetId] = useState<string>("");
  const [adapters, setAdapters] = useState<CharacterAdapter[]>([]);
  const [jobs, setJobs] = useState<CharacterTrainingJob[]>([]);
  const [preflight, setPreflight] = useState<TrainingPreflightResult | null>(null);
  const [checkingPreflight, setCheckingPreflight] = useState(false);
  const [startingTraining, setStartingTraining] = useState(false);
  const [telemetry, setTelemetry] = useState<CharacterTrainingTelemetry | null>(null);
  const [trainLogs, setTrainLogs] = useState<string[]>([]);
  const logsEndRef = useRef<HTMLDivElement | null>(null);

  const [trainConfig, setTrainConfig] = useState<CharacterTrainingConfig>({
    baseModelFamily: "illustrious",
    baseCheckpointPath: "",
    triggerToken: "",
    epochs: 10,
    rank: 16,
    alpha: 16,
    resolution: 1024,
    learningRate: 0.0001,
    batchSize: 1,
    precision: "fp16",
    saveEveryNEpochs: 0,
    gradientAccumulationSteps: 1,
    gradientCheckpointing: true,
  });

  const activeJob = jobs.find((j) => j.status === "RUNNING" || j.status === "QUEUED") ?? jobs[0] ?? null;
  const activeJobIdRef = useRef<string | null>(null);
  activeJobIdRef.current = activeJob?.id ?? null;

  const refreshData = async (): Promise<void> => {
    try {
      const [loadedDatasets, loadedJobs, loadedAdapters] = await Promise.all([
        window.kirea.listTrainingDatasets(),
        window.kirea.listTrainingJobs(),
        window.kirea.listTrainingAdapters(),
      ]);
      setDatasets(loadedDatasets);
      setJobs(loadedJobs);
      setAdapters(loadedAdapters);
      setSelectedDatasetId((prev) => prev || loadedDatasets[0]?.id || "");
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
          onToast("LoRA training completed.");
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
  }, []);

  useEffect(() => {
    logsEndRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [trainLogs.length]);

  const selectedDataset = datasets.find((d) => d.id === selectedDatasetId) ?? null;

  const handleRunPreflight = async (): Promise<void> => {
    if (!selectedDatasetId) {
      onToast("Select an existing training dataset first.", "error");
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

  const handleStartTraining = async (): Promise<void> => {
    if (!selectedDatasetId) return;
    setStartingTraining(true);
    setTrainLogs([]);
    setTelemetry(null);
    try {
      const created = await window.kirea.startCharacterTraining(selectedDatasetId, trainConfig);
      setJobs((prev) => [created, ...prev.filter((j) => j.id !== created.id)]);
      activeJobIdRef.current = created.id;
      onToast("Started local LoRA training.");
    } catch (error) {
      onToast(error instanceof Error ? error.message : String(error), "error");
    } finally {
      setStartingTraining(false);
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

  const handleDeleteAdapter = async (characterId: string, adapterId: string): Promise<void> => {
    try {
      await window.kirea.deleteTrainingAdapter(characterId, adapterId);
      setAdapters((prev) => prev.filter((a) => a.id !== adapterId));
      onToast("Removed adapter record.");
    } catch (error) {
      onToast(error instanceof Error ? error.message : String(error), "error");
    }
  };

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h1 className="text-xl font-bold text-fg">Training</h1>
          <p className="text-xs text-fg-muted">
            Local SDXL / Illustrious / Pony LoRA training via kohya sd-scripts. Existing datasets and adapters remain preserved.
          </p>
        </div>
        <Button size="sm" variant="secondary" loading={checkingPreflight} onClick={() => void handleRunPreflight()}>
          Preflight Check
        </Button>
      </div>

      <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
        <div className="p-4 rounded-xl border border-border bg-surface space-y-3">
          <div className="flex items-center gap-1.5 text-xs font-mono font-bold uppercase tracking-wider text-fg">
            <Database className="w-3.5 h-3.5 text-accent" /> Preserved Datasets
          </div>
          {datasets.length === 0 ? (
            <p className="text-xs text-fg-muted">
              No preserved training datasets were found in this profile database.
            </p>
          ) : (
            <Select
              value={selectedDatasetId}
              onChange={(e) => setSelectedDatasetId(e.target.value)}
              className="h-9 text-xs"
            >
              {datasets.map((ds) => (
                <option key={ds.id} value={ds.id}>
                  {ds.name} ({ds.referenceCount} refs · {ds.architecture})
                </option>
              ))}
            </Select>
          )}

          {selectedDataset && (
            <div className="text-[11px] font-mono text-fg-subtle space-y-1">
              <div>References: <b className="text-fg">{selectedDataset.referenceCount}</b></div>
              <div>Trigger words: <b className="text-fg">{selectedDataset.triggerWords.join(", ") || "auto"}</b></div>
            </div>
          )}

          <div className="pt-2 border-t border-border space-y-2">
            <span className="text-[10px] font-mono uppercase tracking-wider text-label block">
              Saved LoRA Adapters ({adapters.length})
            </span>
            <div className="space-y-1.5 max-h-48 overflow-y-auto">
              {adapters.length === 0 ? (
                <span className="text-[11px] text-fg-subtle block">No trained adapters yet.</span>
              ) : (
                adapters.map((a) => (
                  <div
                    key={a.id}
                    className="p-2 rounded-lg border border-border bg-surface-subtle flex items-center justify-between text-xs gap-2"
                  >
                    <div className="font-mono min-w-0">
                      <span className="font-bold text-accent">[{a.baseModelFamily.toUpperCase()}]</span>{" "}
                      {a.triggerToken}
                      <div className="text-[10px] text-fg-subtle truncate">{a.fileLocation}</div>
                    </div>
                    <button
                      type="button"
                      onClick={() => void handleDeleteAdapter(a.characterId, a.id)}
                      className="text-danger hover:opacity-80 p-1 cursor-pointer"
                      aria-label="Delete adapter record"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                ))
              )}
            </div>
          </div>
        </div>

        <div className="p-4 rounded-xl border border-border bg-surface space-y-3">
          <div className="flex items-center gap-1.5 text-xs font-mono font-bold uppercase tracking-wider text-fg">
            <Cpu className="w-3.5 h-3.5 text-accent" /> Training Parameters
          </div>

          {preflight && (
            <div className="p-2.5 rounded-lg border border-border bg-surface-subtle font-mono text-[11px] space-y-1">
              <div>GPU: <b>{preflight.gpuName}</b> ({Math.round(preflight.vramTotalMB / 1024)} GB VRAM)</div>
              <div>CUDA: <b className="text-accent">{preflight.cudaAvailable ? "Ready" : "Unavailable"}</b></div>
              <div>Free Disk: <b>{preflight.diskFreeGB} GB</b></div>
              {preflight.blockers.length > 0 && (
                <div className="text-danger">{preflight.blockers.join(" ")}</div>
              )}
            </div>
          )}

          <div className="grid grid-cols-2 gap-2 text-xs">
            <div>
              <label className="text-[10px] font-mono text-fg-subtle block uppercase">Base Architecture</label>
              <Select
                value={trainConfig.baseModelFamily}
                onChange={(e) => setTrainConfig((p) => ({ ...p, baseModelFamily: e.target.value }))}
                className="h-8 text-xs font-mono"
              >
                <option value="illustrious">Illustrious XL</option>
                <option value="sdxl">SDXL 1.0</option>
                <option value="pony">Pony Diffusion</option>
              </Select>
            </div>
            <div>
              <label className="text-[10px] font-mono text-fg-subtle block uppercase">Epochs</label>
              <Input
                type="number"
                value={trainConfig.epochs}
                onChange={(e) => setTrainConfig((p) => ({ ...p, epochs: Number(e.target.value) }))}
                className="h-8 text-xs font-mono"
              />
            </div>
            <div>
              <label className="text-[10px] font-mono text-fg-subtle block uppercase">Rank / Alpha</label>
              <Input
                value={`${trainConfig.rank} / ${trainConfig.alpha}`}
                disabled
                className="h-8 text-xs font-mono opacity-80"
              />
            </div>
            <div>
              <label className="text-[10px] font-mono text-fg-subtle block uppercase">Resolution</label>
              <Input
                type="number"
                value={trainConfig.resolution}
                onChange={(e) => setTrainConfig((p) => ({ ...p, resolution: Number(e.target.value) }))}
                className="h-8 text-xs font-mono"
              />
            </div>
          </div>

          <div className="pt-2 flex flex-wrap items-center justify-between border-t border-border gap-2">
            <div className="flex items-center gap-2">
              {activeJob?.status === "RUNNING" ? (
                <Button variant="danger" size="sm" onClick={() => void handleCancelTraining()}>
                  <StopCircle className="w-3.5 h-3.5" />
                  Cancel Training
                </Button>
              ) : (
                <Button
                  variant="accent"
                  size="sm"
                  onClick={() => void handleStartTraining()}
                  loading={startingTraining}
                  disabled={!selectedDataset || selectedDataset.referenceCount < 2 || activeJob?.status === "QUEUED"}
                >
                  <Sparkles className="w-3.5 h-3.5" />
                  Start LoRA Training
                </Button>
              )}
              {activeJob && (
                <Badge tone={activeJob.status === "RUNNING" || activeJob.status === "COMPLETED" ? "accent" : "warning"}>
                  {activeJob.status}
                </Badge>
              )}
            </div>
            {telemetry?.estimatedRemainingMs ? (
              <span className="text-[11px] font-mono text-fg-subtle flex items-center gap-1">
                <Clock className="w-3 h-3" />
                {formatRemainingMs(telemetry.estimatedRemainingMs)}
              </span>
            ) : null}
          </div>

          {activeJob?.status === "RUNNING" && (
            <LiveLossGraph telemetry={telemetry} activeJob={activeJob} />
          )}
        </div>
      </div>

      <div className="rounded-xl border border-border bg-[#0B0C10] p-3 space-y-2">
        <div className="flex items-center justify-between text-xs font-mono text-[#F2F2EE]/70 border-b border-border/40 pb-1">
          <span className="flex items-center gap-1.5">
            <Terminal className="w-3.5 h-3.5 text-accent" /> Training Logs
          </span>
          <span className="text-[10px]">{trainLogs.length} lines</span>
        </div>
        <div className="h-36 overflow-y-auto font-mono text-[11px] text-[#F2F2EE]/90 space-y-0.5 leading-relaxed">
          {trainLogs.length === 0 ? (
            <span className="text-fg-subtle italic">No active training logs.</span>
          ) : (
            trainLogs.map((line, idx) => (
              <div key={idx} className="break-all">{line}</div>
            ))
          )}
          <div ref={logsEndRef} />
        </div>
      </div>
    </div>
  );
};
