import React, { useMemo, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  CloudDownload,
  Copy,
  Cpu,
  Download,
  ExternalLink,
  FolderOpen,
  HardDrive,
  Layers,
  Pencil,
  Play,
  Plus,
  RefreshCw,
  Search,
  Sparkles,
  Star,
  Trash2,
  X,
} from "lucide-react";
import {
  ARCHITECTURE_LABELS,
  architectureBadgeTone,
  getEffectiveModelInfo,
  isGenerationSupportedArchitecture,
} from "../../../shared/model-utils";
import {
  canUseModelInCreate,
  countCompatibleBaseModelsForLora,
  countCompatibleLorasForModel,
  evaluateHardwareFit,
  evaluateModelDependencies,
  summarizeModelPreset,
} from "../../../shared/model-intelligence";
import type {
  CuratedModelCatalogItem,
  DownloadTask,
  GpuStats,
  ModelArchitecture,
  ModelCategory,
  ModelRecord,
  ResourceProfile,
} from "../../../shared/types";
import { formatBytes, formatDurationSeconds } from "../../utils/format";
import { ModelPreview } from "../ModelPreview";
import {
  Badge,
  Button,
  Card,
  EmptyState,
  Input,
  Select,
  useContextMenu,
  type ContextMenuItem,
} from "../ui/Primitives";
import {
  ARCHITECTURE_FILTERS,
  CATEGORY_LABELS,
  categoryLabel,
  formatSpeed,
} from "./models-helpers";

interface ModelVaultViewProps {
  models: ModelRecord[];
  filteredModels: ModelRecord[];
  catalog: CuratedModelCatalogItem[];
  downloads: DownloadTask[];
  hardware: GpuStats | null;
  workflowNames: Map<string, string>;
  vaultTab: "installed" | "catalog";
  setVaultTab: (tab: "installed" | "catalog") => void;
  category: "all" | ModelCategory;
  setCategory: (category: "all" | ModelCategory) => void;
  architecture: "all" | ModelArchitecture;
  setArchitecture: (arch: "all" | ModelArchitecture) => void;
  search: string;
  setSearch: (value: string) => void;
  favoritesOnly: boolean;
  setFavoritesOnly: React.Dispatch<React.SetStateAction<boolean>>;
  readinessFilter?: "all" | "ready" | "missing";
  setReadinessFilter?: (v: "all" | "ready" | "missing") => void;
  resourceProfile?: ResourceProfile;
  isManagedPath: (filePath: string) => boolean;
  onUseModel: (model: ModelRecord) => void;
  onToggleFavorite: (model: ModelRecord) => void;
  onOpenEditor: (model: ModelRecord) => void;
  onRequestDelete: (model: ModelRecord) => void;
  onStartCatalogDownload: (item: CuratedModelCatalogItem) => void;
  onOpenHub: () => void;
  onSwitchToQueue?: () => void;
  onScan: () => void;
  onOpenPath: (targetPath: string) => void;
}

export const ModelVaultView: React.FC<ModelVaultViewProps> = ({
  models,
  filteredModels,
  catalog,
  downloads,
  hardware,
  workflowNames,
  vaultTab,
  setVaultTab,
  category,
  setCategory,
  architecture,
  setArchitecture,
  search,
  setSearch,
  favoritesOnly,
  setFavoritesOnly,
  readinessFilter = "all",
  setReadinessFilter,
  resourceProfile = "adaptive",
  isManagedPath,
  onUseModel,
  onToggleFavorite,
  onOpenEditor,
  onRequestDelete,
  onStartCatalogDownload,
  onOpenHub,
  onSwitchToQueue,
  onScan,
  onOpenPath,
}) => {
  const { showContextMenu } = useContextMenu();

  const handleModelContextMenu = (e: React.MouseEvent, m: ModelRecord) => {
    e.preventDefault();
    e.stopPropagation();

    const info = getEffectiveModelInfo(m);
    const supported = isGenerationSupportedArchitecture(info.architecture);
    const canUse = canUseModelInCreate(m);
    const canAddLora = m.installed && supported && m.category === "lora";
    const canDelete = isManagedPath(m.filePath) || m.isIncomplete;

    const items: ContextMenuItem[] = [
      {
        id: "model-editor",
        label: "View / Edit Model Details",
        icon: <Pencil className="w-3.5 h-3.5" />,
        onClick: () => onOpenEditor(m),
      },
    ];

    if (canUse || canAddLora) {
      items.push({
        id: "model-use",
        label: canAddLora ? "Add LoRA to Creation" : "Use in Creation Studio",
        icon: <Play className="w-3.5 h-3.5" />,
        onClick: () => onUseModel(m),
        separator: true,
      });
    }

    items.push({
      id: "model-favorite",
      label: m.metadata?.favorite ? "Remove from Favorites" : "Mark as Favorite",
      icon: <Star className="w-3.5 h-3.5" />,
      onClick: () => onToggleFavorite(m),
    });

    items.push(
      {
        id: "copy-model-name",
        label: "Copy Model Name",
        icon: <Copy className="w-3.5 h-3.5" />,
        onClick: () => {
          void navigator.clipboard.writeText(info.name);
        },
      },
      {
        id: "copy-model-path",
        label: "Copy Model File Path",
        icon: <Copy className="w-3.5 h-3.5" />,
        onClick: () => {
          void navigator.clipboard.writeText(m.filePath);
        },
      }
    );

    if (m.installed && !m.filePath.startsWith("comfy-api://")) {
      items.push({
        id: "reveal-model",
        label: "Reveal in File Explorer",
        icon: <FolderOpen className="w-3.5 h-3.5" />,
        onClick: () => onOpenPath(m.sourceRoot),
        separator: canDelete,
      });
    }

    if (canDelete) {
      items.push({
        id: "delete-model",
        label: "Delete Model...",
        icon: <Trash2 className="w-3.5 h-3.5" />,
        destructive: true,
        onClick: () => onRequestDelete(m),
      });
    }

    showContextMenu({
      x: e.clientX,
      y: e.clientY,
      title: info.name,
      items,
    });
  };

  const handleEmptyVaultContextMenu = (e: React.MouseEvent) => {
    if ((e.target as HTMLElement).closest(".rounded-xl, .border, button, input")) {
      return;
    }
    e.preventDefault();
    e.stopPropagation();

    showContextMenu({
      x: e.clientX,
      y: e.clientY,
      title: "Model Vault",
      items: [
        {
          id: "vault-scan",
          label: "Scan Local Models",
          icon: <RefreshCw className="w-3.5 h-3.5" />,
          onClick: onScan,
        },
        {
          id: "vault-hub",
          label: "Browse Online Hub",
          icon: <Download className="w-3.5 h-3.5" />,
          onClick: onOpenHub,
        },
      ],
    });
  };

  const [visibleLimit, setVisibleLimit] = useState(60);
  const visibleModels = useMemo(
    () => filteredModels.slice(0, visibleLimit),
    [filteredModels, visibleLimit]
  );

  return (
    <div onContextMenu={handleEmptyVaultContextMenu} className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="inline-flex p-0.5 rounded-md bg-surface border border-border">
          <button
            type="button"
            onClick={() => setVaultTab("installed")}
            className={`px-3 h-7 text-xs rounded-sm transition-colors cursor-pointer ${
              vaultTab === "installed"
                ? "bg-surface-subtle font-semibold text-fg"
                : "font-medium text-fg-muted hover:text-fg"
            }`}
          >
            Installed Local ({models.filter((m) => m.installed).length})
          </button>
          <button
            type="button"
            onClick={() => setVaultTab("catalog")}
            className={`px-3 h-7 text-xs rounded-sm transition-colors cursor-pointer ${
              vaultTab === "catalog"
                ? "bg-surface-subtle font-semibold text-fg"
                : "font-medium text-fg-muted hover:text-fg"
            }`}
          >
            Curated Catalog ({catalog.length})
          </button>
        </div>

        {vaultTab === "installed" && (
          <div className="flex flex-wrap items-center gap-2">
            <div className="relative w-60">
              <Search className="w-4 h-4 text-fg-subtle absolute left-3 top-2.5" />
              <Input
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                aria-label="Search installed models"
                placeholder="Search name, path, trigger words..."
                className="pl-9"
              />
            </div>
            <div className="w-40 shrink-0">
              <Select
                value={architecture}
                onChange={(e) =>
                  setArchitecture(e.target.value as "all" | ModelArchitecture)
                }
                className="h-8 text-xs"
                aria-label="Filter by architecture"
              >
                <option value="all">All architectures</option>
                {ARCHITECTURE_FILTERS.map((arch) => (
                  <option key={arch} value={arch}>
                    {ARCHITECTURE_LABELS[arch]}
                  </option>
                ))}
              </Select>
            </div>
            {setReadinessFilter && (
              <div className="w-32 shrink-0">
                <Select
                  value={readinessFilter}
                  onChange={(e) =>
                    setReadinessFilter(e.target.value as "all" | "ready" | "missing")
                  }
                  className="h-8 text-xs"
                  aria-label="Filter by dependency readiness"
                >
                  <option value="all">All status</option>
                  <option value="ready">Ready</option>
                  <option value="missing">Needs deps</option>
                </Select>
              </div>
            )}
            <Button
              size="sm"
              variant={favoritesOnly ? "primary" : "secondary"}
              onClick={() => setFavoritesOnly((v) => !v)}
              title="Show favorite models only"
            >
              <Star className={`w-3.5 h-3.5 ${favoritesOnly ? "fill-current" : ""}`} />
              Favorites
            </Button>
          </div>
        )}
      </div>

      {vaultTab === "installed" ? (
        <>
          <div className="flex flex-wrap gap-1.5">
            {CATEGORY_LABELS.map((cat) => (
              <button
                key={cat.id}
                type="button"
                onClick={() => setCategory(cat.id)}
                className={`px-3 py-1.5 text-xs font-medium rounded-lg border transition-colors cursor-pointer ${
                  category === cat.id
                    ? "bg-accent-soft border-accent text-accent-hover"
                    : "bg-surface border-border text-fg-muted hover:text-fg"
                }`}
              >
                {cat.label}
              </button>
            ))}
          </div>

          {filteredModels.length === 0 ? (
            <EmptyState
              icon={<Layers className="w-5 h-5" />}
              title="No matching models found"
              description="Configure your existing ComfyUI folder or extra model folders in Settings, or fetch models from the Civitai Hub."
              action={
                <Button variant="primary" onClick={() => onOpenHub()}>
                  <CloudDownload className="w-4 h-4" />
                  Browse Civitai Hub
                </Button>
              }
            />
          ) : (
            <div className="space-y-4">
              <div className="grid gap-3 [grid-template-columns:repeat(auto-fill,minmax(240px,1fr))]">
                {visibleModels.map((m) => (
                  <VaultModelCard
                    key={m.id}
                    model={m}
                    allModels={models}
                    hardware={hardware}
                    resourceProfile={resourceProfile}
                    workflowNames={workflowNames}
                    canDelete={isManagedPath(m.filePath) || m.isIncomplete}
                    onContextMenu={(e) => handleModelContextMenu(e, m)}
                    onOpenPath={onOpenPath}
                    onOpenEditor={onOpenEditor}
                    onToggleFavorite={onToggleFavorite}
                    onRequestDelete={onRequestDelete}
                    onSwitchToQueue={onSwitchToQueue}
                    onUseModel={onUseModel}
                  />
                ))}
              </div>
              {filteredModels.length > visibleLimit && (
                <div className="flex justify-center pt-1">
                  <Button
                    size="sm"
                    variant="secondary"
                    onClick={() => setVisibleLimit((prev) => prev + 60)}
                  >
                    Load more ({filteredModels.length - visibleLimit} remaining)
                  </Button>
                </div>
              )}
            </div>
          )}
        </>
      ) : (
        <div className="space-y-4">
          {hardware && Object.keys(hardware.diskFreeGB).length > 0 && (
            <div className="p-3 rounded-xl bg-surface border border-border flex flex-wrap items-center gap-3 text-xs text-fg-muted">
              <HardDrive className="w-4 h-4 text-accent shrink-0" />
              <span>Available disk space before downloading:</span>
              {Object.entries(hardware.diskFreeGB).map(([drive, gb]) => (
                <Badge key={drive} tone="neutral" className="tabular-nums">
                  {drive} {gb.toFixed(1)} GB free
                </Badge>
              ))}
            </div>
          )}

          <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
            {catalog.map((item) => {
              const dl = downloads.find((d) => d.id === `model_${item.id}`);
              const alreadyInstalled = models.some(
                (m) =>
                  m.installed &&
                  (m.filePath.toLowerCase().endsWith(item.fileName.toLowerCase()) ||
                    m.name.toLowerCase() ===
                      item.fileName.replace(/\.[^.]+$/, "").toLowerCase())
              );

              const pct =
                dl && dl.totalBytes > 0
                  ? Math.min(100, Math.round((dl.downloadedBytes / dl.totalBytes) * 100))
                  : 0;

              return (
                <Card key={item.id} className="p-4 flex flex-col justify-between gap-4">
                  <div className="space-y-2.5">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="flex items-center gap-1.5">
                        <Badge tone="accent" className="capitalize">
                          {categoryLabel(item.category)}
                        </Badge>
                        {item.architecture !== "unknown" && (
                          <Badge tone={architectureBadgeTone(item.architecture)}>
                            {ARCHITECTURE_LABELS[item.architecture]}
                          </Badge>
                        )}
                      </div>
                      <span className="text-xs font-semibold text-fg tabular-nums">
                        {formatBytes(item.sizeBytes)}
                      </span>
                    </div>

                    <div>
                      <h3 className="text-base font-semibold text-fg">{item.name}</h3>
                      <p className="text-xs text-fg-muted mt-1">{item.description}</p>
                    </div>

                    <div className="p-3 rounded-xl bg-bg border border-border space-y-1 text-xs">
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-fg-subtle">Source</span>
                        <button
                          type="button"
                          onClick={() => void window.kirea.openExternalUrl(item.sourceUrl)}
                          className="inline-flex items-center gap-1 text-accent hover:underline cursor-pointer"
                        >
                          {item.sourceName}
                          <ExternalLink className="w-3 h-3" />
                        </button>
                      </div>
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-fg-subtle">License</span>
                        <button
                          type="button"
                          onClick={() => void window.kirea.openExternalUrl(item.licenseUrl)}
                          className="inline-flex items-center gap-1 text-fg hover:underline cursor-pointer"
                        >
                          {item.licenseName}
                          <ExternalLink className="w-3 h-3" />
                        </button>
                      </div>
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-fg-subtle">Target Folder</span>
                        <span className="text-fg font-mono text-[11px]">
                          models/{item.targetSubdir}/{item.fileName}
                        </span>
                      </div>
                    </div>

                    {dl && (
                      <div className="p-3 rounded-xl bg-surface-elevated border border-border space-y-2">
                        <div className="flex items-center justify-between text-xs">
                          <span className="font-semibold text-fg capitalize">
                            {dl.status === "verifying"
                              ? "Verifying SHA-256 checksum..."
                              : dl.status}
                          </span>
                          <span className="tabular-nums text-fg-muted">
                            {pct}% • {formatBytes(dl.downloadedBytes)} /{" "}
                            {formatBytes(dl.totalBytes)}
                          </span>
                        </div>
                        <div className="w-full h-1.5 bg-bg rounded-full overflow-hidden">
                          <div
                            className="h-full bg-accent transition-[width] duration-200 ease-out"
                            style={{ width: `${pct}%` }}
                          />
                        </div>
                        {dl.status === "downloading" && (
                          <div className="flex justify-between text-[11px] text-fg-subtle tabular-nums">
                            <span>{formatSpeed(dl.speedBytesPerSec)}</span>
                            <span>ETA {formatDurationSeconds(dl.etaSeconds)}</span>
                          </div>
                        )}
                        {dl.error && (
                          <p className="text-xs text-danger flex items-center gap-1.5">
                            <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
                            {dl.error}
                          </p>
                        )}
                      </div>
                    )}
                  </div>

                  <div className="flex items-center justify-between gap-2 pt-2 border-t border-border">
                    {alreadyInstalled ? (
                      <Badge tone="success">
                        <CheckCircle2 className="w-3.5 h-3.5" />
                        Installed Locally
                      </Badge>
                    ) : (
                      <span className="text-[11px] text-fg-subtle">
                        Explicit user download confirmation
                      </span>
                    )}

                    <div className="flex items-center gap-1.5">
                      {dl && dl.status === "downloading" && (
                        <>
                          <Button
                            size="sm"
                            variant="secondary"
                            onClick={() => void window.kirea.pauseDownload(dl.id)}
                          >
                            <Play className="w-3.5 h-3.5" />
                            Pause
                          </Button>
                          <Button
                            size="sm"
                            variant="danger"
                            onClick={() => void window.kirea.cancelDownload(dl.id)}
                          >
                            <X className="w-3.5 h-3.5" />
                          </Button>
                        </>
                      )}
                      {dl && (dl.status === "paused" || dl.status === "failed") && (
                        <>
                          <Button
                            size="sm"
                            variant="primary"
                            onClick={() => void window.kirea.resumeDownload(dl.id)}
                          >
                            <Play className="w-3.5 h-3.5" />
                            Resume
                          </Button>
                          <Button
                            size="sm"
                            variant="ghost"
                            onClick={() => void window.kirea.cancelDownload(dl.id)}
                          >
                            <X className="w-3.5 h-3.5" />
                          </Button>
                        </>
                      )}
                      {(!dl ||
                        dl.status === "cancelled" ||
                        (dl.status === "completed" && !alreadyInstalled)) && (
                        <Button
                          size="sm"
                          variant={alreadyInstalled ? "secondary" : "primary"}
                          onClick={() => onStartCatalogDownload(item)}
                        >
                          <Download className="w-3.5 h-3.5" />
                          {alreadyInstalled ? "Re-download" : "Download Model"}
                        </Button>
                      )}
                    </div>
                  </div>
                </Card>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
};

const VaultModelCard: React.FC<{
  model: ModelRecord;
  allModels: ModelRecord[];
  hardware: GpuStats | null;
  resourceProfile: ResourceProfile;
  workflowNames: Map<string, string>;
  canDelete: boolean;
  onContextMenu: (e: React.MouseEvent) => void;
  onOpenPath: (targetPath: string) => void;
  onOpenEditor: (model: ModelRecord) => void;
  onToggleFavorite: (model: ModelRecord) => void;
  onRequestDelete: (model: ModelRecord) => void;
  onSwitchToQueue?: () => void;
  onUseModel: (model: ModelRecord) => void;
}> = React.memo(({
  model: m,
  allModels,
  hardware,
  resourceProfile,
  workflowNames,
  canDelete,
  onContextMenu,
  onOpenPath,
  onOpenEditor,
  onToggleFavorite,
  onRequestDelete,
  onSwitchToQueue,
  onUseModel,
}) => {
  const info = getEffectiveModelInfo(m);
  const supported = isGenerationSupportedArchitecture(info.architecture);
  const isBaseModel = m.category === "checkpoint" || m.category === "diffusion_model";
  const canUse = canUseModelInCreate(m);
  const canAddLora = m.installed && supported && m.category === "lora";
  const deps = isBaseModel ? evaluateModelDependencies(info.architecture, allModels) : null;
  const hwFit = isBaseModel
    ? evaluateHardwareFit({
        sizeBytes: m.sizeBytes,
        architecture: info.architecture,
        models: allModels,
        hardware,
        resourceProfile,
      })
    : null;
  const loraCompatCount = isBaseModel
    ? countCompatibleLorasForModel(m, allModels)
    : m.category === "lora"
      ? countCompatibleBaseModelsForLora(m, allModels)
      : null;
  const preset = isBaseModel ? summarizeModelPreset(m) : null;
  const compatNames = m.compatibleWorkflows
    .map((id) => workflowNames.get(id) ?? id)
    .slice(0, 2);

  return (
    <Card
      variant="raised"
      className="atelier-card-vis p-2.5 flex flex-col gap-2"
      onContextMenu={onContextMenu}
    >
      <ModelPreview model={m} className="aspect-[4/5]" />

      <div className="space-y-1">
        <div className="flex flex-wrap items-center gap-1">
          <Badge tone="neutral" className="capitalize">
            {categoryLabel(m.category)}
          </Badge>
          <Badge tone={architectureBadgeTone(info.architecture)}>
            {ARCHITECTURE_LABELS[info.architecture]}
          </Badge>
          {deps && deps.splitPipeline && (
            <Badge tone={deps.ready ? "success" : "warning"}>
              {deps.ready ? "Ready" : "Needs deps"}
            </Badge>
          )}
          {m.metadata?.favorite && (
            <Badge tone="warning">
              <Star className="w-3 h-3 fill-current" />
            </Badge>
          )}
          {m.isDuplicate && <Badge tone="warning">Duplicate</Badge>}
          {m.isIncomplete && <Badge tone="danger">Incomplete</Badge>}
          {!supported && (
            <Badge tone="warning">
              <AlertTriangle className="w-3 h-3" />
              Label only
            </Badge>
          )}
        </div>

        <div>
          <h3 className="text-xs font-semibold text-fg truncate leading-snug" title={info.name}>
            {info.name}
          </h3>
          <p className="text-[11px] text-fg-subtle truncate" title={m.filePath}>
            {m.relativePath}
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-x-2.5 gap-y-0.5 font-mono text-[10px] text-fg-muted tabular-nums">
          <span>{m.sizeBytes > 0 ? formatBytes(m.sizeBytes) : "External API"}</span>
          {hwFit && hwFit.level !== "unknown" && (
            <span
              className={`inline-flex items-center gap-1 ${
                hwFit.tone === "success"
                  ? "text-success"
                  : hwFit.tone === "danger"
                    ? "text-danger"
                    : "text-warning"
              }`}
              title={hwFit.detail}
            >
              <Cpu className="w-3 h-3 shrink-0" />
              {hwFit.label}
            </span>
          )}
          {loraCompatCount && (
            <span className="text-fg-subtle">
              {isBaseModel
                ? `${loraCompatCount.total} LoRAs`
                : `${loraCompatCount.total} base${loraCompatCount.total === 1 ? "" : "s"}`}
            </span>
          )}
        </div>

        {preset && (
          <p className="text-[10px] font-mono text-fg-subtle truncate">
            Preset: {preset.label}
          </p>
        )}

        {deps && !deps.ready && (
          <p className="text-[10px] text-warning leading-snug line-clamp-2">{deps.summary}</p>
        )}

        {info.triggerWords.length > 0 && (
          <div className="flex flex-wrap gap-1">
            {info.triggerWords.slice(0, 2).map((word) => (
              <span
                key={word}
                className="px-1.5 py-0.5 rounded bg-well border border-border text-[10px] text-fg-muted truncate max-w-[140px]"
              >
                {word}
              </span>
            ))}
            {info.triggerWords.length > 2 && (
              <span className="text-[10px] text-fg-subtle">
                +{info.triggerWords.length - 2}
              </span>
            )}
          </div>
        )}

        {compatNames.length > 0 && (
          <div className="flex flex-wrap gap-1">
            {compatNames.slice(0, 1).map((name) => (
              <Badge key={name} tone="neutral">
                <CheckCircle2 className="w-2.5 h-2.5 text-success" />
                {name}
              </Badge>
            ))}
          </div>
        )}
      </div>

      <div className="flex items-center justify-between gap-2 mt-auto pt-2 border-t border-border/70">
        <div className="flex items-center gap-0.5">
          {!m.filePath.startsWith("comfy-api://") && (
            <Button
              size="sm"
              variant="ghost"
              title="Open containing folder"
              onClick={() => onOpenPath(m.sourceRoot)}
            >
              <FolderOpen className="w-3.5 h-3.5" />
            </Button>
          )}
          <Button
            size="sm"
            variant="ghost"
            title="Edit metadata, preview & trigger words"
            onClick={() => onOpenEditor(m)}
          >
            <Pencil className="w-3.5 h-3.5" />
          </Button>
          <Button
            size="sm"
            variant="ghost"
            title={m.metadata?.favorite ? "Remove from favorites" : "Add to favorites"}
            onClick={() => onToggleFavorite(m)}
          >
            <Star
              className={`w-3.5 h-3.5 ${m.metadata?.favorite ? "fill-warning text-warning" : ""}`}
            />
          </Button>
          {canDelete && (
            <Button
              size="sm"
              variant="ghost"
              title="Delete app-managed model"
              onClick={() => onRequestDelete(m)}
            >
              <Trash2 className="w-3.5 h-3.5 text-fg-muted hover:text-danger" />
            </Button>
          )}
        </div>

        {m.isIncomplete ? (
          <Button
            size="sm"
            variant="secondary"
            onClick={() => onSwitchToQueue?.()}
            title="View and resume this download in the Downloads Queue"
          >
            <CloudDownload className="w-3.5 h-3.5 text-accent-hover" />
            Resume
          </Button>
        ) : canAddLora ? (
          <Button size="sm" variant="primary" onClick={() => onUseModel(m)}>
            <Plus className="w-3.5 h-3.5" />
            Add LoRA
          </Button>
        ) : canUse ? (
          <Button size="sm" variant="primary" onClick={() => onUseModel(m)}>
            <Sparkles className="w-3.5 h-3.5" />
            Use Model
          </Button>
        ) : null}
      </div>
    </Card>
  );
});
