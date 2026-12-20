import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { buildComfyPromptGraph } from "../../src/main/comfy/workflow-registry";
import {
  resolveAppliedClipSkip,
  resolveModelSamplingProfile,
} from "../../src/shared/model-presets";
import type { GenerationRequest, ModelRecord } from "../../src/shared/types";

const MODELS: ModelRecord[] = [
  {
    id: "m_illustrious",
    name: "NovaCartoonILV6",
    relativePath: "illustrious/NovaCartoonILV6.safetensors",
    filePath: "C:\\models\\checkpoints\\illustrious\\NovaCartoonILV6.safetensors",
    category: "checkpoint",
    architecture: "illustrious",
    sizeBytes: 7_105_000_000,
    sha256: null,
    sourceRoot: "C:\\models\\checkpoints",
    isDuplicate: false,
    duplicateOf: null,
    isIncomplete: false,
    compatibleWorkflows: ["t2i_illustrious_base", "i2i_illustrious_base"],
    license: null,
    description: null,
    installed: true,
    lastSeenAt: "2026-11-20T00:00:00Z",
  },
  {
    id: "m_moss_sft",
    name: "PornMaster_Moss_MIX_V2_int8_convrot",
    relativePath: "moss_image/PornMaster_Moss_MIX_V2_int8_convrot.safetensors",
    filePath:
      "C:\\models\\diffusion_models\\moss_image\\PornMaster_Moss_MIX_V2_int8_convrot.safetensors",
    category: "diffusion_model",
    architecture: "moss_image",
    sizeBytes: 15_000_000_000,
    sha256: null,
    sourceRoot: "C:\\models\\diffusion_models",
    isDuplicate: false,
    duplicateOf: null,
    isIncomplete: false,
    compatibleWorkflows: ["t2i_moss_image", "i2i_moss_image_edit"],
    license: null,
    description: null,
    installed: true,
    lastSeenAt: "2026-11-21T00:00:00Z",
  },
  {
    id: "m_moss_clip",
    name: "qwen3.5_9b_w4a8_gptq.safetensors",
    relativePath: "qwen3.5_9b_w4a8_gptq.safetensors",
    filePath: "C:\\models\\text_encoders\\qwen3.5_9b_w4a8_gptq.safetensors",
    category: "text_encoder",
    architecture: "unknown",
    sizeBytes: 7_300_000_000,
    sha256: null,
    sourceRoot: "C:\\models\\text_encoders",
    isDuplicate: false,
    duplicateOf: null,
    isIncomplete: false,
    compatibleWorkflows: [],
    license: null,
    description: null,
    installed: true,
    lastSeenAt: "2026-11-21T00:00:00Z",
  },
  {
    id: "m_moss_vae",
    name: "flux2-vae_small",
    relativePath: "flux2-vae_small.safetensors",
    filePath: "C:\\models\\vae\\flux2-vae_small.safetensors",
    category: "vae",
    architecture: "unknown",
    sizeBytes: 335_000_000,
    sha256: null,
    sourceRoot: "C:\\models\\vae",
    isDuplicate: false,
    duplicateOf: null,
    isIncomplete: false,
    compatibleWorkflows: [],
    license: null,
    description: null,
    installed: true,
    lastSeenAt: "2026-11-21T00:00:00Z",
  },
  {
    id: "m_moss_edit_lora",
    name: "moss_image_edit_lora_rank_64_bf16",
    relativePath: "moss_image/moss_image_edit_lora_rank_64_bf16.safetensors",
    filePath:
      "C:\\models\\loras\\moss_image\\moss_image_edit_lora_rank_64_bf16.safetensors",
    category: "lora",
    architecture: "moss_image",
    sizeBytes: 380_000_000,
    sha256: null,
    sourceRoot: "C:\\models\\loras",
    isDuplicate: false,
    duplicateOf: null,
    isIncomplete: false,
    compatibleWorkflows: ["i2i_moss_image_edit"],
    license: null,
    description: null,
    installed: true,
    lastSeenAt: "2026-11-21T00:00:00Z",
  },
];

const ILLUSTRIOUS_REQUEST: GenerationRequest = {
  workflowId: "t2i_illustrious_base",
  mode: "txt2img",
  prompt: "1girl, solo, red hair, anime style",
  negativePrompt: "lowres, blurry",
  checkpoint: "illustrious/NovaCartoonILV6.safetensors",
  vae: null,
  loras: [],
  aspectRatio: "2:3",
  width: 896,
  height: 1344,
  steps: 25,
  cfg: 4.0,
  sampler: "euler_ancestral",
  scheduler: "normal",
  seed: 12345,
  randomSeed: false,
  batchCount: 1,
  batchSize: 1,
  outputFormat: "png",
  inputImagePath: null,
  denoise: 1.0,
};

const MOSS_EDIT_REQUEST: GenerationRequest = {
  workflowId: "i2i_moss_image_edit",
  mode: "img2img",
  prompt: "Change the jacket to red",
  negativePrompt: "",
  checkpoint: "moss_image/PornMaster_Moss_MIX_V2_int8_convrot.safetensors",
  vae: null,
  loras: [],
  aspectRatio: "1:1",
  width: 1024,
  height: 1024,
  steps: 20,
  cfg: 2.5,
  sampler: "euler",
  scheduler: "simple",
  seed: 12345,
  randomSeed: false,
  batchCount: 1,
  batchSize: 1,
  outputFormat: "png",
  inputImagePath: "C:\\inputs\\source.png",
  denoise: 0.7,
  clipSkip: 2,
};

describe("model-specific Clip Skip", () => {
  it("applies creator-recommended Clip Skip to the compatible CLIP pipeline", () => {
    const profile = resolveModelSamplingProfile({
      modelPath: ILLUSTRIOUS_REQUEST.checkpoint,
      family: "illustrious",
      task: "txt2img",
    });
    expect(resolveAppliedClipSkip(profile, "illustrious")).toBe(2);

    const { graph } = buildComfyPromptGraph({
      request: { ...ILLUSTRIOUS_REQUEST, clipSkip: 2 },
      availableModels: MODELS,
    });

    expect(graph["18"]?.class_type).toBe("CLIPSetLastLayer");
    expect(graph["18"]?.inputs.stop_at_clip_layer).toBe(-2);
    expect(graph["18"]?.inputs.clip).toEqual(["4", 1]);
    expect(graph["6"]?.inputs.clip).toEqual(["18", 0]);
    expect(graph["7"]?.inputs.clip).toEqual(["18", 0]);
  });

  it("does not insert Clip Skip when it is not requested", () => {
    const { graph } = buildComfyPromptGraph({
      request: ILLUSTRIOUS_REQUEST,
      availableModels: MODELS,
    });
    expect(graph["18"]).toBeUndefined();
    expect(graph["6"]?.inputs.clip).toEqual(["4", 1]);
    expect(graph["7"]?.inputs.clip).toEqual(["4", 1]);
  });

  it("ignores explicit Clip Skip on unsupported MOSS architecture and keeps edit denoise locked at 1.0", () => {
    const { graph } = buildComfyPromptGraph({
      request: MOSS_EDIT_REQUEST,
      uploadedInputFilename: "uploaded_source.png",
      availableModels: MODELS,
    });

    expect(graph["18"]).toBeUndefined();
    expect(graph["27"]?.inputs.clip).toEqual(["30", 0]);
    expect(graph["33"]?.inputs.clip).toEqual(["30", 0]);
    expect(graph["3"]?.inputs.denoise).toBe(1.0);
    expect(graph["45"]?.inputs.lora_name).toContain("moss_image_edit_lora");
  });

  it("keeps MOSS sampling profile denoise at 1.0 for edit", () => {
    const profile = resolveModelSamplingProfile({
      modelPath: MOSS_EDIT_REQUEST.checkpoint,
      family: "moss_image",
      task: "img2img",
    });
    expect(profile.workflowId).toBe("i2i_moss_image_edit");
    expect(profile.sampling.denoise).toBe(1);
  });
});

describe("Send to Edit replaces the previous img2img reference", () => {
  const appController = readFileSync(
    resolve(__dirname, "../../src/renderer/app/useAppController.ts"),
    "utf8"
  );
  const createController = readFileSync(
    resolve(
      __dirname,
      "../../src/renderer/components/create/useCreateController.ts"
    ),
    "utf8"
  );

  it("uses the newly selected image filePath for workflow handoff", () => {
    expect(appController).toMatch(
      /inputImagePath:\s*img\.filePath,[\s\S]*?randomSeed:\s*targetWorkflow === "variations",[\s\S]*?denoise:\s*handoffIsMossEdit/
    );
  });

  it("uses the newly chosen image when selecting edit or upscale mode", () => {
    expect(appController).toContain("inputImagePath: img.filePath");
    expect(createController).toMatch(
      /const chosenImagePath =\s*sourceImage\?\.filePath \|\| draft\.inputImagePath \|\| \(images\[0\]\?\.filePath \?\? null\);/
    );
    expect(createController).toMatch(
      /mode === "edit"\)[\s\S]*?inputImagePath: chosenImagePath,[\s\S]*?workspaceWorkflow: "edit",/
    );
    expect(createController).toMatch(
      /mode === "upscale"\)[\s\S]*?inputImagePath: chosenImagePath,\s*\}\)\);/
    );
  });
});
