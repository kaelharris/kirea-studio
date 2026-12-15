import { invoke, isTauri } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { z } from "zod";
import type { KireaDesktopApi } from "../../shared/api";
import type {
  AppSettings,
  GeneratedImageRecord,
  GenerationJob,
  GenerationRequest,
  ModelRecord,
  RuntimeState,
} from "../../shared/types";

const MAX_DIALOG_TITLE_LENGTH = 128;
const MAX_EXTERNAL_URL_LENGTH = 2048;

const NativeComfySystemStatsSchema = z.object({
  comfyVersion: z.string().nullable(),
  pythonVersion: z.string().nullable(),
  pytorchVersion: z.string().nullable(),
  devices: z.array(
    z.object({
      name: z.string(),
      type: z.string(),
      index: z.number().int().nonnegative(),
      vramTotal: z.number().nonnegative(),
      vramFree: z.number().nonnegative(),
    })
  ),
});

export type NativeComfySystemStats = z.infer<typeof NativeComfySystemStatsSchema>;

export interface NativeCreateSupport {
  checkpoints: string[];
  models: ModelRecord[];
  samplers: string[];
  schedulers: string[];
}

export interface NativeCreateData {
  jobs: GenerationJob[];
  images: GeneratedImageRecord[];
}

export type NativeCreateBridge = Pick<
  KireaDesktopApi,
  | "cancelJob"
  | "getFileDataUrl"
  | "getRuntimeState"
  | "openPath"
  | "pickImage"
  | "startRuntime"
  | "stopRuntime"
  | "submitJob"
  | "testRuntimeConnection"
>;

function assertTauriRuntime(): void {
  if (!isTauri()) {
    throw new Error("This native desktop operation is only available in Tauri.");
  }
}

function validateDialogTitle(title?: string): string | undefined {
  if (title === undefined) return undefined;
  if (typeof title !== "string" || title.length > MAX_DIALOG_TITLE_LENGTH) {
    throw new Error("Dialog title must be a string of at most 128 characters.");
  }
  return title.trim() || undefined;
}

export function validateExternalHttpsUrl(rawUrl: string): string {
  if (
    typeof rawUrl !== "string" ||
    rawUrl.length === 0 ||
    rawUrl.length > MAX_EXTERNAL_URL_LENGTH
  ) {
    throw new Error("External URL must contain 1 to 2048 characters.");
  }

  let url: URL;
  try {
    url = new URL(rawUrl);
  } catch {
    throw new Error("External URL is invalid.");
  }

  if (url.protocol !== "https:" || !url.hostname || url.username || url.password) {
    throw new Error("Only credential-free HTTPS URLs may be opened externally.");
  }

  return url.toString();
}

export async function pickNativeDirectory(title?: string): Promise<string | null> {
  assertTauriRuntime();
  const selected = await open({
    title: validateDialogTitle(title) ?? "Select Directory",
    directory: true,
    multiple: false,
  });
  if (selected === null || typeof selected === "string") return selected;
  throw new Error("The directory picker returned an unexpected selection.");
}

export async function pickNativeImage(): Promise<string | null> {
  assertTauriRuntime();
  return invoke<string | null>("pick_native_image");
}

export async function openNativeExternalUrl(rawUrl: string): Promise<void> {
  assertTauriRuntime();
  await invoke("open_external_url", { rawUrl: validateExternalHttpsUrl(rawUrl) });
}

export async function getNativeSettings(): Promise<AppSettings> {
  assertTauriRuntime();
  return invoke<AppSettings>("get_settings");
}

export async function getNativeComfySystemStats(): Promise<NativeComfySystemStats> {
  assertTauriRuntime();
  const result: unknown = await invoke("get_comfy_system_stats");
  return NativeComfySystemStatsSchema.parse(result);
}

export async function getNativeRuntimeState(): Promise<RuntimeState> {
  assertTauriRuntime();
  return invoke<RuntimeState>("get_runtime_state");
}

export async function testNativeRuntimeConnection(): Promise<RuntimeState> {
  assertTauriRuntime();
  return invoke<RuntimeState>("test_runtime_connection");
}

export async function startNativeRuntime(): Promise<RuntimeState> {
  assertTauriRuntime();
  return invoke<RuntimeState>("start_runtime");
}

export async function stopNativeRuntime(): Promise<RuntimeState> {
  assertTauriRuntime();
  return invoke<RuntimeState>("stop_runtime");
}

export async function getNativeCreateSupport(): Promise<NativeCreateSupport> {
  assertTauriRuntime();
  return invoke<NativeCreateSupport>("get_comfy_create_support");
}

export async function getNativeCreateData(): Promise<NativeCreateData> {
  assertTauriRuntime();
  return invoke<NativeCreateData>("get_native_create_data");
}

export async function submitNativeGeneration(
  request: GenerationRequest
): Promise<GenerationJob[]> {
  assertTauriRuntime();
  return invoke<GenerationJob[]>("submit_generation", { request });
}

export async function cancelNativeGeneration(jobId: string): Promise<boolean> {
  assertTauriRuntime();
  return invoke<boolean>("cancel_generation", { jobId });
}

export async function toggleNativeImageFavorite(
  id: string
): Promise<GeneratedImageRecord | null> {
  assertTauriRuntime();
  return invoke<GeneratedImageRecord | null>("toggle_native_image_favorite", { id });
}

export function installNativeCreateBridge(): void {
  const bridge: NativeCreateBridge = {
    cancelJob: cancelNativeGeneration,
    getFileDataUrl: getNativeFileDataUrl,
    getRuntimeState: getNativeRuntimeState,
    openPath: openNativePath,
    pickImage: pickNativeImage,
    startRuntime: startNativeRuntime,
    stopRuntime: stopNativeRuntime,
    submitJob: submitNativeGeneration,
    testRuntimeConnection: testNativeRuntimeConnection,
  };
  const guardedBridge = new Proxy(bridge, {
    get(target, property, receiver) {
      if (Reflect.has(target, property)) return Reflect.get(target, property, receiver);
      if (typeof property !== "string") return undefined;
      return () =>
        Promise.reject(
          new Error(`The native Create slice does not implement window.kirea.${property}.`)
        );
    },
  });
  Object.defineProperty(window, "kirea", {
    configurable: true,
    enumerable: false,
    value: guardedBridge,
  });
}

export async function updateNativeSettings(
  patch: Partial<AppSettings>
): Promise<AppSettings> {
  assertTauriRuntime();
  return invoke<AppSettings>("update_settings", { patch });
}

export async function setNativeCivitaiApiKey(apiKey: string): Promise<boolean> {
  assertTauriRuntime();
  return invoke<boolean>("set_civitai_api_key", { apiKey });
}

export async function setNativeHuggingFaceToken(token: string): Promise<boolean> {
  assertTauriRuntime();
  return invoke<boolean>("set_huggingface_token", { token });
}

export async function openNativePath(targetPath: string): Promise<void> {
  assertTauriRuntime();
  await invoke("open_path", { targetPath });
}

export async function getNativeFileDataUrl(filePath: string): Promise<string> {
  assertTauriRuntime();
  return invoke<string>("get_file_data_url", { filePath });
}
