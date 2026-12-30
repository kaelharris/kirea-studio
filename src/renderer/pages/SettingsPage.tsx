import React, { useEffect, useState } from "react";
import {
  CheckCircle2,
  Cpu,
  Download,
  Eye,
  EyeOff,
  FileText,
  FolderOpen,
  HardDrive,
  Info,
  KeyRound,
  Play,
  Plug,
  Plus,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Square,
  Trash2,
} from "lucide-react";
import type { RuntimeReleaseInfo } from "../../shared/api";
import type { CivitaiConnectionTest } from "../../shared/civitai";
import type { HuggingFaceConnectionTest } from "../../shared/huggingface";
import type {
  UpdateChannel,
  UpdateInstallResult,
  UpdatePhase,
  UpdateState,
} from "../../shared/update-types";
import type {
  AppDiagnostics,
  AppSettings,
  DownloadTask,
  GpuStats,
  NavSection,
  OutputFormat,
  PerformanceProfile,
  ResourceConfig,
  ResourceProfile,
  ResourceSnapshot,
  RuntimeMode,
  RuntimeState,
} from "../../shared/types";
import { Badge, Button, Card, Input, SectionHeader, Select } from "../components/ui/Primitives";
import { BrandMark } from "../components/BrandMark";
import { formatBytes, formatDurationSeconds, formatRelativeTime } from "../utils/format";

interface SettingsPageProps {
  settings: AppSettings;
  runtime: RuntimeState;
  hardware: GpuStats | null;
  downloads: DownloadTask[];
  samplersAndSchedulers: { samplers: string[]; schedulers: string[] };
  updateState: UpdateState;
  onUpdateSettings: (partial: Partial<AppSettings>) => Promise<void>;
  onStartRuntime: (mode?: RuntimeMode) => Promise<void>;
  onStopRuntime: () => Promise<void>;
  onTestConnection: () => Promise<void>;
  onCheckForUpdates: () => Promise<void>;
  onDownloadUpdate: () => Promise<void>;
  onCancelUpdateDownload: () => Promise<void>;
  onInstallUpdate: (force?: boolean) => Promise<UpdateInstallResult>;
  onSetUpdateChannel: (channel: UpdateChannel) => Promise<void>;
  onNavigate?: (page: NavSection) => void;
  onToast: (msg: string, tone?: "info" | "error") => void;
}

type SettingsTab =
  | "runtime"
  | "performance"
  | "storage"
  | "providers"
  | "system";

const UPDATE_STATUS_LABELS: Record<UpdatePhase, string> = {
  disabled: "Unavailable in development",
  idle: "Idle",
  checking: "Checking for updates",
  "up-to-date": "Up to date",
  available: "Update available",
  downloading: "Downloading update",
  downloaded: "Ready to install",
  installing: "Restarting to install",
  error: "Update check failed",
};

function updateStatusTone(
  phase: UpdatePhase
): "neutral" | "accent" | "success" | "warning" | "danger" {
  switch (phase) {
    case "available":
    case "installing":
      return "accent";
    case "downloaded":
      return "success";
    case "checking":
    case "downloading":
      return "warning";
    case "error":
      return "danger";
    default:
      return "neutral";
  }
}

export const SettingsPage: React.FC<SettingsPageProps> = ({
  settings,
  runtime,
  hardware,
  downloads,
  samplersAndSchedulers,
  updateState,
  onUpdateSettings,
  onStartRuntime,
  onStopRuntime,
  onTestConnection,
  onCheckForUpdates,
  onDownloadUpdate,
  onCancelUpdateDownload,
  onInstallUpdate,
  onSetUpdateChannel,
  onNavigate,
  onToast,
}) => {
  const [tab, setTab] = useState<SettingsTab>("runtime");
  const [diagnostics, setDiagnostics] = useState<AppDiagnostics | null>(null);
  const [runtimeLogs, setRuntimeLogs] = useState<string[]>([]);
  const [latestRelease, setLatestRelease] = useState<RuntimeReleaseInfo | null>(null);
  const [checkingRelease, setCheckingRelease] = useState(false);
  const [installingManaged, setInstallingManaged] = useState(false);
  const [apiKeyDraft, setApiKeyDraft] = useState("");
  const [showApiKey, setShowApiKey] = useState(false);
  const [savingApiKey, setSavingApiKey] = useState(false);
  const [testingCivitai, setTestingCivitai] = useState(false);
  const [civitaiTest, setCivitaiTest] = useState<CivitaiConnectionTest | null>(null);
  const [hfTokenDraft, setHfTokenDraft] = useState("");
  const [showHfToken, setShowHfToken] = useState(false);
  const [savingHfToken, setSavingHfToken] = useState(false);
  const [testingHf, setTestingHf] = useState(false);
  const [hfTest, setHfTest] = useState<HuggingFaceConnectionTest | null>(null);
  const [installingUpdate, setInstallingUpdate] = useState(false);
  const [updateBlockedJobs, setUpdateBlockedJobs] = useState<number | null>(null);
  const [resourceSnapshot, setResourceSnapshot] = useState<ResourceSnapshot | null>(null);
  const [reclaiming, setReclaiming] = useState(false);

  const refreshResources = (): void => {
    void window.kirea.getResourceSnapshot().then(setResourceSnapshot).catch(() => undefined);
  };

  useEffect(() => {
    if (tab === "system") {
      void window.kirea.getDiagnostics().then(setDiagnostics);
    } else if (tab === "runtime") {
      void window.kirea.getRuntimeLogs().then(setRuntimeLogs);
    } else if (tab === "performance") {
      refreshResources();
      const timer = setInterval(refreshResources, 5000);
      const unsub = window.kirea.onResourceUpdated(() => refreshResources());
      return () => {
        clearInterval(timer);
        unsub();
      };
    }
  }, [tab]);

  const managedDownload = downloads.find((d) => d.kind === "comfy_runtime");
  const managedPct =
    managedDownload && managedDownload.totalBytes > 0
      ? Math.min(
          100,
          Math.round((managedDownload.downloadedBytes / managedDownload.totalBytes) * 100)
        )
      : 0;

  const handleCheckRelease = async (): Promise<void> => {
    setCheckingRelease(true);
    try {
      const info = await window.kirea.checkRuntimeRelease();
      setLatestRelease(info);
    } catch (err) {
      onToast(err instanceof Error ? err.message : String(err), "error");
    } finally {
      setCheckingRelease(false);
    }
  };

  const handleInstallManaged = async (): Promise<void> => {
    setInstallingManaged(true);
    try {
      const res = await window.kirea.installManagedRuntime();
      setLatestRelease(res.release);
      onToast(`Started managed ComfyUI (${res.release.tagName}) download & setup.`);
    } catch (err) {
      onToast(err instanceof Error ? err.message : String(err), "error");
    } finally {
      setInstallingManaged(false);
    }
  };

  const pickAndSaveDir = async (
    title: string,
    field: "externalComfyPath" | "managedComfyPath" | "outputDirectory" | "downloadDirectory"
  ): Promise<void> => {
    const picked = await window.kirea.pickDirectory(title);
    if (picked) {
      await onUpdateSettings({ [field]: picked });
      onToast(`Updated directory to ${picked}`);
    }
  };

  const handleAddExtraModelDir = async (): Promise<void> => {
    const picked = await window.kirea.pickDirectory("Add Extra Models Folder");
    if (picked && !settings.extraModelDirs.includes(picked)) {
      await onUpdateSettings({
        extraModelDirs: [...settings.extraModelDirs, picked],
      });
      onToast(`Added model directory ${picked}`);
    }
  };

  const handleSaveCivitaiKey = async (): Promise<void> => {
    setSavingApiKey(true);
    try {
      const hadKey = apiKeyDraft.trim().length > 0;
      await window.kirea.setCivitaiApiKey(apiKeyDraft);
      await onUpdateSettings({});
      setApiKeyDraft("");
      setCivitaiTest(null);
      onToast(hadKey ? "Civitai API key stored securely." : "Civitai API key cleared.");
    } catch (err) {
      onToast(err instanceof Error ? err.message : String(err), "error");
    } finally {
      setSavingApiKey(false);
    }
  };

  const handleClearCivitaiKey = async (): Promise<void> => {
    setSavingApiKey(true);
    try {
      await window.kirea.setCivitaiApiKey("");
      await onUpdateSettings({});
      setApiKeyDraft("");
      setCivitaiTest(null);
      onToast("Civitai API key cleared.");
    } catch (err) {
      onToast(err instanceof Error ? err.message : String(err), "error");
    } finally {
      setSavingApiKey(false);
    }
  };

  const handleTestCivitai = async (): Promise<void> => {
    setTestingCivitai(true);
    try {
      setCivitaiTest(await window.kirea.testCivitaiConnection());
    } catch (err) {
      setCivitaiTest({
        ok: false,
        authenticated: settings.civitaiApiKeySet,
        message: err instanceof Error ? err.message : String(err),
      });
    } finally {
      setTestingCivitai(false);
    }
  };

  const handleSaveHuggingFaceToken = async (): Promise<void> => {
    setSavingHfToken(true);
    try {
      const hadToken = hfTokenDraft.trim().length > 0;
      await window.kirea.setHuggingFaceToken(hfTokenDraft);
      await onUpdateSettings({});
      setHfTokenDraft("");
      setHfTest(null);
      onToast(hadToken ? "Hugging Face token stored securely." : "Hugging Face token cleared.");
    } catch (err) {
      onToast(err instanceof Error ? err.message : String(err), "error");
    } finally {
      setSavingHfToken(false);
    }
  };

  const handleClearHuggingFaceToken = async (): Promise<void> => {
    setSavingHfToken(true);
    try {
      await window.kirea.setHuggingFaceToken("");
      await onUpdateSettings({});
      setHfTokenDraft("");
      setHfTest(null);
      onToast("Hugging Face token cleared.");
    } catch (err) {
      onToast(err instanceof Error ? err.message : String(err), "error");
    } finally {
      setSavingHfToken(false);
    }
  };

  const handleTestHuggingFace = async (): Promise<void> => {
    setTestingHf(true);
    try {
      setHfTest(await window.kirea.testHuggingFaceConnection());
    } catch (err) {
      setHfTest({
        ok: false,
        authenticated: Boolean(settings.huggingfaceTokenSet),
        username: null,
        message: err instanceof Error ? err.message : String(err),
      });
    } finally {
      setTestingHf(false);
    }
  };

  const handleInstallUpdate = async (force = false): Promise<void> => {
    setInstallingUpdate(true);
    const result = await onInstallUpdate(force);
    if (!result.started) {
      setInstallingUpdate(false);
      setUpdateBlockedJobs(result.reason === "active-jobs" ? result.activeJobs : null);
    }
  };

  return (
    <div className="space-y-4">
      <SectionHeader
        compact
        title="System"
        subtitle="Runtime engine, resource profiles, storage directories, provider keys, and diagnostics."
      />

      <div className="flex flex-col gap-5 lg:flex-row lg:items-start">
        <nav
          aria-label="Settings sections"
          className="shrink-0 lg:sticky lg:top-0 lg:w-[192px] space-y-3"
        >
          <div className="flex flex-wrap gap-0.5 lg:flex-col">
            {(
              [
                ["runtime", "Runtime & Engine"],
                ["performance", "Resource & Defaults"],
                ["storage", "Storage & Paths"],
                ["providers", "Providers & Keys"],
                ["system", "Updates & Diagnostics"],
              ] as Array<[SettingsTab, string]>
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                aria-current={tab === id ? "page" : undefined}
                onClick={() => setTab(id)}
                className={`relative h-9 rounded-lg px-3 text-left text-small transition-colors lg:w-full cursor-pointer ${
                  tab === id
                    ? "bg-accent-soft font-semibold text-fg before:hidden lg:before:block before:absolute before:left-0 before:top-2 before:bottom-2 before:w-[2px] before:rounded-full before:bg-accent"
                    : "font-medium text-fg-muted hover:bg-surface-subtle/60 hover:text-fg"
                }`}
              >
                {label}
              </button>
            ))}
          </div>
          {onNavigate && (
            <div className="hidden lg:block border-t border-border pt-2.5 space-y-0.5">
              <div className="px-3 pb-1 label-mono text-fg-faint">Tools</div>
              <button
                type="button"
                onClick={() => onNavigate("queue")}
                className="h-7 w-full rounded-md px-3 text-left text-xs font-medium text-fg-muted hover:bg-surface-subtle/60 hover:text-fg transition-colors cursor-pointer"
              >
                Job Queue
              </button>
              <button
                type="button"
                onClick={() => onNavigate("workflows")}
                className="h-7 w-full rounded-md px-3 text-left text-xs font-medium text-fg-muted hover:bg-surface-subtle/60 hover:text-fg transition-colors cursor-pointer"
              >
                Workflows
              </button>
            </div>
          )}
        </nav>

        <div className="studio-surface w-full min-w-0 max-w-[780px] p-4 sm:p-5 space-y-4">
          {/* TAB 1: RUNTIME */}
      {tab === "runtime" && (
        <div className="space-y-4">
          {/* Runtime Mode Cards */}
          <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
            <Card
              className={`p-4 space-y-4 border ${
                settings.runtimeMode === "external"
                  ? "border-accent/60 bg-accent-soft/5"
                  : "border-border"
              }`}
            >
              <div className="flex items-center justify-between gap-3">
                <div className="min-w-0">
                  <Badge tone="accent">Option A</Badge>
                  <h3 className="text-base font-semibold text-fg mt-1">
                    Existing ComfyUI Installation
                  </h3>
                </div>
                <Button
                  size="sm"
                  variant={settings.runtimeMode === "external" ? "primary" : "secondary"}
                  className="shrink-0"
                  onClick={() => void onUpdateSettings({ runtimeMode: "external" })}
                >
                  {settings.runtimeMode === "external" ? "Active Mode" : "Select Mode"}
                </Button>
              </div>
              <p className="text-xs text-fg-muted leading-relaxed">
                Connects to or launches an existing ComfyUI installation in read-only mode.
                Outputs, temp files, and databases are routed strictly to Kirea Studio directories
                without altering external installs or models.
              </p>

              <div className="space-y-2">
                <label className="text-xs font-medium text-fg-muted">
                  ComfyUI Installation Path
                </label>
                <div className="flex gap-2">
                  <Input
                    aria-label="ComfyUI Installation Path"
                    value={settings.externalComfyPath}
                    onChange={(e) =>
                      void onUpdateSettings({ externalComfyPath: e.target.value })
                    }
                    placeholder="C:\path\to\ComfyUI"
                    className="text-xs"
                  />
                  <Button
                    size="sm"
                    variant="secondary"
                    onClick={() =>
                      void pickAndSaveDir("Select Existing ComfyUI Folder", "externalComfyPath")
                    }
                  >
                    Browse
                  </Button>
                </div>

                {runtime.detectedExternalPaths.length > 0 && (
                  <div className="space-y-1 pt-1">
                    <div className="flex items-center justify-between text-[11px] text-fg-subtle">
                      <span>Auto-detected local installations:</span>
                      <button
                        type="button"
                        onClick={() => void window.kirea.discoverRuntime()}
                        className="inline-flex min-h-6 items-center text-accent hover:underline cursor-pointer"
                      >
                        Re-detect
                      </button>
                    </div>
                    <div className="flex flex-wrap gap-1.5">
                      {runtime.detectedExternalPaths.map((p) => (
                        <button
                          key={p}
                          type="button"
                          onClick={() =>
                            void onUpdateSettings({
                              runtimeMode: "external",
                              externalComfyPath: p,
                            })
                          }
                          className={`px-2.5 py-1 text-[11px] rounded-lg border text-left truncate max-w-full cursor-pointer ${
                            settings.externalComfyPath.toLowerCase() === p.toLowerCase()
                              ? "bg-accent-soft border-accent text-accent-hover"
                              : "bg-bg border-border text-fg-muted hover:text-fg"
                          }`}
                        >
                          {p}
                        </button>
                      ))}
                    </div>
                  </div>
                )}
              </div>
            </Card>

            <Card
              className={`p-4 space-y-4 border ${
                settings.runtimeMode === "managed"
                  ? "border-accent/60 bg-accent-soft/5"
                  : "border-border"
              }`}
            >
              <div className="flex items-center justify-between gap-3">
                <div className="min-w-0">
                  <Badge tone="neutral">Option B</Badge>
                  <h3 className="text-base font-semibold text-fg mt-1">
                    App-Managed ComfyUI Runtime
                  </h3>
                </div>
                <Button
                  size="sm"
                  variant={settings.runtimeMode === "managed" ? "primary" : "secondary"}
                  className="shrink-0"
                  onClick={() => void onUpdateSettings({ runtimeMode: "managed" })}
                >
                  {settings.runtimeMode === "managed" ? "Active Mode" : "Select Mode"}
                </Button>
              </div>
              <p className="text-xs text-fg-muted leading-relaxed">
                Downloads the official Comfy-Org Windows Portable NVIDIA CUDA package into
                Kirea Studio&apos;s isolated runtime directory without touching system Python.
                Future runtime updates never touch your separate models folder.
              </p>

              <div className="p-3 rounded-xl bg-bg border border-border text-xs space-y-1">
                <div className="flex items-center justify-between gap-3">
                  <span className="text-fg-subtle shrink-0 whitespace-nowrap">Managed Location</span>
                  <span
                    className="font-mono text-[11px] text-fg truncate text-right"
                    title={settings.managedComfyPath}
                  >
                    {settings.managedComfyPath}
                  </span>
                </div>
                <div className="flex justify-between gap-2">
                  <span className="text-fg-subtle">Install Status</span>
                  {runtime.installedManagedPath ? (
                    <Badge tone="success">Installed</Badge>
                  ) : (
                    <Badge tone="neutral">Not Installed</Badge>
                  )}
                </div>
              </div>

              {latestRelease && (
                <div className="p-3 rounded-xl bg-surface-elevated border border-border text-xs space-y-1">
                  <div className="font-semibold text-fg">
                    Official Release {latestRelease.tagName} ({formatBytes(latestRelease.sizeBytes)})
                  </div>
                  <p className="text-fg-muted">{latestRelease.compatibilityNote}</p>
                </div>
              )}

              {managedDownload &&
                managedDownload.status !== "cancelled" &&
                managedDownload.status !== "completed" && (
                <div className="space-y-1.5">
                  <div className="flex justify-between text-xs">
                    <span className="text-fg font-medium capitalize">
                      {managedDownload.status}
                    </span>
                    <span className="tabular-nums text-fg-muted">{managedPct}%</span>
                  </div>
                  <div className="w-full h-1.5 bg-surface-subtle rounded-full overflow-hidden">
                    <div
                      className="h-full bg-accent transition-[width] duration-200 ease-out"
                      style={{ width: `${managedPct}%` }}
                    />
                  </div>
                </div>
              )}

              <div className="flex flex-wrap gap-2">
                <Button
                  size="sm"
                  variant="secondary"
                  loading={checkingRelease}
                  onClick={() => void handleCheckRelease()}
                >
                  <RefreshCw className="w-3.5 h-3.5" />
                  Check Official Release
                </Button>
                <Button
                  size="sm"
                  variant="primary"
                  loading={installingManaged}
                  onClick={() => void handleInstallManaged()}
                >
                  <Download className="w-3.5 h-3.5" />
                  {runtime.installedManagedPath
                    ? "Reinstall / Update Runtime"
                    : "Download & Install Managed Runtime"}
                </Button>
              </div>
            </Card>
          </div>

          {/* Connection & Engine Controls */}
          <Card className="p-4 space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div>
                <h3 className="text-sm font-semibold text-fg">
                  Loopback API Endpoint &amp; Process Controls
                </h3>
                <p className="text-xs text-fg-muted">
                  Only loopback hosts (127.0.0.1 / localhost) are permitted for local inference security.
                </p>
              </div>
              <div className="flex items-center gap-2">
                <Button size="sm" variant="secondary" onClick={() => void onTestConnection()}>
                  <Plug className="w-3.5 h-3.5" />
                  Test Connection
                </Button>
                {runtime.status !== "connected" ? (
                  <Button
                    size="sm"
                    variant="primary"
                    loading={runtime.status === "starting"}
                    onClick={() => void onStartRuntime()}
                  >
                    <Play className="w-3.5 h-3.5" />
                    Start Engine
                  </Button>
                ) : (
                  <Button
                    size="sm"
                    variant="danger"
                    disabled={!runtime.managedOwned}
                    title={
                      runtime.managedOwned
                        ? "Stop Kirea-owned ComfyUI process"
                        : "Externally launched ComfyUI is never terminated by Kirea Studio"
                    }
                    onClick={() => void onStopRuntime()}
                  >
                    <Square className="w-3.5 h-3.5 fill-current" />
                    {runtime.managedOwned ? "Stop Owned Engine" : "External Running"}
                  </Button>
                )}
              </div>
            </div>

            <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
              <div className="space-y-1">
                <label className="text-xs text-fg-muted">Loopback Host</label>
                <Select
                  aria-label="Loopback Host"
                  value={settings.comfyHost}
                  onChange={(e) => void onUpdateSettings({ comfyHost: e.target.value })}
                >
                  <option value="127.0.0.1">127.0.0.1 (Recommended)</option>
                  <option value="localhost">localhost</option>
                </Select>
              </div>
              <div className="space-y-1">
                <label className="text-xs text-fg-muted">Port</label>
                <Input
                  type="number"
                  aria-label="Port"
                  min={1024}
                  max={65535}
                  value={settings.comfyPort}
                  onChange={(e) =>
                    void onUpdateSettings({
                      comfyPort: Number(e.target.value) || 8188,
                    })
                  }
                  className="tabular-nums"
                />
              </div>
              <div className="flex items-end pb-2">
                <label className="inline-flex items-center gap-2 text-xs text-fg cursor-pointer">
                  <input
                    type="checkbox"
                    checked={settings.autoStartRuntime}
                    onChange={(e) =>
                      void onUpdateSettings({ autoStartRuntime: e.target.checked })
                    }
                    className="accent-accent"
                  />
                  Auto-start ComfyUI when Kirea Studio launches
                </label>
              </div>
            </div>

            {/* Live Runtime Metadata & Logs */}
            <div className="pt-2 border-t border-border space-y-2">
              <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                <div className="flex flex-wrap gap-2">
                  <Badge tone={runtime.status === "connected" ? "success" : "neutral"}>
                    Status: {runtime.status}
                  </Badge>
                  {runtime.comfyVersion && <Badge>ComfyUI v{runtime.comfyVersion}</Badge>}
                  {runtime.pytorchVersion && <Badge>PyTorch {runtime.pytorchVersion}</Badge>}
                  {runtime.pythonVersion && (
                    <Badge>Python {runtime.pythonVersion.split(" ")[0]}</Badge>
                  )}
                </div>
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() => void window.kirea.getRuntimeLogs().then(setRuntimeLogs)}
                >
                  <RefreshCw className="w-3.5 h-3.5" />
                  Refresh Process Logs
                </Button>
              </div>

              {runtimeLogs.length > 0 && (
                <pre className="p-3 rounded-xl bg-bg border border-border text-[11px] font-mono text-fg-muted max-h-44 overflow-y-auto whitespace-pre-wrap">
                  {runtimeLogs.slice(-40).join("\n")}
                </pre>
              )}
            </div>
          </Card>
        </div>
      )}

      {/* TAB 2: STORAGE */}
      {tab === "storage" && (
        <Card className="p-4 space-y-5">
          <div className="space-y-2">
            <label className="text-xs font-semibold text-fg-muted">
              Generated Images Output Directory
            </label>
            <div className="flex gap-2">
              <Input aria-label="Generated Images Output Directory" value={settings.outputDirectory} readOnly className="text-xs" />
              <Button
                variant="secondary"
                onClick={() =>
                  void pickAndSaveDir("Select Output Directory", "outputDirectory")
                }
              >
                Change
              </Button>
              <Button
                variant="ghost"
                onClick={() => void window.kirea.openPath(settings.outputDirectory)}
              >
                <FolderOpen className="w-4 h-4" />
              </Button>
            </div>
          </div>

          <div className="space-y-2">
            <label className="text-xs font-semibold text-fg-muted">
              Downloads Staging Directory
            </label>
            <div className="flex gap-2">
              <Input aria-label="Downloads Staging Directory" value={settings.downloadDirectory} readOnly className="text-xs" />
              <Button
                variant="secondary"
                onClick={() =>
                  void pickAndSaveDir("Select Downloads Directory", "downloadDirectory")
                }
              >
                Change
              </Button>
              <Button
                variant="ghost"
                onClick={() => void window.kirea.openPath(settings.downloadDirectory)}
              >
                <FolderOpen className="w-4 h-4" />
              </Button>
            </div>
          </div>

          <div className="space-y-2 pt-2 border-t border-border">
            <div className="flex items-center justify-between">
              <div>
                <h3 className="text-xs font-semibold text-fg-muted">
                  Additional Read-Only Model Directories
                </h3>
                <p className="text-[11px] text-fg-subtle">
                  Points Kirea Studio&apos;s model scanner to extra local directories containing checkpoints, LoRAs, or VAEs.
                </p>
              </div>
              <Button size="sm" variant="secondary" onClick={() => void handleAddExtraModelDir()}>
                <Plus className="w-3.5 h-3.5" />
                Add Folder
              </Button>
            </div>

            {settings.extraModelDirs.length === 0 ? (
              <p className="text-xs text-fg-subtle italic">
                No extra model folders configured beyond your active ComfyUI install and app-managed models directory.
              </p>
            ) : (
              <div className="space-y-1.5">
                {settings.extraModelDirs.map((dir) => (
                  <div
                    key={dir}
                    className="flex items-center justify-between gap-2 p-2.5 rounded-lg bg-bg border border-border text-xs"
                  >
                    <span className="truncate font-mono">{dir}</span>
                    <Button
                      size="sm"
                      variant="ghost"
                      onClick={() =>
                        void onUpdateSettings({
                          extraModelDirs: settings.extraModelDirs.filter((d) => d !== dir),
                        })
                      }
                    >
                      <Trash2 className="w-3.5 h-3.5 text-danger" />
                    </Button>
                  </div>
                ))}
              </div>
            )}
          </div>
        </Card>
      )}

      {/* TAB 3: PERFORMANCE */}
      {tab === "performance" && (() => {
        const activeResourceProfile: ResourceProfile =
          settings.resourceProfile ??
          (settings.performanceProfile === "memory_saver"
            ? "eco"
            : settings.performanceProfile === "quality"
              ? "performance"
              : "adaptive");
        const cfg: ResourceConfig = {
          ...(resourceSnapshot?.config ?? {
            vramMode: "normal",
            reserveVramMb: 1536,
            idleUnloadSeconds: 180,
            autoStopIdleSeconds: 0,
            maxRamUsagePct: 86,
            maxVramUsagePct: 88,
            autoUnloadOnPressure: true,
            autoUnloadBeforeTraining: true,
            disableSmartMemory: false,
            oomAutoRetry: true,
          }),
          ...(activeResourceProfile === "custom" ? settings.resourceConfig : {}),
        };
        const legacyMap: Record<ResourceProfile, PerformanceProfile> = {
          eco: "memory_saver",
          adaptive: "balanced",
          performance: "quality",
          custom: "balanced",
        };
        const applyResourceProfile = (profile: ResourceProfile) => {
          void onUpdateSettings({
            resourceProfile: profile,
            performanceProfile: legacyMap[profile],
            ...(profile === "custom" && !settings.resourceConfig ? { resourceConfig: cfg } : {}),
          }).then(() => refreshResources());
        };
        const updateCustomConfig = (patch: Partial<ResourceConfig>) => {
          void onUpdateSettings({
            resourceProfile: "custom",
            resourceConfig: { ...cfg, ...patch },
          }).then(() => refreshResources());
        };
        const handleReclaim = async (stopOwned: boolean) => {
          setReclaiming(true);
          try {
            const res = await window.kirea.reclaimResources(stopOwned);
            refreshResources();
            onToast(
              res.reclaimed
                ? `Reclaimed ${Math.max(0, res.vramFreedMb)} MiB VRAM · ${Math.max(0, res.ramFreedMb)} MiB RAM${res.stoppedComfy ? " (ComfyUI stopped)" : ""}.`
                : "No resident GPU models needed unloading."
            );
          } catch (err) {
            onToast(err instanceof Error ? err.message : String(err), "error");
          } finally {
            setReclaiming(false);
          }
        };

        return (
        <div className="space-y-4">
          <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-4 gap-4">
            {(
              [
                [
                  "eco",
                  "Eco",
                  "Lowest VRAM & RAM footprint (--lowvram, aggressive 60s idle unload, 5m auto-stop).",
                ],
                [
                  "adaptive",
                  "Adaptive",
                  "Recommended: hardware-scaled reserve, smart residency, 3m idle unload, pressure recovery.",
                ],
                [
                  "performance",
                  "Performance",
                  "Maximum throughput & model retention (--highvram on ≥16 GB, 10m idle unload).",
                ],
                [
                  "custom",
                  "Custom",
                  "Explicit VRAM mode, reserve budget, idle timers, and memory pressure thresholds.",
                ],
              ] as Array<[ResourceProfile, string, string]>
            ).map(([id, title, desc]) => (
              <Card
                key={id}
                className={`p-4 flex flex-col justify-between gap-3 border ${
                  activeResourceProfile === id ? "border-accent/60 bg-accent-soft/5" : "border-border"
                }`}
              >
                <div className="space-y-1">
                  <h3 className="text-sm font-semibold text-fg">{title}</h3>
                  <p className="text-xs text-fg-muted leading-relaxed">{desc}</p>
                </div>
                <Button
                  size="sm"
                  variant={activeResourceProfile === id ? "primary" : "secondary"}
                  onClick={() => applyResourceProfile(id)}
                >
                  {activeResourceProfile === id ? (
                    <>
                      <CheckCircle2 className="w-3.5 h-3.5" /> Selected
                    </>
                  ) : (
                    "Apply Profile"
                  )}
                </Button>
              </Card>
            ))}
          </div>

          {resourceSnapshot && (
            <Card className="p-4 space-y-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <Cpu className="w-4 h-4 text-accent" />
                  <h3 className="text-sm font-semibold text-fg">Resource Engine Telemetry</h3>
                  <Badge
                    tone={
                      resourceSnapshot.pressure === "critical"
                        ? "danger"
                        : resourceSnapshot.pressure === "elevated"
                          ? "warning"
                          : "success"
                    }
                  >
                    {resourceSnapshot.pressure}
                  </Badge>
                </div>
                <div className="flex items-center gap-2">
                  <Button
                    size="sm"
                    variant="secondary"
                    loading={reclaiming}
                    onClick={() => void handleReclaim(false)}
                  >
                    Unload Models
                  </Button>
                  <Button
                    size="sm"
                    variant="ghost"
                    loading={reclaiming}
                    onClick={() => void handleReclaim(true)}
                  >
                    Reclaim &amp; Stop Engine
                  </Button>
                </div>
              </div>
              <div className="grid grid-cols-2 md:grid-cols-4 gap-2.5 text-xs font-mono">
                <div className="rounded-lg border border-border bg-well p-2.5">
                  <div className="text-[11px] text-fg-subtle">VRAM Used</div>
                  <div className="font-semibold text-fg">
                    {resourceSnapshot.hardware.vramUsedMB} / {resourceSnapshot.hardware.vramTotalMB} MiB
                    {resourceSnapshot.hardware.vramUsedPct !== undefined ? ` (${resourceSnapshot.hardware.vramUsedPct}%)` : ""}
                  </div>
                </div>
                <div className="rounded-lg border border-border bg-well p-2.5">
                  <div className="text-[11px] text-fg-subtle">System RAM Free</div>
                  <div className="font-semibold text-fg">
                    {Math.round((resourceSnapshot.hardware.systemRamFreeMB / 1024) * 10) / 10} /{" "}
                    {Math.round((resourceSnapshot.hardware.systemRamTotalMB / 1024) * 10) / 10} GiB
                  </div>
                </div>
                <div className="rounded-lg border border-border bg-well p-2.5">
                  <div className="text-[11px] text-fg-subtle">CPU / GPU Util</div>
                  <div className="font-semibold text-fg">
                    {resourceSnapshot.hardware.cpuUsagePct ?? "—"}% /{" "}
                    {resourceSnapshot.hardware.gpuUtilizationPct ?? "—"}%
                    {resourceSnapshot.hardware.gpuTempC !== undefined && resourceSnapshot.hardware.gpuTempC !== null
                      ? ` · ${resourceSnapshot.hardware.gpuTempC}°C`
                      : ""}
                  </div>
                </div>
                <div className="rounded-lg border border-border bg-well p-2.5">
                  <div className="text-[11px] text-fg-subtle">Kirea Shell / ComfyUI</div>
                  <div className="font-semibold text-fg">
                    {resourceSnapshot.kireaProcess.workingSetMb} MiB /{" "}
                    {resourceSnapshot.comfyProcess
                      ? `${resourceSnapshot.comfyProcess.workingSetMb} MiB`
                      : "idle"}
                  </div>
                </div>
              </div>
              <div className="flex flex-wrap gap-4 text-[11px] text-fg-subtle font-mono">
                <span>Residency: <b className="text-fg">{resourceSnapshot.modelResidency}</b></span>
                <span>Reclaims: <b className="text-fg">{resourceSnapshot.reclaimCount}</b></span>
                <span>OOM recoveries: <b className="text-fg">{resourceSnapshot.oomRecoveryCount}</b></span>
                {resourceSnapshot.activeModel && (
                  <span>Active model: <b className="text-fg">{resourceSnapshot.activeModel}</b></span>
                )}
              </div>
            </Card>
          )}

          {activeResourceProfile === "custom" && (
            <Card className="p-4 grid grid-cols-1 md:grid-cols-2 lg:grid-cols-4 gap-4">
              <div className="space-y-1">
                <label className="text-xs text-fg-muted">VRAM Mode</label>
                <Select
                  aria-label="VRAM Mode"
                  value={cfg.vramMode}
                  onChange={(e) =>
                    updateCustomConfig({ vramMode: e.target.value as ResourceConfig["vramMode"] })
                  }
                >
                  <option value="auto">Auto</option>
                  <option value="low">Low (--lowvram)</option>
                  <option value="normal">Normal (--normalvram)</option>
                  <option value="high">High (--highvram)</option>
                  <option value="cpu">CPU (--cpu)</option>
                </Select>
              </div>
              <div className="space-y-1">
                <label className="text-xs text-fg-muted">Reserve VRAM (MiB)</label>
                <Input
                  type="number"
                  min={0}
                  max={12288}
                  step={256}
                  value={cfg.reserveVramMb}
                  onChange={(e) =>
                    updateCustomConfig({ reserveVramMb: Number(e.target.value) || 0 })
                  }
                />
              </div>
              <div className="space-y-1">
                <label className="text-xs text-fg-muted">Idle Unload (s, 0=off)</label>
                <Input
                  type="number"
                  min={0}
                  max={86400}
                  step={30}
                  value={cfg.idleUnloadSeconds}
                  onChange={(e) =>
                    updateCustomConfig({ idleUnloadSeconds: Number(e.target.value) || 0 })
                  }
                />
              </div>
              <div className="space-y-1">
                <label className="text-xs text-fg-muted">Auto-Stop Idle Engine (s)</label>
                <Input
                  type="number"
                  min={0}
                  max={86400}
                  step={60}
                  value={cfg.autoStopIdleSeconds}
                  onChange={(e) =>
                    updateCustomConfig({ autoStopIdleSeconds: Number(e.target.value) || 0 })
                  }
                />
              </div>
              <div className="space-y-1">
                <label className="text-xs text-fg-muted">RAM Pressure Threshold (%)</label>
                <Input
                  type="number"
                  min={50}
                  max={98}
                  value={cfg.maxRamUsagePct}
                  onChange={(e) =>
                    updateCustomConfig({ maxRamUsagePct: Number(e.target.value) || 82 })
                  }
                />
              </div>
              <div className="space-y-1">
                <label className="text-xs text-fg-muted">VRAM Pressure Threshold (%)</label>
                <Input
                  type="number"
                  min={50}
                  max={98}
                  value={cfg.maxVramUsagePct}
                  onChange={(e) =>
                    updateCustomConfig({ maxVramUsagePct: Number(e.target.value) || 88 })
                  }
                />
              </div>
            </Card>
          )}

          <Card className="p-4 grid grid-cols-1 md:grid-cols-2 lg:grid-cols-4 gap-4">
            <div className="space-y-1">
              <label className="text-xs text-fg-muted">Default Steps</label>
              <Input
                type="number"
                aria-label="Default Steps"
                min={1}
                max={120}
                value={settings.defaultSteps}
                onChange={(e) =>
                  void onUpdateSettings({ defaultSteps: Number(e.target.value) || 24 })
                }
              />
            </div>
            <div className="space-y-1">
              <label className="text-xs text-fg-muted">Default CFG</label>
              <Input
                type="number"
                aria-label="Default CFG"
                step={0.5}
                min={1}
                max={25}
                value={settings.defaultCfg}
                onChange={(e) =>
                  void onUpdateSettings({ defaultCfg: Number(e.target.value) || 6.5 })
                }
              />
            </div>
            <div className="space-y-1">
              <label className="text-xs text-fg-muted">Default Sampler</label>
              <Select
                aria-label="Default Sampler"
                value={settings.defaultSampler}
                onChange={(e) =>
                  void onUpdateSettings({ defaultSampler: e.target.value })
                }
              >
                {samplersAndSchedulers.samplers.map((s) => (
                  <option key={s} value={s}>
                    {s}
                  </option>
                ))}
              </Select>
            </div>
            <div className="space-y-1">
              <label className="text-xs text-fg-muted">Default Output Format</label>
              <Select
                aria-label="Default Output Format"
                value={settings.defaultOutputFormat}
                onChange={(e) =>
                  void onUpdateSettings({
                    defaultOutputFormat: e.target.value as OutputFormat,
                  })
                }
              >
                <option value="png">PNG (Lossless)</option>
                <option value="jpeg">JPEG</option>
                <option value="webp">WebP</option>
              </Select>
            </div>
          </Card>
        </div>
        );
      })()}

      {/* TAB: CIVITAI HUB */}
      {tab === "providers" && (
        <div className="space-y-4">
          <Card className="p-4 space-y-4">
            <div className="flex items-start gap-2.5">
              <KeyRound className="w-4 h-4 text-accent mt-0.5 shrink-0" />
              <div>
                <h3 className="text-sm font-semibold text-fg">Civitai API Key</h3>
                <p className="text-xs text-fg-muted leading-relaxed mt-1">
                  Optional. Required for gated or early-access models. The key is
                  encrypted with the OS keychain (DPAPI) in a dedicated secrets file,
                  never stored in the settings database, and sent only to civitai.com.
                  Public browsing and downloads work without a key.
                </p>
              </div>
            </div>

            <div className="space-y-2">
              <div className="flex flex-wrap items-center gap-2">
                <Badge tone={settings.civitaiApiKeySet ? "success" : "neutral"}>
                  {settings.civitaiApiKeySet ? "API key stored" : "Public browsing only"}
                </Badge>
              </div>
              <div className="flex flex-wrap gap-2">
                <div className="relative flex-1 min-w-[260px]">
                  <Input
                    aria-label="Civitai API key"
                    type={showApiKey ? "text" : "password"}
                    value={apiKeyDraft}
                    onChange={(e) => setApiKeyDraft(e.target.value)}
                    placeholder={
                      settings.civitaiApiKeySet
                        ? "Stored key — paste a new one to replace it"
                        : "Paste your Civitai API key"
                    }
                    autoComplete="off"
                    spellCheck={false}
                    className="pr-9 font-mono text-xs"
                  />
                  <button
                    type="button"
                    onClick={() => setShowApiKey((v) => !v)}
                    aria-label={showApiKey ? "Hide API key" : "Show API key"}
                    className="absolute right-2 top-2 p-0.5 text-fg-subtle hover:text-fg cursor-pointer"
                  >
                    {showApiKey ? (
                      <EyeOff className="w-4 h-4" />
                    ) : (
                      <Eye className="w-4 h-4" />
                    )}
                  </button>
                </div>
                <Button
                  variant="primary"
                  loading={savingApiKey}
                  onClick={() => void handleSaveCivitaiKey()}
                >
                  Save Key
                </Button>
                {settings.civitaiApiKeySet && (
                  <Button
                    variant="danger"
                    disabled={savingApiKey}
                    onClick={() => void handleClearCivitaiKey()}
                  >
                    Remove
                  </Button>
                )}
              </div>
            </div>

            <div className="flex flex-wrap items-center gap-2">
              <Button
                size="sm"
                variant="secondary"
                loading={testingCivitai}
                onClick={() => void handleTestCivitai()}
              >
                <Plug className="w-3.5 h-3.5" />
                Test Connection
              </Button>
              <Button
                size="sm"
                variant="ghost"
                onClick={() =>
                  void window.kirea.openExternalUrl("https://civitai.com/user/account")
                }
              >
                Get an API key
              </Button>
              {civitaiTest && (
                <Badge tone={civitaiTest.ok ? "success" : "danger"}>
                  {civitaiTest.message}
                </Badge>
              )}
            </div>
          </Card>

          <Card className="p-4 flex flex-wrap items-center justify-between gap-3">
            <div>
              <h3 className="text-sm font-semibold text-fg">
                Mature Content (18+)
                <Badge tone={settings.nsfwFilter ? "neutral" : "warning"} className="ml-2">
                  {settings.nsfwFilter ? "Off" : "On"}
                </Badge>
              </h3>
              <p className="text-xs text-fg-muted leading-relaxed mt-1 max-w-xl">
                Off by default. When off, discovery sends provider safe-browsing flags
                and any result the provider still marks mature is hidden or blurred
                locally. When on, mature models returned by the provider are shown
                unblurred with a visible label. You must be of legal age in your
                jurisdiction. This setting does not change how generation prompts are
                handled, does not add prompt suppression and does not bypass provider
                age gates.
              </p>
            </div>
            <label className="inline-flex items-center gap-2 text-xs text-fg cursor-pointer">
              <input
                type="checkbox"
                checked={!settings.nsfwFilter}
                onChange={(e) =>
                  void onUpdateSettings({ nsfwFilter: !e.target.checked })
                }
                className="accent-accent"
              />
              Show mature content
            </label>
          </Card>

          <Card className="p-4 space-y-1.5">
            <h3 className="text-sm font-semibold text-fg">Download Destination</h3>
            <p className="text-xs text-fg-muted leading-relaxed">
              Checkpoints, LoRAs, VAEs, and upscalers stream into the active ComfyUI
              models tree (<span className="font-mono text-fg">checkpoints/</span>,{" "}
              <span className="font-mono text-fg">loras/</span>,{" "}
              <span className="font-mono text-fg">vae/</span>,{" "}
              <span className="font-mono text-fg">upscale_models/</span>). Checkpoints
              and LoRAs are nested by architecture (for example{" "}
              <span className="font-mono text-fg">checkpoints/sdxl</span>). Existing
              model files are never moved or modified.
            </p>
            <p className="text-[11px] font-mono text-fg-muted break-all pt-1">
              {settings.externalComfyPath ||
                settings.managedComfyPath ||
                "App-managed models directory"}
            </p>
          </Card>
        </div>
      )}

      {/* TAB: HUGGING FACE HUB */}
      {tab === "providers" && (
        <div className="space-y-4">
          <Card className="p-4 space-y-4">
            <div className="flex items-start gap-2.5">
              <KeyRound className="w-4 h-4 text-accent mt-0.5 shrink-0" />
              <div>
                <h3 className="text-sm font-semibold text-fg">Hugging Face Access Token</h3>
                <p className="text-xs text-fg-muted leading-relaxed mt-1">
                  Optional. Required for gated or private repositories. The token is
                  encrypted with the OS credential store (DPAPI) in a dedicated secrets
                  file, never stored in the settings database, never written to logs, and
                  sent only to huggingface.co. Public search and public downloads work
                  without a token.
                </p>
              </div>
            </div>

            <div className="space-y-2">
              <div className="flex flex-wrap items-center gap-2">
                <Badge tone={settings.huggingfaceTokenSet ? "success" : "neutral"}>
                  {settings.huggingfaceTokenSet ? "Token stored" : "Anonymous access"}
                </Badge>
              </div>
              <div className="flex flex-wrap gap-2">
                <div className="relative flex-1 min-w-[260px]">
                  <Input
                    aria-label="Hugging Face access token"
                    type={showHfToken ? "text" : "password"}
                    value={hfTokenDraft}
                    onChange={(e) => setHfTokenDraft(e.target.value)}
                    placeholder={
                      settings.huggingfaceTokenSet
                        ? "Stored token — paste a new one to replace it"
                        : "Paste a Hugging Face read token (hf_…)"
                    }
                    autoComplete="off"
                    spellCheck={false}
                    className="pr-9 font-mono text-xs"
                  />
                  <button
                    type="button"
                    onClick={() => setShowHfToken((v) => !v)}
                    aria-label={showHfToken ? "Hide token" : "Show token"}
                    className="absolute right-2 top-2 p-0.5 text-fg-subtle hover:text-fg cursor-pointer"
                  >
                    {showHfToken ? (
                      <EyeOff className="w-4 h-4" />
                    ) : (
                      <Eye className="w-4 h-4" />
                    )}
                  </button>
                </div>
                <Button
                  variant="primary"
                  loading={savingHfToken}
                  onClick={() => void handleSaveHuggingFaceToken()}
                >
                  Save Token
                </Button>
                {settings.huggingfaceTokenSet && (
                  <Button
                    variant="danger"
                    disabled={savingHfToken}
                    onClick={() => void handleClearHuggingFaceToken()}
                  >
                    Remove
                  </Button>
                )}
              </div>
            </div>

            <div className="flex flex-wrap items-center gap-2">
              <Button
                size="sm"
                variant="secondary"
                loading={testingHf}
                onClick={() => void handleTestHuggingFace()}
              >
                <Plug className="w-3.5 h-3.5" />
                Test Connection
              </Button>
              <Button
                size="sm"
                variant="ghost"
                onClick={() =>
                  void window.kirea.openExternalUrl("https://huggingface.co/settings/tokens")
                }
              >
                Create a read token
              </Button>
              {hfTest && (
                <Badge tone={hfTest.ok ? "success" : "danger"}>{hfTest.message}</Badge>
              )}
            </div>
          </Card>

          <Card className="p-4 space-y-1.5">
            <h3 className="text-sm font-semibold text-fg">Compatibility policy</h3>
            <p className="text-xs text-fg-muted leading-relaxed">
              Hugging Face downloads are gated by a compatibility report that checks the
              installed ComfyUI workflow, required loader nodes, companion components,
              detected GPU/RAM, and free disk space. Kirea never installs custom nodes or
              model dependencies automatically, and never overwrites existing model files.
            </p>
          </Card>
        </div>
      )}

      {/* TAB: ABOUT & UPDATES */}
      {tab === "system" && (
        <div className="space-y-4">
          <Card className="p-4 space-y-4">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div className="flex items-center gap-3">
                <span className="flex h-11 w-11 items-center justify-center rounded-xl border border-border bg-well">
                  <BrandMark size={26} />
                </span>
                <div>
                  <h3 className="text-base font-semibold text-fg">Kirea Studio</h3>
                  <p className="text-xs text-fg-muted">
                    Installed v{updateState.currentVersion || diagnostics?.appVersion || "—"}
                  </p>
                </div>
              </div>
              <Badge tone={updateStatusTone(updateState.phase)}>
                {UPDATE_STATUS_LABELS[updateState.phase]}
              </Badge>
            </div>

            <div className="grid grid-cols-1 gap-3 rounded-xl border border-border bg-bg p-3.5 text-xs md:grid-cols-3">
              <div>
                <div className="text-fg-subtle">Installed version</div>
                <div className="font-mono font-semibold text-fg">
                  v{updateState.currentVersion || "—"}
                </div>
              </div>
              <div>
                <div className="text-fg-subtle">Latest available</div>
                <div className="font-mono font-semibold text-fg">
                  {updateState.availableVersion ? `v${updateState.availableVersion}` : "—"}
                </div>
              </div>
              <div>
                <div className="text-fg-subtle">Last update check</div>
                <div className="font-semibold text-fg">
                  {formatRelativeTime(updateState.lastCheckedAt)}
                </div>
              </div>
            </div>

            {updateState.error && (
              <div className="rounded-lg border border-danger/30 bg-danger-soft px-3 py-2 text-xs text-danger">
                {updateState.error}
              </div>
            )}

            {!updateState.canCheck && (
              <div className="rounded-lg border border-border bg-surface-subtle px-3 py-2 text-[11px] leading-relaxed text-fg-muted">
                Automatic updates are available in packaged releases. This development
                build does not check for updates and will never contact the release feed.
              </div>
            )}

            <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
              <div className="space-y-1">
                <label className="text-xs font-medium text-fg-muted">Release channel</label>
                <Select
                  aria-label="Release channel"
                  value={updateState.channel}
                  onChange={(e) =>
                    void onSetUpdateChannel(e.target.value as UpdateChannel)
                  }
                >
                  <option value="stable">Stable — published releases</option>
                  <option value="prerelease">Prerelease — early builds</option>
                </Select>
                <p className="text-[11px] text-fg-subtle">
                  Prerelease only accepts releases explicitly marked as prerelease.
                </p>
              </div>
              <div className="flex items-end pb-1">
                <label className="inline-flex items-center gap-2 text-xs text-fg cursor-pointer">
                  <input
                    type="checkbox"
                    checked={settings.checkUpdatesAutomatically}
                    onChange={(e) =>
                      void onUpdateSettings({
                        checkUpdatesAutomatically: e.target.checked,
                      })
                    }
                    className="accent-accent"
                  />
                  Check for updates automatically
                </label>
              </div>
            </div>

            {(updateState.phase === "downloading" || updateState.phase === "downloaded") &&
              updateState.progress && (
                <div className="space-y-1.5 rounded-xl border border-border bg-bg p-3">
                  <div className="flex items-baseline justify-between text-xs">
                    <span className="font-medium text-fg">
                      {updateState.phase === "downloaded"
                        ? "Download complete"
                        : `Downloading v${updateState.availableVersion ?? ""}`}
                    </span>
                    <span className="font-mono tabular-nums text-fg-muted">
                      {Math.round(updateState.progress.percent)}%
                    </span>
                  </div>
                  <div
                    className="h-1.5 w-full overflow-hidden rounded-full bg-surface-subtle"
                    role="progressbar"
                    aria-valuemin={0}
                    aria-valuemax={100}
                    aria-valuenow={Math.round(updateState.progress.percent)}
                  >
                    <div
                      className="h-full bg-accent-solid transition-[width] duration-200 ease-out"
                      style={{ width: `${updateState.progress.percent}%` }}
                    />
                  </div>
                  <div className="flex flex-wrap justify-between gap-2 text-[11px] text-fg-subtle">
                    <span className="font-mono tabular-nums">
                      {updateState.progress.totalBytes > 0
                        ? `${formatBytes(updateState.progress.transferredBytes)} / ${formatBytes(updateState.progress.totalBytes)}`
                        : "Size appears when the server reports it"}
                    </span>
                    <span className="font-mono tabular-nums">
                      {updateState.phase === "downloading" &&
                      updateState.progress.bytesPerSecond > 0
                        ? `${formatBytes(updateState.progress.bytesPerSecond)}/s · ${
                            updateState.progress.totalBytes >
                            updateState.progress.transferredBytes
                              ? `${formatDurationSeconds(
                                  (updateState.progress.totalBytes -
                                    updateState.progress.transferredBytes) /
                                    updateState.progress.bytesPerSecond
                                )} left`
                              : "finishing"
                          }`
                        : ""}
                    </span>
                  </div>
                </div>
              )}

            {updateState.releaseNotes && (
              <div className="space-y-1">
                <div className="text-xs font-medium text-fg-muted">Release notes</div>
                <pre className="max-h-48 overflow-y-auto whitespace-pre-wrap rounded-xl border border-border bg-bg p-3 text-[11px] leading-relaxed text-fg-muted">
                  {updateState.releaseNotes}
                </pre>
              </div>
            )}

            {updateBlockedJobs !== null && (
              <div className="space-y-2 rounded-lg border border-warning/30 bg-warning-soft px-3 py-2">
                <p className="text-[11px] leading-relaxed text-warning">
                  {updateBlockedJobs} generation{" "}
                  {updateBlockedJobs === 1 ? "job is" : "jobs are"} still running. Restarting
                  now stops {updateBlockedJobs === 1 ? "it" : "them"}.
                </p>
                <div className="flex gap-2">
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={() => setUpdateBlockedJobs(null)}
                  >
                    Keep working
                  </Button>
                  <Button
                    size="sm"
                    variant="danger"
                    loading={installingUpdate}
                    onClick={() => void handleInstallUpdate(true)}
                  >
                    Restart anyway
                  </Button>
                </div>
              </div>
            )}

            <div className="flex flex-wrap gap-2 border-t border-border pt-3">
              <Button
                size="sm"
                variant="secondary"
                loading={updateState.phase === "checking"}
                disabled={!updateState.canCheck || updateState.phase === "downloading"}
                onClick={() => void onCheckForUpdates()}
              >
                <RefreshCw className="h-3.5 w-3.5" />
                Check for Updates
              </Button>
              {updateState.phase === "available" && (
                <Button size="sm" variant="primary" onClick={() => void onDownloadUpdate()}>
                  <Download className="h-3.5 w-3.5" />
                  Download Update
                </Button>
              )}
              {updateState.phase === "downloading" && (
                <Button size="sm" variant="secondary" onClick={() => void onCancelUpdateDownload()}>
                  Cancel Download
                </Button>
              )}
              {updateState.phase === "downloaded" && updateBlockedJobs === null && (
                <Button
                  size="sm"
                  variant="primary"
                  loading={installingUpdate}
                  onClick={() => void handleInstallUpdate(false)}
                >
                  <RotateCcw className="h-3.5 w-3.5" />
                  Restart &amp; Update
                </Button>
              )}
              {updateState.phase === "error" && updateState.availableVersion && (
                <Button size="sm" variant="primary" onClick={() => void onDownloadUpdate()}>
                  <Download className="h-3.5 w-3.5" />
                  Retry Download
                </Button>
              )}
              <Button
                size="sm"
                variant="ghost"
                onClick={() =>
                  void window.kirea.openExternalUrl(
                    "https://github.com/kaelharris/kirea-studio/releases"
                  )
                }
              >
                <FileText className="h-3.5 w-3.5" />
                View Releases
              </Button>
            </div>
          </Card>

          <Card className="p-4 space-y-2">
            <div className="flex items-center gap-2 text-sm font-semibold text-fg">
              <ShieldCheck className="h-4 w-4 text-success" />
              Update Security &amp; Data Safety
            </div>
            <p className="text-xs leading-relaxed text-fg-muted">
              Update metadata and installers are fetched over HTTPS from this
              repository&apos;s GitHub release feed, and every download is SHA-512 verified
              against the release manifest before it can run. Updates replace only the
              application files: generated images and videos, model weights, LoRAs,
              workflows, characters, settings, SQLite databases, and your ComfyUI
              installation are never touched. Builds are currently unsigned, so Windows may
              show “Unknown publisher” during installation.
            </p>
            <div className="flex items-center gap-1.5 pt-1 text-[11px] text-fg-subtle">
              <Info className="h-3.5 w-3.5" />
              Kirea Studio never downloads or installs an update without your confirmation.
            </div>
          </Card>
        </div>
      )}

      {/* TAB 4: INTERFACE, DIAGNOSTICS & NOTICES */}
      {tab === "system" && (
        <div className="space-y-4">
          <Card className="p-4 grid grid-cols-1 md:grid-cols-3 gap-4">
            <div className="space-y-1">
              <label className="text-xs text-fg-muted">Color Theme</label>
              <Select
                aria-label="Color Theme"
                value={settings.theme}
                onChange={(e) =>
                  void onUpdateSettings({
                    theme: e.target.value as "dark" | "light" | "system",
                  })
                }
              >
                <option value="dark">Dark · Charcoal</option>
                <option value="light">Light · Ivory</option>
                <option value="system">Match system</option>
              </Select>
            </div>
            <div className="space-y-1">
              <label className="text-xs text-fg-muted">Gallery Density</label>
              <Select
                aria-label="Gallery Density"
                value={settings.galleryLayout}
                onChange={(e) =>
                  void onUpdateSettings({
                    galleryLayout: e.target.value as "comfortable" | "compact",
                  })
                }
              >
                <option value="comfortable">Comfortable Cards</option>
                <option value="compact">Compact Grid</option>
              </Select>
            </div>
            <div className="space-y-1">
              <label className="text-xs text-fg-muted">Startup Workspace</label>
              <Select
                aria-label="Startup Workspace"
                value={settings.startupPage}
                onChange={(e) =>
                  void onUpdateSettings({
                    startupPage: e.target.value as NavSection,
                  })
                }
              >
                <option value="home">Home Overview</option>
                <option value="create">Create Studio</option>
                <option value="library">Image Library</option>
              </Select>
            </div>
          </Card>

          <Card className="p-4 space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Cpu className="w-4 h-4 text-accent" />
                <h3 className="text-sm font-semibold text-fg">
                  System Hardware &amp; Storage Diagnostics
                </h3>
              </div>
              <div className="flex items-center gap-2">
                <Button
                  size="sm"
                  variant="secondary"
                  onClick={() => void window.kirea.exportLogs().then((p) => p && onToast(`Exported logs to ${p}`))}
                >
                  <FileText className="w-3.5 h-3.5" />
                  Export Diagnostics Logs
                </Button>
              </div>
            </div>

            {hardware && (
              <div className="grid grid-cols-1 md:grid-cols-3 gap-3 text-xs bg-bg border border-border rounded-xl p-3.5">
                <div>
                  <div className="text-fg-subtle">GPU / Driver</div>
                  <div className="font-semibold text-fg">{hardware.name}</div>
                  <div className="text-fg-muted">
                    Driver {hardware.driverVersion} • CUDA {hardware.cudaVersion}
                  </div>
                </div>
                <div>
                  <div className="text-fg-subtle">VRAM &amp; System Memory</div>
                  <div className="font-semibold text-fg tabular-nums">
                    {hardware.vramFreeMB} / {hardware.vramTotalMB} MiB VRAM
                  </div>
                  <div className="text-fg-muted tabular-nums">
                    {hardware.systemRamTotalMB} MB RAM
                  </div>
                </div>
                <div>
                  <div className="text-fg-subtle">Free Disk Space</div>
                  <div className="flex flex-wrap gap-1.5 mt-1">
                    {Object.entries(hardware.diskFreeGB).map(([drive, gb]) => (
                      <Badge key={drive} tone="neutral" className="tabular-nums">
                        <HardDrive className="w-3 h-3" />
                        {drive} {gb} GB
                      </Badge>
                    ))}
                  </div>
                </div>
              </div>
            )}

            {diagnostics && (
              <div className="space-y-2 text-xs">
                <div className="grid grid-cols-1 md:grid-cols-2 gap-2 text-fg-muted">
                  <div>
                    <span className="text-fg-subtle">Version:</span> Kirea Studio v
                    {diagnostics.appVersion} ({diagnostics.shellVersion},{" "}
                    {diagnostics.webviewVersion}, {diagnostics.backendVersion})
                  </div>
                  <div className="truncate" title={diagnostics.dbPath}>
                    <span className="text-fg-subtle">SQLite DB:</span> {diagnostics.dbPath}
                  </div>
                </div>
                <pre className="p-3 rounded-xl bg-bg border border-border text-[11px] font-mono text-fg-muted max-h-40 overflow-y-auto whitespace-pre-wrap">
                  {diagnostics.recentLogs.slice(-25).join("\n")}
                </pre>
              </div>
            )}
          </Card>

          <Card className="p-4 space-y-2">
            <div className="flex items-center gap-2 text-sm font-semibold text-fg">
              <ShieldCheck className="w-4 h-4 text-success" />
              Licensing, Attribution &amp; Architecture Boundary
            </div>
            <p className="text-xs text-fg-muted leading-relaxed">
              Kirea Studio is original MIT-licensed desktop software (Tauri 2, Rust,
              `rusqlite`, `image`, `reqwest`, `lucide-react`, `zod`, React). ComfyUI (GPL-3.0)
              runs strictly as an isolated external local subprocess over localhost HTTP/WebSocket
              APIs; no GPL source code is compiled or bundled into Kirea Studio. Workflow JSON
              adaptation insights were derived from MIT-licensed `Comfy-Org/workflow_templates`
              and UX inspiration from `mcmonkeyprojects/SwarmUI` (MIT). See{" "}
              <span className="font-mono text-fg">THIRD_PARTY_NOTICES.md</span> for full notices.
            </p>
            <div className="flex items-center gap-1.5 text-[11px] text-fg-subtle pt-1">
              <Info className="w-3.5 h-3.5" />
              All prompts, workflows, generated images, and models remain strictly on your machine.
            </div>
          </Card>
        </div>
      )}
        </div>
      </div>
    </div>
  );
};

