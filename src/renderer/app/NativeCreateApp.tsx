import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useMemo, useState } from "react";
import { INITIAL_DRAFT, DEFAULT_RUNTIME } from "./app-constants";
import {
  getNativeCreateData,
  getNativeCreateSupport,
  getNativeRuntimeState,
  getNativeSettings,
  startNativeRuntime,
  stopNativeRuntime,
  testNativeRuntimeConnection,
  toggleNativeImageFavorite,
  updateNativeSettings,
  type NativeCreateSupport,
} from "./nativeDesktop";
import { CreatePage } from "../pages/CreatePage";
import {
  DEFAULT_HIRES_CONFIG,
  DEFAULT_UPSCALE_CONFIG,
} from "../components/create/create-helpers";
import { WORKFLOW_TEMPLATES } from "../../main/comfy/workflow-templates";
import { MediaImage } from "../components/ui/MediaImage";
import { Button, ContextMenuProvider } from "../components/ui/Primitives";
import type {
  AppSettings,
  GeneratedImageRecord,
  GenerationJob,
  GenerationRequest,
  LoraRecipe,
  LoraRecipeInput,
  PerformanceProfile,
  RuntimeState,
  WorkflowTemplate,
} from "../../shared/types";

interface NativeGenerationUpdate {
  job: GenerationJob;
  image: GeneratedImageRecord | null;
}

const createWorkflow: WorkflowTemplate = (() => {
  const workflow = WORKFLOW_TEMPLATES.find(
    (candidate) => candidate.id === "t2i_sdxl_base"
  );
  if (!workflow) throw new Error("The existing text-to-image workflow is unavailable.");
  return workflow;
})();

function gibibytes(bytes: number): string {
  return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
}

function upsertJob(jobs: GenerationJob[], next: GenerationJob): GenerationJob[] {
  return [next, ...jobs.filter((job) => job.id !== next.id)].slice(0, 150);
}

export function NativeCreateApp() {
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [runtime, setRuntime] = useState<RuntimeState>(DEFAULT_RUNTIME);
  const [support, setSupport] = useState<NativeCreateSupport>({
    checkpoints: [],
    models: [],
    samplers: [],
    schedulers: [],
  });
  const [jobs, setJobs] = useState<GenerationJob[]>([]);
  const [images, setImages] = useState<GeneratedImageRecord[]>([]);
  const [draft, setDraft] = useState<GenerationRequest>({
    ...INITIAL_DRAFT,
    hiresFix: { ...DEFAULT_HIRES_CONFIG },
    upscale: { ...DEFAULT_UPSCALE_CONFIG },
  });
  const [loading, setLoading] = useState(true);
  const [runtimeAction, setRuntimeAction] = useState(false);
  const [supportError, setSupportError] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [toast, setToast] = useState<{ message: string; tone: "info" | "error" } | null>(
    null
  );
  const [inspectedImage, setInspectedImage] = useState<GeneratedImageRecord | null>(null);

  const loadSupport = useCallback(async () => {
    try {
      const current = await getNativeCreateSupport();
      setSupport(current);
      setSupportError(null);
    } catch (reason) {
      setSupportError(reason instanceof Error ? reason.message : String(reason));
    }
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;

    const initialize = async () => {
      try {
        unlisten = await listen<NativeGenerationUpdate>(
          "native-generation-update",
          ({ payload }) => {
            setJobs((current) => upsertJob(current, payload.job));
            if (payload.image) {
              setImages((current) => [
                payload.image!,
                ...current.filter((image) => image.id !== payload.image!.id),
              ]);
            }
          }
        );
        if (disposed) {
          unlisten();
          return;
        }

        const loadedSettings = await getNativeSettings();
        if (disposed) return;
        setSettings(loadedSettings);
        const [runtimeResult, supportResult, dataResult] = await Promise.allSettled([
          getNativeRuntimeState(),
          getNativeCreateSupport(),
          getNativeCreateData(),
        ]);
        if (disposed) return;

        if (runtimeResult.status === "fulfilled") setRuntime(runtimeResult.value);
        else setError(String(runtimeResult.reason));
        if (supportResult.status === "fulfilled") setSupport(supportResult.value);
        else setSupportError(
          supportResult.reason instanceof Error
            ? supportResult.reason.message
            : String(supportResult.reason)
        );
        if (dataResult.status === "fulfilled") {
          setJobs(dataResult.value.jobs);
          setImages(dataResult.value.images);
        } else {
          setError(
            dataResult.reason instanceof Error
              ? dataResult.reason.message
              : String(dataResult.reason)
          );
        }
      } catch (reason) {
        if (!disposed) setError(reason instanceof Error ? reason.message : String(reason));
      } finally {
        if (!disposed) setLoading(false);
      }
    };

    void initialize();
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (!settings || support.models.length === 0) return;
    setDraft((current) => ({
      ...current,
      checkpoint: support.models.some((model) => model.relativePath === current.checkpoint)
        ? current.checkpoint
        : support.models[0]!.relativePath,
      sampler: support.samplers.includes(settings.defaultSampler)
        ? settings.defaultSampler
        : support.samplers[0] ?? current.sampler,
      scheduler: support.schedulers.includes(settings.defaultScheduler)
        ? settings.defaultScheduler
        : support.schedulers[0] ?? current.scheduler,
      steps: settings.defaultSteps,
      cfg: settings.defaultCfg,
      outputFormat: "png",
      mode: "txt2img",
      workflowId: createWorkflow.id,
      batchCount: 1,
      batchSize: 1,
      loras: [],
      inputImagePath: null,
      hiresFix: { ...(current.hiresFix ?? DEFAULT_HIRES_CONFIG), enabled: false },
    }));
  }, [settings, support]);

  useEffect(() => {
    const timer = window.setInterval(() => {
      void getNativeRuntimeState()
        .then(setRuntime)
        .catch((reason: unknown) =>
          setToast({
            message: reason instanceof Error ? reason.message : String(reason),
            tone: "error",
          })
        );
    }, 5000);
    return () => window.clearInterval(timer);
  }, []);

  const showToast = useCallback((message: string, tone: "info" | "error" = "info") => {
    setToast({ message, tone });
    window.setTimeout(() => setToast(null), 5000);
  }, []);

  const runRuntimeAction = useCallback(
    async (action: () => Promise<RuntimeState>) => {
      setRuntimeAction(true);
      setToast(null);
      try {
        const next = await action();
        setRuntime(next);
        if (next.status === "connected") await loadSupport();
        if (next.status === "connected") {
          showToast("Connected to the configured ComfyUI runtime.");
        } else if (next.lastError) {
          showToast(next.lastError, "error");
        }
      } catch (reason) {
        showToast(reason instanceof Error ? reason.message : String(reason), "error");
      } finally {
        setRuntimeAction(false);
      }
    },
    [loadSupport, showToast]
  );

  const updateSettings = useCallback(async (patch: Partial<AppSettings>) => {
    const saved = await updateNativeSettings(patch);
    setSettings(saved);
  }, []);

  const toggleFavorite = useCallback(
    async (id: string) => {
      const updated = await toggleNativeImageFavorite(id);
      if (!updated) throw new Error("The image no longer exists in the Kirea library.");
      setImages((current) => current.map((image) => (image.id === id ? updated : image)));
    },
    []
  );

  if (loading) {
    return (
      <main className="flex min-h-screen items-center justify-center bg-bg text-fg">
        <p className="font-mono text-small text-fg-muted">Opening the existing Kirea profile…</p>
      </main>
    );
  }
  if (!settings) {
    return (
      <main className="flex min-h-screen items-center justify-center bg-bg px-6 text-fg">
        <section role="alert" className="w-full max-w-xl rounded-2xl border border-danger/50 bg-surface p-8">
          <h1 className="text-h2">Kirea profile unavailable</h1>
          <p className="mt-3 text-small text-fg-muted">
            The native Create workspace could not open the existing profile. No replacement profile was created.
          </p>
          <p className="mt-3 break-words text-caption text-danger">{error}</p>
        </section>
      </main>
    );
  }

  const gpu = runtime.devices.find((device) => device.type.toLowerCase() === "cuda");
  const workflowJobs = jobs;

  return (
    <ContextMenuProvider>
      <main className="flex h-screen min-h-[600px] flex-col bg-bg text-fg">
      <header className="z-10 flex shrink-0 flex-wrap items-center justify-between gap-3 border-b border-border bg-surface px-5 py-3">
        <div className="min-w-[220px]">
          <div className="flex items-center gap-2">
            <span
              aria-hidden="true"
              className={`h-2 w-2 rounded-full ${
                runtime.status === "connected" ? "bg-success" : "bg-warning"
              }`}
            />
            <h1 className="text-small font-semibold text-fg">ComfyUI runtime</h1>
            <span className="font-mono text-caption uppercase tracking-wide text-fg-muted">
              {runtime.status}
            </span>
          </div>
          <p className="mt-1 truncate font-mono text-caption text-fg-subtle">
            {runtime.apiUrl}
            {runtime.comfyVersion ? ` · ComfyUI ${runtime.comfyVersion}` : ""}
          </p>
        </div>

        <div className="flex min-w-[220px] flex-1 items-center justify-center">
          {gpu ? (
            <p className="text-caption text-fg-muted">
              <span className="font-medium text-fg">{gpu.name}</span>
              <span className="mx-2 text-fg-subtle">·</span>
              VRAM {gibibytes(gpu.vramTotal - gpu.vramFree)} used / {gibibytes(gpu.vramTotal)} total
            </p>
          ) : (
            <p className="text-caption text-fg-subtle">
              {runtime.status === "connected"
                ? "ComfyUI reports no CUDA GPU."
                : "GPU telemetry appears when ComfyUI connects."}
            </p>
          )}
        </div>

        <div className="flex items-center gap-2">
          <Button
            size="sm"
            variant="secondary"
            disabled={runtimeAction}
            onClick={() => void runRuntimeAction(testNativeRuntimeConnection)}
          >
            Test connection
          </Button>
          {runtime.status !== "connected" && (
            <Button
              size="sm"
              variant="accent"
              loading={runtimeAction}
              disabled={!runtime.isConfiguredPathValid}
              onClick={() => void runRuntimeAction(startNativeRuntime)}
              title={
                runtime.isConfiguredPathValid
                  ? "Start the configured ComfyUI installation"
                  : "The configured ComfyUI path or virtual environment is unavailable"
              }
            >
              Start runtime
            </Button>
          )}
          {runtime.managedOwned && (
            <Button
              size="sm"
              variant="danger"
              loading={runtimeAction}
              disabled={runtimeAction}
              onClick={() => void runRuntimeAction(stopNativeRuntime)}
            >
              Stop owned runtime
            </Button>
          )}
        </div>
      </header>

      {(toast || supportError || error) && (
        <div
          role={toast?.tone === "error" || supportError || error ? "alert" : "status"}
          className={`border-b px-5 py-2 text-small ${
            toast?.tone === "error" || supportError || error
              ? "border-danger/30 bg-danger-soft text-danger"
              : "border-border bg-surface-subtle text-fg-muted"
          }`}
        >
          {toast?.message ?? supportError ?? error}
        </div>
      )}

      <CreatePage
        draft={draft}
        setDraft={setDraft}
        settings={settings}
        runtime={runtime}
        models={support.models}
        workflows={[createWorkflow]}
        samplersAndSchedulers={{
          samplers: support.samplers,
          schedulers: support.schedulers,
        }}
        jobs={workflowJobs}
        images={images}
        recipes={[]}
        characters={[]}
        activeCharacterId={null}
        onSelectCharacter={() => {
          throw new Error("Character Studio is not part of the native Create slice.");
        }}
        onOpenCharacters={() =>
          showToast("Character Studio is not part of this native Create slice.", "error")
        }
        activeRecipeId={null}
        onSelectRecipe={() => {
          throw new Error("Recipe selection is not part of the native Create slice.");
        }}
        onSaveRecipe={async (_input: LoraRecipeInput): Promise<LoraRecipe> => {
          throw new Error("Recipe saving is not available in the native Create slice.");
        }}
        onChangeProfile={async (profile: PerformanceProfile) => {
          await updateSettings({ performanceProfile: profile });
        }}
        onInspectImage={setInspectedImage}
        onToggleFavorite={toggleFavorite}
        onSavePrompt={async () => {
          throw new Error("Prompt library writes are not available in the native Create slice.");
        }}
        onUpdateSettings={updateSettings}
        onToast={showToast}
        nativeTxt2ImgOnly
      />

      {inspectedImage && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-6"
          role="dialog"
          aria-modal="true"
          aria-label="Image preview"
          onClick={() => setInspectedImage(null)}
        >
          <div
            className="flex max-h-full max-w-6xl flex-col overflow-hidden rounded-xl border border-border bg-surface"
            onClick={(event) => event.stopPropagation()}
          >
            <MediaImage
              src={`kirea-media://image/?p=${encodeURIComponent(inspectedImage.filePath)}`}
              alt={inspectedImage.prompt}
              className="max-h-[78vh] max-w-full"
            />
            <div className="flex items-center justify-between gap-4 border-t border-border p-3 text-caption text-fg-muted">
              <span className="truncate">{inspectedImage.prompt}</span>
              <Button size="sm" variant="secondary" onClick={() => setInspectedImage(null)}>
                Close
              </Button>
            </div>
          </div>
        </div>
      )}
      </main>
    </ContextMenuProvider>
  );
}
