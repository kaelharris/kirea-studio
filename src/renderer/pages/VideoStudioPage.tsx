import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  Clapperboard,
  Download,
  Film,
  FolderOpen,
  Heart,
  ImagePlus,
  Layers,
  Play,
  RefreshCw,
  Square,
  Trash2,
  Wand2,
} from "lucide-react";
import {
  ASPECT_RATIOS,
  CUSTOM_ASPECT_ID,
  resolveVideoDimensions,
} from "../../shared/aspect-ratios";
import {
  MOTION_CAMERA_PRESETS,
  MOTION_QUALITY_PRESETS,
  composeMotionPrompt,
  evaluateVideoReadiness,
  type MotionIntensity,
} from "../../shared/motion-presets";
import type {
  AppSettings,
  GeneratedImageRecord,
  GeneratedVideoRecord,
  GenerationJob,
  GenerationRequest,
  GpuStats,
  ModelRecord,
  RuntimeState,
  ValidationIssue,
  VideoContainerFormat,
  WorkflowTemplate,
} from "../../shared/types";
import {
  formatDurationSeconds,
  formatFileSize,
  resolveVideoFrameCount,
  videoDurationOptions,
} from "../../shared/video-utils";
import {
  Badge,
  Button,
  Card,
  ConfirmDialog,
  EmptyState,
  Input,
  Modal,
  SectionHeader,
  Select,
  SliderField,
  Textarea,
} from "../components/ui/Primitives";
import { getModelDisplayName } from "../../shared/model-utils";
import type { ModelHubFilterRequest } from "../components/create/create-helpers";
import { toMediaUrl } from "../utils/format";

interface VideoStudioPageProps {
  workflows: WorkflowTemplate[];
  models: ModelRecord[];
  images?: GeneratedImageRecord[];
  settings: AppSettings;
  runtime: RuntimeState;
  hardware: GpuStats | null;
  jobs: GenerationJob[];
  initialVideoId?: string;
  initialStartFramePath?: string | null;
  onConsumeStartFrame?: () => void;
  onFocusApplied?: () => void;
  onOpenModels?: (filter?: ModelHubFilterRequest) => void;
  onToast: (message: string, tone?: "info" | "error") => void;
}

const ACTIVE_STATUSES = new Set([
  "IDLE",
  "VALIDATING",
  "SUBMITTING",
  "QUEUED",
  "RUNNING",
  "PROCESSING_OUTPUT",
]);

const STATUS_LABEL: Record<string, string> = {
  IDLE: "Preparing",
  VALIDATING: "Validating",
  SUBMITTING: "Submitting",
  QUEUED: "Queued",
  RUNNING: "Rendering",
  PROCESSING_OUTPUT: "Saving video",
  COMPLETED: "Completed",
  FAILED: "Failed",
  CANCELLED: "Cancelled",
};

const PLAYBACK_SPEEDS = [0.5, 1, 1.5, 2];

export const VideoStudioPage: React.FC<VideoStudioPageProps> = ({
  workflows,
  models,
  images = [],
  settings,
  runtime,
  hardware,
  jobs,
  initialVideoId,
  initialStartFramePath = null,
  onConsumeStartFrame,
  onFocusApplied,
  onOpenModels,
  onToast,
}) => {
  const videoWorkflows = useMemo(() => workflows.filter((wf) => wf.video), [workflows]);
  const [mode, setMode] = useState<"t2v" | "i2v">("t2v");
  const [workflowId, setWorkflowId] = useState("");

  const candidates = useMemo(
    () => videoWorkflows.filter((wf) => wf.mode === mode),
    [videoWorkflows, mode]
  );
  const wf = useMemo(() => {
    const explicit = candidates.find((c) => c.id === workflowId);
    if (explicit) return explicit;
    const firstReady = candidates.find((c) => evaluateVideoReadiness(c, models)?.ready);
    return firstReady ?? candidates[0] ?? null;
  }, [candidates, workflowId, models]);
  const spec = wf?.video ?? null;

  const [prompt, setPrompt] = useState("");
  const [negativePrompt, setNegativePrompt] = useState(
    "blurry, low quality, watermark, static, frozen frame, distorted anatomy"
  );
  const [checkpoint, setCheckpoint] = useState("");
  const [aspect, setAspect] = useState("16:9");
  const [customWidth, setCustomWidth] = useState(832);
  const [customHeight, setCustomHeight] = useState(480);
  const [durationSeconds, setDurationSeconds] = useState(2.06);
  const [format, setFormat] = useState<VideoContainerFormat>("mp4");
  const [seed, setSeed] = useState(42);
  const [randomSeed, setRandomSeed] = useState(true);
  const [steps, setSteps] = useState(30);
  const [cfg, setCfg] = useState(6);
  const [fpsOverride, setFpsOverride] = useState(16);
  const [sampler, setSampler] = useState("uni_pc");
  const [scheduler, setScheduler] = useState("simple");
  const [availableSamplers, setAvailableSamplers] = useState<string[]>([]);
  const [availableSchedulers, setAvailableSchedulers] = useState<string[]>([]);
  const [motionShift, setMotionShift] = useState(8.0);
  const [conditioningStrength, setConditioningStrength] = useState(1.0);
  const [cameraPreset, setCameraPreset] = useState("none");
  const [motionIntensity, setMotionIntensity] = useState<MotionIntensity>("balanced");
  const [inputImagePath, setInputImagePath] = useState<string | null>(null);
  const [libraryPickerOpen, setLibraryPickerOpen] = useState(false);
  const [issues, setIssues] = useState<ValidationIssue[]>([]);
  const [submitting, setSubmitting] = useState(false);

  const [videos, setVideos] = useState<GeneratedVideoRecord[]>([]);
  const [selectedVideoId, setSelectedVideoId] = useState<string | null>(null);
  const [pendingDelete, setPendingDelete] = useState<GeneratedVideoRecord | null>(null);
  const [playbackRate, setPlaybackRate] = useState(1);
  const [loopPlayback, setLoopPlayback] = useState(true);
  const videoRef = useRef<HTMLVideoElement | null>(null);

  const readiness = useMemo(
    () => (wf ? evaluateVideoReadiness(wf, models) : null),
    [wf, models]
  );

  const compatibleModels = useMemo(
    () =>
      wf
        ? models.filter((m) => m.installed && m.compatibleWorkflows.includes(wf.id))
        : [],
    [models, wf]
  );

  useEffect(() => {
    if (!initialStartFramePath) return;
    setMode("i2v");
    setInputImagePath(initialStartFramePath);
    onConsumeStartFrame?.();
  }, [initialStartFramePath, onConsumeStartFrame]);

  useEffect(() => {
    if (!wf) return;
    setWorkflowId(wf.id);
    setAspect(wf.video?.presets[0]?.id ?? "16:9");
    const specNow = wf.video;
    setDurationSeconds(
      specNow ? Number((specNow.defaultFrameCount / specNow.fps).toFixed(2)) : 2
    );
    setFormat(specNow?.formats[0] ?? "mp4");
    setCustomWidth(wf.defaults.width);
    setCustomHeight(wf.defaults.height);
    setSteps(wf.defaults.steps);
    setCfg(wf.defaults.cfg);
    setFpsOverride(specNow?.fps ?? 16);
    setSampler(wf.defaults.sampler);
    setScheduler(wf.defaults.scheduler);
    setMotionShift(8.0);
    setConditioningStrength(specNow?.family === "ltx25_distilled" ? 0.7 : 1.0);
    setIssues([]);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wf?.id]);

  useEffect(() => {
    if (!initialStartFramePath) return;
    setMode("i2v");
    setInputImagePath(initialStartFramePath);
    onConsumeStartFrame?.();
  }, [initialStartFramePath, onConsumeStartFrame]);

  useEffect(() => {
    if (!wf) return;
    if (!compatibleModels.some((m) => m.relativePath === checkpoint)) {
      setCheckpoint(compatibleModels[0]?.relativePath ?? "");
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wf?.id, models]);

  useEffect(() => {
    if (runtime.status !== "connected") return;
    let cancelled = false;
    void window.kirea
      .getSamplersAndSchedulers()
      .then((res) => {
        if (cancelled) return;
        setAvailableSamplers(res.samplers ?? []);
        setAvailableSchedulers(res.schedulers ?? []);
      })
      .catch(() => {
        // Leave fallback defaults when runtime does not report lists
      });
    return () => {
      cancelled = true;
    };
  }, [runtime.status]);

  useEffect(() => {
    let cancelled = false;
    void window.kirea.listVideos().then((list) => {
      if (cancelled) return;
      setVideos(list);
      const focus =
        initialVideoId && list.some((video) => video.id === initialVideoId)
          ? initialVideoId
          : null;
      setSelectedVideoId((prev) => focus ?? prev ?? list[0]?.id ?? null);
      if (focus) onFocusApplied?.();
    });
    const unsubscribe = window.kirea.onVideoCreated((video) => {
      setVideos((prev) => [video, ...prev.filter((v) => v.id !== video.id)]);
      setSelectedVideoId(video.id);
    });
    return () => {
      cancelled = true;
      unsubscribe();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (videoRef.current) {
      videoRef.current.playbackRate = playbackRate;
    }
  }, [playbackRate, selectedVideoId]);

  const resolved = spec ? resolveVideoFrameCount(durationSeconds, spec) : null;

  const dimensions = useMemo(() => {
    if (!wf) return null;
    const template =
      aspect === CUSTOM_ASPECT_ID
        ? {
            ...wf,
            defaults: { ...wf.defaults, width: customWidth, height: customHeight },
          }
        : wf;
    return resolveVideoDimensions(aspect, template);
  }, [wf, aspect, customWidth, customHeight]);

  const durationOptions = useMemo(() => (spec ? videoDurationOptions(spec) : []), [spec]);

  const qualityPresets = useMemo(
    () => (spec ? MOTION_QUALITY_PRESETS[spec.family] : []),
    [spec]
  );

  const aspectOptions = useMemo(() => {
    if (!spec) return [];
    const curated = spec.presets.map((preset) => ({
      id: preset.id,
      label: `${preset.id} · ${preset.width}×${preset.height}`,
      curated: true,
    }));
    const ids = new Set(curated.map((c) => c.id));
    const extra = ASPECT_RATIOS.filter((ratio) => !ids.has(ratio.id)).map((ratio) => ({
      id: ratio.id,
      label: ratio.label,
      curated: false,
    }));
    return [...curated, ...extra, { id: CUSTOM_ASPECT_ID, label: "Custom", curated: false }];
  }, [spec]);

  const vramMB = hardware?.vramTotalMB ?? 0;
  const vramTooLow = Boolean(spec && vramMB > 0 && vramMB < spec.minVramMB);
  const vramBelowRecommended = Boolean(
    spec && vramMB > 0 && vramMB >= spec.minVramMB && vramMB < spec.recommendedVramMB
  );

  const activeJob = useMemo(
    () =>
      jobs
        .filter((job) => job.mode === "t2v" || job.mode === "i2v")
        .sort((a, b) => b.submittedAt.localeCompare(a.submittedAt))
        .find((job) => ACTIVE_STATUSES.has(job.status)) ?? null,
    [jobs]
  );

  const latestJob = useMemo(
    () =>
      jobs
        .filter((job) => job.mode === "t2v" || job.mode === "i2v")
        .sort((a, b) => b.submittedAt.localeCompare(a.submittedAt))[0] ?? null,
    [jobs]
  );

  const displayJob = activeJob ?? (latestJob?.status === "FAILED" ? latestJob : null);
  const selectedVideo =
    videos.find((video) => video.id === selectedVideoId) ?? videos[0] ?? null;

  const nativeModelMissing = compatibleModels.length === 0;
  const missingCompanions = readiness?.missingCompanions ?? [];

  const runtimeReadyOrAutoStart =
    runtime.status === "connected" || runtime.isConfiguredPathValid;

  const canSubmit =
    Boolean(wf) &&
    runtimeReadyOrAutoStart &&
    prompt.trim().length > 0 &&
    !nativeModelMissing &&
    (mode === "t2v" || Boolean(inputImagePath)) &&
    !vramTooLow &&
    !submitting;

  const applyQualityPreset = (presetId: string): void => {
    const preset = qualityPresets.find((p) => p.id === presetId);
    if (!preset) return;
    setDurationSeconds(preset.durationSeconds);
    setSteps(preset.steps);
    setCfg(preset.cfg);
    if (preset.fps !== undefined) setFpsOverride(preset.fps);
    if (preset.motionShift !== undefined) setMotionShift(preset.motionShift);
    if (preset.conditioningStrength !== undefined) {
      setConditioningStrength(preset.conditioningStrength);
    }
    onToast(`Applied "${preset.label}" motion preset.`);
  };

  const applyCameraHint = (): void => {
    if (cameraPreset === "none") return;
    const next = composeMotionPrompt(prompt, cameraPreset, motionIntensity);
    setPrompt(next);
    onToast("Added camera direction to prompt.");
  };

  const buildRequest = useCallback((): GenerationRequest | null => {
    if (!wf || !spec || !dimensions || !resolved) return null;
    const composedPrompt =
      cameraPreset === "none"
        ? prompt
        : composeMotionPrompt(prompt, cameraPreset, motionIntensity);
    return {
      workflowId: wf.id,
      mode: wf.mode,
      prompt: composedPrompt,
      negativePrompt,
      checkpoint,
      vae: null,
      loras: [],
      aspectRatio: aspect,
      width: dimensions.width,
      height: dimensions.height,
      steps,
      cfg,
      sampler,
      scheduler,
      seed,
      randomSeed,
      batchCount: 1,
      batchSize: 1,
      outputFormat: settings.defaultOutputFormat,
      inputImagePath: mode === "i2v" ? inputImagePath : null,
      denoise: 1,
      video: {
        fps: fpsOverride,
        frameCount: resolved.frameCount,
        durationSeconds: resolved.durationSeconds,
        format,
        motionShift: spec.family === "wan21_t2v" ? motionShift : undefined,
        conditioningStrength: mode === "i2v" ? conditioningStrength : undefined,
        cameraPreset: cameraPreset === "none" ? undefined : cameraPreset,
      },
    };
  }, [
    wf,
    spec,
    dimensions,
    resolved,
    cameraPreset,
    motionIntensity,
    prompt,
    negativePrompt,
    checkpoint,
    aspect,
    steps,
    cfg,
    sampler,
    scheduler,
    seed,
    randomSeed,
    settings.defaultOutputFormat,
    mode,
    inputImagePath,
    fpsOverride,
    format,
    motionShift,
    conditioningStrength,
  ]);

  const handleGenerate = async (): Promise<void> => {
    const request = buildRequest();
    if (!request) return;
    setSubmitting(true);
    try {
      const validation = await window.kirea.validateJob(request);
      setIssues(validation);
      if (validation.some((issue) => issue.severity === "error")) {
        onToast("Resolve the blocking video validation issues first.", "error");
        return;
      }
      await window.kirea.submitJob(request);
      onToast("Video job queued via Resource Engine.");
    } catch (err) {
      onToast(err instanceof Error ? err.message : "Could not submit video job.", "error");
    } finally {
      setSubmitting(false);
    }
  };

  const handlePickImage = async (): Promise<void> => {
    const picked = await window.kirea.pickImage();
    if (picked) setInputImagePath(picked);
  };

  const handleCancel = async (jobId: string): Promise<void> => {
    await window.kirea.cancelJob(jobId);
  };

  const handleToggleFavorite = async (video: GeneratedVideoRecord): Promise<void> => {
    const updated = await window.kirea.toggleVideoFavorite(video.id);
    if (updated) {
      setVideos((prev) => prev.map((v) => (v.id === updated.id ? updated : v)));
    }
  };

  const handleDelete = async (video: GeneratedVideoRecord): Promise<void> => {
    await window.kirea.deleteVideo(video.id);
    setVideos((prev) => prev.filter((v) => v.id !== video.id));
    setSelectedVideoId((prev) => (prev === video.id ? null : prev));
    onToast("Deleted video and sidecar metadata.");
  };

  const handleExport = async (video: GeneratedVideoRecord): Promise<void> => {
    const saved = await window.kirea.exportVideo(video.id);
    if (saved) onToast(`Exported to ${saved}`);
  };

  const stepFrame = (delta: -1 | 1): void => {
    const el = videoRef.current;
    if (!el || !selectedVideo) return;
    el.pause();
    const stepSeconds = 1 / Math.max(1, selectedVideo.fps || 24);
    el.currentTime = Math.max(
      0,
      Math.min(el.duration || Infinity, el.currentTime + delta * stepSeconds)
    );
  };

  const activePercent = displayJob
    ? displayJob.progressMax > 0
      ? Math.min(100, (displayJob.progressStep / displayJob.progressMax) * 100)
      : 0
    : 0;

  const samplerChoices = availableSamplers.length > 0 ? availableSamplers : [sampler, "euler", "uni_pc", "dpmpp_2m"];
  const schedulerChoices = availableSchedulers.length > 0 ? availableSchedulers : [scheduler, "normal", "simple", "karras"];

  return (
    <div className="space-y-4">
      <SectionHeader
        sticky
        compact
        title="Motion"
        subtitle="Model-aware text-to-video and image-to-video with camera controls, presets, and Resource Engine scheduling."
        actions={
          <div className="flex items-center gap-2">
            <Badge tone="neutral">
              {settings.resourceProfile} profile
            </Badge>
            <Badge tone={runtime.status === "connected" ? "success" : "neutral"}>
              <span
                className={`w-1.5 h-1.5 rounded-full ${
                  runtime.status === "connected" ? "bg-success" : "bg-fg-subtle"
                }`}
              />
              {runtime.status === "connected"
                ? `Engine v${runtime.comfyVersion ?? "ready"}`
                : "Standby"}
            </Badge>
            <Badge tone="accent">{videoWorkflows.length} workflows</Badge>
          </div>
        }
      />

      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="atelier-segmented" role="tablist" aria-label="Motion mode">
          {(
            [
              { id: "t2v" as const, label: "Text to Video" },
              { id: "i2v" as const, label: "Image to Video" },
            ]
          ).map((tab) => (
            <button
              key={tab.id}
              type="button"
              role="tab"
              aria-selected={mode === tab.id}
              data-active={mode === tab.id}
              onClick={() => setMode(tab.id)}
              className="atelier-seg-item"
            >
              {tab.label}
            </button>
          ))}
        </div>

        {qualityPresets.length > 0 && (
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="label-mono text-label mr-1">Preset</span>
            {qualityPresets.map((preset) => (
              <Button
                key={preset.id}
                size="sm"
                variant="secondary"
                onClick={() => applyQualityPreset(preset.id)}
                title={preset.description}
              >
                <Wand2 className="w-3 h-3" />
                {preset.label}
              </Button>
            ))}
          </div>
        )}
      </div>

      <div className="grid grid-cols-1 xl:grid-cols-[minmax(0,440px)_minmax(0,1fr)] gap-5 items-start">
        {/* CONTROL COLUMN */}
        <div className="space-y-4">
          <Card className="studio-surface p-4 space-y-4">
            <div className="space-y-2">
              <div className="label-mono text-label">Workflow</div>
              <Select
                value={wf?.id ?? ""}
                onChange={(e) => setWorkflowId(e.target.value)}
                disabled={candidates.length <= 1}
                aria-label="Video workflow"
              >
                {candidates.map((candidate) => (
                  <option key={candidate.id} value={candidate.id}>
                    {candidate.name}
                  </option>
                ))}
              </Select>
              {wf && <p className="text-small text-fg-muted leading-relaxed">{wf.description}</p>}
            </div>

            <div className="space-y-2">
              <div className="label-mono text-label">
                {spec?.family === "wan21_t2v"
                  ? "Wan diffusion model"
                  : spec?.family === "ltx25_distilled"
                    ? "LTX-2.5 diffusion model"
                    : "LTX-Video checkpoint"}
              </div>
              {compatibleModels.length > 0 ? (
                <Select
                  value={checkpoint}
                  onChange={(e) => setCheckpoint(e.target.value)}
                  aria-label="Video model"
                >
                  {compatibleModels.map((model) => (
                    <option key={model.id} value={model.relativePath}>
                      {getModelDisplayName(model)}
                    </option>
                  ))}
                </Select>
              ) : (
                <div className="rounded-lg border border-warning/30 bg-warning-soft p-3 space-y-2">
                  <div className="flex items-center gap-1.5 text-small font-semibold text-warning">
                    <AlertTriangle className="w-3.5 h-3.5" />
                    No compatible video model installed
                  </div>
                  <p className="text-small text-fg-muted leading-relaxed">
                    {spec?.family === "wan21_t2v"
                      ? "Install a Wan 2.1 1.3B diffusion model (e.g. wan2.1_t2v_1.3B_fp16.safetensors) in models/diffusion_models, then rescan Model Hub."
                      : spec?.family === "ltx25_distilled"
                        ? "Install the LTX-2.5 22B distilled diffusion model (e.g. ltx-2.5-22b-distilled-transformer-comfy-int8-convrot.safetensors) in models/diffusion_models, then rescan Model Hub."
                        : "Install an LTX-Video 2B checkpoint (e.g. ltx-video-2b-v0.9.5.safetensors) in models/checkpoints, then rescan Model Hub."}
                  </p>
                  {onOpenModels && (
                    <Button
                      size="sm"
                      variant="secondary"
                      onClick={() =>
                        onOpenModels({
                          category:
                            spec?.family === "wan21_t2v" || spec?.family === "ltx25_distilled"
                              ? "diffusion_model"
                              : "checkpoint",
                        })
                      }
                    >
                      <FolderOpen className="w-3.5 h-3.5" />
                      Open Model Hub
                    </Button>
                  )}
                </div>
              )}
            </div>

            {mode === "i2v" && (
              <div className="space-y-2 border-t border-border pt-3">
                <div className="flex items-center justify-between">
                  <div className="label-mono text-label">Start frame conditioning</div>
                  <Badge tone="neutral">Single frame</Badge>
                </div>
                {inputImagePath ? (
                  <div className="flex items-center gap-3 rounded-lg border border-border bg-bg p-2">
                    <img
                      src={toMediaUrl(inputImagePath)}
                      alt="Image-to-video source"
                      className="w-16 h-16 rounded-md object-contain object-center bg-surface-subtle p-0.5"
                    />
                    <div className="min-w-0 flex-1">
                      <div className="text-small font-medium text-fg truncate">
                        {inputImagePath.split(/[\\/]/).pop()}
                      </div>
                      <div className="text-[11px] text-fg-subtle">
                        {spec?.family === "ltx25_distilled"
                          ? "Anchored via LTXVImgToVideoInplace (Lanczos resized)"
                          : "Anchored via LTXVImgToVideo (Lanczos resized)"}
                      </div>
                    </div>
                    <div className="flex flex-col gap-1">
                      <Button size="sm" variant="secondary" onClick={() => void handlePickImage()}>
                        Disk
                      </Button>
                      <Button size="sm" variant="ghost" onClick={() => setLibraryPickerOpen(true)}>
                        Library
                      </Button>
                    </div>
                  </div>
                ) : (
                  <div className="flex flex-wrap gap-2">
                    <Button variant="secondary" size="sm" onClick={() => void handlePickImage()}>
                      <ImagePlus className="w-3.5 h-3.5" />
                      Choose from disk
                    </Button>
                    <Button
                      variant="secondary"
                      size="sm"
                      disabled={images.length === 0}
                      onClick={() => setLibraryPickerOpen(true)}
                    >
                      <Layers className="w-3.5 h-3.5" />
                      Pick from Library
                    </Button>
                  </div>
                )}
                <SliderField
                  label="Start-frame strength"
                  value={conditioningStrength}
                  min={0.1}
                  max={1.0}
                  step={0.05}
                  onChange={setConditioningStrength}
                />
                <p className="text-[11px] text-fg-subtle leading-relaxed">
                  LTX-Video I2V anchors a single start frame. End-frame or multi-keyframe interpolation is not supported by this workflow yet.
                </p>
              </div>
            )}

            <div className="space-y-2">
              <div className="label-mono text-label">Prompt</div>
              <div className="studio-prompt-box rounded-lg border border-border overflow-hidden">
                <Textarea
                  rows={4}
                  value={prompt}
                  onChange={(e) => setPrompt(e.target.value)}
                  placeholder="Describe subject, motion, camera movement and lighting…"
                  className="border-0 bg-transparent focus-visible:border-0"
                />
              </div>
              <Textarea
                rows={2}
                value={negativePrompt}
                onChange={(e) => setNegativePrompt(e.target.value)}
                placeholder="Negative prompt"
                className="text-[11px]"
              />
            </div>

            <div className="space-y-2 border-t border-border pt-3">
              <div className="flex items-center justify-between">
                <div className="label-mono text-label">Camera & motion</div>
                {spec?.family === "wan21_t2v" && (
                  <span className="font-mono text-[10px] text-fg-subtle">
                    SD3 shift {motionShift.toFixed(1)}
                  </span>
                )}
              </div>
              <div className="grid grid-cols-[minmax(0,1fr)_auto] gap-2">
                <Select
                  value={cameraPreset}
                  onChange={(e) => setCameraPreset(e.target.value)}
                  aria-label="Camera preset"
                >
                  {MOTION_CAMERA_PRESETS.map((preset) => (
                    <option key={preset.id} value={preset.id}>
                      {preset.label}
                    </option>
                  ))}
                </Select>
                <Button
                  size="sm"
                  variant="ghost"
                  disabled={cameraPreset === "none"}
                  onClick={applyCameraHint}
                  title="Bake camera direction permanently into prompt text"
                >
                  Bake
                </Button>
              </div>
              {cameraPreset !== "none" && (
                <p className="text-[11px] text-fg-subtle leading-snug">
                  Auto-applied on generate ({motionIntensity}) — click Bake to edit wording directly.
                </p>
              )}
              {cameraPreset !== "none" && (
                <div className="flex items-center gap-1.5">
                  {(["subtle", "balanced", "strong"] as MotionIntensity[]).map((lvl) => (
                    <button
                      key={lvl}
                      type="button"
                      onClick={() => setMotionIntensity(lvl)}
                      className={`h-6 px-2.5 rounded text-[11px] font-medium capitalize border transition-colors cursor-pointer ${
                        motionIntensity === lvl
                          ? "bg-accent text-accent-fg border-accent"
                          : "border-border bg-surface-subtle text-fg-muted hover:text-fg"
                      }`}
                    >
                      {lvl}
                    </button>
                  ))}
                </div>
              )}
              {spec?.family === "wan21_t2v" && (
                <SliderField
                  label="Motion shift"
                  value={motionShift}
                  min={1}
                  max={14}
                  step={0.5}
                  onChange={setMotionShift}
                />
              )}
            </div>

            <div className="grid grid-cols-2 gap-3 border-t border-border pt-4">
              <div className="space-y-1.5">
                <div className="label-mono text-label">Duration</div>
                <Select
                  value={durationSeconds}
                  onChange={(e) => setDurationSeconds(Number(e.target.value))}
                  aria-label="Video duration"
                >
                  {durationOptions.map((duration) => {
                    const frames = spec ? Math.round(duration * spec.fps) : 0;
                    return (
                      <option key={duration} value={duration}>
                        {formatDurationSeconds(duration)} · {frames}f
                      </option>
                    );
                  })}
                </Select>
              </div>
              <div className="space-y-1.5">
                <div className="label-mono text-label">Frame rate (fps)</div>
                <Input
                  type="number"
                  min={8}
                  max={30}
                  step={1}
                  value={fpsOverride}
                  onChange={(e) =>
                    setFpsOverride(Math.max(8, Math.min(30, Number(e.target.value) || spec?.fps || 16)))
                  }
                  aria-label="Video frame rate"
                />
              </div>
              <div className="space-y-1.5">
                <div className="label-mono text-label">Container</div>
                <Select
                  value={format}
                  onChange={(e) => setFormat(e.target.value as VideoContainerFormat)}
                  aria-label="Video container"
                >
                  {(spec?.formats ?? ["mp4"]).map((container) => (
                    <option key={container} value={container}>
                      {container.toUpperCase()}
                    </option>
                  ))}
                </Select>
              </div>
              <div className="space-y-1.5">
                <div className="label-mono text-label">Seed</div>
                <div className="flex items-center gap-1.5">
                  <Input
                    type="number"
                    value={seed}
                    min={0}
                    max={4294967295}
                    disabled={randomSeed}
                    onChange={(e) => setSeed(Number(e.target.value))}
                  />
                  <Button
                    size="sm"
                    variant={randomSeed ? "accent" : "secondary"}
                    onClick={() => setRandomSeed((value) => !value)}
                    title="Randomize seed"
                  >
                    <RefreshCw className="w-3.5 h-3.5" />
                  </Button>
                </div>
              </div>
            </div>

            <div className="space-y-3 border-t border-border pt-4">
              <div className="flex items-center justify-between">
                <div className="label-mono text-label">Frame</div>
                <Badge tone={dimensions?.validated ? "success" : "warning"}>
                  {dimensions?.validated ? "Model-validated" : "Fitted to grid"}
                </Badge>
              </div>
              <div className="flex flex-wrap gap-1.5">
                {aspectOptions.map((option) => (
                  <Button
                    key={option.id}
                    size="sm"
                    variant={aspect === option.id ? "primary" : "secondary"}
                    onClick={() => setAspect(option.id)}
                  >
                    {option.label}
                  </Button>
                ))}
              </div>
              {aspect === CUSTOM_ASPECT_ID && (
                <div className="grid grid-cols-2 gap-2">
                  <Input
                    type="number"
                    value={customWidth}
                    min={wf?.minDim ?? 256}
                    max={wf?.maxDim ?? 1280}
                    onChange={(e) => setCustomWidth(Number(e.target.value))}
                    aria-label="Custom width"
                  />
                  <Input
                    type="number"
                    value={customHeight}
                    min={wf?.minDim ?? 256}
                    max={wf?.maxDim ?? 1280}
                    onChange={(e) => setCustomHeight(Number(e.target.value))}
                    aria-label="Custom height"
                  />
                </div>
              )}
              {dimensions && (
                <div className="rounded-lg border border-border bg-bg p-2.5 space-y-1">
                  <div className="font-mono text-tech text-fg">
                    {dimensions.width}×{dimensions.height} ·{" "}
                    {formatDurationSeconds(resolved?.durationSeconds ?? 0)} ·{" "}
                    {resolved?.frameCount ?? 0} frames · {fpsOverride} fps
                  </div>
                  {dimensions.notes.map((note) => (
                    <p key={note} className="text-[11px] text-fg-subtle leading-relaxed">
                      {note}
                    </p>
                  ))}
                  {resolved?.snapped && !dimensions.notes.length && (
                    <p className="text-[11px] text-fg-subtle leading-relaxed">
                      Duration snapped to the {spec?.frameStep}-frame stride required by this model.
                    </p>
                  )}
                </div>
              )}
            </div>

            <details className="border-t border-border pt-3">
              <summary className="label-mono text-label cursor-pointer select-none">
                Advanced sampling & manual overrides
              </summary>
              <div className="mt-3 space-y-3">
                <SliderField
                  label="Steps"
                  value={steps}
                  min={4}
                  max={60}
                  step={1}
                  onChange={setSteps}
                />
                <SliderField
                  label="CFG"
                  value={cfg}
                  min={1}
                  max={12}
                  step={0.5}
                  onChange={setCfg}
                />
                <div className="grid grid-cols-2 gap-2">
                  <div className="space-y-1">
                    <div className="text-[10px] font-mono uppercase text-fg-subtle">Sampler</div>
                    <Select
                      value={sampler}
                      onChange={(e) => setSampler(e.target.value)}
                      aria-label="Video sampler"
                    >
                      {[...new Set(samplerChoices)].map((item) => (
                        <option key={item} value={item}>
                          {item}
                        </option>
                      ))}
                    </Select>
                  </div>
                  <div className="space-y-1">
                    <div className="text-[10px] font-mono uppercase text-fg-subtle">Scheduler</div>
                    <Select
                      value={scheduler}
                      onChange={(e) => setScheduler(e.target.value)}
                      aria-label="Video scheduler"
                    >
                      {[...new Set(schedulerChoices)].map((item) => (
                        <option key={item} value={item}>
                          {item}
                        </option>
                      ))}
                    </Select>
                  </div>
                </div>
              </div>
            </details>
          </Card>

          <Card className="p-4 space-y-3">
            <div className="flex items-center justify-between">
              <div className="label-mono text-label">Readiness</div>
              <Badge
                tone={
                  nativeModelMissing || missingCompanions.length > 0 || vramTooLow
                    ? "danger"
                    : vramBelowRecommended
                      ? "warning"
                      : "success"
                }
              >
                {nativeModelMissing || missingCompanions.length > 0 || vramTooLow
                  ? "Action needed"
                  : vramBelowRecommended
                    ? "Tight VRAM"
                    : "Ready"}
              </Badge>
            </div>
            {readiness && (
              <p className="text-small text-fg-muted leading-relaxed">{readiness.summary}</p>
            )}
            <div className="space-y-2">
              {(spec?.companionModels ?? []).map((requirement) => {
                const installed = readiness?.presentCompanions.some(
                  (c) => c.fileName === requirement.fileName
                );
                return (
                  <div key={requirement.fileName} className="flex items-start gap-2">
                    {installed ? (
                      <CheckCircle2 className="w-3.5 h-3.5 mt-0.5 text-success shrink-0" />
                    ) : (
                      <AlertTriangle className="w-3.5 h-3.5 mt-0.5 text-warning shrink-0" />
                    )}
                    <div className="min-w-0">
                      <div className="text-small text-fg">{requirement.label}</div>
                      <div className="font-mono text-[10px] text-fg-subtle break-all">
                        {requirement.fileName} · ~{requirement.approxSizeGB} GB ·{" "}
                        {requirement.category === "text_encoder"
                          ? "text_encoders"
                          : requirement.category}
                      </div>
                    </div>
                  </div>
                );
              })}
            </div>

            {spec && (
              <div className="border-t border-border pt-2 text-[11px] text-fg-muted leading-relaxed">
                VRAM: min {Math.round(spec.minVramMB / 1024)} GB, recommended{" "}
                {Math.round(spec.recommendedVramMB / 1024)} GB
                {vramMB > 0
                  ? ` (detected ${Math.round(vramMB / 1024)} GB)`
                  : " (no GPU telemetry)"}
                . {spec.notes}
              </div>
            )}
          </Card>

          {issues.length > 0 && (
            <Card className="p-3 space-y-1.5">
              {issues.map((issue, index) => (
                <div
                  key={`${issue.field}-${index}`}
                  className={`flex items-start gap-2 text-small ${
                    issue.severity === "error" ? "text-danger" : "text-warning"
                  }`}
                >
                  <AlertTriangle className="w-3.5 h-3.5 mt-0.5 shrink-0" />
                  <span>{issue.message}</span>
                </div>
              ))}
            </Card>
          )}

          <Button
            variant="accent"
            size="lg"
            className="studio-generate w-full"
            disabled={!canSubmit}
            loading={submitting}
            onClick={() => void handleGenerate()}
          >
            <Clapperboard className="w-4 h-4" />
            {runtime.status === "connected" ? "Generate video" : "Start & Generate video"}
          </Button>
          {!runtimeReadyOrAutoStart && (
            <p className="text-[11px] text-fg-subtle text-center">
              Configure a local ComfyUI installation in System to render.
            </p>
          )}
        </div>

        {/* PREVIEW & HISTORY */}
        <div className="space-y-4 min-w-0">
          {displayJob && (
            <Card className="p-4 space-y-2">
              <div className="flex items-center justify-between gap-3">
                <div className="flex items-center gap-2">
                  <Badge
                    tone={
                      displayJob.status === "FAILED"
                        ? "danger"
                        : displayJob.status === "COMPLETED"
                          ? "success"
                          : "accent"
                    }
                  >
                    {STATUS_LABEL[displayJob.status] ?? displayJob.status}
                  </Badge>
                  <span className="font-mono text-[11px] text-fg-subtle">
                    {displayJob.workflowId} · {displayJob.settings.width}×
                    {displayJob.settings.height}
                  </span>
                </div>
                {ACTIVE_STATUSES.has(displayJob.status) && (
                  <Button
                    size="sm"
                    variant="danger"
                    onClick={() => void handleCancel(displayJob.id)}
                  >
                    <Square className="w-3 h-3" />
                    Cancel
                  </Button>
                )}
              </div>
              {ACTIVE_STATUSES.has(displayJob.status) && (
                <>
                  <div className="h-1.5 bg-surface-subtle rounded-full overflow-hidden">
                    <div
                      className="h-full bg-accent rounded-full transition-[width] duration-300 ease-out"
                      style={{ width: `${activePercent}%` }}
                    />
                  </div>
                  <div className="flex items-center justify-between font-mono text-[11px] text-fg-subtle">
                    <span>{displayJob.currentNode ?? "Waiting for ComfyUI…"}</span>
                    <span className="tabular-nums">
                      {displayJob.progressStep}/{displayJob.progressMax}
                    </span>
                  </div>
                </>
              )}
              {displayJob.status === "FAILED" && displayJob.errorMessage && (
                <p className="text-small text-danger leading-relaxed">
                  {displayJob.errorMessage}
                </p>
              )}
            </Card>
          )}

          <Card className="overflow-hidden">
            {selectedVideo ? (
              <div className="space-y-3 p-4">
                <div className="rounded-lg bg-black overflow-hidden flex items-center justify-center">
                  <video
                    ref={videoRef}
                    key={selectedVideo.id}
                    src={toMediaUrl(selectedVideo.filePath)}
                    controls
                    loop={loopPlayback}
                    playsInline
                    className="w-full max-h-[60vh] object-contain"
                  />
                </div>
                <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border pb-2">
                  <div className="flex items-center gap-1.5">
                    <Button
                      size="sm"
                      variant="secondary"
                      onClick={() => stepFrame(-1)}
                      title="Step back 1 frame"
                    >
                      <ChevronLeft className="w-3.5 h-3.5" />
                      1f
                    </Button>
                    <Button
                      size="sm"
                      variant="secondary"
                      onClick={() => stepFrame(1)}
                      title="Step forward 1 frame"
                    >
                      1f
                      <ChevronRight className="w-3.5 h-3.5" />
                    </Button>
                    <button
                      type="button"
                      onClick={() => setLoopPlayback((v) => !v)}
                      className={`h-7 px-2 rounded text-[11px] font-mono border cursor-pointer ${
                        loopPlayback
                          ? "border-accent text-accent bg-accent-soft"
                          : "border-border text-fg-muted"
                      }`}
                    >
                      Loop
                    </button>
                  </div>
                  <div className="flex items-center gap-1">
                    {PLAYBACK_SPEEDS.map((spd) => (
                      <button
                        key={spd}
                        type="button"
                        onClick={() => setPlaybackRate(spd)}
                        className={`h-6 px-2 rounded text-[10px] font-mono border cursor-pointer ${
                          playbackRate === spd
                            ? "bg-sand text-sand-fg border-sand"
                            : "border-border text-fg-muted hover:text-fg"
                        }`}
                      >
                        {spd}×
                      </button>
                    ))}
                  </div>
                </div>
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex flex-wrap items-center gap-2">
                    <Badge tone="neutral">{selectedVideo.container.toUpperCase()}</Badge>
                    <span className="font-mono text-[11px] text-fg-muted">
                      {selectedVideo.width}×{selectedVideo.height} ·{" "}
                      {formatDurationSeconds(selectedVideo.durationSeconds)} ·{" "}
                      {selectedVideo.fps} fps · {selectedVideo.frameCount} frames
                    </span>
                    <span className="font-mono text-[11px] text-fg-subtle">
                      {formatFileSize(selectedVideo.sizeBytes)} · seed {selectedVideo.seed}
                    </span>
                  </div>
                  <div className="flex items-center gap-1.5">
                    <Button
                      size="sm"
                      variant={selectedVideo.favorite ? "primary" : "secondary"}
                      onClick={() => void handleToggleFavorite(selectedVideo)}
                      title="Favorite"
                    >
                      <Heart
                        className={`w-3.5 h-3.5 ${
                          selectedVideo.favorite ? "fill-current" : ""
                        }`}
                      />
                    </Button>
                    <Button
                      size="sm"
                      variant="secondary"
                      onClick={() => void handleExport(selectedVideo)}
                    >
                      <Download className="w-3.5 h-3.5" />
                      Export
                    </Button>
                    <Button
                      size="sm"
                      variant="danger"
                      onClick={() => setPendingDelete(selectedVideo)}
                      title="Delete"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </Button>
                  </div>
                </div>
                <p className="text-small text-fg-muted leading-relaxed line-clamp-3">
                  {selectedVideo.prompt}
                </p>
              </div>
            ) : (
              <div className="p-4">
                <EmptyState
                  icon={<Film />}
                  title="No generated videos yet"
                  description="Video renders appear here with exact frame, seed, and duration metadata, plus frame-step and speed controls."
                />
              </div>
            )}
          </Card>

          <div className="space-y-3">
            <div className="flex items-center justify-between">
              <div className="label-mono text-label">Video history</div>
              <span className="font-mono text-[11px] text-fg-subtle">
                {videos.length} saved
              </span>
            </div>
            {videos.length > 0 ? (
              <div className="grid grid-cols-2 md:grid-cols-3 gap-3">
                {videos.slice(0, 12).map((video) => (
                  <button
                    key={video.id}
                    type="button"
                    onClick={() => setSelectedVideoId(video.id)}
                    className={`group relative text-left rounded-lg overflow-hidden border transition-colors cursor-pointer ${
                      selectedVideo?.id === video.id
                        ? "border-accent"
                        : "border-border hover:border-border-strong"
                    }`}
                  >
                    <div
                      className="bg-black flex items-center justify-center"
                      style={{ aspectRatio: `${video.width}/${video.height}` }}
                    >
                      <video
                        src={`${toMediaUrl(video.filePath)}#t=0.1`}
                        preload="metadata"
                        muted
                        className="w-full h-full object-contain object-center"
                      />
                    </div>
                    <div className="absolute inset-0 flex items-center justify-center opacity-0 group-hover:opacity-100 transition-opacity bg-black/35">
                      <Play className="w-6 h-6 text-white" />
                    </div>
                    <div className="p-2 space-y-0.5 bg-surface">
                      <div className="font-mono text-[10px] text-fg-muted tabular-nums">
                        {video.width}×{video.height} · {formatDurationSeconds(video.durationSeconds)}
                      </div>
                      <div className="text-[11px] text-fg-subtle truncate">
                        {video.prompt || video.fileName}
                      </div>
                    </div>
                    {video.favorite && (
                      <Heart className="absolute top-1.5 right-1.5 w-3.5 h-3.5 text-white fill-current drop-shadow" />
                    )}
                  </button>
                ))}
              </div>
            ) : (
              <p className="text-small text-fg-subtle">
                Completed videos are stored in your output folder with a JSON metadata sidecar.
              </p>
            )}
          </div>
        </div>
      </div>

      <Modal
        open={libraryPickerOpen}
        onClose={() => setLibraryPickerOpen(false)}
        title="Choose start frame from Library"
        maxWidthClass="max-w-3xl"
      >
        {images.length === 0 ? (
          <p className="text-small text-fg-muted py-6 text-center">
            No images found in your Library yet.
          </p>
        ) : (
          <div className="grid grid-cols-3 sm:grid-cols-4 gap-2.5 max-h-[60vh] overflow-y-auto pr-1">
            {images.slice(0, 60).map((img) => (
              <button
                key={img.id}
                type="button"
                onClick={() => {
                  setInputImagePath(img.filePath);
                  setLibraryPickerOpen(false);
                  onToast("Loaded start frame from Library.");
                }}
                className="group relative rounded-lg overflow-hidden border border-border hover:border-accent bg-surface-subtle aspect-square cursor-pointer"
              >
                <img
                  src={toMediaUrl(img.filePath)}
                  alt={img.prompt || img.fileName}
                  className="w-full h-full object-cover"
                  loading="lazy"
                />
                <div className="absolute inset-x-0 bottom-0 bg-black/60 px-1.5 py-1 text-[10px] text-white truncate opacity-0 group-hover:opacity-100 transition-opacity">
                  {img.width}×{img.height}
                </div>
              </button>
            ))}
          </div>
        )}
      </Modal>

      <ConfirmDialog
        open={Boolean(pendingDelete)}
        onClose={() => setPendingDelete(null)}
        onConfirm={() => {
          if (pendingDelete) void handleDelete(pendingDelete);
        }}
        title="Delete generated video"
        description="This removes the video file and its metadata sidecar from the output folder. This cannot be undone."
        confirmLabel="Delete video"
      />
    </div>
  );
};
