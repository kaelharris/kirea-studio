import { invoke } from "@tauri-apps/api/core";

export interface TagIntelligenceStatus {
  mode: "semantic_only" | "llm_idle" | "llm_loaded" | "llm_releasing";
  endpoint: string;
  llmAvailable: boolean;
  embeddedEmbedderInstalled: boolean;
  embeddedLlmInstalled: boolean;
  availableModels: string[];
  activeModel: string | null;
  idleUnloadSeconds: number;
  vramEstimateMb: number;
  ramEstimateMb: number;
  unloadCount: number;
  lastProbeNote: string;
}

export interface AiSuggestRequest {
  prompt: string;
  architecture: string;
  checkpointName?: string | null;
  loraTriggers: string[];
  direction?: string | null;
  variationIndex?: number;
  candidateTags: string[];
  preferredModel?: string | null;
  maxTokens?: number;
}

export interface SemanticTagHit {
  tag: string;
  similarity: number;
}

export interface AiSuggestResponse {
  backend: string;
  modelName: string | null;
  semanticHits: SemanticTagHit[];
  llmTags: string[];
  creativeExpansion: string | null;
  embedLatencyMs: number;
  llmLatencyMs: number;
  tokensGenerated: number;
  tokensPerSec: number;
  vramMb: number;
}

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function getTagIntelligenceStatus(): Promise<TagIntelligenceStatus | null> {
  if (!isTauriRuntime()) return null;
  try {
    return await invoke<TagIntelligenceStatus>("get_tag_intelligence_status");
  } catch {
    return null;
  }
}

export async function probeLocalTagLlm(
  endpoint?: string
): Promise<TagIntelligenceStatus | null> {
  if (!isTauriRuntime()) return null;
  try {
    return await invoke<TagIntelligenceStatus>("probe_local_tag_llm", {
      endpoint: endpoint ?? null,
    });
  } catch {
    return null;
  }
}

export async function releaseTagIntelligenceLlm(
  force = true
): Promise<TagIntelligenceStatus | null> {
  if (!isTauriRuntime()) return null;
  try {
    return await invoke<TagIntelligenceStatus>("release_tag_intelligence_llm", {
      force,
    });
  } catch {
    return null;
  }
}

export async function runAiSuggestTags(
  request: AiSuggestRequest
): Promise<AiSuggestResponse | null> {
  if (!isTauriRuntime()) return null;
  return await invoke<AiSuggestResponse>("ai_suggest_tags", { request });
}
