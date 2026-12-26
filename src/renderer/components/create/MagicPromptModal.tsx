import React, { useMemo, useState } from "react";
import {
  AlertTriangle,
  Check,
  Copy,
  Cpu,
  Plus,
  RefreshCw,
  Sparkles,
  Trash2,
  Wand2,
  Wrench,
} from "lucide-react";
import { Badge, Button, Modal } from "../ui/Primitives";
import {
  analyzePromptIntelligence,
  appendUniquePromptTags,
  type ExpansionDirection,
  type LoraContext,
  type TagEngineContext,
} from "../../../shared/tag-intelligence";
import { VERIFIED_TAG_VOCABULARY } from "../../../shared/tag-vocabulary";
import {
  downloadTagModelPack,
  getTagIntelligenceStatus,
  getTagModelCatalog,
  releaseTagIntelligenceLlm,
  runAiSuggestTags,
  type AiSuggestResponse,
  type TagIntelligenceStatus,
  type TagModelPackInfo,
} from "../../api/tag-intelligence-client";
import type { ModelArchitecture } from "../../../shared/types";

interface MagicPromptModalProps {
  open: boolean;
  onClose: () => void;
  currentPrompt: string;
  architecture: ModelArchitecture | "unknown";
  modelPath?: string;
  modelName?: string;
  loras?: LoraContext[];
  historyPrompts?: string[];
  onApply: (newPrompt: string) => void;
  onAppend: (appendedPrompt: string) => void;
  onToast?: (msg: string) => void;
}

const DIRECTION_ORDER: ExpansionDirection[] = [
  "balanced",
  "atmospheric",
  "cinematic",
  "creative_twist",
];

export const MagicPromptModal: React.FC<MagicPromptModalProps> = ({
  open,
  onClose,
  currentPrompt,
  architecture,
  modelPath,
  modelName,
  loras,
  historyPrompts,
  onApply,
  onAppend,
  onToast,
}) => {
  const [variationIndex, setVariationIndex] = useState(0);
  const [activeDirection, setActiveDirection] = useState<ExpansionDirection>("balanced");
  const [workingPrompt, setWorkingPrompt] = useState(currentPrompt);
  const [editedPrompt, setEditedPrompt] = useState("");
  const [copied, setCopied] = useState(false);
  const [aiStatus, setAiStatus] = useState<TagIntelligenceStatus | null>(null);
  const [aiModels, setAiModels] = useState<TagModelPackInfo[]>([]);
  const [aiDownloading, setAiDownloading] = useState<string | null>(null);
  const [aiResponse, setAiResponse] = useState<AiSuggestResponse | null>(null);
  const [aiRunning, setAiRunning] = useState(false);
  const [aiError, setAiError] = useState<string | null>(null);

  const engineContext: TagEngineContext = useMemo(
    () => ({
      architecture,
      modelPath,
      modelName,
      loras,
      historyPrompts,
      variationIndex,
    }),
    [architecture, modelPath, modelName, loras, historyPrompts, variationIndex]
  );

  const report = useMemo(
    () => analyzePromptIntelligence(workingPrompt, engineContext),
    [workingPrompt, engineContext]
  );

  const activeExpansion = useMemo(() => {
    return (
      report.expansions.find((e) => e.direction === activeDirection) ??
      report.expansions[0]
    );
  }, [report.expansions, activeDirection]);

  // Reset when modal opens with a new prompt
  React.useEffect(() => {
    if (open) {
      setWorkingPrompt(currentPrompt);
      setVariationIndex(0);
      setActiveDirection("balanced");
      setCopied(false);
      setAiResponse(null);
      setAiError(null);
      void getTagIntelligenceStatus().then((status) => {
        if (status) setAiStatus(status);
      });
      void getTagModelCatalog().then((packs) => {
        setAiModels(packs);
      });
    }
  }, [open, currentPrompt]);

  const handleDownloadPack = async (packId: string) => {
    setAiDownloading(packId);
    setAiError(null);
    try {
      const status = await downloadTagModelPack(packId);
      if (status) setAiStatus(status);
      const packs = await getTagModelCatalog();
      setAiModels(packs);
      onToast?.(`Downloaded ${packId} (Apache-2.0, SHA-256 verified).`);
    } catch (err) {
      setAiError(err instanceof Error ? err.message : String(err));
    } finally {
      setAiDownloading(null);
    }
  };

  const handleRunLocalAi = async () => {
    if (!workingPrompt.trim()) return;
    setAiRunning(true);
    setAiError(null);
    try {
      // Pass the FULL architecture-compatible vocabulary (never sliced to character-heavy head)
      const supportsBooru = report.checkpoint.supportsDanbooruTags;
      const candidateTags = VERIFIED_TAG_VOCABULARY.filter((e) =>
        supportsBooru ? true : e.syntax !== "booru"
      ).map((e) => e.tag);
      const res = await runAiSuggestTags({
        prompt: workingPrompt,
        architecture,
        checkpointName: report.checkpoint.presetName,
        loraTriggers: report.checkpoint.triggerWords,
        direction: activeDirection,
        variationIndex,
        candidateTags,
        maxTokens: 48,
      });
      if (!res) {
        setAiError("Embedded AI runtime is only available inside the KIREA desktop app.");
      } else {
        setAiResponse(res);
        if (res.creativeExpansion) {
          const base = workingPrompt.trim();
          setEditedPrompt(base ? `${base}, ${res.creativeExpansion}` : res.creativeExpansion);
        }
        const status = await getTagIntelligenceStatus();
        if (status) setAiStatus(status);
        onToast?.(
          res.modelName
            ? `Local CPU AI (${res.modelName}) generated ${res.llmTags.length} tags in ${Math.round(res.llmLatencyMs)} ms (0 MB VRAM).`
            : `Semantic retrieval found ${res.semanticHits.length} contextual tags.`
        );
      }
    } catch (err) {
      setAiError(err instanceof Error ? err.message : String(err));
    } finally {
      setAiRunning(false);
    }
  };

  const handleReleaseAiMemory = async () => {
    const status = await releaseTagIntelligenceLlm(true);
    if (status) setAiStatus(status);
    onToast?.("Released local AI model memory (0 MB RAM/VRAM).");
  };

  // Sync editable output whenever active direction or variation updates
  React.useEffect(() => {
    if (activeExpansion) {
      setEditedPrompt(activeExpansion.prompt);
    } else {
      setEditedPrompt(workingPrompt);
    }
  }, [activeExpansion, workingPrompt]);

  const handleCopy = async () => {
    await navigator.clipboard.writeText(editedPrompt);
    setCopied(true);
    setTimeout(() => setCopied(false), 2000);
    onToast?.("Copied enhanced prompt to clipboard.");
  };

  const handleFreshAngles = () => {
    setVariationIndex((prev) => prev + 1);
    onToast?.("Generated fresh creative angles.");
  };

  const handleToggleTag = (tag: string) => {
    const tokens = editedPrompt
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    const lowerTag = tag.toLowerCase();
    const exists = tokens.some((t) => t.toLowerCase() === lowerTag);
    const next = exists
      ? tokens.filter((t) => t.toLowerCase() !== lowerTag)
      : [...tokens, tag];
    setEditedPrompt(next.join(", "));
  };

  const handleApplyReplace = () => {
    onApply(editedPrompt);
    onClose();
    onToast?.("Applied enhanced prompt.");
  };

  const handleApplyAppend = () => {
    const combined = appendUniquePromptTags(currentPrompt, editedPrompt);
    const changed = combined.trim() !== currentPrompt.trim();
    onAppend(combined);
    onClose();
    onToast?.(
      changed
        ? "Appended new unique tags to existing prompt."
        : "No new tags to append — existing prompt already contains them."
    );
  };

  const editedTokenSet = useMemo(
    () =>
      new Set(
        editedPrompt
          .split(",")
          .map((s) => s.trim().toLowerCase())
          .filter(Boolean)
      ),
    [editedPrompt]
  );

  return (
    <Modal
      open={open}
      onClose={onClose}
      title="KIREA Tag Intelligence Engine"
      maxWidthClass="max-w-3xl"
    >
      <div className="space-y-4">
        {/* Checkpoint & Engine Telemetry Banner */}
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-border bg-surface-subtle p-3">
          <div className="flex items-center gap-2.5 min-w-0">
            <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-accent-soft text-accent">
              <Sparkles className="h-4 w-4" />
            </span>
            <div className="min-w-0">
              <p className="text-xs font-semibold text-fg truncate">
                {report.checkpoint.presetName}
                {report.checkpoint.presetName.toLowerCase() !==
                  report.checkpoint.architecture.toLowerCase() && (
                  <span className="uppercase text-accent font-mono text-[10px] ml-1">
                    {report.checkpoint.architecture}
                  </span>
                )}
              </p>
              <p className="text-[11px] text-fg-subtle truncate">
                Local semantic ontology · 0 MB VRAM · {report.latencyMs.toFixed(2)} ms · Quality {report.qualityScore}/100 · Diversity {report.diversityScore}%
              </p>
            </div>
          </div>
          <div className="flex items-center gap-1.5">
            {aiStatus?.mode === "llm_loaded" && (
              <Button
                size="sm"
                variant="ghost"
                onClick={() => void handleReleaseAiMemory()}
                title="Unload local CPU AI model from RAM immediately"
              >
                <Trash2 className="h-3.5 w-3.5" />
                Release RAM
              </Button>
            )}
            <Button
              size="sm"
              variant="secondary"
              loading={aiRunning}
              disabled={!workingPrompt.trim()}
              onClick={() => void handleRunLocalAi()}
              title="Run embedded local CPU AI + MiniLM semantic retrieval (0 MB VRAM, loads on demand)"
            >
              <Cpu className="h-3.5 w-3.5" />
              AI Enhance (CPU)
            </Button>
            <Button size="sm" variant="ghost" onClick={handleFreshAngles} title="Cycle to fresh creative directions">
              <RefreshCw className="h-3.5 w-3.5" />
              Fresh angles
            </Button>
          </div>
        </div>

        {/* Local Embedded AI Result / Telemetry Panel */}
        {(aiResponse || aiError) && (
          <div className="rounded-xl border border-accent/30 bg-accent-soft/20 p-2.5 space-y-2">
            {aiError ? (
              <p className="text-[11px] text-danger">{aiError}</p>
            ) : aiResponse ? (
              <>
                <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
                  <span className="font-semibold text-fg flex items-center gap-1.5">
                    <Cpu className="h-3.5 w-3.5 text-accent" />
                    {aiResponse.modelName
                      ? `Embedded CPU AI · ${aiResponse.modelName}`
                      : "Embedded MiniLM Semantic Retrieval"}
                  </span>
                  <span className="font-mono text-[10px] text-fg-subtle">
                    embed {aiResponse.embedLatencyMs.toFixed(0)}ms{aiResponse.cacheHit ? " (cached)" : ""} · llm {aiResponse.llmLatencyMs.toFixed(0)}ms · {aiResponse.tokensPerSec.toFixed(1)} tok/s · {aiResponse.vramMb} MB VRAM · RSS {aiResponse.processRssMb} MB
                  </span>
                </div>
                {aiResponse.semanticHits.length > 0 && (
                  <div className="flex flex-wrap items-center gap-1 text-[10px] text-fg-subtle">
                    <span className="font-mono uppercase tracking-wider mr-1">Semantic:</span>
                    {aiResponse.semanticHits.slice(0, 6).map((hit) => (
                      <button
                        key={`sem-${hit.tag}`}
                        type="button"
                        onClick={() => handleToggleTag(hit.tag)}
                        className="rounded border border-border/70 bg-bg/60 px-1.5 py-0.2 hover:border-accent/60 hover:text-fg cursor-pointer"
                        title={`Cosine similarity ${hit.similarity.toFixed(2)}`}
                      >
                        {hit.tag} <span className="opacity-60">{hit.similarity.toFixed(2)}</span>
                      </button>
                    ))}
                  </div>
                )}
                {aiResponse.llmTags.length > 0 && (
                  <div className="flex flex-wrap gap-1.5">
                    {aiResponse.llmTags.map((tag) => {
                      const included = editedTokenSet.has(tag.toLowerCase());
                      return (
                        <button
                          key={`ai-${tag}`}
                          type="button"
                          onClick={() => handleToggleTag(tag)}
                          className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[11px] transition-colors cursor-pointer ${
                            included
                              ? "border-accent bg-accent-soft text-accent font-medium"
                              : "border-border bg-surface text-fg-muted hover:border-accent/60 hover:text-fg"
                          }`}
                        >
                          <span>{included ? "✓" : "+"}</span>
                          <span>{tag}</span>
                        </button>
                      );
                    })}
                  </div>
                )}
              </>
            ) : null}
          </div>
        )}

        {/* First-Run Local Model Download Panel (only shown if models are missing) */}
        {aiModels.length > 0 && aiModels.some((p) => p.defaultPack && !p.installed) && (
          <div className="rounded-xl border border-border bg-surface-subtle p-2.5 space-y-2">
            <div className="text-[11px] font-semibold text-fg">
              Optional Local CPU AI Packs (Apache-2.0 · SHA-256 verified · 0 MB VRAM)
            </div>
            <div className="flex flex-wrap gap-2">
              {aiModels
                .filter((p) => !p.installed)
                .map((pack) => (
                  <Button
                    key={pack.id}
                    size="sm"
                    variant="secondary"
                    loading={aiDownloading === pack.id}
                    disabled={aiDownloading !== null}
                    onClick={() => void handleDownloadPack(pack.id)}
                  >
                    Download {pack.name} ({Math.round(pack.totalBytes / 1_048_576)} MB)
                  </Button>
                ))}
            </div>
          </div>
        )}

        {/* Turbo / Missing LoRA Trigger Context Badges */}
        {(report.checkpoint.isTurbo || report.checkpoint.missingTriggers.length > 0) && (
          <div className="flex flex-wrap items-center gap-2">
            {report.checkpoint.isTurbo && (
              <Badge tone="warning" className="text-[11px]">
                Turbo checkpoint{report.checkpoint.recommendedCfg ? ` · Recommended CFG ${report.checkpoint.recommendedCfg}` : ""}
              </Badge>
            )}
            {report.checkpoint.missingTriggers.length > 0 && (
              <Badge tone="danger" className="text-[11px]">
                Missing LoRA trigger: {report.checkpoint.missingTriggers.join(", ")}
              </Badge>
            )}
          </div>
        )}

        {/* Contradiction & Quality Alerts with One-Click Fixes */}
        {report.contradictions.length > 0 && (
          <div className="space-y-1.5 rounded-xl border border-warning/40 bg-warning-soft/30 p-2.5">
            <div className="text-[11px] font-semibold text-warning flex items-center gap-1.5">
              <AlertTriangle className="h-3.5 w-3.5" />
              Detected {report.contradictions.length} prompt issue{report.contradictions.length > 1 ? "s" : ""}
            </div>
            <div className="space-y-1">
              {report.contradictions.map((finding) => (
                <div
                  key={finding.id}
                  className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-bg/60 px-2.5 py-1.5 text-[11px]"
                >
                  <div className="min-w-0">
                    <span className="font-semibold text-fg">{finding.label}:</span>{" "}
                    <span className="text-fg-muted">{finding.explanation}</span>
                  </div>
                  {finding.applyFix && finding.fixLabel && (
                    <Button
                      size="sm"
                      variant="secondary"
                      onClick={() => {
                        const fixed = finding.applyFix?.(workingPrompt);
                        if (typeof fixed === "string") {
                          setWorkingPrompt(fixed);
                          onToast?.(`Fixed: ${finding.fixLabel}`);
                        }
                      }}
                    >
                      <Wrench className="h-3 w-3" />
                      {finding.fixLabel}
                    </Button>
                  )}
                </div>
              ))}
            </div>
          </div>
        )}

        {/* 4 Distinct Creative Expansion Tabs */}
        {report.expansions.length > 0 && (
          <div>
          <div className="mb-1.5 flex items-center justify-between">
            <span className="text-xs font-medium text-fg">
              Choose a creative direction (Variation #{variationIndex + 1})
            </span>
            {report.detectedClusters.length > 0 && (
              <span className="text-[10px] text-fg-subtle font-mono">
                Clusters: {report.detectedClusters.join(" · ")}
              </span>
            )}
          </div>
          <div className="grid grid-cols-2 sm:grid-cols-4 gap-1.5">
            {DIRECTION_ORDER.map((dir) => {
              const exp = report.expansions.find((e) => e.direction === dir);
              if (!exp) return null;
              const selected = activeExpansion?.direction === dir;
              return (
                <button
                  key={dir}
                  type="button"
                  onClick={() => setActiveDirection(dir)}
                  className={`rounded-lg border px-2.5 py-2 text-left transition-colors cursor-pointer ${
                    selected
                      ? "border-accent bg-accent-soft text-fg"
                      : "border-border bg-surface-subtle text-fg-muted hover:border-border-strong hover:text-fg"
                  }`}
                >
                  <div className="text-[11px] font-semibold leading-tight">{exp.title}</div>
                  <div className="mt-0.5 text-[10px] text-fg-subtle line-clamp-2 leading-snug">
                    {exp.summary}
                  </div>
                </button>
              );
            })}
          </div>
          </div>
        )}

        {/* Toggleable Verified Contextual Tag Suggestions */}
        {report.contextualSuggestions.length > 0 && (
          <div>
            <div className="flex items-center justify-between mb-1.5">
              <label className="text-xs font-medium text-fg">
                Verified Contextual Tags ({report.contextualSuggestions.length})
              </label>
              <span className="text-[11px] text-fg-subtle">Click pill to add or remove</span>
            </div>
            <div className="flex flex-wrap gap-1.5 max-h-28 overflow-y-auto p-1.5 rounded-lg border border-border/70 bg-bg/40">
              {report.contextualSuggestions.slice(0, 14).map((s) => {
                const included = editedTokenSet.has(s.tag.toLowerCase());
                return (
                  <button
                    key={s.tag}
                    type="button"
                    onClick={() => handleToggleTag(s.tag)}
                    title={s.reasonLabel}
                    className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[11px] transition-colors cursor-pointer ${
                      included
                        ? "border-accent bg-accent-soft text-accent font-medium"
                        : "border-border bg-surface-subtle text-fg-muted hover:border-border-strong hover:text-fg"
                    }`}
                  >
                    <span>{included ? "✓" : "+"}</span>
                    <span>{s.tag}</span>
                  </button>
                );
              })}
            </div>
          </div>
        )}

        {/* Editable Enhanced Output */}
        <div>
          <div className="flex items-center justify-between mb-1">
            <label className="text-xs font-medium text-fg flex items-center gap-1.5">
              <span>Enhanced Prompt:</span>
              <span className="text-[10px] text-accent font-semibold px-1.5 py-0.2 rounded bg-accent-soft">
                Ready to render
              </span>
            </label>
            <button
              type="button"
              onClick={handleCopy}
              className="inline-flex items-center gap-1 text-[11px] text-fg-subtle hover:text-fg transition-colors cursor-pointer"
            >
              {copied ? <Check className="h-3 w-3 text-success" /> : <Copy className="h-3 w-3" />}
              {copied ? "Copied" : "Copy text"}
            </button>
          </div>
          <textarea
            rows={4}
            value={editedPrompt}
            onChange={(e) => setEditedPrompt(e.target.value)}
            className="w-full rounded-xl border border-border bg-surface px-3 py-2 text-xs text-fg leading-relaxed focus:border-accent focus:outline-none"
            placeholder="Enhanced prompt tags will appear here..."
          />
        </div>

        {/* Footer Actions */}
        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border pt-3">
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>

          <div className="flex items-center gap-2">
            <Button
              variant="secondary"
              onClick={handleApplyAppend}
              disabled={!editedPrompt.trim()}
              title="Append enhanced tags to the end of your existing text"
            >
              <Plus className="h-3.5 w-3.5" />
              Append Tags
            </Button>
            <Button
              variant="accent"
              onClick={handleApplyReplace}
              disabled={!editedPrompt.trim()}
              title="Replace prompt with this enhanced version"
            >
              <Wand2 className="h-3.5 w-3.5" />
              Replace Prompt
            </Button>
          </div>
        </div>
      </div>
    </Modal>
  );
};
