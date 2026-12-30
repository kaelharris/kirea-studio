import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertCircle,
  AlertTriangle,
  BookmarkPlus,
  ChevronDown,
  ChevronUp,
  Eraser,
  Sparkles,
  Square,
  Wand2,
  Wrench,
} from "lucide-react";
import {
  Button,
  useContextMenu,
  type ContextMenuItem,
} from "../ui/Primitives";
import { PROMPT_SNIPPETS } from "../../../shared/presets";
import {
  appendUniquePromptTags,
  detectContradictions,
  suggestTags,
  type LoraContext,
  type TagEngineContext,
  type TagSuggestion,
} from "../../../shared/tag-intelligence";
import { MagicPromptModal } from "./MagicPromptModal";
import type { ModelArchitecture, ValidationIssue } from "../../../shared/types";

export interface CompactPromptComposerProps {
  prompt: string;
  negativePrompt: string;
  onPromptChange: (newPrompt: string) => void;
  onNegativePromptChange: (newNegative: string) => void;
  onGenerate: () => void;
  onCancel?: () => void;
  submitting: boolean;
  blockingErrors: ValidationIssue[];
  warnings: ValidationIssue[];
  architecture?: ModelArchitecture | "unknown";
  modelPath?: string;
  modelName?: string;
  loras?: LoraContext[];
  historyPrompts?: string[];
  onSavePrompt?: () => void;
  onToast: (msg: string) => void;
  isEngineOnline?: boolean;
  activeJob?: boolean;
  docked?: boolean;
}

function getActiveTokenAtCaret(
  value: string,
  caret: number
): { start: number; end: number; token: string } {
  const safeCaret = Math.max(0, Math.min(value.length, caret));
  let start = safeCaret;
  while (start > 0 && value[start - 1] !== "," && value[start - 1] !== "\n" && value[start - 1] !== ";") {
    start -= 1;
  }
  let end = safeCaret;
  while (end < value.length && value[end] !== "," && value[end] !== "\n" && value[end] !== ";") {
    end += 1;
  }
  const rawSegment = value.slice(start, end);
  return { start, end, token: rawSegment.trim() };
}

export const CompactPromptComposer: React.FC<CompactPromptComposerProps> = ({
  prompt,
  negativePrompt,
  onPromptChange,
  onNegativePromptChange,
  onGenerate,
  onCancel,
  submitting,
  blockingErrors,
  warnings,
  architecture = "illustrious",
  modelPath,
  modelName,
  loras,
  historyPrompts,
  onSavePrompt,
  onToast,
  isEngineOnline = true,
  activeJob = false,
  docked = false,
}) => {
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const [isFocused, setIsFocused] = useState(false);
  const [isHovered, setIsHovered] = useState(false);
  const [showNegative, setShowNegative] = useState(false);
  const [magicModalOpen, setMagicModalOpen] = useState(false);
  const [caretPos, setCaretPos] = useState(prompt.length);
  const [acDismissed, setAcDismissed] = useState(false);
  const [acIndex, setAcIndex] = useState(0);

  const engineContext: TagEngineContext = useMemo(
    () => ({
      architecture,
      modelPath,
      modelName,
      loras,
      historyPrompts,
    }),
    [architecture, modelPath, modelName, loras, historyPrompts]
  );

  const activeSegment = useMemo(
    () => getActiveTokenAtCaret(prompt, caretPos),
    [prompt, caretPos]
  );

  const suggestions: TagSuggestion[] = useMemo(() => {
    if (!isFocused || acDismissed) return [];
    const q = activeSegment.token;
    if (q.length < 2) return [];
    return suggestTags(q, prompt, engineContext, 7);
  }, [isFocused, acDismissed, activeSegment.token, prompt, engineContext]);

  const contradictions = useMemo(
    () => (prompt.trim() ? detectContradictions(prompt, engineContext) : []),
    [prompt, engineContext]
  );

  useEffect(() => {
    setAcIndex(0);
  }, [activeSegment.token, suggestions.length]);

  const negativeTagCount = negativePrompt
    .split(/[,;\n]+/)
    .map((s) => s.trim())
    .filter(Boolean).length;

  // Content-aware expansion state:
  // Expanded if user is interacting (focus or hover) OR prompt has multiple lines / length > 70
  const isMultiLine = prompt.includes("\n") || prompt.length > 70;
  const isExpanded = isFocused || isHovered || isMultiLine;

  // Auto-resize textarea height to content with smooth transition
  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    if (!isExpanded && !isMultiLine) {
      el.style.height = "76px";
      return;
    }
    el.style.height = "auto";
    const nextHeight = Math.min(220, Math.max(96, el.scrollHeight));
    el.style.height = `${nextHeight}px`;
  }, [prompt, isExpanded, isMultiLine]);

  const acceptSuggestion = (suggestion: TagSuggestion) => {
    const before = prompt.slice(0, activeSegment.start);
    const after = prompt.slice(activeSegment.end);
    const leadingSpace = before.endsWith(",") ? " " : "";
    const replacement = `${leadingSpace}${suggestion.tag}`;
    const suffix = after.trimStart().startsWith(",") ? "" : ", ";
    const nextPrompt = `${before}${replacement}${suffix}${after.trimStart()}`;
    onPromptChange(nextPrompt);
    setAcDismissed(true);
    const nextCaret = before.length + replacement.length + suffix.length;
    requestAnimationFrame(() => {
      if (textareaRef.current) {
        textareaRef.current.focus();
        textareaRef.current.setSelectionRange(nextCaret, nextCaret);
        setCaretPos(nextCaret);
      }
    });
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
      e.preventDefault();
      setAcDismissed(true);
      if (!submitting && blockingErrors.length === 0) {
        onGenerate();
      }
      return;
    }

    if (suggestions.length > 0 && !acDismissed) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setAcIndex((prev) => (prev + 1) % suggestions.length);
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setAcIndex((prev) => (prev - 1 + suggestions.length) % suggestions.length);
        return;
      }
      if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) {
        const picked = suggestions[acIndex];
        if (picked) {
          e.preventDefault();
          acceptSuggestion(picked);
          return;
        }
      }
      if (e.key === "Escape") {
        e.preventDefault();
        setAcDismissed(true);
        return;
      }
    }
  };

  const handleApplySnippet = (snippetText: string) => {
    const updated = appendUniquePromptTags(prompt, snippetText);
    onPromptChange(updated);
    textareaRef.current?.focus();
  };

  const primaryAlert = contradictions[0];

  const { showContextMenu } = useContextMenu();

  const handlePromptContextMenu = (e: React.MouseEvent<HTMLTextAreaElement>) => {
    e.preventDefault();
    e.stopPropagation();

    const textarea = textareaRef.current;
    const selectedText = textarea
      ? textarea.value.substring(textarea.selectionStart, textarea.selectionEnd)
      : "";
    const hasSelection = selectedText.length > 0;

    const items: ContextMenuItem[] = [
      {
        id: "prompt-undo",
        label: "Undo",
        shortcut: "Ctrl+Z",
        onClick: () => {
          textarea?.focus();
          document.execCommand("undo");
        },
      },
      {
        id: "prompt-redo",
        label: "Redo",
        shortcut: "Ctrl+Y",
        onClick: () => {
          textarea?.focus();
          document.execCommand("redo");
        },
        separator: true,
      },
      {
        id: "prompt-cut",
        label: "Cut",
        shortcut: "Ctrl+X",
        disabled: !hasSelection,
        disabledReason: "No text selected to cut",
        onClick: () => {
          if (!textarea) return;
          const start = textarea.selectionStart;
          const end = textarea.selectionEnd;
          void navigator.clipboard.writeText(selectedText).catch(() => {});
          const nextVal =
            textarea.value.substring(0, start) + textarea.value.substring(end);
          onPromptChange(nextVal);
        },
      },
      {
        id: "prompt-copy",
        label: hasSelection ? "Copy Selection" : "Copy Entire Prompt",
        shortcut: "Ctrl+C",
        disabled: !prompt,
        disabledReason: "Prompt is empty",
        onClick: () => {
          const textToCopy = hasSelection ? selectedText : prompt;
          void navigator.clipboard.writeText(textToCopy).catch(() => {});
          onToast("Copied to clipboard.");
        },
      },
      {
        id: "prompt-paste",
        label: "Paste",
        shortcut: "Ctrl+V",
        onClick: () => {
          void navigator.clipboard
            .readText()
            .then((clipText) => {
              if (!clipText || !textarea) return;
              const start = textarea.selectionStart;
              const end = textarea.selectionEnd;
              const nextVal =
                textarea.value.substring(0, start) +
                clipText +
                textarea.value.substring(end);
              onPromptChange(nextVal);
            })
            .catch(() => {});
        },
      },
      {
        id: "prompt-select-all",
        label: "Select All",
        shortcut: "Ctrl+A",
        onClick: () => {
          textarea?.select();
        },
        separator: true,
      },
      {
        id: "prompt-magic",
        label: "Tag Intelligence / Magic Prompt...",
        icon: <Wand2 className="w-3.5 h-3.5 text-accent" />,
        onClick: () => setMagicModalOpen(true),
      },
      {
        id: "prompt-snippets",
        label: "Append Snippet",
        icon: <Sparkles className="w-3.5 h-3.5 text-creative" />,
        children: PROMPT_SNIPPETS.map((snip, idx) => ({
          id: `snippet-${idx}`,
          label: snip.label,
          onClick: () => handleApplySnippet(snip.text),
        })),
        separator: Boolean(onSavePrompt),
      },
    ];

    if (onSavePrompt) {
      items.push({
        id: "prompt-save",
        label: "Save Prompt to Library",
        icon: <BookmarkPlus className="w-3.5 h-3.5" />,
        disabled: !prompt.trim(),
        disabledReason: "Prompt is empty",
        onClick: onSavePrompt,
        separator: true,
      });
    }

    items.push({
      id: "prompt-clear",
      label: "Clear Prompt",
      icon: <Eraser className="w-3.5 h-3.5" />,
      disabled: !prompt,
      disabledReason: "Prompt is empty",
      destructive: true,
      onClick: () => onPromptChange(""),
    });

    showContextMenu({
      x: e.clientX,
      y: e.clientY,
      title: "Prompt Composer",
      items,
    });
  };

  const handleNegativePromptContextMenu = (
    e: React.MouseEvent<HTMLTextAreaElement>
  ) => {
    e.preventDefault();
    e.stopPropagation();

    const target = e.currentTarget;
    const selectedText = target.value.substring(
      target.selectionStart,
      target.selectionEnd
    );
    const hasSelection = selectedText.length > 0;

    const items: ContextMenuItem[] = [
      {
        id: "neg-cut",
        label: "Cut",
        shortcut: "Ctrl+X",
        disabled: !hasSelection,
        disabledReason: "No text selected",
        onClick: () => {
          const start = target.selectionStart;
          const end = target.selectionEnd;
          void navigator.clipboard.writeText(selectedText).catch(() => {});
          const nextVal =
            target.value.substring(0, start) + target.value.substring(end);
          onNegativePromptChange(nextVal);
        },
      },
      {
        id: "neg-copy",
        label: hasSelection ? "Copy Selection" : "Copy Entire Negative Prompt",
        shortcut: "Ctrl+C",
        disabled: !negativePrompt,
        disabledReason: "Negative prompt is empty",
        onClick: () => {
          const textToCopy = hasSelection ? selectedText : negativePrompt;
          void navigator.clipboard.writeText(textToCopy).catch(() => {});
          onToast("Copied to clipboard.");
        },
      },
      {
        id: "neg-paste",
        label: "Paste",
        shortcut: "Ctrl+V",
        onClick: () => {
          void navigator.clipboard
            .readText()
            .then((clipText) => {
              if (!clipText) return;
              const start = target.selectionStart;
              const end = target.selectionEnd;
              const nextVal =
                target.value.substring(0, start) +
                clipText +
                target.value.substring(end);
              onNegativePromptChange(nextVal);
            })
            .catch(() => {});
        },
      },
      {
        id: "neg-select-all",
        label: "Select All",
        shortcut: "Ctrl+A",
        onClick: () => target.select(),
        separator: true,
      },
      {
        id: "neg-clear",
        label: "Clear Negative Prompt",
        icon: <Eraser className="w-3.5 h-3.5" />,
        disabled: !negativePrompt,
        disabledReason: "Negative prompt is empty",
        destructive: true,
        onClick: () => onNegativePromptChange(""),
      },
    ];

    showContextMenu({
      x: e.clientX,
      y: e.clientY,
      title: "Negative Prompt",
      items,
    });
  };

  return (
    <div
      onMouseEnter={() => setIsHovered(true)}
      onMouseLeave={() => setIsHovered(false)}
      className={`space-y-2 p-3 transition-all duration-200 focus-within:border-accent/80 ${
        docked
          ? "bg-transparent"
          : "order-2 shrink-0 rounded-xl border border-border bg-surface-elevated shadow-[var(--shadow-float)]"
      }`}
    >
      {/* Top Composer Bar: Architecture indicator, Magic Prompt, Snippets & Actions */}
      <div className="flex flex-wrap items-center justify-between gap-1.5 text-xs">
        <div className="flex flex-wrap items-center gap-1.5">
          <span className="font-mono text-[10px] font-semibold uppercase tracking-[0.12em] text-label">
            Prompt
          </span>

          {/* Tag Intelligence / Magic Danbooru Enhancer Trigger */}
          <button
            type="button"
            onClick={() => setMagicModalOpen(true)}
            className="inline-flex items-center gap-1 rounded-md border border-accent/40 bg-accent-soft/40 px-2 py-0.5 font-medium text-accent hover:bg-accent-soft hover:border-accent transition-colors cursor-pointer text-[11px]"
            title="Open Tag Intelligence Engine — checkpoint-aware expansion, contradiction fixes & 4 creative angles"
          >
            <Sparkles className="h-3 w-3 animate-pulse" />
            <span>Magic Danbooru</span>
          </button>

          {/* Quick Snippets (visible when expanded or prompt has content) */}
          {isExpanded &&
            PROMPT_SNIPPETS.slice(0, 3).map((snippet) => (
              <button
                key={snippet.label}
                type="button"
                onClick={() => handleApplySnippet(snippet.text)}
                className="hidden sm:inline-flex items-center rounded-md border border-border bg-surface-subtle px-1.5 py-0.5 text-[10px] text-fg-muted hover:border-border-strong hover:text-fg transition-colors cursor-pointer"
              >
                + {snippet.label}
              </button>
            ))}
        </div>

        {/* Right Tool Buttons */}
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={() => setShowNegative((open) => !open)}
            aria-expanded={showNegative}
            className={`inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-[11px] font-medium transition-colors cursor-pointer border ${
              showNegative
                ? "bg-accent-soft text-accent border-accent/40"
                : negativeTagCount > 0
                  ? "bg-surface-subtle text-fg-muted border-border hover:border-border-strong"
                  : "text-fg-subtle hover:text-fg border-transparent hover:bg-surface-subtle"
            }`}
          >
            <span>
              Negative{negativeTagCount > 0 ? ` · ${negativeTagCount} tags` : ""}
            </span>
            {showNegative ? (
              <ChevronUp className="h-3 w-3" />
            ) : (
              <ChevronDown className="h-3 w-3" />
            )}
          </button>

          {onSavePrompt && (
            <button
              type="button"
              onClick={onSavePrompt}
              disabled={!prompt.trim()}
              title="Save current prompt to Library"
              className="inline-flex items-center gap-1 rounded-md p-1 text-fg-subtle hover:text-fg disabled:opacity-40 transition-colors cursor-pointer"
            >
              <BookmarkPlus className="h-3.5 w-3.5" />
            </button>
          )}

          {prompt.trim() && (
            <button
              type="button"
              onClick={() => {
                onPromptChange("");
                onNegativePromptChange("");
              }}
              title="Clear prompt fields"
              className="inline-flex items-center gap-1 rounded-md p-1 text-fg-subtle hover:text-danger transition-colors cursor-pointer"
            >
              <Eraser className="h-3.5 w-3.5" />
            </button>
          )}
        </div>
      </div>

      {/* Main Prompt Input Field (Single-line to Multi-line Auto-expanding) + Inline Semantic Autocomplete */}
      <div className="relative">
        <div className="studio-prompt-box relative overflow-hidden rounded-lg border border-border bg-bg/90 transition-colors focus-within:border-accent">
          <textarea
            ref={textareaRef}
            value={prompt}
            onChange={(e) => {
              onPromptChange(e.target.value);
              setCaretPos(e.target.selectionStart ?? e.target.value.length);
              setAcDismissed(false);
            }}
            onClick={(e) => setCaretPos(e.currentTarget.selectionStart ?? prompt.length)}
            onKeyUp={(e) => {
              if (!["ArrowDown", "ArrowUp", "Enter", "Tab", "Escape"].includes(e.key)) {
                setCaretPos(e.currentTarget.selectionStart ?? prompt.length);
              }
            }}
            onFocus={(e) => {
              setIsFocused(true);
              setCaretPos(e.currentTarget.selectionStart ?? prompt.length);
            }}
            onBlur={() => {
              setIsFocused(false);
              // Allow mouse click inside dropdown before hiding
              window.setTimeout(() => setAcDismissed(true), 120);
            }}
            onKeyDown={handleKeyDown}
            onContextMenu={handlePromptContextMenu}
            placeholder="Describe your scene, characters, lighting, framing, aesthetic mood... (Ctrl+Enter to render)"
            style={{
              minHeight: isExpanded ? "96px" : "76px",
              maxHeight: "220px",
            }}
            className="block w-full resize-none bg-transparent px-3 pt-2 pr-36 pb-12 text-xs text-fg leading-relaxed placeholder:text-fg-subtle focus:outline-none transition-[min-height] duration-200 ease-out"
          />
          <Button
            variant="accent"
            size="md"
            className="studio-generate absolute bottom-2 right-2 z-10"
            loading={submitting}
            disabled={blockingErrors.length > 0}
            onClick={onGenerate}
          >
            <Sparkles className="h-3.5 w-3.5" />
            {activeJob ? "Queue Another" : "Generate Image"}
          </Button>
        </div>

        {/* Inline Semantic Autocomplete Dropdown (opens upward so it never clips off bottom of viewport) */}
        {isFocused && !acDismissed && suggestions.length > 0 && (
          <div
            role="listbox"
            aria-label="Semantic tag suggestions"
            className="absolute bottom-full left-0 right-0 z-30 mb-1.5 overflow-hidden rounded-lg border border-border-strong bg-surface-elevated shadow-[var(--shadow-float)]"
          >
            <div className="flex items-center justify-between border-b border-border/70 bg-surface-subtle px-2.5 py-1 text-[10px] text-fg-subtle">
              <span>
                Tag suggestions for <strong className="text-fg font-mono">{activeSegment.token}</strong>
              </span>
              <span>↑↓ navigate · Tab/Enter insert · Esc close</span>
            </div>
            <ul className="max-h-48 overflow-y-auto py-0.5">
              {suggestions.map((s, idx) => {
                const active = idx === acIndex;
                return (
                  <li key={`${s.tag}-${idx}`}>
                    <button
                      type="button"
                      onMouseDown={(e) => {
                        e.preventDefault();
                        acceptSuggestion(s);
                      }}
                      onMouseEnter={() => setAcIndex(idx)}
                      className={`flex w-full items-center justify-between gap-2 px-2.5 py-1.5 text-left text-xs transition-colors cursor-pointer ${
                        active ? "bg-accent-soft text-fg" : "text-fg-muted hover:bg-surface-subtle"
                      }`}
                    >
                      <div className="flex min-w-0 items-center gap-2">
                        <span className="truncate font-medium text-fg">{s.tag}</span>
                        <span className="shrink-0 rounded bg-surface-subtle px-1.5 py-0.2 font-mono text-[9px] uppercase tracking-wider text-fg-subtle">
                          {s.category}
                        </span>
                      </div>
                      <span className="shrink-0 text-[10px] text-accent">
                        {s.reasonLabel}
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
          </div>
        )}
      </div>

      {/* Collapsible Negative Prompt Field */}
      {showNegative && (
        <div className="pt-0.5 animate-[kirea-panel-in_150ms_ease-out]">
          <textarea
            rows={2}
            value={negativePrompt}
            onChange={(e) => onNegativePromptChange(e.target.value)}
            onContextMenu={handleNegativePromptContextMenu}
            placeholder="Negative prompt: blurry, artifacts, bad anatomy, text, low quality..."
            className="w-full resize-none rounded-lg border border-border bg-bg/70 px-3 py-1.5 text-xs text-fg-muted placeholder:text-fg-subtle focus:border-border-strong focus:outline-none"
          />
        </div>
      )}

      {/* Bottom Status & Execution Row */}
      <div className="flex flex-wrap items-center justify-between gap-2 pt-1 border-t border-border/60">
        <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2">
          {blockingErrors.map((err, i) => (
            <span
              key={`err-${i}`}
              className="inline-flex items-center gap-1 rounded bg-danger-soft px-2 py-0.5 text-[11px] text-danger"
            >
              <AlertCircle className="h-3 w-3 shrink-0" />
              {err.message}
            </span>
          ))}

          {blockingErrors.length === 0 &&
            warnings.map((w, i) => (
              <span
                key={`warn-${i}`}
                className="inline-flex items-center gap-1 rounded bg-warning-soft px-2 py-0.5 text-[11px] text-warning"
              >
                <AlertTriangle className="h-3 w-3 shrink-0" />
                {w.message}
              </span>
            ))}

          {blockingErrors.length === 0 && primaryAlert && (
            <span
              className={`inline-flex items-center gap-1.5 rounded px-2 py-0.5 text-[11px] ${
                primaryAlert.severity === "error"
                  ? "bg-danger-soft text-danger"
                  : "bg-warning-soft text-warning"
              }`}
              title={primaryAlert.explanation}
            >
              <AlertTriangle className="h-3 w-3 shrink-0" />
              <span className="truncate">{primaryAlert.label}</span>
              {primaryAlert.applyFix && primaryAlert.fixLabel && (
                <button
                  type="button"
                  onClick={() => {
                    const fixed = primaryAlert.applyFix?.(prompt);
                    if (typeof fixed === "string") {
                      onPromptChange(fixed);
                      onToast(`Applied fix: ${primaryAlert.fixLabel}`);
                    }
                  }}
                  className="inline-flex items-center gap-0.5 rounded bg-bg/60 px-1.5 py-0.2 font-semibold text-fg hover:bg-bg cursor-pointer"
                >
                  <Wrench className="h-2.5 w-2.5" />
                  {primaryAlert.fixLabel}
                </button>
              )}
              {contradictions.length > 1 && (
                <button
                  type="button"
                  onClick={() => setMagicModalOpen(true)}
                  className="underline opacity-80 hover:opacity-100 cursor-pointer"
                >
                  +{contradictions.length - 1}
                </button>
              )}
            </span>
          )}

          {blockingErrors.length === 0 && warnings.length === 0 && !primaryAlert && (
            <span className="inline-flex items-center gap-1.5 text-[11px] text-fg-subtle">
              <span
                className={`h-1.5 w-1.5 rounded-full ${
                  isEngineOnline ? "bg-success" : "bg-warning"
                }`}
              />
              <span>{isEngineOnline ? "Engine online" : "Engine idle"} · Ctrl+Enter</span>
            </span>
          )}
        </div>

        {activeJob && onCancel && (
          <Button
            variant="danger"
            size="sm"
            className="shrink-0"
            onClick={onCancel}
          >
            <Square className="h-3.5 w-3.5 fill-current" />
            Cancel
          </Button>
        )}
      </div>

      {/* Tag Intelligence / Magic Danbooru Prompt Modal */}
      <MagicPromptModal
        open={magicModalOpen}
        onClose={() => setMagicModalOpen(false)}
        currentPrompt={prompt}
        architecture={architecture}
        modelPath={modelPath}
        modelName={modelName}
        loras={loras}
        historyPrompts={historyPrompts}
        onApply={(newPrompt) => {
          onPromptChange(newPrompt);
          setMagicModalOpen(false);
        }}
        onAppend={(appendedPrompt) => {
          onPromptChange(appendedPrompt);
          setMagicModalOpen(false);
        }}
        onToast={onToast}
      />
    </div>
  );
};
