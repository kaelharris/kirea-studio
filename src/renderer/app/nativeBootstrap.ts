import { invoke, isTauri } from "@tauri-apps/api/core";
import { z } from "zod";

const NativeBootstrapSchema = z.object({
  appVersion: z.string(),
  platform: z.string(),
  architecture: z.string(),
});

export type NativeBootstrap = z.infer<typeof NativeBootstrapSchema>;

export const getNativeBootstrap = async (): Promise<NativeBootstrap> => {
  if (!isTauri()) {
    throw new Error("The native bootstrap command is only available in Tauri.");
  }

  const result: unknown = await invoke("native_bootstrap");
  return NativeBootstrapSchema.parse(result);
};

export const initializeNativeBridge = async (): Promise<void> => {
  if (!isTauri()) return;

  const bootstrap = await getNativeBootstrap();
  console.info(
    `Kirea native runtime ${bootstrap.appVersion} (${bootstrap.platform}/${bootstrap.architecture})`
  );
};
