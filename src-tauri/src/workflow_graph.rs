use crate::model_vault::{infer_model_architecture, ModelRecord};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::path::Path;

const ANIMA_DEFAULT_NEGATIVE: &str =
    "worst quality, low quality, score_1, score_2, score_3, blurry, jpeg artifacts, sepia";
const MOSS_DEFAULT_NEGATIVE: &str = "nsfw, worst quality, bad anatomy, watermark, jpeg artifact";
const MAX_PROMPT_CHARS: usize = 10_000;
const REFINER_CREATIVITY_MIN: f64 = 0.2;
const REFINER_CREATIVITY_MAX: f64 = 0.5;
const LATENT_UPSCALER_BICUBIC: &str = "latent_bicubic";
const IMAGE_UPSCALER_LANCZOS: &str = "lanczos";
const VAE_AUTO: &str = "auto";
const VAE_EMBEDDED: &str = "embedded";

#[derive(Debug, Clone)]
pub(crate) struct WorkflowSpec {
    pub(crate) id: &'static str,
    pub(crate) version: &'static str,
    pub(crate) name: &'static str,
    pub(crate) mode: &'static str,
    pub(crate) output_node_id: &'static str,
    pub(crate) max_loras: usize,
    pub(crate) min_dim: u32,
    pub(crate) max_dim: u32,
    pub(crate) dim_step: u32,
    pub(crate) supported_architectures: &'static [&'static str],
}

pub(crate) const WORKFLOW_SPECS: &[WorkflowSpec] = &[
    WorkflowSpec {
        id: "t2i_illustrious_base",
        version: "1.0.0",
        name: "Illustrious Text-to-Image",
        mode: "txt2img",
        output_node_id: "9",
        max_loras: 10,
        min_dim: 512,
        max_dim: 1536,
        dim_step: 8,
        supported_architectures: &["illustrious"],
    },
    WorkflowSpec {
        id: "t2i_sdxl_base",
        version: "1.0.0",
        name: "SDXL / Illustrious Text-to-Image",
        mode: "txt2img",
        output_node_id: "9",
        max_loras: 4,
        min_dim: 512,
        max_dim: 1536,
        dim_step: 8,
        supported_architectures: &["sdxl", "illustrious", "pony", "unknown"],
    },
    WorkflowSpec {
        id: "t2i_sd15_base",
        version: "1.0.0",
        name: "Stable Diffusion 1.5 Text-to-Image",
        mode: "txt2img",
        output_node_id: "9",
        max_loras: 4,
        min_dim: 256,
        max_dim: 1024,
        dim_step: 8,
        supported_architectures: &["sd15", "unknown"],
    },
    WorkflowSpec {
        id: "i2i_illustrious_base",
        version: "1.0.0",
        name: "Illustrious Image-to-Image",
        mode: "img2img",
        output_node_id: "9",
        max_loras: 10,
        min_dim: 512,
        max_dim: 1536,
        dim_step: 8,
        supported_architectures: &["illustrious"],
    },
    WorkflowSpec {
        id: "i2i_sdxl_base",
        version: "1.0.0",
        name: "SDXL / Illustrious Image-to-Image",
        mode: "img2img",
        output_node_id: "9",
        max_loras: 4,
        min_dim: 512,
        max_dim: 1536,
        dim_step: 8,
        supported_architectures: &["sdxl", "illustrious", "pony", "unknown"],
    },
    WorkflowSpec {
        id: "i2i_sd15_base",
        version: "1.0.0",
        name: "Stable Diffusion 1.5 Image-to-Image",
        mode: "img2img",
        output_node_id: "9",
        max_loras: 4,
        min_dim: 256,
        max_dim: 1024,
        dim_step: 8,
        supported_architectures: &["sd15", "unknown"],
    },
    WorkflowSpec {
        id: "t2i_z_image_turbo",
        version: "1.0.0",
        name: "Z-Image Turbo (Split UNET + Qwen3 Text Encoder)",
        mode: "txt2img",
        output_node_id: "9",
        max_loras: 2,
        min_dim: 512,
        max_dim: 1536,
        dim_step: 16,
        supported_architectures: &["z_image"],
    },
    WorkflowSpec {
        id: "t2i_moss_image",
        version: "1.0.0",
        name: "MOSS-Image (Qwen3.5-9B + FLUX.2 VAE)",
        mode: "txt2img",
        output_node_id: "9",
        max_loras: 8,
        min_dim: 512,
        max_dim: 2048,
        dim_step: 16,
        supported_architectures: &["moss_image"],
    },
    WorkflowSpec {
        id: "t2i_moss_image_turbo",
        version: "1.0.0",
        name: "MOSS-Image Turbo (4-Step Distilled)",
        mode: "txt2img",
        output_node_id: "9",
        max_loras: 8,
        min_dim: 512,
        max_dim: 2048,
        dim_step: 16,
        supported_architectures: &["moss_image"],
    },
    WorkflowSpec {
        id: "t2i_moss_image_base",
        version: "1.0.0",
        name: "MOSS-Image Base (Text-to-Image)",
        mode: "txt2img",
        output_node_id: "9",
        max_loras: 8,
        min_dim: 512,
        max_dim: 2048,
        dim_step: 16,
        supported_architectures: &["moss_image"],
    },
    WorkflowSpec {
        id: "t2i_moss_image_layout",
        version: "1.0.0",
        name: "MOSS-Image Layout-Guided",
        mode: "txt2img",
        output_node_id: "9",
        max_loras: 8,
        min_dim: 512,
        max_dim: 2048,
        dim_step: 16,
        supported_architectures: &["moss_image"],
    },
    WorkflowSpec {
        id: "i2i_moss_image_edit",
        version: "1.0.0",
        name: "MOSS-Image Edit",
        mode: "img2img",
        output_node_id: "9",
        max_loras: 2,
        min_dim: 512,
        max_dim: 1536,
        dim_step: 16,
        supported_architectures: &["moss_image"],
    },
    WorkflowSpec {
        id: "i2i_moss_image_color_control",
        version: "1.0.0",
        name: "MOSS-Image Color Region Control",
        mode: "img2img",
        output_node_id: "9",
        max_loras: 2,
        min_dim: 512,
        max_dim: 1536,
        dim_step: 16,
        supported_architectures: &["moss_image"],
    },
    WorkflowSpec {
        id: "i2i_moss_image_depth_control",
        version: "1.0.0",
        name: "MOSS-Image Depth Control",
        mode: "img2img",
        output_node_id: "9",
        max_loras: 2,
        min_dim: 512,
        max_dim: 1536,
        dim_step: 16,
        supported_architectures: &["moss_image"],
    },
    WorkflowSpec {
        id: "t2i_anima_base",
        version: "1.0.0",
        name: "Anima Split-DiT Text-to-Image",
        mode: "txt2img",
        output_node_id: "9",
        max_loras: 4,
        min_dim: 512,
        max_dim: 1536,
        dim_step: 16,
        supported_architectures: &["anima"],
    },
    WorkflowSpec {
        id: "i2i_anima_base",
        version: "1.0.0",
        name: "Anima Split-DiT Image-to-Image",
        mode: "img2img",
        output_node_id: "9",
        max_loras: 4,
        min_dim: 512,
        max_dim: 1536,
        dim_step: 16,
        supported_architectures: &["anima"],
    },
    WorkflowSpec {
        id: "t2i_krea2_base",
        version: "1.0.0",
        name: "Krea 2 Text-to-Image",
        mode: "txt2img",
        output_node_id: "9",
        max_loras: 4,
        min_dim: 512,
        max_dim: 1536,
        dim_step: 16,
        supported_architectures: &["krea2"],
    },
    WorkflowSpec {
        id: "i2i_krea2_base",
        version: "1.0.0",
        name: "Krea 2 Image-to-Image",
        mode: "img2img",
        output_node_id: "9",
        max_loras: 4,
        min_dim: 512,
        max_dim: 1536,
        dim_step: 16,
        supported_architectures: &["krea2"],
    },
    WorkflowSpec {
        id: "upscale_model_v1",
        version: "1.0.0",
        name: "4x AI Super-Resolution Upscaler",
        mode: "upscale",
        output_node_id: "9",
        max_loras: 0,
        min_dim: 64,
        max_dim: 4096,
        dim_step: 1,
        supported_architectures: &["sd15", "sdxl", "illustrious", "pony", "z_image", "unknown"],
    },
    WorkflowSpec {
        id: "upscale_refiner_v1",
        version: "1.0.0",
        name: "Alchemy Refiner Upscale",
        mode: "upscale",
        output_node_id: "9",
        max_loras: 2,
        min_dim: 64,
        max_dim: 4096,
        dim_step: 8,
        supported_architectures: &["sd15", "sdxl", "illustrious", "pony", "unknown"],
    },
    WorkflowSpec {
        id: "t2v_wan21_1_3b",
        version: "1.0.0",
        name: "Wan 2.1 1.3B Text-to-Video",
        mode: "t2v",
        output_node_id: "11",
        max_loras: 0,
        min_dim: 256,
        max_dim: 1280,
        dim_step: 16,
        supported_architectures: &["wan_video"],
    },
    WorkflowSpec {
        id: "t2v_wan21_14b",
        version: "1.0.0",
        name: "Wan 2.1 14B Text-to-Video",
        mode: "t2v",
        output_node_id: "11",
        max_loras: 0,
        min_dim: 256,
        max_dim: 1280,
        dim_step: 16,
        supported_architectures: &["wan_video"],
    },
    WorkflowSpec {
        id: "t2v_ltx_2b",
        version: "1.0.0",
        name: "LTX-Video 2B Text-to-Video",
        mode: "t2v",
        output_node_id: "10",
        max_loras: 0,
        min_dim: 256,
        max_dim: 1280,
        dim_step: 32,
        supported_architectures: &["ltx_video"],
    },
    WorkflowSpec {
        id: "i2v_ltx_2b",
        version: "1.0.0",
        name: "LTX-Video 2B Image-to-Video",
        mode: "i2v",
        output_node_id: "11",
        max_loras: 0,
        min_dim: 256,
        max_dim: 1280,
        dim_step: 32,
        supported_architectures: &["ltx_video"],
    },
    WorkflowSpec {
        id: "t2v_ltx25_distilled",
        version: "1.0.0",
        name: "LTX-2.5 Distilled Text-to-Video (+ Audio)",
        mode: "t2v",
        output_node_id: "18",
        max_loras: 0,
        min_dim: 256,
        max_dim: 1280,
        dim_step: 32,
        supported_architectures: &["ltx_video"],
    },
    WorkflowSpec {
        id: "i2v_ltx25_distilled",
        version: "1.0.0",
        name: "LTX-2.5 Distilled Image-to-Video (+ Audio)",
        mode: "i2v",
        output_node_id: "18",
        max_loras: 0,
        min_dim: 256,
        max_dim: 1280,
        dim_step: 32,
        supported_architectures: &["ltx_video"],
    },
];

#[derive(Debug, Clone)]
pub(crate) struct VideoCompanion {
    pub(crate) category: &'static str,
    pub(crate) file_name: &'static str,
    pub(crate) label: &'static str,
    pub(crate) approx_size_gb: f64,
}

#[derive(Debug, Clone)]
#[allow(dead_code)] // VRAM fields mirror the shared templates; used by HF compatibility port.
pub(crate) struct VideoSpec {
    pub(crate) workflow_id: &'static str,
    pub(crate) family: &'static str,
    pub(crate) fps: f64,
    pub(crate) min_frames: u32,
    pub(crate) max_frames: u32,
    pub(crate) frame_step: u32,
    pub(crate) default_frame_count: u32,
    pub(crate) formats: &'static [&'static str],
    pub(crate) companion_models: &'static [VideoCompanion],
    pub(crate) min_vram_mb: u32,
    pub(crate) recommended_vram_mb: u32,
}

/// Mirrors the `video` blocks in `src/shared/workflow-templates.ts`.
pub(crate) const VIDEO_SPECS: &[VideoSpec] = &[
    VideoSpec {
        workflow_id: "t2v_wan21_1_3b",
        family: "wan21_t2v",
        fps: 16.0,
        min_frames: 17,
        max_frames: 81,
        frame_step: 4,
        default_frame_count: 33,
        formats: &["mp4", "webm"],
        companion_models: &[
            VideoCompanion {
                category: "text_encoder",
                file_name: "umt5_xxl_fp8_e4m3fn_scaled.safetensors",
                label: "Wan UMT5-XXL text encoder (fp8)",
                approx_size_gb: 6.74,
            },
            VideoCompanion {
                category: "vae",
                file_name: "wan_2.1_vae.safetensors",
                label: "Wan 2.1 VAE",
                approx_size_gb: 0.25,
            },
        ],
        min_vram_mb: 8192,
        recommended_vram_mb: 12288,
    },
    VideoSpec {
        workflow_id: "t2v_wan21_14b",
        family: "wan21_t2v",
        fps: 16.0,
        min_frames: 17,
        max_frames: 81,
        frame_step: 4,
        default_frame_count: 33,
        formats: &["mp4", "webm"],
        companion_models: &[
            VideoCompanion {
                category: "text_encoder",
                file_name: "umt5_xxl_fp8_e4m3fn_scaled.safetensors",
                label: "Wan UMT5-XXL text encoder (fp8)",
                approx_size_gb: 6.74,
            },
            VideoCompanion {
                category: "vae",
                file_name: "wan_2.1_vae.safetensors",
                label: "Wan 2.1 VAE",
                approx_size_gb: 0.25,
            },
        ],
        min_vram_mb: 12288,
        recommended_vram_mb: 16384,
    },
    VideoSpec {
        workflow_id: "t2v_ltx_2b",
        family: "ltx_video",
        fps: 24.0,
        min_frames: 25,
        max_frames: 121,
        frame_step: 8,
        default_frame_count: 97,
        formats: &["mp4", "webm"],
        companion_models: &[VideoCompanion {
            category: "text_encoder",
            file_name: "t5xxl_fp16.safetensors",
            label: "T5-XXL text encoder (fp16)",
            approx_size_gb: 9.79,
        }],
        min_vram_mb: 10240,
        recommended_vram_mb: 16384,
    },
    VideoSpec {
        workflow_id: "i2v_ltx_2b",
        family: "ltx_video",
        fps: 24.0,
        min_frames: 25,
        max_frames: 121,
        frame_step: 8,
        default_frame_count: 97,
        formats: &["mp4", "webm"],
        companion_models: &[VideoCompanion {
            category: "text_encoder",
            file_name: "t5xxl_fp16.safetensors",
            label: "T5-XXL text encoder (fp16)",
            approx_size_gb: 9.79,
        }],
        min_vram_mb: 10240,
        recommended_vram_mb: 16384,
    },
    VideoSpec {
        workflow_id: "t2v_ltx25_distilled",
        family: "ltx25_distilled",
        fps: 24.0,
        min_frames: 25,
        max_frames: 121,
        frame_step: 8,
        default_frame_count: 49,
        formats: &["mp4", "webm"],
        companion_models: &[
            VideoCompanion {
                category: "text_encoder",
                file_name: "gemma4-12b-with-proj-ltx-2.5-comfy-int8-convrot.safetensors",
                label: "Gemma 4 12B LTX-2.5 text encoder (INT8)",
                approx_size_gb: 14.32,
            },
            VideoCompanion {
                category: "vae",
                file_name: "ltx-2.5-video-vae-conv-bf16.safetensors",
                label: "LTX-2.5 Video VAE (Conv BF16)",
                approx_size_gb: 1.35,
            },
            VideoCompanion {
                category: "vae",
                file_name: "ltx-2.5-audio-vae-bf16.safetensors",
                label: "LTX-2.5 Audio VAE (BF16)",
                approx_size_gb: 0.34,
            },
        ],
        min_vram_mb: 12288,
        recommended_vram_mb: 16384,
    },
    VideoSpec {
        workflow_id: "i2v_ltx25_distilled",
        family: "ltx25_distilled",
        fps: 24.0,
        min_frames: 25,
        max_frames: 121,
        frame_step: 8,
        default_frame_count: 49,
        formats: &["mp4", "webm"],
        companion_models: &[
            VideoCompanion {
                category: "text_encoder",
                file_name: "gemma4-12b-with-proj-ltx-2.5-comfy-int8-convrot.safetensors",
                label: "Gemma 4 12B LTX-2.5 text encoder (INT8)",
                approx_size_gb: 14.32,
            },
            VideoCompanion {
                category: "vae",
                file_name: "ltx-2.5-video-vae-conv-bf16.safetensors",
                label: "LTX-2.5 Video VAE (Conv BF16)",
                approx_size_gb: 1.35,
            },
            VideoCompanion {
                category: "vae",
                file_name: "ltx-2.5-audio-vae-bf16.safetensors",
                label: "LTX-2.5 Audio VAE (BF16)",
                approx_size_gb: 0.34,
            },
        ],
        min_vram_mb: 12288,
        recommended_vram_mb: 16384,
    },
];

pub(crate) fn get_video_spec(workflow_id: &str) -> Option<&'static VideoSpec> {
    VIDEO_SPECS.iter().find(|s| s.workflow_id == workflow_id)
}

pub(crate) fn is_video_mode(mode: &str) -> bool {
    matches!(mode, "t2v" | "i2v")
}

/// Port of `resolveVideoFrameCount` in `src/shared/video-utils.ts`.
pub(crate) fn resolve_video_frame_count(
    duration_seconds: f64,
    spec: &VideoSpec,
) -> (u32, f64, bool, bool) {
    let fps = if spec.fps > 0.0 { spec.fps } else { 16.0 };
    let min = spec.min_frames.min(spec.max_frames);
    let max = spec.min_frames.max(spec.max_frames);
    let step = spec.frame_step.max(1) as i64;
    let target_frames = if duration_seconds.is_finite() {
        ((duration_seconds * fps).round() as i64).max(1)
    } else {
        1
    };
    let clamped_target = target_frames.clamp(min as i64, max as i64);
    let snapped =
        min as i64 + ((clamped_target - min as i64) as f64 / step as f64).round() as i64 * step;
    let frame_count = snapped.clamp(min as i64, max as i64) as u32;
    (
        frame_count,
        frame_count as f64 / fps,
        frame_count as i64 != target_frames,
        clamped_target != target_frames,
    )
}

pub(crate) struct ResolvedVideoModels {
    pub(crate) text_encoder: Option<String>,
    pub(crate) vae: Option<String>,
    pub(crate) audio_vae: Option<String>,
    pub(crate) missing: Vec<VideoCompanion>,
}

/// Port of `resolveVideoModels` in `src/main/comfy/video-graph-builder.ts`.
pub(crate) fn resolve_video_models(
    spec: &VideoSpec,
    available_models: &[ModelRecord],
) -> ResolvedVideoModels {
    let mut text_encoder = None;
    let mut vae = None;
    let mut audio_vae = None;
    let mut missing = Vec::new();
    for requirement in spec.companion_models {
        let wanted = requirement.file_name.to_ascii_lowercase();
        let is_audio_vae = requirement.category == "vae" && wanted.contains("audio");
        let found = available_models.iter().find(|model| {
            model.category == requirement.category
                && (model.relative_path.to_ascii_lowercase() == wanted
                    || model.name.to_ascii_lowercase() == wanted)
        });
        match found {
            Some(model) => {
                if requirement.category == "text_encoder" {
                    text_encoder = Some(model.relative_path.clone());
                } else if is_audio_vae {
                    audio_vae = Some(model.relative_path.clone());
                } else if requirement.category == "vae" {
                    vae = Some(model.relative_path.clone());
                }
            }
            None => {
                if requirement.category == "text_encoder" && text_encoder.is_none() {
                    text_encoder = Some(requirement.file_name.to_string());
                } else if is_audio_vae && audio_vae.is_none() {
                    audio_vae = Some(requirement.file_name.to_string());
                } else if requirement.category == "vae" && vae.is_none() {
                    vae = Some(requirement.file_name.to_string());
                }
                missing.push(requirement.clone());
            }
        }
    }
    ResolvedVideoModels {
        text_encoder,
        vae,
        audio_vae,
        missing,
    }
}

pub(crate) fn get_workflow_spec(id: &str) -> Option<&'static WorkflowSpec> {
    WORKFLOW_SPECS.iter().find(|spec| spec.id == id)
}

pub(crate) fn is_moss_workflow(id: &str) -> bool {
    matches!(
        id,
        "t2i_moss_image"
            | "t2i_moss_image_turbo"
            | "t2i_moss_image_base"
            | "t2i_moss_image_layout"
            | "i2i_moss_image_edit"
            | "i2i_moss_image_color_control"
            | "i2i_moss_image_depth_control"
    )
}

pub(crate) fn is_anima_workflow(id: &str) -> bool {
    matches!(id, "t2i_anima_base" | "i2i_anima_base")
}

pub(crate) fn is_krea2_workflow(id: &str) -> bool {
    matches!(id, "t2i_krea2_base" | "i2i_krea2_base")
}

fn uses_diffusion_model_loader(id: &str) -> bool {
    id == "t2i_z_image_turbo"
        || is_moss_workflow(id)
        || is_anima_workflow(id)
        || is_krea2_workflow(id)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ValidationIssue {
    pub(crate) field: &'static str,
    pub(crate) severity: &'static str,
    pub(crate) message: String,
}

pub(crate) fn snap_dimension(value: u32, multiple: u32, min: u32, max: u32) -> u32 {
    let step = multiple.max(1);
    let safe_min = min.min(max);
    let safe_max = min.max(max);
    let clamped = value.clamp(safe_min, safe_max);
    let snapped = ((clamped as f64 / step as f64).round() as u32).saturating_mul(step);
    snapped.clamp(safe_min, safe_max)
}

fn is_latent_upscaler(name: &str) -> bool {
    name == LATENT_UPSCALER_BICUBIC || name == "latent_bislerp"
}

fn find_model<'a>(models: &'a [ModelRecord], reference: &str) -> Option<&'a ModelRecord> {
    let norm = reference.replace('\\', "/").to_ascii_lowercase();
    models.iter().find(|m| {
        m.relative_path.replace('\\', "/").to_ascii_lowercase() == norm
            || m.relative_path.eq_ignore_ascii_case(reference)
            || m.name.eq_ignore_ascii_case(reference)
    })
}

fn resolve_model_relative_path(reference: &str, models: &[ModelRecord]) -> String {
    find_model(models, reference)
        .map(|m| m.relative_path.clone())
        .unwrap_or_else(|| reference.to_string())
}

fn effective_arch(model: &ModelRecord) -> &str {
    model
        .metadata
        .as_ref()
        .and_then(|m| m.architecture_override.as_deref())
        .filter(|s| !s.is_empty())
        .unwrap_or(&model.architecture)
}

fn requested_clip_skip(request: &Value, arch: &str) -> Option<i64> {
    if !matches!(arch, "sd15" | "sdxl" | "illustrious" | "pony") {
        return None;
    }
    let raw = request.get("clipSkip")?.as_i64()?;
    (1..=12).contains(&raw).then_some(raw)
}

fn resolve_architecture_for<'a>(reference: &'a str, models: &'a [ModelRecord]) -> &'a str {
    find_model(models, reference)
        .map(effective_arch)
        .unwrap_or_else(|| infer_model_architecture(reference))
}

fn resolve_auto_vae_name(arch: &str, models: &[ModelRecord]) -> Option<String> {
    let candidates: &[&str] = match arch {
        "sdxl" | "illustrious" | "pony" => &["sdxl_vae_fp16fix", "sdxl_vae", "sdxl-vae"],
        "sd15" => &[
            "vae-ft-mse-840000-ema-pruned",
            "vae-ft-mse",
            "kl-f8-anime2",
            "blessed2",
        ],
        "anima" => &["qwen_image_vae"],
        "z_image" | "flux" | "krea2" => &["ae.safetensors", "ae"],
        "moss_image" => &["flux2-vae_small", "flux2_vae_small", "flux2-vae"],
        _ => return None,
    };
    let vaes: Vec<&ModelRecord> = models.iter().filter(|m| m.category == "vae").collect();
    for cand in candidates {
        if let Some(hit) = vaes.iter().find(|vae| {
            let base = Path::new(&vae.relative_path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&vae.name)
                .to_ascii_lowercase();
            let stem = Path::new(&base)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&base);
            base == *cand
                || stem == *cand
                || base == format!("{cand}.safetensors")
                || base.contains(cand)
        }) {
            return Some(hit.relative_path.clone());
        }
    }
    None
}

fn resolve_requested_vae(request: &Value, arch: &str, models: &[ModelRecord]) -> Option<String> {
    let vae = request.get("vae").and_then(Value::as_str)?;
    if vae.is_empty() || vae == VAE_EMBEDDED {
        return None;
    }
    if vae == VAE_AUTO {
        return resolve_auto_vae_name(arch, models);
    }
    Some(resolve_model_relative_path(vae, models))
}

fn find_preset_upscaler(preset_id: Option<&str>, models: &[ModelRecord]) -> Option<String> {
    let file = match preset_id? {
        "anime_crisp" => "4x-animesharp",
        "universal_ultrasharp" => "4x-ultrasharp",
        "smooth_illustration" => "4x_nmkd-siax_200k",
        _ => return None,
    };
    models
        .iter()
        .filter(|m| m.category == "upscale")
        .find(|m| {
            let base = Path::new(&m.relative_path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&m.name)
                .to_ascii_lowercase();
            base.contains(file)
        })
        .map(|m| m.relative_path.clone())
}

fn is_refiner_upscale(request: &Value) -> bool {
    request.get("workflowId").and_then(Value::as_str) == Some("upscale_refiner_v1")
        || request
            .get("upscale")
            .and_then(|u| u.get("pipeline"))
            .and_then(Value::as_str)
            == Some("refiner")
}

fn resolve_refiner_checkpoint(request: &Value) -> String {
    request
        .get("upscale")
        .and_then(|u| u.get("checkpoint"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            request
                .get("checkpoint")
                .and_then(Value::as_str)
                .map(str::trim)
        })
        .unwrap_or_default()
        .to_string()
}

fn lora_compatible(lora_arch: &str, base_arch: &str) -> (bool, bool) {
    if lora_arch == "unknown" || base_arch == "unknown" {
        return (false, false);
    }
    if lora_arch == base_arch {
        return (true, false);
    }
    if (lora_arch == "sdxl" && base_arch == "illustrious")
        || (lora_arch == "illustrious" && base_arch == "sdxl")
    {
        return (true, true);
    }
    (false, false)
}

/// Port of `validateVideoRequest` (VRAM checks omitted: the Rust validator
/// has no VRAM input, matching Electron's `vramTotalMB > 0` guard).
fn validate_video_request(
    req: &Value,
    wf: &WorkflowSpec,
    installed_models: &[ModelRecord],
    issues: &mut Vec<ValidationIssue>,
) {
    let Some(spec) = get_video_spec(wf.id) else {
        issues.push(ValidationIssue {
            field: "workflowId",
            severity: "error",
            message: format!("Workflow '{}' is not a video workflow.", wf.name),
        });
        return;
    };

    let prompt = req
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if prompt.trim().is_empty() {
        issues.push(ValidationIssue {
            field: "prompt",
            severity: "error",
            message: "Prompt cannot be empty.".into(),
        });
    }

    let checkpoint = req
        .get("checkpoint")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if checkpoint.is_empty() {
        issues.push(ValidationIssue {
            field: "checkpoint",
            severity: "error",
            message: format!(
                "Select a {} model before generating video.",
                wf.supported_architectures.join(" or ")
            ),
        });
    } else {
        let record = installed_models
            .iter()
            .find(|m| m.relative_path == checkpoint || m.name == checkpoint);
        let arch = record
            .map(effective_arch)
            .unwrap_or_else(|| infer_model_architecture(checkpoint));
        if arch != "unknown" && !wf.supported_architectures.contains(&arch) {
            issues.push(ValidationIssue {
                field: "checkpoint",
                severity: "error",
                message: format!("'{checkpoint}' ({arch}) cannot run '{}'.", wf.name),
            });
        }
        if let Some(record) = record {
            if spec.family == "wan21_t2v" && record.category != "diffusion_model" {
                issues.push(ValidationIssue {
                    field: "checkpoint",
                    severity: "error",
                    message: format!(
                        "Wan workflows load the video model with UNETLoader; '{checkpoint}' is registered as a {}.",
                        record.category
                    ),
                });
            }
            if spec.family == "ltx25_distilled" && record.category != "diffusion_model" {
                issues.push(ValidationIssue {
                    field: "checkpoint",
                    severity: "error",
                    message: format!(
                        "LTX-2.5 distilled workflows load the transformer with UNETLoader; '{checkpoint}' is registered as a {}.",
                        record.category
                    ),
                });
            }
            if spec.family == "ltx_video" && record.category != "checkpoint" {
                issues.push(ValidationIssue {
                    field: "checkpoint",
                    severity: "error",
                    message: format!(
                        "LTX-Video workflows load an all-in-one checkpoint; '{checkpoint}' is registered as a {}.",
                        record.category
                    ),
                });
            }
        }
    }

    if !installed_models.is_empty() {
        let resolved = resolve_video_models(spec, installed_models);
        for missing in &resolved.missing {
            let folder = if missing.category == "text_encoder" {
                "text_encoders"
            } else {
                missing.category
            };
            issues.push(ValidationIssue {
                field: "checkpoint",
                severity: "error",
                message: format!(
                    "Video workflow requires '{}' ({}, ~{} GB) in ComfyUI's {folder} folder.",
                    missing.file_name, missing.label, missing.approx_size_gb
                ),
            });
        }
    }

    if req.get("mode").and_then(Value::as_str) == Some("i2v")
        && req
            .get("inputImagePath")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .is_empty()
    {
        issues.push(ValidationIssue {
            field: "inputImagePath",
            severity: "error",
            message: "Image-to-Video mode requires an uploaded or selected input image.".into(),
        });
    }

    let width = req.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
    let height = req.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
    if width < wf.min_dim || width > wf.max_dim || height < wf.min_dim || height > wf.max_dim {
        issues.push(ValidationIssue {
            field: "dimensions",
            severity: "error",
            message: format!(
                "Video dimensions must be between {}px and {}px for this workflow.",
                wf.min_dim, wf.max_dim
            ),
        });
    }
    if !width.is_multiple_of(wf.dim_step.max(1)) || !height.is_multiple_of(wf.dim_step.max(1)) {
        issues.push(ValidationIssue {
            field: "dimensions",
            severity: "warning",
            message: format!(
                "Video dimensions snap to {}px multiples for this workflow.",
                wf.dim_step
            ),
        });
    }

    if let Some(video) = req.get("video") {
        if let Some(fps) = video.get("fps").and_then(Value::as_f64) {
            if fps != spec.fps {
                issues.push(ValidationIssue {
                    field: "video",
                    severity: "warning",
                    message: format!(
                        "This workflow runs at {} fps; the requested {fps} fps is ignored.",
                        spec.fps
                    ),
                });
            }
        }
        if let Some(format) = video.get("format").and_then(Value::as_str) {
            if !spec.formats.contains(&format) {
                issues.push(ValidationIssue {
                    field: "video",
                    severity: "error",
                    message: format!(
                        "This workflow can only write {} files.",
                        spec.formats.join(" or ")
                    ),
                });
            }
        }
    }

    let requested_duration = req
        .get("video")
        .and_then(|v| v.get("durationSeconds"))
        .and_then(Value::as_f64)
        .unwrap_or(spec.default_frame_count as f64 / spec.fps);
    let (frame_count, duration_seconds, snapped, clamped) =
        resolve_video_frame_count(requested_duration, spec);
    if clamped {
        issues.push(ValidationIssue {
            field: "video",
            severity: "warning",
            message: format!(
                "Requested duration is outside this model's {:.1}-{:.1}s range; using {:.1}s.",
                spec.min_frames as f64 / spec.fps,
                spec.max_frames as f64 / spec.fps,
                duration_seconds
            ),
        });
    } else if snapped {
        issues.push(ValidationIssue {
            field: "video",
            severity: "warning",
            message: format!(
                "Duration snaps to the {}-frame grid; using {frame_count} frames ({:.1}s at {} fps).",
                spec.frame_step, duration_seconds, spec.fps
            ),
        });
    }
}

pub(crate) fn validate_generation_request(
    req: &Value,
    installed_models: &[ModelRecord],
) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    let workflow_id = req
        .get("workflowId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mode = req.get("mode").and_then(Value::as_str).unwrap_or_default();

    let Some(wf) = get_workflow_spec(workflow_id) else {
        issues.push(ValidationIssue {
            field: "workflowId",
            severity: "error",
            message: format!("Unknown or unsupported image workflow '{workflow_id}'."),
        });
        return issues;
    };

    if wf.mode != mode {
        issues.push(ValidationIssue {
            field: "mode",
            severity: "error",
            message: format!(
                "Workflow '{}' only supports {}, not {}.",
                wf.name, wf.mode, mode
            ),
        });
    }

    if is_video_mode(mode) {
        validate_video_request(req, wf, installed_models, &mut issues);
        return issues;
    }

    if mode == "upscale" {
        let input_path = req
            .get("inputImagePath")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if input_path.is_empty() {
            issues.push(ValidationIssue {
                field: "inputImagePath",
                severity: "error",
                message: "Upscale mode requires a selected or uploaded input image.".into(),
            });
        }
        let preset_upscaler = find_preset_upscaler(
            req.get("upscale")
                .and_then(|u| u.get("preset"))
                .and_then(Value::as_str),
            installed_models,
        );
        let upscaler_name = preset_upscaler.unwrap_or_else(|| {
            req.get("upscale")
                .and_then(|u| u.get("upscaler"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_string()
        });
        if upscaler_name.is_empty() {
            issues.push(ValidationIssue {
                field: "upscale",
                severity: "error",
                message: "Please select an upscaler model or Alchemy preset before upscaling."
                    .into(),
            });
        } else if upscaler_name != IMAGE_UPSCALER_LANCZOS
            && !installed_models.is_empty()
            && !installed_models.iter().any(|m| {
                m.category == "upscale"
                    && (m.relative_path == upscaler_name || m.name == upscaler_name)
            })
        {
            issues.push(ValidationIssue {
                field: "upscale",
                severity: "error",
                message: format!(
                    "Upscaler model '{upscaler_name}' was not found in scanned upscale_models directories."
                ),
            });
        }
        if is_refiner_upscale(req) {
            let ckpt = resolve_refiner_checkpoint(req);
            if ckpt.is_empty() {
                issues.push(ValidationIssue {
                    field: "checkpoint",
                    severity: "error",
                    message: "Alchemy Refiner requires a checkpoint for the refining pass.".into(),
                });
            } else {
                let arch = resolve_architecture_for(&ckpt, installed_models);
                if matches!(arch, "ltx_video" | "anima" | "z_image" | "flux" | "krea2") {
                    issues.push(ValidationIssue {
                        field: "checkpoint",
                        severity: "error",
                        message: format!(
                            "'{ckpt}' cannot drive the refiner pass. Choose an SDXL, Illustrious, Pony, or SD 1.5 checkpoint."
                        ),
                    });
                }
            }
        }
        return issues;
    }

    let prompt = req
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if prompt.is_empty() {
        issues.push(ValidationIssue {
            field: "prompt",
            severity: "error",
            message: "Prompt cannot be empty.".into(),
        });
    } else if prompt.chars().count() > MAX_PROMPT_CHARS {
        let len = prompt.chars().count();
        issues.push(ValidationIssue {
            field: "prompt",
            severity: "error",
            message: format!(
                "Prompt exceeds the 10,000-character limit (currently {len} characters). Remove duplicate or excess tags before generating."
            ),
        });
    }
    let negative_prompt = req
        .get("negativePrompt")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if negative_prompt.chars().count() > MAX_PROMPT_CHARS {
        let len = negative_prompt.chars().count();
        issues.push(ValidationIssue {
            field: "negativePrompt",
            severity: "error",
            message: format!(
                "Negative prompt exceeds the 10,000-character limit (currently {len} characters). Shorten it before generating."
            ),
        });
    }

    let checkpoint = req
        .get("checkpoint")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if checkpoint.is_empty() {
        issues.push(ValidationIssue {
            field: "checkpoint",
            severity: "error",
            message: "Please select a model before generating.".into(),
        });
    } else {
        let model_rec = find_model(installed_models, checkpoint);
        let arch = model_rec
            .map(effective_arch)
            .unwrap_or_else(|| infer_model_architecture(checkpoint));
        if arch != "unknown" && !wf.supported_architectures.contains(&arch) {
            issues.push(ValidationIssue {
                field: "checkpoint",
                severity: "error",
                message: format!(
                    "Model architecture '{arch}' is incompatible with workflow '{}'.",
                    wf.name
                ),
            });
        }
        if !uses_diffusion_model_loader(workflow_id)
            && model_rec.is_some_and(|m| m.category == "diffusion_model")
        {
            issues.push(ValidationIssue {
                field: "checkpoint",
                severity: "error",
                message: format!(
                    "'{checkpoint}' is a standalone diffusion model; switch to an Anima, MOSS, Krea 2, or Z-Image workflow."
                ),
            });
        }
        let effective_max_loras = if arch == "illustrious"
            && (workflow_id == "t2i_sdxl_base" || workflow_id == "i2i_sdxl_base")
        {
            10
        } else {
            wf.max_loras
        };
        let loras = req
            .get("loras")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if loras.len() > effective_max_loras {
            issues.push(ValidationIssue {
                field: "loras",
                severity: "error",
                message: format!(
                    "Workflow '{}' supports at most {effective_max_loras} LoRAs.",
                    wf.name
                ),
            });
        }
        for lora in loras {
            let lora_name = lora.get("name").and_then(Value::as_str).unwrap_or_default();
            if let Some(lora_rec) = installed_models.iter().find(|m| {
                m.category == "lora" && (m.relative_path == lora_name || m.name == lora_name)
            }) {
                let (ok, cross) = lora_compatible(effective_arch(lora_rec), arch);
                if !ok {
                    issues.push(ValidationIssue {
                        field: "loras",
                        severity: "error",
                        message: format!(
                            "LoRA '{lora_name}' ({}) is incompatible with {} models.",
                            effective_arch(lora_rec),
                            arch
                        ),
                    });
                } else if cross {
                    issues.push(ValidationIssue {
                        field: "loras",
                        severity: "warning",
                        message: format!(
                            "LoRA '{lora_name}' is SDXL-family cross-paired with {arch}."
                        ),
                    });
                }
            } else if !installed_models.is_empty() {
                issues.push(ValidationIssue {
                    field: "loras",
                    severity: "error",
                    message: format!(
                        "LoRA '{lora_name}' was not found in scanned model directories."
                    ),
                });
            }
        }
    }

    if mode == "img2img" {
        let input_path = req
            .get("inputImagePath")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if input_path.is_empty() {
            issues.push(ValidationIssue {
                field: "inputImagePath",
                severity: "error",
                message: "Image-to-Image mode requires an uploaded or selected input image.".into(),
            });
        }
    }

    let width = req.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
    let height = req.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
    if width < wf.min_dim || width > wf.max_dim || height < wf.min_dim || height > wf.max_dim {
        issues.push(ValidationIssue {
            field: "dimensions",
            severity: "error",
            message: format!(
                "Dimensions must be between {}px and {}px for this workflow.",
                wf.min_dim, wf.max_dim
            ),
        });
    }

    // Warn (never block) when split-pipeline companion artifacts are absent from the vault scan.
    if !installed_models.is_empty() {
        let has_model = |cat: &str, pred: &dyn Fn(&str) -> bool| -> bool {
            installed_models.iter().any(|m| {
                m.category == cat
                    && pred(&format!("{} {}", m.name, m.relative_path).to_ascii_lowercase())
            })
        };
        if is_anima_workflow(workflow_id) {
            if !has_model("text_encoder", &|n| n.contains("qwen_3_06b")) {
                issues.push(ValidationIssue {
                    field: "dependencies",
                    severity: "warning",
                    message: "Missing Anima text encoder (qwen_3_06b_base.safetensors).".into(),
                });
            }
            if !has_model("vae", &|n| n.contains("qwen_image_vae")) {
                issues.push(ValidationIssue {
                    field: "dependencies",
                    severity: "warning",
                    message: "Missing Anima VAE (qwen_image_vae.safetensors).".into(),
                });
            }
        } else if is_krea2_workflow(workflow_id) {
            if !has_model("text_encoder", &|n| {
                n.contains("qwen3vl_4b") || n.contains("qwen3_vl_4b") || n.contains("qwen3-vl-4b")
            }) {
                issues.push(ValidationIssue {
                    field: "dependencies",
                    severity: "warning",
                    message: "Missing Krea 2 text encoder (qwen3vl_4b_fp8_scaled.safetensors)."
                        .into(),
                });
            }
            if !has_model("vae", &|n| n.contains("ae")) {
                issues.push(ValidationIssue {
                    field: "dependencies",
                    severity: "warning",
                    message: "Missing Krea 2 VAE (ae.safetensors).".into(),
                });
            }
        } else if is_moss_workflow(workflow_id) {
            if !has_model("text_encoder", &|n| {
                n.contains("qwen3.5_9b")
                    || n.contains("qwen3.5-9b")
                    || n.contains("qwen3_5_9b")
                    || n.contains("qwen35_9b")
            }) {
                issues.push(ValidationIssue {
                    field: "dependencies",
                    severity: "warning",
                    message: "Missing MOSS-Image text encoder (qwen3.5_9b_w4a8_gptq.safetensors)."
                        .into(),
                });
            }
            if !has_model("vae", &|n| {
                n.contains("flux2-vae_small")
                    || n.contains("flux2_vae_small")
                    || n.contains("flux2-vae-small")
            }) {
                issues.push(ValidationIssue {
                    field: "dependencies",
                    severity: "warning",
                    message: "Missing MOSS-Image VAE (flux2-vae_small.safetensors).".into(),
                });
            }
        } else if workflow_id == "t2i_z_image_turbo" {
            if !has_model("text_encoder", &|n| n.contains("qwen_3_4b")) {
                issues.push(ValidationIssue {
                    field: "dependencies",
                    severity: "warning",
                    message: "Missing Z-Image text encoder (qwen_3_4b.safetensors).".into(),
                });
            }
            if !has_model("vae", &|n| n.contains("ae")) {
                issues.push(ValidationIssue {
                    field: "dependencies",
                    severity: "warning",
                    message: "Missing Z-Image VAE (ae.safetensors).".into(),
                });
            }
        }
    }

    // Anima quality-guard warnings (non-blocking — manual overrides stay runnable).
    if is_anima_workflow(workflow_id) {
        let ckpt_lower = checkpoint.to_ascii_lowercase();
        let req_loras = req
            .get("loras")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let has_turbo_lora = req_loras.iter().any(|l| {
            l.get("name")
                .and_then(Value::as_str)
                .is_some_and(|n| n.to_ascii_lowercase().contains("turbo"))
        });
        let is_turbo = ckpt_lower.contains("turbo") || has_turbo_lora;
        let req_sampler = req
            .get("sampler")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let req_scheduler = req
            .get("scheduler")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let req_cfg = req.get("cfg").and_then(Value::as_f64).unwrap_or(4.0);
        let req_steps = req.get("steps").and_then(Value::as_u64).unwrap_or(30);

        if is_turbo {
            if req_cfg > 2.0 || req_steps > 14 {
                issues.push(ValidationIssue {
                    field: "cfg",
                    severity: "warning",
                    message: "Turbo Anima models expect 8–12 steps at CFG 1.0 (euler / simple). Higher CFG or steps can burn distilled weights.".into(),
                });
            }
        } else if req_cfg > 6.0 {
            issues.push(ValidationIssue {
                field: "cfg",
                severity: "warning",
                message: "Anima flow-matching models typically burn or distort above CFG 6.0. Recommended: CFG 3.0–5.5.".into(),
            });
        } else if req_cfg <= 1.5 {
            issues.push(ValidationIssue {
                field: "cfg",
                severity: "warning",
                message: "CFG near 1.0 disables guidance on non-turbo Anima models and causes flat, low-contrast output. Recommended: CFG 4.0–5.0.".into(),
            });
        }

        if req_sampler == "dpmpp_2m_sde" && req_scheduler == "karras" {
            issues.push(ValidationIssue {
                field: "sampler",
                severity: "warning",
                message: "dpmpp_2m_sde + karras degrades Anima flow schedules and causes severe contrast burn/anatomy errors. Prefer er_sde/simple or euler_ancestral/normal.".into(),
            });
        }
    }

    issues
}

struct HiresFixPass<'a> {
    spec: &'a WorkflowSpec,
    request: &'a Value,
    resolved_seed: i64,
    base_width: u32,
    base_height: u32,
    model_ref: Value,
    positive_ref: Value,
    negative_ref: Value,
    vae_ref: Value,
    supports_upscale_model: bool,
}

fn attach_hires_fix_pass(graph: &mut Map<String, Value>, ctx: HiresFixPass<'_>) {
    let HiresFixPass {
        spec,
        request,
        resolved_seed,
        base_width,
        base_height,
        model_ref,
        positive_ref,
        negative_ref,
        vae_ref,
        supports_upscale_model,
    } = ctx;
    let Some(hires) = request.get("hiresFix") else {
        return;
    };
    if hires.get("enabled").and_then(Value::as_bool) != Some(true) {
        return;
    }

    let scale = hires
        .get("scale")
        .and_then(Value::as_f64)
        .unwrap_or(1.5)
        .clamp(1.1, 2.5);
    let hires_width = snap_dimension(
        (f64::from(base_width) * scale).round() as u32,
        spec.dim_step,
        spec.min_dim,
        4096,
    );
    let hires_height = snap_dimension(
        (f64::from(base_height) * scale).round() as u32,
        spec.dim_step,
        spec.min_dim,
        4096,
    );
    let upscaler = hires
        .get("upscaler")
        .and_then(Value::as_str)
        .unwrap_or("latent_bislerp");
    let refiner_pipeline = hires.get("pipeline").and_then(Value::as_str) == Some("refiner")
        && !is_latent_upscaler(upscaler)
        && supports_upscale_model;
    let creativity = hires
        .get("creativity")
        .and_then(Value::as_f64)
        .unwrap_or(0.35)
        .clamp(REFINER_CREATIVITY_MIN, REFINER_CREATIVITY_MAX);
    let denoise = if refiner_pipeline {
        creativity
    } else {
        hires
            .get("denoise")
            .and_then(Value::as_f64)
            .unwrap_or(0.42)
            .clamp(0.05, 0.95)
    };
    let steps = hires
        .get("steps")
        .and_then(Value::as_u64)
        .unwrap_or(14)
        .clamp(1, 60);

    let upscaled_latent_ref = if is_latent_upscaler(upscaler) || !supports_upscale_model {
        let method = if upscaler == LATENT_UPSCALER_BICUBIC {
            "bicubic"
        } else {
            "bislerp"
        };
        graph.insert(
            "90".into(),
            json!({
                "class_type": "LatentUpscale",
                "inputs": {
                    "samples": ["3", 0],
                    "upscale_method": method,
                    "width": hires_width,
                    "height": hires_height,
                    "crop": "disabled"
                },
                "_meta": { "title": "Hires Latent Upscale" }
            }),
        );
        json!(["90", 0])
    } else {
        graph.insert(
            "91".into(),
            json!({
                "class_type": "VAEDecode",
                "inputs": { "samples": ["3", 0], "vae": vae_ref },
                "_meta": { "title": "Hires Intermediate Decode" }
            }),
        );
        graph.insert(
            "92".into(),
            json!({
                "class_type": "UpscaleModelLoader",
                "inputs": { "model_name": upscaler },
                "_meta": { "title": "Hires Load Upscale Model" }
            }),
        );
        graph.insert(
            "93".into(),
            json!({
                "class_type": "ImageUpscaleWithModel",
                "inputs": { "upscale_model": ["92", 0], "image": ["91", 0] },
                "_meta": { "title": "Hires AI Upscale" }
            }),
        );
        graph.insert(
            "94".into(),
            json!({
                "class_type": "ImageScale",
                "inputs": {
                    "image": ["93", 0],
                    "upscale_method": "lanczos",
                    "width": hires_width,
                    "height": hires_height,
                    "crop": "disabled"
                },
                "_meta": { "title": "Hires Target Resize" }
            }),
        );
        graph.insert(
            "95".into(),
            json!({
                "class_type": "VAEEncode",
                "inputs": { "pixels": ["94", 0], "vae": vae_ref },
                "_meta": { "title": "Hires VAE Encode" }
            }),
        );
        json!(["95", 0])
    };

    let sampler = if refiner_pipeline && !is_anima_workflow(spec.id) {
        json!("dpmpp_2m_sde")
    } else {
        request["sampler"].clone()
    };
    let scheduler = if refiner_pipeline && !is_anima_workflow(spec.id) {
        json!("karras")
    } else {
        request["scheduler"].clone()
    };

    graph.insert(
        "96".into(),
        json!({
            "class_type": "KSampler",
            "inputs": {
                "seed": resolved_seed,
                "steps": steps,
                "cfg": request["cfg"],
                "sampler_name": sampler,
                "scheduler": scheduler,
                "denoise": denoise,
                "model": model_ref,
                "positive": positive_ref,
                "negative": negative_ref,
                "latent_image": upscaled_latent_ref
            },
            "_meta": { "title": "Hires Pass 2 KSampler" }
        }),
    );

    if let Some(node8) = graph.get_mut("8").and_then(Value::as_object_mut) {
        if let Some(inputs) = node8.get_mut("inputs").and_then(Value::as_object_mut) {
            inputs.insert("samples".into(), json!(["96", 0]));
        }
    }
}

fn has_outpaint_padding(request: &Value) -> bool {
    let Some(pad) = request.get("outpaintPadding") else {
        return false;
    };
    ["top", "bottom", "left", "right"]
        .iter()
        .any(|k| pad.get(*k).and_then(Value::as_u64).unwrap_or(0) > 0)
}

fn graph_node(class_type: &str, inputs: Value, title: &str) -> Value {
    json!({
        "class_type": class_type,
        "inputs": inputs,
        "_meta": { "title": title }
    })
}

/// Port of `buildVideoPromptGraph` in `src/main/comfy/video-graph-builder.ts`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_video_prompt_graph(
    request: &Value,
    spec: &WorkflowSpec,
    video_spec: &VideoSpec,
    uploaded_input: Option<&str>,
    available_models: &[ModelRecord],
    filename_prefix: &str,
    resolved_seed: i64,
    width: u32,
    height: u32,
) -> Result<Value, String> {
    let models = resolve_video_models(video_spec, available_models);
    let text_encoder = models
        .text_encoder
        .ok_or_else(|| format!("Workflow '{}' requires a text encoder model.", spec.name))?;
    let requested_duration = request
        .get("video")
        .and_then(|v| v.get("durationSeconds"))
        .and_then(Value::as_f64)
        .unwrap_or(video_spec.default_frame_count as f64 / video_spec.fps);
    let effective_fps = request
        .get("video")
        .and_then(|v| v.get("fps"))
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(8.0, 30.0))
        .unwrap_or(video_spec.fps);
    let motion_shift = request
        .get("video")
        .and_then(|v| v.get("motionShift"))
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(1.0, 14.0))
        .unwrap_or(8.0);
    let conditioning_strength = request
        .get("video")
        .and_then(|v| v.get("conditioningStrength"))
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(0.1, 1.0))
        .unwrap_or(1.0);
    let (frame_count, _, _, _) = resolve_video_frame_count(requested_duration, video_spec);
    let format = request
        .get("video")
        .and_then(|v| v.get("format"))
        .and_then(Value::as_str)
        .filter(|f| video_spec.formats.contains(f))
        .unwrap_or(video_spec.formats.first().copied().unwrap_or("mp4"));
    let batch_size = request
        .get("batchSize")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .max(1);
    let checkpoint = request
        .get("checkpoint")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let prompt = request
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let negative_prompt = request
        .get("negativePrompt")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let steps = request.get("steps").and_then(Value::as_i64).unwrap_or(30);
    let cfg = request.get("cfg").and_then(Value::as_f64).unwrap_or(6.0);
    let sampler = request
        .get("sampler")
        .and_then(Value::as_str)
        .unwrap_or("euler");
    let scheduler = request
        .get("scheduler")
        .and_then(Value::as_str)
        .unwrap_or("normal");

    let mut graph = Map::new();
    if video_spec.family == "wan21_t2v" {
        let vae = models
            .vae
            .ok_or_else(|| format!("Workflow '{}' requires a Wan VAE model.", spec.name))?;
        graph.insert(
            "1".into(),
            graph_node(
                "UNETLoader",
                json!({ "unet_name": checkpoint, "weight_dtype": "default" }),
                "Load Wan Diffusion Model",
            ),
        );
        graph.insert(
            "2".into(),
            graph_node(
                "CLIPLoader",
                json!({ "clip_name": text_encoder, "type": "wan", "device": "default" }),
                "Load UMT5-XXL Text Encoder",
            ),
        );
        graph.insert(
            "3".into(),
            graph_node("VAELoader", json!({ "vae_name": vae }), "Load Wan VAE"),
        );
        graph.insert(
            "4".into(),
            graph_node(
                "ModelSamplingSD3",
                json!({ "shift": motion_shift, "model": ["1", 0] }),
                "Wan Sampling Shift",
            ),
        );
        graph.insert(
            "5".into(),
            graph_node(
                "CLIPTextEncode",
                json!({ "text": prompt, "clip": ["2", 0] }),
                "Positive Prompt",
            ),
        );
        graph.insert(
            "6".into(),
            graph_node(
                "CLIPTextEncode",
                json!({ "text": negative_prompt, "clip": ["2", 0] }),
                "Negative Prompt",
            ),
        );
        graph.insert(
            "7".into(),
            graph_node(
                "EmptyHunyuanLatentVideo",
                json!({ "width": width, "height": height, "length": frame_count, "batch_size": batch_size }),
                "Empty Video Latent",
            ),
        );
        graph.insert(
            "8".into(),
            graph_node(
                "KSampler",
                json!({
                    "seed": resolved_seed, "steps": steps, "cfg": cfg,
                    "sampler_name": sampler, "scheduler": scheduler, "denoise": 1.0,
                    "model": ["4", 0], "positive": ["5", 0], "negative": ["6", 0],
                    "latent_image": ["7", 0]
                }),
                "Video KSampler",
            ),
        );
        graph.insert(
            "9".into(),
            graph_node(
                "VAEDecode",
                json!({ "samples": ["8", 0], "vae": ["3", 0] }),
                "Decode Video Frames",
            ),
        );
        graph.insert(
            "10".into(),
            graph_node(
                "CreateVideo",
                json!({ "images": ["9", 0], "fps": effective_fps }),
                "Assemble Video",
            ),
        );
        graph.insert(
            "11".into(),
            graph_node(
                "SaveVideo",
                json!({ "video": ["10", 0], "filename_prefix": filename_prefix, "format": format, "codec": "auto" }),
                "Save Video",
            ),
        );
        return Ok(Value::Object(graph));
    }

    if video_spec.family == "ltx25_distilled" {
        let video_vae = models
            .vae
            .ok_or_else(|| format!("Workflow '{}' requires an LTX-2.5 Video VAE.", spec.name))?;
        let audio_vae = models
            .audio_vae
            .ok_or_else(|| format!("Workflow '{}' requires an LTX-2.5 Audio VAE.", spec.name))?;
        let distilled_sigmas =
            "1.0, 0.99375, 0.9875, 0.98125, 0.975, 0.909375, 0.725, 0.421875, 0.0";
        let audio_fps = effective_fps.round() as i64;

        graph.insert(
            "1".into(),
            graph_node(
                "UNETLoader",
                json!({ "unet_name": checkpoint, "weight_dtype": "default" }),
                "Load LTX-2.5 Distilled DiT",
            ),
        );
        graph.insert(
            "2".into(),
            graph_node(
                "CLIPLoader",
                json!({ "clip_name": text_encoder, "type": "ltxv", "device": "default" }),
                "Load Gemma 4 12B Text Encoder",
            ),
        );
        graph.insert(
            "3".into(),
            graph_node(
                "VAELoader",
                json!({ "vae_name": video_vae }),
                "Load LTX-2.5 Video VAE",
            ),
        );
        graph.insert(
            "4".into(),
            graph_node(
                "VAELoader",
                json!({ "vae_name": audio_vae }),
                "Load LTX-2.5 Audio VAE",
            ),
        );
        graph.insert(
            "5".into(),
            graph_node(
                "CLIPTextEncode",
                json!({ "text": prompt, "clip": ["2", 0] }),
                "Positive Prompt",
            ),
        );
        graph.insert(
            "6".into(),
            graph_node(
                "CLIPTextEncode",
                json!({ "text": negative_prompt, "clip": ["2", 0] }),
                "Negative Prompt",
            ),
        );
        graph.insert(
            "7".into(),
            graph_node(
                "LTXVConditioning",
                json!({ "positive": ["5", 0], "negative": ["6", 0], "frame_rate": effective_fps }),
                "LTXV Frame Rate Conditioning",
            ),
        );
        graph.insert(
            "8".into(),
            graph_node(
                "EmptyLTXVLatentVideo",
                json!({ "width": width, "height": height, "length": frame_count, "batch_size": batch_size }),
                "Empty Video Latent",
            ),
        );
        graph.insert(
            "9".into(),
            graph_node(
                "LTXVEmptyLatentAudio",
                json!({ "frames_number": frame_count, "frame_rate": audio_fps, "batch_size": batch_size, "audio_vae": ["4", 0] }),
                "Empty Audio Latent",
            ),
        );

        let video_latent_ref = if spec.mode == "i2v" {
            let uploaded = uploaded_input.ok_or_else(|| {
                "Input image must be uploaded to ComfyUI before building image-to-video graph."
                    .to_string()
            })?;
            graph.insert(
                "21".into(),
                graph_node(
                    "LoadImage",
                    json!({ "image": uploaded }),
                    "Load Input Image",
                ),
            );
            graph.insert(
                "22".into(),
                graph_node(
                    "ImageScale",
                    json!({ "image": ["21", 0], "upscale_method": "lanczos", "width": width, "height": height, "crop": "center" }),
                    "Resize Input Image",
                ),
            );
            graph.insert(
                "23".into(),
                graph_node(
                    "LTXVPreprocess",
                    json!({ "image": ["22", 0], "img_compression": 18 }),
                    "LTXV Preprocess Start Frame",
                ),
            );
            graph.insert(
                "24".into(),
                graph_node(
                    "LTXVImgToVideoInplace",
                    json!({
                        "vae": ["3", 0], "image": ["23", 0], "latent": ["8", 0],
                        "strength": conditioning_strength, "bypass": false
                    }),
                    "LTXV Start Frame Conditioning",
                ),
            );
            json!(["24", 0])
        } else {
            json!(["8", 0])
        };

        graph.insert(
            "10".into(),
            graph_node(
                "LTXVConcatAVLatent",
                json!({ "video_latent": video_latent_ref, "audio_latent": ["9", 0] }),
                "Concat Audio/Video Latent",
            ),
        );
        graph.insert(
            "11".into(),
            graph_node(
                "RandomNoise",
                json!({ "noise_seed": resolved_seed }),
                "Noise Seed",
            ),
        );
        graph.insert(
            "12".into(),
            graph_node(
                "CFGGuider",
                json!({ "model": ["1", 0], "positive": ["7", 0], "negative": ["7", 1], "cfg": cfg }),
                "CFG Guider",
            ),
        );
        graph.insert(
            "13".into(),
            graph_node(
                "KSamplerSelect",
                json!({ "sampler_name": sampler }),
                "Select Sampler",
            ),
        );
        graph.insert(
            "14".into(),
            graph_node(
                "ManualSigmas",
                json!({ "sigmas": distilled_sigmas }),
                "LTX-2.5 Distilled Sigmas",
            ),
        );
        graph.insert(
            "19".into(),
            graph_node(
                "SamplerCustomAdvanced",
                json!({
                    "noise": ["11", 0], "guider": ["12", 0], "sampler": ["13", 0],
                    "sigmas": ["14", 0], "latent_image": ["10", 0]
                }),
                "Distilled AV Sampler",
            ),
        );
        graph.insert(
            "20".into(),
            graph_node(
                "LTXVSeparateAVLatent",
                json!({ "av_latent": ["19", 0] }),
                "Separate Audio/Video Latent",
            ),
        );
        graph.insert(
            "15".into(),
            graph_node(
                "VAEDecodeTiled",
                json!({
                    "samples": ["20", 0], "vae": ["3", 0],
                    "tile_size": 512, "overlap": 64, "temporal_size": 64, "temporal_overlap": 8
                }),
                "Decode Video Frames (Tiled)",
            ),
        );
        graph.insert(
            "16".into(),
            graph_node(
                "LTXVAudioVAEDecode",
                json!({ "samples": ["20", 1], "audio_vae": ["4", 0] }),
                "Decode Audio Track",
            ),
        );
        graph.insert(
            "17".into(),
            graph_node(
                "CreateVideo",
                json!({ "images": ["15", 0], "fps": effective_fps, "audio": ["16", 0] }),
                "Assemble Audio/Video",
            ),
        );
        graph.insert(
            "18".into(),
            graph_node(
                "SaveVideo",
                json!({ "video": ["17", 0], "filename_prefix": filename_prefix, "format": format, "codec": "auto" }),
                "Save Video",
            ),
        );
        return Ok(Value::Object(graph));
    }

    // LTX-Video: one checkpoint supplies UNET + VAE; T5-XXL is loaded separately.
    graph.insert(
        "1".into(),
        graph_node(
            "CheckpointLoaderSimple",
            json!({ "ckpt_name": checkpoint }),
            "Load LTX-Video Checkpoint",
        ),
    );
    graph.insert(
        "2".into(),
        graph_node(
            "CLIPLoader",
            json!({ "clip_name": text_encoder, "type": "ltxv", "device": "default" }),
            "Load T5-XXL Text Encoder",
        ),
    );
    graph.insert(
        "3".into(),
        graph_node(
            "CLIPTextEncode",
            json!({ "text": prompt, "clip": ["2", 0] }),
            "Positive Prompt",
        ),
    );
    graph.insert(
        "4".into(),
        graph_node(
            "CLIPTextEncode",
            json!({ "text": negative_prompt, "clip": ["2", 0] }),
            "Negative Prompt",
        ),
    );

    let sampler_inputs = |positive: Value, negative: Value, latent: Value| {
        json!({
            "seed": resolved_seed, "steps": steps, "cfg": cfg,
            "sampler_name": sampler, "scheduler": scheduler, "denoise": 1.0,
            "model": ["1", 0], "positive": positive, "negative": negative,
            "latent_image": latent
        })
    };

    if spec.mode == "i2v" {
        let uploaded = uploaded_input.ok_or_else(|| {
            "Input image must be uploaded to ComfyUI before building image-to-video graph."
                .to_string()
        })?;
        graph.insert(
            "5".into(),
            graph_node(
                "LoadImage",
                json!({ "image": uploaded }),
                "Load Input Image",
            ),
        );
        graph.insert(
            "6".into(),
            graph_node(
                "ImageScale",
                json!({ "image": ["5", 0], "upscale_method": "lanczos", "width": width, "height": height, "crop": "center" }),
                "Resize Input Image",
            ),
        );
        graph.insert(
            "7".into(),
            graph_node(
                "LTXVImgToVideo",
                json!({
                    "positive": ["3", 0], "negative": ["4", 0], "vae": ["1", 2],
                    "image": ["6", 0], "width": width, "height": height,
                    "length": frame_count, "batch_size": batch_size, "strength": conditioning_strength
                }),
                "LTXV Image Conditioning",
            ),
        );
        graph.insert(
            "8".into(),
            graph_node(
                "KSampler",
                sampler_inputs(json!(["7", 0]), json!(["7", 1]), json!(["7", 2])),
                "Video KSampler",
            ),
        );
        graph.insert(
            "9".into(),
            graph_node(
                "VAEDecode",
                json!({ "samples": ["8", 0], "vae": ["1", 2] }),
                "Decode Video Frames",
            ),
        );
        graph.insert(
            "10".into(),
            graph_node(
                "CreateVideo",
                json!({ "images": ["9", 0], "fps": effective_fps }),
                "Assemble Video",
            ),
        );
        graph.insert(
            "11".into(),
            graph_node(
                "SaveVideo",
                json!({ "video": ["10", 0], "filename_prefix": filename_prefix, "format": format, "codec": "auto" }),
                "Save Video",
            ),
        );
        return Ok(Value::Object(graph));
    }

    graph.insert(
        "5".into(),
        graph_node(
            "EmptyLTXVLatentVideo",
            json!({ "width": width, "height": height, "length": frame_count, "batch_size": batch_size }),
            "Empty Video Latent",
        ),
    );
    graph.insert(
        "6".into(),
        graph_node(
            "LTXVConditioning",
            json!({ "positive": ["3", 0], "negative": ["4", 0], "frame_rate": effective_fps }),
            "LTXV Frame Rate Conditioning",
        ),
    );
    graph.insert(
        "7".into(),
        graph_node(
            "KSampler",
            sampler_inputs(json!(["6", 0]), json!(["6", 1]), json!(["5", 0])),
            "Video KSampler",
        ),
    );
    graph.insert(
        "8".into(),
        graph_node(
            "VAEDecode",
            json!({ "samples": ["7", 0], "vae": ["1", 2] }),
            "Decode Video Frames",
        ),
    );
    graph.insert(
        "9".into(),
        graph_node(
            "CreateVideo",
            json!({ "images": ["8", 0], "fps": effective_fps }),
            "Assemble Video",
        ),
    );
    graph.insert(
        "10".into(),
        graph_node(
            "SaveVideo",
            json!({ "video": ["9", 0], "filename_prefix": filename_prefix, "format": format, "codec": "auto" }),
            "Save Video",
        ),
    );
    Ok(Value::Object(graph))
}

pub(crate) fn build_comfy_prompt_graph(
    request: &Value,
    uploaded_input: Option<&str>,
    uploaded_mask: Option<&str>,
    available_models: &[ModelRecord],
    filename_prefix: &str,
    resolved_seed: i64,
    supports_upscale_model: bool,
) -> Result<(WorkflowSpec, Value), String> {
    let workflow_id = request
        .get("workflowId")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing workflowId.".to_string())?;
    let spec = get_workflow_spec(workflow_id)
        .cloned()
        .ok_or_else(|| format!("Unknown workflow template: {workflow_id}"))?;

    let req_w = request.get("width").and_then(Value::as_u64).unwrap_or(1024) as u32;
    let req_h = request
        .get("height")
        .and_then(Value::as_u64)
        .unwrap_or(1024) as u32;
    let width = snap_dimension(req_w, spec.dim_step, spec.min_dim, spec.max_dim);
    let height = snap_dimension(req_h, spec.dim_step, spec.min_dim, spec.max_dim);
    let batch_size = request
        .get("batchSize")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .clamp(1, 8);
    let checkpoint = request
        .get("checkpoint")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let prompt = request
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let negative_prompt = request
        .get("negativePrompt")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let loras = request
        .get("loras")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let denoise = request
        .get("denoise")
        .and_then(Value::as_f64)
        .unwrap_or(0.55)
        .clamp(0.05, 1.0);

    if let Some(video_spec) = get_video_spec(spec.id) {
        let graph = build_video_prompt_graph(
            request,
            &spec,
            video_spec,
            uploaded_input,
            available_models,
            filename_prefix,
            resolved_seed,
            width,
            height,
        )?;
        return Ok((spec, graph));
    }

    let mut graph = Map::new();

    if spec.mode == "upscale" {
        let input_name = uploaded_input.ok_or_else(|| {
            "Input image must be uploaded to ComfyUI before building upscale graph.".to_string()
        })?;
        let preset_upscaler = find_preset_upscaler(
            request
                .get("upscale")
                .and_then(|u| u.get("preset"))
                .and_then(Value::as_str),
            available_models,
        );
        let target_scale = request
            .get("upscale")
            .and_then(|u| u.get("scale"))
            .and_then(Value::as_f64)
            .unwrap_or(4.0)
            .clamp(1.25, 4.0);
        let upscaler_name = preset_upscaler.unwrap_or_else(|| {
            request
                .get("upscale")
                .and_then(|u| u.get("upscaler"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(IMAGE_UPSCALER_LANCZOS)
                .to_string()
        });
        let use_model_upscaler = supports_upscale_model && upscaler_name != IMAGE_UPSCALER_LANCZOS;

        if is_refiner_upscale(request) {
            let refiner_ckpt = resolve_refiner_checkpoint(request);
            if refiner_ckpt.is_empty() {
                return Err("Alchemy Refiner requires a checkpoint for the refining pass.".into());
            }
            let refiner_resolved = resolve_model_relative_path(&refiner_ckpt, available_models);
            let refiner_arch = resolve_architecture_for(&refiner_ckpt, available_models);
            let refiner_vae = resolve_requested_vae(request, refiner_arch, available_models);
            let target_w =
                (((f64::from(width) * target_scale) / 8.0).round() as u32 * 8).clamp(64, 4096);
            let target_h =
                (((f64::from(height) * target_scale) / 8.0).round() as u32 * 8).clamp(64, 4096);

            graph.insert(
                "11".into(),
                json!({
                    "class_type": "LoadImage",
                    "inputs": { "image": input_name }
                }),
            );
            let mut upscaled_ref = json!(["11", 0]);
            if use_model_upscaler {
                graph.insert(
                    "14".into(),
                    json!({
                        "class_type": "UpscaleModelLoader",
                        "inputs": { "model_name": upscaler_name }
                    }),
                );
                graph.insert(
                    "15".into(),
                    json!({
                        "class_type": "ImageUpscaleWithModel",
                        "inputs": { "upscale_model": ["14", 0], "image": ["11", 0] }
                    }),
                );
                upscaled_ref = json!(["15", 0]);
            }
            graph.insert(
                "16".into(),
                json!({
                    "class_type": "ImageScale",
                    "inputs": {
                        "image": upscaled_ref,
                        "upscale_method": "lanczos",
                        "width": target_w,
                        "height": target_h,
                        "crop": "disabled"
                    }
                }),
            );
            graph.insert(
                "4".into(),
                json!({
                    "class_type": "CheckpointLoaderSimple",
                    "inputs": { "ckpt_name": refiner_resolved }
                }),
            );
            let mut model_ref = json!(["4", 0]);
            let mut clip_ref = json!(["4", 1]);
            let mut vae_ref = json!(["4", 2]);
            if let Some(vae_name) = refiner_vae {
                graph.insert(
                    "10".into(),
                    json!({
                        "class_type": "VAELoader",
                        "inputs": { "vae_name": vae_name }
                    }),
                );
                vae_ref = json!(["10", 0]);
            }
            for (idx, lora) in loras.iter().take(2).enumerate() {
                let node_id = format!("2{idx}");
                let lora_name = resolve_model_relative_path(
                    lora["name"].as_str().unwrap_or_default(),
                    available_models,
                );
                graph.insert(
                    node_id.clone(),
                    json!({
                        "class_type": "LoraLoader",
                        "inputs": {
                            "lora_name": lora_name,
                            "strength_model": lora["strengthModel"].as_f64().unwrap_or(0.85),
                            "strength_clip": lora["strengthClip"].as_f64().unwrap_or(0.85),
                            "model": model_ref,
                            "clip": clip_ref
                        }
                    }),
                );
                model_ref = json!([node_id, 0]);
                clip_ref = json!([node_id, 1]);
            }
            graph.insert(
                "6".into(),
                json!({
                    "class_type": "CLIPTextEncode",
                    "inputs": { "text": prompt, "clip": clip_ref }
                }),
            );
            graph.insert(
                "7".into(),
                json!({
                    "class_type": "CLIPTextEncode",
                    "inputs": { "text": negative_prompt, "clip": clip_ref }
                }),
            );
            graph.insert(
                "17".into(),
                json!({
                    "class_type": "VAEEncode",
                    "inputs": { "pixels": ["16", 0], "vae": vae_ref }
                }),
            );
            let refiner_steps = request
                .get("upscale")
                .and_then(|u| u.get("steps"))
                .and_then(Value::as_u64)
                .unwrap_or(20)
                .clamp(4, 60);
            let creativity = request
                .get("upscale")
                .and_then(|u| u.get("creativity"))
                .and_then(Value::as_f64)
                .unwrap_or(0.35)
                .clamp(REFINER_CREATIVITY_MIN, REFINER_CREATIVITY_MAX);
            graph.insert(
                "18".into(),
                json!({
                    "class_type": "KSampler",
                    "inputs": {
                        "seed": resolved_seed,
                        "steps": refiner_steps,
                        "cfg": request["cfg"],
                        "sampler_name": "dpmpp_2m_sde",
                        "scheduler": "karras",
                        "denoise": creativity,
                        "model": model_ref,
                        "positive": ["6", 0],
                        "negative": ["7", 0],
                        "latent_image": ["17", 0]
                    }
                }),
            );
            graph.insert(
                "8".into(),
                json!({
                    "class_type": "VAEDecode",
                    "inputs": { "samples": ["18", 0], "vae": vae_ref }
                }),
            );
            graph.insert(
                "9".into(),
                json!({
                    "class_type": "SaveImage",
                    "inputs": { "filename_prefix": filename_prefix, "images": ["8", 0] }
                }),
            );
            return Ok((spec, Value::Object(graph)));
        }

        graph.insert(
            "11".into(),
            json!({
                "class_type": "LoadImage",
                "inputs": { "image": input_name }
            }),
        );
        let mut final_ref = json!(["11", 0]);
        if use_model_upscaler {
            graph.insert(
                "14".into(),
                json!({
                    "class_type": "UpscaleModelLoader",
                    "inputs": { "model_name": upscaler_name }
                }),
            );
            graph.insert(
                "15".into(),
                json!({
                    "class_type": "ImageUpscaleWithModel",
                    "inputs": { "upscale_model": ["14", 0], "image": ["11", 0] }
                }),
            );
            final_ref = json!(["15", 0]);
            let base_name = Path::new(&upscaler_name)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&upscaler_name)
                .to_ascii_lowercase();
            let native_factor = if base_name.starts_with("2x") {
                2.0
            } else {
                4.0
            };
            let relative_scale = ((target_scale / native_factor) * 10_000.0).round() / 10_000.0;
            if (relative_scale - 1.0).abs() > 0.001 {
                graph.insert(
                    "16".into(),
                    json!({
                        "class_type": "ImageScaleBy",
                        "inputs": {
                            "image": final_ref,
                            "upscale_method": "lanczos",
                            "scale_by": relative_scale
                        }
                    }),
                );
                final_ref = json!(["16", 0]);
            }
        } else {
            let scale_by = (target_scale * 10_000.0).round() / 10_000.0;
            graph.insert(
                "16".into(),
                json!({
                    "class_type": "ImageScaleBy",
                    "inputs": {
                        "image": ["11", 0],
                        "upscale_method": "lanczos",
                        "scale_by": scale_by
                    }
                }),
            );
            final_ref = json!(["16", 0]);
        }
        graph.insert(
            "9".into(),
            json!({
                "class_type": "SaveImage",
                "inputs": { "filename_prefix": filename_prefix, "images": final_ref }
            }),
        );
        return Ok((spec, Value::Object(graph)));
    }

    if workflow_id == "t2i_z_image_turbo" {
        let qwen_clip = available_models
            .iter()
            .find(|m| {
                m.category == "text_encoder" && m.name.to_ascii_lowercase().contains("qwen_3_4b")
            })
            .map(|m| m.relative_path.clone())
            .unwrap_or_else(|| "qwen_3_4b.safetensors".into());
        let ae_vae = resolve_requested_vae(request, "z_image", available_models)
            .or_else(|| resolve_auto_vae_name("z_image", available_models))
            .unwrap_or_else(|| "ae.safetensors".into());
        let unet = resolve_model_relative_path(checkpoint, available_models);

        graph.insert(
            "28".into(),
            json!({ "class_type": "UNETLoader", "inputs": { "unet_name": unet, "weight_dtype": "default" } }),
        );
        graph.insert(
            "30".into(),
            json!({ "class_type": "CLIPLoader", "inputs": { "clip_name": qwen_clip, "type": "lumina2", "device": "default" } }),
        );
        graph.insert(
            "29".into(),
            json!({ "class_type": "VAELoader", "inputs": { "vae_name": ae_vae } }),
        );
        graph.insert(
            "11".into(),
            json!({ "class_type": "ModelSamplingAuraFlow", "inputs": { "shift": 3, "model": ["28", 0] } }),
        );
        let mut model_out = json!(["11", 0]);
        let mut clip_out = json!(["30", 0]);
        for (idx, lora) in loras.iter().take(spec.max_loras).enumerate() {
            let node_id = format!("5{idx}");
            let lora_name = resolve_model_relative_path(
                lora["name"].as_str().unwrap_or_default(),
                available_models,
            );
            graph.insert(
                node_id.clone(),
                json!({
                    "class_type": "LoraLoader",
                    "inputs": {
                        "lora_name": lora_name,
                        "strength_model": lora["strengthModel"].as_f64().unwrap_or(0.85),
                        "strength_clip": lora["strengthClip"].as_f64().unwrap_or(0.85),
                        "model": model_out,
                        "clip": clip_out
                    }
                }),
            );
            model_out = json!([node_id, 0]);
            clip_out = json!([node_id, 1]);
        }
        graph.insert(
            "27".into(),
            json!({ "class_type": "CLIPTextEncode", "inputs": { "text": prompt, "clip": clip_out } }),
        );
        graph.insert(
            "33".into(),
            json!({ "class_type": "ConditioningZeroOut", "inputs": { "conditioning": ["27", 0] } }),
        );
        graph.insert(
            "13".into(),
            json!({ "class_type": "EmptySD3LatentImage", "inputs": { "width": width, "height": height, "batch_size": batch_size } }),
        );
        graph.insert(
            "3".into(),
            json!({
                "class_type": "KSampler",
                "inputs": {
                    "seed": resolved_seed,
                    "steps": request["steps"],
                    "cfg": request["cfg"],
                    "sampler_name": request["sampler"],
                    "scheduler": request["scheduler"],
                    "denoise": 1.0,
                    "model": model_out,
                    "positive": ["27", 0],
                    "negative": ["33", 0],
                    "latent_image": ["13", 0]
                }
            }),
        );
        graph.insert(
            "8".into(),
            json!({ "class_type": "VAEDecode", "inputs": { "samples": ["3", 0], "vae": ["29", 0] } }),
        );
        graph.insert(
            "9".into(),
            json!({ "class_type": "SaveImage", "inputs": { "filename_prefix": filename_prefix, "images": ["8", 0] } }),
        );
        attach_hires_fix_pass(
            &mut graph,
            HiresFixPass {
                spec: &spec,
                request,
                resolved_seed,
                base_width: width,
                base_height: height,
                model_ref: model_out,
                positive_ref: json!(["27", 0]),
                negative_ref: json!(["33", 0]),
                vae_ref: json!(["29", 0]),
                supports_upscale_model,
            },
        );
        return Ok((spec, Value::Object(graph)));
    }

    if is_moss_workflow(workflow_id) {
        let qwen_clip = available_models
            .iter()
            .find(|m| {
                let n = m.name.to_ascii_lowercase();
                m.category == "text_encoder"
                    && (n.contains("qwen3.5_9b")
                        || n.contains("qwen3.5-9b")
                        || n.contains("qwen3_5_9b")
                        || n.contains("qwen35_9b"))
            })
            .map(|m| m.relative_path.clone())
            .unwrap_or_else(|| "qwen3.5_9b_w4a8_gptq.safetensors".into());
        let flux2_vae = resolve_requested_vae(request, "moss_image", available_models)
            .or_else(|| resolve_auto_vae_name("moss_image", available_models))
            .unwrap_or_else(|| "flux2-vae_small.safetensors".into());
        let unet = resolve_model_relative_path(checkpoint, available_models);

        graph.insert(
            "28".into(),
            json!({ "class_type": "UNETLoader", "inputs": { "unet_name": unet, "weight_dtype": "default" } }),
        );
        graph.insert(
            "30".into(),
            json!({ "class_type": "CLIPLoader", "inputs": { "clip_name": qwen_clip, "type": "moss_image", "device": "default" } }),
        );
        graph.insert(
            "29".into(),
            json!({ "class_type": "VAELoader", "inputs": { "vae_name": flux2_vae } }),
        );

        let mut model_ref = json!(["28", 0]);
        let clip_ref = json!(["30", 0]);
        for (idx, lora) in loras.iter().take(spec.max_loras).enumerate() {
            let node_id = format!("4{idx}");
            let lora_name = resolve_model_relative_path(
                lora["name"].as_str().unwrap_or_default(),
                available_models,
            );
            graph.insert(
                node_id.clone(),
                json!({
                    "class_type": "LoraLoaderModelOnly",
                    "inputs": {
                        "lora_name": lora_name,
                        "strength_model": lora["strengthModel"].as_f64().unwrap_or(0.85),
                        "model": model_ref
                    }
                }),
            );
            model_ref = json!([node_id, 0]);
        }

        if spec.mode == "img2img" {
            let input_name = uploaded_input.ok_or_else(|| {
                "MOSS-Image edit/control workflows require an input image.".to_string()
            })?;
            let is_edit = workflow_id == "i2i_moss_image_edit";
            graph.insert(
                "10".into(),
                json!({ "class_type": "LoadImage", "inputs": { "image": input_name } }),
            );
            graph.insert(
                "11".into(),
                json!({
                    "class_type": "ImageScale",
                    "inputs": {
                        "image": ["10", 0],
                        "upscale_method": "lanczos",
                        "width": width,
                        "height": height,
                        "crop": "disabled"
                    }
                }),
            );
            let adapter_lora = available_models
                .iter()
                .find(|m| {
                    let n = m.name.to_ascii_lowercase();
                    m.category == "lora"
                        && if is_edit {
                            n.contains("moss_image_edit_lora")
                                || (n.contains("moss") && n.contains("edit"))
                        } else {
                            n.contains("moss_image_color_depth_control")
                                || (n.contains("moss") && n.contains("control"))
                        }
                })
                .map(|m| m.relative_path.clone())
                .unwrap_or_else(|| {
                    if is_edit {
                        "moss_image_edit_lora_rank_64_bf16.safetensors".into()
                    } else {
                        "moss_image_color_depth_control.safetensors".into()
                    }
                });
            graph.insert(
                "45".into(),
                json!({
                    "class_type": "LoraLoaderModelOnly",
                    "inputs": { "lora_name": adapter_lora, "strength_model": 1, "model": model_ref }
                }),
            );
            model_ref = json!(["45", 0]);

            let neg = if negative_prompt.trim().is_empty() {
                MOSS_DEFAULT_NEGATIVE
            } else {
                negative_prompt
            };
            if is_edit {
                graph.insert(
                    "31".into(),
                    json!({
                        "class_type": "SkipLayerGuidanceDiTSimple",
                        "inputs": {
                            "model": model_ref,
                            "double_layers": "",
                            "single_layers": "22",
                            "start_percent": 0,
                            "end_percent": 1
                        }
                    }),
                );
                graph.insert(
                    "27".into(),
                    json!({
                        "class_type": "TextEncodeMOSSImageEdit",
                        "inputs": {
                            "clip": clip_ref,
                            "prompt": prompt,
                            "edit_format": "Moss-Image-Edit",
                            "images.image_0": ["11", 0],
                            "image_strength": 1,
                            "vae": ["29", 0]
                        }
                    }),
                );
                graph.insert(
                    "33".into(),
                    json!({
                        "class_type": "TextEncodeMOSSImageEdit",
                        "inputs": {
                            "clip": clip_ref,
                            "prompt": neg,
                            "edit_format": "Moss-Image-Edit",
                            "images.image_0": ["11", 0],
                            "image_strength": 1,
                            "vae": ["29", 0]
                        }
                    }),
                );
                graph.insert(
                    "13".into(),
                    json!({ "class_type": "EmptyFlux2LatentImage", "inputs": { "width": width, "height": height, "batch_size": batch_size } }),
                );
                graph.insert(
                    "3".into(),
                    json!({
                        "class_type": "KSampler",
                        "inputs": {
                            "seed": resolved_seed,
                            "steps": request["steps"],
                            "cfg": request["cfg"],
                            "sampler_name": request["sampler"],
                            "scheduler": request["scheduler"],
                            "denoise": 1.0,
                            "model": ["31", 0],
                            "positive": ["27", 0],
                            "negative": ["33", 0],
                            "latent_image": ["13", 0]
                        }
                    }),
                );
                graph.insert(
                    "8".into(),
                    json!({ "class_type": "VAEDecode", "inputs": { "samples": ["3", 0], "vae": ["29", 0] } }),
                );
                graph.insert(
                    "9".into(),
                    json!({ "class_type": "SaveImage", "inputs": { "filename_prefix": filename_prefix, "images": ["8", 0] } }),
                );
            } else {
                let is_depth = workflow_id == "i2i_moss_image_depth_control";
                graph.insert(
                    "46".into(),
                    json!({ "class_type": "TemporalScoreRescaling", "inputs": { "model": model_ref, "tsr_k": 0.95, "tsr_sigma": 1 } }),
                );
                graph.insert(
                    "47".into(),
                    json!({ "class_type": "ModelSamplingAuraFlow", "inputs": { "model": ["46", 0], "shift": 5, "sampling": "flow" } }),
                );
                graph.insert(
                    "31".into(),
                    json!({
                        "class_type": "SkipLayerGuidanceDiTSimple",
                        "inputs": { "model": ["47", 0], "double_layers": "", "single_layers": "24", "start_percent": 0, "end_percent": 1 }
                    }),
                );
                graph.insert(
                    "27".into(),
                    json!({ "class_type": "CLIPTextEncode", "inputs": { "text": prompt, "clip": clip_ref } }),
                );
                graph.insert(
                    "33".into(),
                    json!({ "class_type": "CLIPTextEncode", "inputs": { "text": neg, "clip": clip_ref } }),
                );
                let map_key = if is_depth { "depth_map" } else { "color_map" };
                graph.insert(
                    "48".into(),
                    json!({
                        "class_type": "MOSSImageControl",
                        "inputs": {
                            "positive": ["27", 0],
                            "negative": ["33", 0],
                            "vae": ["29", 0],
                            "strength": 1,
                            "start_percent": 0,
                            "end_percent": 0.6,
                            map_key: ["11", 0]
                        }
                    }),
                );
                graph.insert(
                    "49".into(),
                    json!({ "class_type": "EmptyFlux2LatentImage", "inputs": { "width": width, "height": height, "batch_size": batch_size } }),
                );
                graph.insert(
                    "50".into(),
                    json!({ "class_type": "BasicScheduler", "inputs": { "model": ["31", 0], "scheduler": request["scheduler"], "steps": request["steps"], "denoise": 1 } }),
                );
                graph.insert(
                    "51".into(),
                    json!({ "class_type": "SamplerER_SDE", "inputs": { "solver_type": "ER-SDE", "max_stage": 3, "eta": 1, "s_noise": 1.05 } }),
                );
                graph.insert(
                    "52".into(),
                    json!({
                        "class_type": "SamplerCustom",
                        "inputs": {
                            "model": ["31", 0],
                            "add_noise": true,
                            "noise_seed": resolved_seed,
                            "cfg": request["cfg"],
                            "positive": ["48", 0],
                            "negative": ["48", 1],
                            "sampler": ["51", 0],
                            "sigmas": ["50", 0],
                            "latent_image": ["49", 0]
                        }
                    }),
                );
                graph.insert(
                    "3".into(),
                    json!({ "class_type": "VAEDecode", "inputs": { "samples": ["52", 0], "vae": ["29", 0] } }),
                );
                graph.insert(
                    "9".into(),
                    json!({ "class_type": "SaveImage", "inputs": { "filename_prefix": filename_prefix, "images": ["3", 0] } }),
                );
            }
            return Ok((spec, Value::Object(graph)));
        }

        if workflow_id == "t2i_moss_image_turbo" {
            let has_turbo = loras.iter().any(|l| {
                let n = l["name"].as_str().unwrap_or_default().to_ascii_lowercase();
                n.contains("4_step") || n.contains("4step") || n.contains("turbo")
            });
            if !has_turbo {
                let turbo_lora = available_models
                    .iter()
                    .find(|m| {
                        let n = m.name.to_ascii_lowercase();
                        m.category == "lora"
                            && n.contains("moss")
                            && (n.contains("4_step") || n.contains("4step"))
                    })
                    .map(|m| m.relative_path.clone())
                    .unwrap_or_else(|| {
                        "moss_image_sft_4_steps_lora_v2_600_avg_rank_72_bf16.safetensors".into()
                    });
                graph.insert(
                    "4_turbo".into(),
                    json!({
                        "class_type": "LoraLoaderModelOnly",
                        "inputs": { "lora_name": turbo_lora, "strength_model": 1.0, "model": model_ref }
                    }),
                );
                model_ref = json!(["4_turbo", 0]);
            }
        }

        let effective_cfg = request.get("cfg").and_then(Value::as_f64).unwrap_or(1.0);
        // At CFG <= 1.0 (Turbo / distilled SFT presets), guidance is disabled:
        // SkipLayerGuidanceDiTSimple and encoding a negative prompt waste GPU time
        // and Qwen3.5-9B passes without affecting output. Verified 1.65x faster
        // on RTX 4070 Ti SUPER (2.95s -> 1.79s avg, 1024px 4-step uncached).
        let skip_cfg_guidance = effective_cfg <= 1.001;
        let final_model_ref = if skip_cfg_guidance {
            model_ref
        } else {
            graph.insert(
                "31".into(),
                json!({
                    "class_type": "SkipLayerGuidanceDiTSimple",
                    "inputs": {
                        "model": model_ref,
                        "double_layers": "",
                        "single_layers": "22",
                        "start_percent": 0,
                        "end_percent": 0.5
                    }
                }),
            );
            json!(["31", 0])
        };
        let mut positive_node = "27";
        let mut positive_text = prompt.to_string();
        if workflow_id == "t2i_moss_image_layout" {
            let layout_raw = request
                .get("layoutJson")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("[]");
            if layout_raw.starts_with('{') {
                positive_text = layout_raw.to_string();
            } else {
                graph.insert(
                    "50".into(),
                    json!({
                        "class_type": "CreateBoundingBoxes",
                        "inputs": { "width": width, "height": height, "editor_state": {}, "bboxes": layout_raw }
                    }),
                );
                graph.insert(
                    "51".into(),
                    json!({
                        "class_type": "MOSSImageLayoutPrompt",
                        "inputs": { "prompt": prompt, "element": ["50", 2], "width": width, "height": height, "character_boxes": "" }
                    }),
                );
                graph.insert(
                    "52".into(),
                    json!({ "class_type": "CLIPTextEncode", "inputs": { "text": ["51", 0], "clip": clip_ref } }),
                );
                positive_text.clear();
                positive_node = "52";
            }
        }
        if positive_node == "27" {
            graph.insert(
                "27".into(),
                json!({ "class_type": "CLIPTextEncode", "inputs": { "text": positive_text, "clip": clip_ref } }),
            );
        }
        if skip_cfg_guidance {
            graph.insert(
                "33".into(),
                json!({ "class_type": "ConditioningZeroOut", "inputs": { "conditioning": [positive_node, 0] } }),
            );
        } else {
            let neg = if negative_prompt.trim().is_empty() {
                MOSS_DEFAULT_NEGATIVE
            } else {
                negative_prompt
            };
            graph.insert(
                "33".into(),
                json!({ "class_type": "CLIPTextEncode", "inputs": { "text": neg, "clip": clip_ref } }),
            );
        }
        graph.insert(
            "13".into(),
            json!({ "class_type": "EmptyFlux2LatentImage", "inputs": { "width": width, "height": height, "batch_size": batch_size } }),
        );
        graph.insert(
            "3".into(),
            json!({
                "class_type": "KSampler",
                "inputs": {
                    "seed": resolved_seed,
                    "steps": request["steps"],
                    "cfg": request["cfg"],
                    "sampler_name": request["sampler"],
                    "scheduler": request["scheduler"],
                    "denoise": 1.0,
                    "model": final_model_ref,
                    "positive": [positive_node, 0],
                    "negative": ["33", 0],
                    "latent_image": ["13", 0]
                }
            }),
        );
        graph.insert(
            "8".into(),
            json!({ "class_type": "VAEDecode", "inputs": { "samples": ["3", 0], "vae": ["29", 0] } }),
        );
        graph.insert(
            "9".into(),
            json!({ "class_type": "SaveImage", "inputs": { "filename_prefix": filename_prefix, "images": ["8", 0] } }),
        );
        attach_hires_fix_pass(
            &mut graph,
            HiresFixPass {
                spec: &spec,
                request,
                resolved_seed,
                base_width: width,
                base_height: height,
                model_ref: json!(["31", 0]),
                positive_ref: json!([positive_node, 0]),
                negative_ref: json!(["33", 0]),
                vae_ref: json!(["29", 0]),
                supports_upscale_model,
            },
        );
        return Ok((spec, Value::Object(graph)));
    }

    if is_anima_workflow(workflow_id) {
        let qwen_clip = available_models
            .iter()
            .find(|m| {
                m.category == "text_encoder" && m.name.to_ascii_lowercase().contains("qwen_3_06b")
            })
            .map(|m| m.relative_path.clone())
            .unwrap_or_else(|| "qwen_3_06b_base.safetensors".into());
        let anima_vae = resolve_requested_vae(request, "anima", available_models)
            .or_else(|| {
                available_models
                    .iter()
                    .find(|m| {
                        m.category == "vae"
                            && m.name.to_ascii_lowercase().contains("qwen_image_vae")
                    })
                    .map(|m| m.relative_path.clone())
            })
            .unwrap_or_else(|| "qwen_image_vae.safetensors".into());
        let unet = resolve_model_relative_path(checkpoint, available_models);

        graph.insert(
            "28".into(),
            json!({ "class_type": "UNETLoader", "inputs": { "unet_name": unet, "weight_dtype": "default" } }),
        );
        graph.insert(
            "30".into(),
            json!({ "class_type": "CLIPLoader", "inputs": { "clip_name": qwen_clip, "type": "stable_diffusion", "device": "default" } }),
        );
        graph.insert(
            "29".into(),
            json!({ "class_type": "VAELoader", "inputs": { "vae_name": anima_vae } }),
        );
        let mut model_ref = json!(["28", 0]);
        for (idx, lora) in loras.iter().take(spec.max_loras).enumerate() {
            let node_id = format!("4{idx}");
            let lora_name = resolve_model_relative_path(
                lora["name"].as_str().unwrap_or_default(),
                available_models,
            );
            graph.insert(
                node_id.clone(),
                json!({
                    "class_type": "LoraLoaderModelOnly",
                    "inputs": {
                        "lora_name": lora_name,
                        "strength_model": lora["strengthModel"].as_f64().unwrap_or(0.85),
                        "model": model_ref
                    }
                }),
            );
            model_ref = json!([node_id, 0]);
        }
        if let Some(shift) = request
            .get("modelShift")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(0.5, 12.0))
        {
            graph.insert(
                "31".into(),
                json!({
                    "class_type": "ModelSamplingAuraFlow",
                    "inputs": {
                        "model": model_ref,
                        "shift": shift
                    }
                }),
            );
            model_ref = json!(["31", 0]);
        }
        let neg = if negative_prompt.trim().is_empty() {
            ANIMA_DEFAULT_NEGATIVE
        } else {
            negative_prompt
        };
        graph.insert(
            "6".into(),
            json!({ "class_type": "CLIPTextEncode", "inputs": { "text": prompt, "clip": ["30", 0] } }),
        );
        graph.insert(
            "7".into(),
            json!({ "class_type": "CLIPTextEncode", "inputs": { "text": neg, "clip": ["30", 0] } }),
        );

        let (latent_ref, eff_denoise, composite_mask) = build_img2img_or_empty_latent(
            &mut graph,
            &spec,
            request,
            uploaded_input,
            uploaded_mask,
            width,
            height,
            batch_size,
            denoise,
            json!(["29", 0]),
        )?;
        graph.insert(
            "3".into(),
            json!({
                "class_type": "KSampler",
                "inputs": {
                    "seed": resolved_seed,
                    "steps": request["steps"],
                    "cfg": request["cfg"],
                    "sampler_name": request["sampler"],
                    "scheduler": request["scheduler"],
                    "denoise": eff_denoise,
                    "model": model_ref,
                    "positive": ["6", 0],
                    "negative": ["7", 0],
                    "latent_image": latent_ref
                }
            }),
        );
        graph.insert(
            "8".into(),
            json!({ "class_type": "VAEDecode", "inputs": { "samples": ["3", 0], "vae": ["29", 0] } }),
        );
        let mut out_img = json!(["8", 0]);
        if let Some(mask_ref) = composite_mask {
            graph.insert(
                "16".into(),
                json!({
                    "class_type": "ImageCompositeMasked",
                    "inputs": {
                        "destination": ["12", 0],
                        "source": ["8", 0],
                        "x": 0,
                        "y": 0,
                        "resize_source": false,
                        "mask": mask_ref
                    }
                }),
            );
            out_img = json!(["16", 0]);
        }
        graph.insert(
            "9".into(),
            json!({ "class_type": "SaveImage", "inputs": { "filename_prefix": filename_prefix, "images": out_img } }),
        );
        attach_hires_fix_pass(
            &mut graph,
            HiresFixPass {
                spec: &spec,
                request,
                resolved_seed,
                base_width: width,
                base_height: height,
                model_ref,
                positive_ref: json!(["6", 0]),
                negative_ref: json!(["7", 0]),
                vae_ref: json!(["29", 0]),
                supports_upscale_model,
            },
        );
        return Ok((spec, Value::Object(graph)));
    }

    if is_krea2_workflow(workflow_id) {
        let qwen_clip = available_models
            .iter()
            .find(|m| {
                let n = m.name.to_ascii_lowercase();
                m.category == "text_encoder"
                    && (n.contains("qwen3vl_4b") || n.contains("qwen3vl-4b"))
            })
            .map(|m| m.relative_path.clone())
            .unwrap_or_else(|| "qwen3vl_4b_fp8_scaled.safetensors".into());
        let ae_vae = resolve_requested_vae(request, "krea2", available_models)
            .or_else(|| {
                available_models
                    .iter()
                    .find(|m| m.category == "vae" && m.name.to_ascii_lowercase().contains("ae"))
                    .map(|m| m.relative_path.clone())
            })
            .unwrap_or_else(|| "ae.safetensors".into());
        let model_rec = find_model(available_models, checkpoint);
        let is_diffusion = model_rec.is_some_and(|m| m.category == "diffusion_model");
        let resolved_model = resolve_model_relative_path(checkpoint, available_models);

        if is_diffusion {
            graph.insert(
                "28".into(),
                json!({ "class_type": "UNETLoader", "inputs": { "unet_name": resolved_model, "weight_dtype": "default" } }),
            );
        } else {
            graph.insert(
                "28".into(),
                json!({ "class_type": "CheckpointLoaderSimple", "inputs": { "ckpt_name": resolved_model } }),
            );
        }
        graph.insert(
            "30".into(),
            json!({ "class_type": "CLIPLoader", "inputs": { "clip_name": qwen_clip, "type": "krea2", "device": "default" } }),
        );
        graph.insert(
            "29".into(),
            json!({ "class_type": "VAELoader", "inputs": { "vae_name": ae_vae } }),
        );
        let mut model_ref = json!(["28", 0]);
        let mut clip_ref = json!(["30", 0]);
        for (idx, lora) in loras.iter().take(spec.max_loras).enumerate() {
            let node_id = format!("4{idx}");
            let lora_name = resolve_model_relative_path(
                lora["name"].as_str().unwrap_or_default(),
                available_models,
            );
            graph.insert(
                node_id.clone(),
                json!({
                    "class_type": "LoraLoader",
                    "inputs": {
                        "lora_name": lora_name,
                        "strength_model": lora["strengthModel"].as_f64().unwrap_or(0.85),
                        "strength_clip": lora["strengthClip"].as_f64().unwrap_or(0.85),
                        "model": model_ref,
                        "clip": clip_ref
                    }
                }),
            );
            model_ref = json!([node_id, 0]);
            clip_ref = json!([node_id, 1]);
        }
        let neg = if negative_prompt.trim().is_empty() {
            "worst quality, low quality, blurry"
        } else {
            negative_prompt
        };
        graph.insert(
            "6".into(),
            json!({ "class_type": "CLIPTextEncode", "inputs": { "text": prompt, "clip": clip_ref } }),
        );
        graph.insert(
            "7".into(),
            json!({ "class_type": "CLIPTextEncode", "inputs": { "text": neg, "clip": clip_ref } }),
        );
        let (latent_ref, eff_denoise) = if spec.mode == "img2img" {
            let input_name = uploaded_input.ok_or_else(|| {
                "Krea 2 image-to-image workflow requires an input image.".to_string()
            })?;
            graph.insert(
                "10".into(),
                json!({ "class_type": "LoadImage", "inputs": { "image": input_name } }),
            );
            graph.insert(
                "11".into(),
                json!({
                    "class_type": "ImageScale",
                    "inputs": { "image": ["10", 0], "upscale_method": "lanczos", "width": width, "height": height, "crop": "center" }
                }),
            );
            graph.insert(
                "12".into(),
                json!({ "class_type": "VAEEncode", "inputs": { "pixels": ["11", 0], "vae": ["29", 0] } }),
            );
            (json!(["12", 0]), denoise)
        } else {
            graph.insert(
                "5".into(),
                json!({ "class_type": "EmptySD3LatentImage", "inputs": { "width": width, "height": height, "batch_size": 1 } }),
            );
            (json!(["5", 0]), 1.0)
        };
        graph.insert(
            "3".into(),
            json!({
                "class_type": "KSampler",
                "inputs": {
                    "seed": resolved_seed,
                    "steps": request["steps"],
                    "cfg": request["cfg"],
                    "sampler_name": request["sampler"],
                    "scheduler": request["scheduler"],
                    "denoise": eff_denoise,
                    "model": model_ref,
                    "positive": ["6", 0],
                    "negative": ["7", 0],
                    "latent_image": latent_ref
                }
            }),
        );
        graph.insert(
            "8".into(),
            json!({ "class_type": "VAEDecode", "inputs": { "samples": ["3", 0], "vae": ["29", 0] } }),
        );
        graph.insert(
            "9".into(),
            json!({ "class_type": "SaveImage", "inputs": { "filename_prefix": filename_prefix, "images": ["8", 0] } }),
        );
        attach_hires_fix_pass(
            &mut graph,
            HiresFixPass {
                spec: &spec,
                request,
                resolved_seed,
                base_width: width,
                base_height: height,
                model_ref,
                positive_ref: json!(["6", 0]),
                negative_ref: json!(["7", 0]),
                vae_ref: json!(["29", 0]),
                supports_upscale_model,
            },
        );
        return Ok((spec, Value::Object(graph)));
    }

    // Standard CheckpointLoaderSimple pipelines (SDXL / Illustrious / SD 1.5, txt2img & img2img)
    let resolved_ckpt = resolve_model_relative_path(checkpoint, available_models);
    graph.insert(
        "4".into(),
        json!({ "class_type": "CheckpointLoaderSimple", "inputs": { "ckpt_name": resolved_ckpt } }),
    );
    let mut model_ref = json!(["4", 0]);
    let mut clip_ref = json!(["4", 1]);
    let mut vae_ref = json!(["4", 2]);

    let base_arch = resolve_architecture_for(checkpoint, available_models);
    if let Some(vae_name) = resolve_requested_vae(request, base_arch, available_models) {
        graph.insert(
            "10".into(),
            json!({ "class_type": "VAELoader", "inputs": { "vae_name": vae_name } }),
        );
        vae_ref = json!(["10", 0]);
    }

    let effective_max_loras = if workflow_id == "t2i_illustrious_base"
        || workflow_id == "i2i_illustrious_base"
        || (base_arch == "illustrious"
            && (workflow_id == "t2i_sdxl_base" || workflow_id == "i2i_sdxl_base"))
    {
        10
    } else {
        spec.max_loras
    };

    for (idx, lora) in loras.iter().take(effective_max_loras).enumerate() {
        let node_id = format!("2{idx}");
        let lora_name = resolve_model_relative_path(
            lora["name"].as_str().unwrap_or_default(),
            available_models,
        );
        graph.insert(
            node_id.clone(),
            json!({
                "class_type": "LoraLoader",
                "inputs": {
                    "lora_name": lora_name,
                    "strength_model": lora["strengthModel"].as_f64().unwrap_or(0.85),
                    "strength_clip": lora["strengthClip"].as_f64().unwrap_or(0.85),
                    "model": model_ref,
                    "clip": clip_ref
                }
            }),
        );
        model_ref = json!([node_id, 0]);
        clip_ref = json!([node_id, 1]);
    }

    if let Some(clip_skip) = requested_clip_skip(request, base_arch) {
        graph.insert(
            "18".into(),
            json!({
                "class_type": "CLIPSetLastLayer",
                "inputs": {
                    "clip": clip_ref.clone(),
                    "stop_at_clip_layer": -clip_skip
                }
            }),
        );
        clip_ref = json!(["18", 0]);
    }

    graph.insert(
        "6".into(),
        json!({ "class_type": "CLIPTextEncode", "inputs": { "text": prompt, "clip": clip_ref } }),
    );
    graph.insert(
        "7".into(),
        json!({ "class_type": "CLIPTextEncode", "inputs": { "text": negative_prompt, "clip": clip_ref } }),
    );

    let (latent_ref, eff_denoise, composite_mask) = build_img2img_or_empty_latent(
        &mut graph,
        &spec,
        request,
        uploaded_input,
        uploaded_mask,
        width,
        height,
        batch_size,
        denoise,
        vae_ref.clone(),
    )?;

    graph.insert(
        "3".into(),
        json!({
            "class_type": "KSampler",
            "inputs": {
                "seed": resolved_seed,
                "steps": request["steps"],
                "cfg": request["cfg"],
                "sampler_name": request["sampler"],
                "scheduler": request["scheduler"],
                "denoise": eff_denoise,
                "model": model_ref,
                "positive": ["6", 0],
                "negative": ["7", 0],
                "latent_image": latent_ref
            }
        }),
    );
    graph.insert(
        "8".into(),
        json!({ "class_type": "VAEDecode", "inputs": { "samples": ["3", 0], "vae": vae_ref } }),
    );
    let mut output_ref = json!(["8", 0]);
    if let Some(mask_ref) = composite_mask {
        graph.insert(
            "16".into(),
            json!({
                "class_type": "ImageCompositeMasked",
                "inputs": {
                    "destination": ["12", 0],
                    "source": ["8", 0],
                    "x": 0,
                    "y": 0,
                    "resize_source": false,
                    "mask": mask_ref
                }
            }),
        );
        output_ref = json!(["16", 0]);
    }
    graph.insert(
        "9".into(),
        json!({
            "class_type": "SaveImage",
            "inputs": { "filename_prefix": filename_prefix, "images": output_ref }
        }),
    );

    attach_hires_fix_pass(
        &mut graph,
        HiresFixPass {
            spec: &spec,
            request,
            resolved_seed,
            base_width: width,
            base_height: height,
            model_ref,
            positive_ref: json!(["6", 0]),
            negative_ref: json!(["7", 0]),
            vae_ref,
            supports_upscale_model,
        },
    );

    Ok((spec, Value::Object(graph)))
}

#[allow(clippy::too_many_arguments)]
fn build_img2img_or_empty_latent(
    graph: &mut Map<String, Value>,
    spec: &WorkflowSpec,
    request: &Value,
    uploaded_input: Option<&str>,
    uploaded_mask: Option<&str>,
    width: u32,
    height: u32,
    batch_size: u64,
    denoise: f64,
    vae_ref: Value,
) -> Result<(Value, f64, Option<Value>), String> {
    if spec.mode != "img2img" {
        graph.insert(
            "5".into(),
            json!({
                "class_type": "EmptyLatentImage",
                "inputs": { "width": width, "height": height, "batch_size": batch_size }
            }),
        );
        return Ok((json!(["5", 0]), 1.0, None));
    }

    let input_name = uploaded_input.ok_or_else(|| {
        "Input image must be uploaded to ComfyUI before building img2img graph.".to_string()
    })?;
    graph.insert(
        "11".into(),
        json!({ "class_type": "LoadImage", "inputs": { "image": input_name } }),
    );

    if let Some(mask_name) = uploaded_mask {
        let grow_mask = request
            .get("maskGrowBy")
            .and_then(Value::as_u64)
            .unwrap_or(6);
        graph.insert(
            "12".into(),
            json!({
                "class_type": "ImageScale",
                "inputs": { "image": ["11", 0], "upscale_method": "lanczos", "width": width, "height": height, "crop": "center" }
            }),
        );
        graph.insert(
            "13".into(),
            json!({ "class_type": "LoadImage", "inputs": { "image": mask_name } }),
        );
        graph.insert(
            "14".into(),
            json!({
                "class_type": "ImageScale",
                "inputs": { "image": ["13", 0], "upscale_method": "nearest-exact", "width": width, "height": height, "crop": "center" }
            }),
        );
        graph.insert(
            "15".into(),
            json!({ "class_type": "ImageToMask", "inputs": { "image": ["14", 0], "channel": "red" } }),
        );
        graph.insert(
            "5".into(),
            json!({
                "class_type": "VAEEncodeForInpaint",
                "inputs": { "pixels": ["12", 0], "vae": vae_ref, "mask": ["15", 0], "grow_mask_by": grow_mask }
            }),
        );
        Ok((json!(["5", 0]), denoise, Some(json!(["15", 0]))))
    } else if has_outpaint_padding(request) {
        let pad = &request["outpaintPadding"];
        let pad_left = snap_dimension(pad["left"].as_u64().unwrap_or(0) as u32, 8, 0, 4096);
        let pad_right = snap_dimension(pad["right"].as_u64().unwrap_or(0) as u32, 8, 0, 4096);
        let pad_top = snap_dimension(pad["top"].as_u64().unwrap_or(0) as u32, 8, 0, 4096);
        let pad_bottom = snap_dimension(pad["bottom"].as_u64().unwrap_or(0) as u32, 8, 0, 4096);
        graph.insert(
            "12".into(),
            json!({
                "class_type": "ImagePadForOutpaint",
                "inputs": { "image": ["11", 0], "left": pad_left, "top": pad_top, "right": pad_right, "bottom": pad_bottom, "feathering": 40 }
            }),
        );
        graph.insert(
            "5".into(),
            json!({
                "class_type": "VAEEncodeForInpaint",
                "inputs": { "pixels": ["12", 0], "vae": vae_ref, "mask": ["12", 1], "grow_mask_by": 6 }
            }),
        );
        Ok((json!(["5", 0]), denoise, Some(json!(["12", 1]))))
    } else {
        graph.insert(
            "12".into(),
            json!({
                "class_type": "ImageScale",
                "inputs": { "image": ["11", 0], "upscale_method": "lanczos", "width": width, "height": height, "crop": "center" }
            }),
        );
        graph.insert(
            "5".into(),
            json!({ "class_type": "VAEEncode", "inputs": { "pixels": ["12", 0], "vae": vae_ref } }),
        );
        Ok((json!(["5", 0]), denoise, None))
    }
}

#[cfg(test)]
mod tests {
    use super::{build_comfy_prompt_graph, validate_generation_request};
    use crate::model_vault::ModelRecord;
    use serde_json::json;

    fn sample_model(relative_path: &str, category: &str, arch: &str) -> ModelRecord {
        ModelRecord {
            id: "m1".into(),
            name: relative_path.into(),
            relative_path: relative_path.into(),
            file_path: format!("C:\\models\\{relative_path}"),
            category: category.into(),
            architecture: arch.into(),
            size_bytes: 1024,
            sha256: None,
            source_root: "C:\\models".into(),
            is_duplicate: false,
            duplicate_of: None,
            is_incomplete: false,
            compatible_workflows: vec![],
            license: None,
            description: None,
            installed: true,
            last_seen_at: "2026-12-15T00:00:00Z".into(),
            metadata: None,
            discovery: None,
        }
    }

    #[test]
    fn builds_illustrious_with_ten_loras_and_hires_fix() {
        let loras: Vec<_> = (0..10)
            .map(|i| json!({ "name": format!("lora_{i}.safetensors"), "strengthModel": 0.7, "strengthClip": 0.7 }))
            .collect();
        let req = json!({
            "workflowId": "t2i_illustrious_base",
            "mode": "txt2img",
            "prompt": "anime portrait",
            "negativePrompt": "blurry",
            "checkpoint": "illustrious\\Nova.safetensors",
            "width": 1024,
            "height": 1024,
            "steps": 24,
            "cfg": 6.5,
            "sampler": "euler",
            "scheduler": "normal",
            "seed": 123,
            "randomSeed": false,
            "batchCount": 1,
            "batchSize": 1,
            "outputFormat": "png",
            "loras": loras,
            "hiresFix": { "enabled": true, "upscaler": "latent_bislerp", "scale": 1.5, "steps": 12, "denoise": 0.42 }
        });
        let (spec, graph) = build_comfy_prompt_graph(&req, None, None, &[], "kirea", 123, true)
            .expect("build graph");
        assert_eq!(spec.output_node_id, "9");
        assert_eq!(graph["29"]["class_type"], "LoraLoader");
        assert_eq!(graph["90"]["class_type"], "LatentUpscale");
        assert_eq!(graph["96"]["class_type"], "KSampler");
        assert_eq!(graph["8"]["inputs"]["samples"], json!(["96", 0]));
    }

    #[test]
    fn builds_inpaint_outpaint_upscale_and_anima_graphs() {
        let inpaint_req = json!({
            "workflowId": "i2i_sdxl_base",
            "mode": "img2img",
            "prompt": "red scarf",
            "negativePrompt": "",
            "checkpoint": "Nova.safetensors",
            "width": 1024,
            "height": 1024,
            "steps": 20,
            "cfg": 6.0,
            "sampler": "dpmpp_2m",
            "scheduler": "karras",
            "denoise": 0.75,
            "batchSize": 1,
            "loras": [],
            "inputImagePath": "in.png"
        });
        let (_, inpaint_graph) = build_comfy_prompt_graph(
            &inpaint_req,
            Some("in.png"),
            Some("mask.png"),
            &[],
            "kirea",
            7,
            true,
        )
        .expect("inpaint graph");
        assert_eq!(inpaint_graph["5"]["class_type"], "VAEEncodeForInpaint");
        assert_eq!(inpaint_graph["16"]["class_type"], "ImageCompositeMasked");

        let outpaint_req = json!({
            "workflowId": "i2i_sdxl_base",
            "mode": "img2img",
            "prompt": "extended forest",
            "negativePrompt": "",
            "checkpoint": "Nova.safetensors",
            "width": 1024,
            "height": 1024,
            "steps": 20,
            "cfg": 6.0,
            "sampler": "dpmpp_2m",
            "scheduler": "karras",
            "denoise": 0.85,
            "batchSize": 1,
            "loras": [],
            "inputImagePath": "in.png",
            "outpaintPadding": { "left": 128, "right": 128, "top": 0, "bottom": 0 }
        });
        let (_, outpaint_graph) =
            build_comfy_prompt_graph(&outpaint_req, Some("in.png"), None, &[], "kirea", 7, true)
                .expect("outpaint graph");
        assert_eq!(outpaint_graph["12"]["class_type"], "ImagePadForOutpaint");
        assert_eq!(outpaint_graph["16"]["class_type"], "ImageCompositeMasked");

        let upscale_req = json!({
            "workflowId": "upscale_model_v1",
            "mode": "upscale",
            "prompt": "",
            "negativePrompt": "",
            "checkpoint": "",
            "width": 512,
            "height": 512,
            "steps": 1,
            "cfg": 1.0,
            "sampler": "euler",
            "scheduler": "normal",
            "batchSize": 1,
            "loras": [],
            "inputImagePath": "in.png",
            "upscale": { "upscaler": "4x-UltraSharp.pth", "scale": 2 }
        });
        let (_, upscale_graph) =
            build_comfy_prompt_graph(&upscale_req, Some("in.png"), None, &[], "kirea", 1, true)
                .expect("upscale graph");
        assert_eq!(upscale_graph["14"]["class_type"], "UpscaleModelLoader");
        assert_eq!(upscale_graph["16"]["class_type"], "ImageScaleBy");

        let models = vec![
            sample_model("anima\\2.9V8.safetensors", "diffusion_model", "anima"),
            sample_model("anima\\style.safetensors", "lora", "anima"),
        ];
        let anima_req = json!({
            "workflowId": "t2i_anima_base",
            "mode": "txt2img",
            "prompt": "test",
            "negativePrompt": "",
            "checkpoint": "anima\\2.9V8.safetensors",
            "width": 1024,
            "height": 1024,
            "steps": 30,
            "cfg": 4.0,
            "sampler": "euler",
            "scheduler": "simple",
            "batchSize": 1,
            "loras": []
        });
        let issues = validate_generation_request(&anima_req, &models);
        assert!(issues.iter().all(|i| i.severity != "error"), "{issues:?}");
        let (_, anima_graph) =
            build_comfy_prompt_graph(&anima_req, None, None, &models, "kirea", 9, true)
                .expect("anima graph");
        assert_eq!(anima_graph["28"]["class_type"], "UNETLoader");
        assert_eq!(anima_graph["30"]["inputs"]["type"], "stable_diffusion");
        assert!(
            anima_graph.get("31").is_none(),
            "no ModelSamplingAuraFlow when modelShift omitted"
        );

        // Explicit modelShift inserts ModelSamplingAuraFlow node 31.
        let mut shifted_req = anima_req.clone();
        shifted_req["modelShift"] = json!(4.0);
        let (_, shifted_graph) =
            build_comfy_prompt_graph(&shifted_req, None, None, &models, "kirea", 9, true)
                .expect("shifted anima graph");
        assert_eq!(shifted_graph["31"]["class_type"], "ModelSamplingAuraFlow");
        assert_eq!(shifted_graph["31"]["inputs"]["shift"], json!(4.0));
        assert_eq!(shifted_graph["3"]["inputs"]["model"], json!(["31", 0]));

        // Anima refiner hires-fix keeps Anima sampler/scheduler instead of forcing dpmpp_2m_sde/karras.
        let mut hires_req = anima_req.clone();
        hires_req["sampler"] = json!("er_sde");
        hires_req["scheduler"] = json!("sgm_uniform");
        hires_req["hiresFix"] = json!({
            "enabled": true,
            "pipeline": "refiner",
            "upscaler": "4x-AnimeSharp.pth",
            "scale": 1.5,
            "steps": 14,
            "creativity": 0.35
        });
        let (_, hires_graph) =
            build_comfy_prompt_graph(&hires_req, None, None, &models, "kirea", 9, true)
                .expect("anima hires graph");
        assert_eq!(hires_graph["96"]["inputs"]["sampler_name"], json!("er_sde"));
        assert_eq!(
            hires_graph["96"]["inputs"]["scheduler"],
            json!("sgm_uniform")
        );

        // Quality guard warnings fire without blocking manual overrides.
        let mut bad_anima = anima_req.clone();
        bad_anima["cfg"] = json!(6.5);
        bad_anima["sampler"] = json!("dpmpp_2m_sde");
        bad_anima["scheduler"] = json!("karras");
        bad_anima["loras"] = json!([{ "name": "anima\\style.safetensors", "strengthModel": 0.85, "strengthClip": 0.85 }]);
        let bad_issues = validate_generation_request(&bad_anima, &models);
        assert!(
            bad_issues.iter().all(|i| i.severity != "error"),
            "{bad_issues:?}"
        );
        assert!(bad_issues
            .iter()
            .any(|i| i.field == "cfg" && i.severity == "warning"));
        assert!(bad_issues
            .iter()
            .any(|i| i.field == "sampler" && i.severity == "warning"));
        // 28-block Anima LoRAs are now auto-remapped natively, so no manual remap warning is emitted.
        assert!(bad_issues.iter().all(|i| i.field != "loras"));

        // Non-turbo CFG 1.0 warning & turbo CFG > 2.0 warning.
        let mut low_cfg = anima_req.clone();
        low_cfg["cfg"] = json!(1.0);
        assert!(validate_generation_request(&low_cfg, &models)
            .iter()
            .any(|i| i.field == "cfg" && i.message.contains("disables guidance")));

        let mut turbo_hot = anima_req.clone();
        turbo_hot["checkpoint"] = json!("anima\\One obsession_animaV5turbo.safetensors");
        turbo_hot["steps"] = json!(20);
        turbo_hot["cfg"] = json!(4.5);
        assert!(validate_generation_request(&turbo_hot, &models)
            .iter()
            .any(|i| i.field == "cfg" && i.message.contains("Turbo Anima")));
    }

    #[test]
    fn builds_wan_and_ltx_video_graphs_and_snaps_frames() {
        let models = vec![
            sample_model(
                "wan2.1_t2v_1.3B_fp16.safetensors",
                "diffusion_model",
                "wan_video",
            ),
            sample_model(
                "umt5_xxl_fp8_e4m3fn_scaled.safetensors",
                "text_encoder",
                "unknown",
            ),
            sample_model("wan_2.1_vae.safetensors", "vae", "unknown"),
            sample_model("ltxv-2b.safetensors", "checkpoint", "ltx_video"),
            sample_model("t5xxl_fp16.safetensors", "text_encoder", "unknown"),
        ];
        let wan_req = json!({
            "workflowId": "t2v_wan21_1_3b", "mode": "t2v", "prompt": "waves",
            "negativePrompt": "", "checkpoint": "wan2.1_t2v_1.3B_fp16.safetensors",
            "width": 832, "height": 480, "steps": 30, "cfg": 6.0,
            "sampler": "uni_pc", "scheduler": "simple", "batchSize": 1, "loras": [],
            "video": { "durationSeconds": 2.0, "fps": 16, "format": "mp4" }
        });
        let wan_issues = validate_generation_request(&wan_req, &models);
        assert!(
            wan_issues.iter().all(|i| i.severity != "error"),
            "{wan_issues:?}"
        );
        let (wan_spec, wan_graph) =
            build_comfy_prompt_graph(&wan_req, None, None, &models, "kirea", 5, true)
                .expect("wan graph");
        assert_eq!(wan_spec.output_node_id, "11");
        assert_eq!(wan_graph["1"]["class_type"], "UNETLoader");
        assert_eq!(wan_graph["2"]["inputs"]["type"], "wan");
        // 2.0s * 16fps = 32 target frames snapped to the 17+4n grid = 33.
        assert_eq!(wan_graph["7"]["inputs"]["length"], 33);
        assert_eq!(wan_graph["11"]["class_type"], "SaveVideo");

        let ltx_req = json!({
            "workflowId": "i2v_ltx_2b", "mode": "i2v", "prompt": "animate",
            "negativePrompt": "", "checkpoint": "ltxv-2b.safetensors",
            "width": 768, "height": 512, "steps": 30, "cfg": 3.0,
            "sampler": "euler", "scheduler": "normal", "batchSize": 1, "loras": [],
            "inputImagePath": "in.png",
            "video": { "durationSeconds": 4.0, "fps": 24, "format": "mp4" }
        });
        let ltx_issues = validate_generation_request(&ltx_req, &models);
        assert!(
            ltx_issues.iter().all(|i| i.severity != "error"),
            "{ltx_issues:?}"
        );
        let (_, ltx_graph) =
            build_comfy_prompt_graph(&ltx_req, Some("in.png"), None, &models, "kirea", 5, true)
                .expect("ltx i2v graph");
        // 4.0s * 24fps = 96 target frames snapped to the 25+8n grid = 97.
        assert_eq!(ltx_graph["7"]["inputs"]["length"], 97);
        assert_eq!(ltx_graph["7"]["class_type"], "LTXVImgToVideo");
        assert_eq!(ltx_graph["11"]["class_type"], "SaveVideo");

        // Wrong-category Wan checkpoint (checkpoint instead of diffusion_model) is an error.
        let bad_req = json!({
            "workflowId": "t2v_wan21_1_3b", "mode": "t2v", "prompt": "waves",
            "negativePrompt": "", "checkpoint": "ltxv-2b.safetensors",
            "width": 832, "height": 480, "steps": 30, "cfg": 6.0,
            "sampler": "uni_pc", "scheduler": "simple", "batchSize": 1, "loras": [],
            "video": { "durationSeconds": 2.0, "fps": 16, "format": "mp4" }
        });
        let bad_issues = validate_generation_request(&bad_req, &models);
        assert!(
            bad_issues.iter().any(|i| i.severity == "error"),
            "{bad_issues:?}"
        );
    }

    #[test]
    fn builds_ltx25_distilled_t2v_and_i2v_av_graphs() {
        let models = vec![
            sample_model(
                "ltx-2.5-22b-distilled-transformer-comfy-int8-convrot.safetensors",
                "diffusion_model",
                "ltx_video",
            ),
            sample_model(
                "gemma4-12b-with-proj-ltx-2.5-comfy-int8-convrot.safetensors",
                "text_encoder",
                "unknown",
            ),
            sample_model("ltx-2.5-video-vae-conv-bf16.safetensors", "vae", "unknown"),
            sample_model("ltx-2.5-audio-vae-bf16.safetensors", "vae", "unknown"),
        ];

        let t2v_req = json!({
            "workflowId": "t2v_ltx25_distilled", "mode": "t2v", "prompt": "ocean waves at sunset",
            "negativePrompt": "blurry",
            "checkpoint": "ltx-2.5-22b-distilled-transformer-comfy-int8-convrot.safetensors",
            "width": 768, "height": 448, "steps": 8, "cfg": 1.0,
            "sampler": "euler_ancestral", "scheduler": "simple", "batchSize": 1, "loras": [],
            "video": { "durationSeconds": 2.04, "fps": 24, "format": "mp4" }
        });
        let t2v_issues = validate_generation_request(&t2v_req, &models);
        assert!(
            t2v_issues.iter().all(|i| i.severity != "error"),
            "{t2v_issues:?}"
        );
        let (t2v_spec, t2v_graph) =
            build_comfy_prompt_graph(&t2v_req, None, None, &models, "kirea", 42, true)
                .expect("ltx25 t2v graph");
        assert_eq!(t2v_spec.output_node_id, "18");
        assert_eq!(t2v_graph["1"]["class_type"], "UNETLoader");
        assert_eq!(t2v_graph["2"]["inputs"]["type"], "ltxv");
        assert_eq!(
            t2v_graph["3"]["inputs"]["vae_name"],
            "ltx-2.5-video-vae-conv-bf16.safetensors"
        );
        assert_eq!(
            t2v_graph["4"]["inputs"]["vae_name"],
            "ltx-2.5-audio-vae-bf16.safetensors"
        );
        assert_eq!(t2v_graph["8"]["inputs"]["length"], 49);
        assert_eq!(t2v_graph["10"]["inputs"]["video_latent"], json!(["8", 0]));
        assert_eq!(t2v_graph["17"]["inputs"]["audio"], json!(["16", 0]));
        assert_eq!(t2v_graph["18"]["class_type"], "SaveVideo");

        let i2v_req = json!({
            "workflowId": "i2v_ltx25_distilled", "mode": "i2v", "prompt": "gentle breeze",
            "negativePrompt": "",
            "checkpoint": "ltx-2.5-22b-distilled-transformer-comfy-int8-convrot.safetensors",
            "width": 768, "height": 448, "steps": 8, "cfg": 1.0,
            "sampler": "euler_ancestral", "scheduler": "simple", "batchSize": 1, "loras": [],
            "inputImagePath": "start.png",
            "video": { "durationSeconds": 2.04, "fps": 24, "format": "mp4", "conditioningStrength": 0.75 }
        });
        let i2v_issues = validate_generation_request(&i2v_req, &models);
        assert!(
            i2v_issues.iter().all(|i| i.severity != "error"),
            "{i2v_issues:?}"
        );
        let (_, i2v_graph) = build_comfy_prompt_graph(
            &i2v_req,
            Some("start.png"),
            None,
            &models,
            "kirea",
            42,
            true,
        )
        .expect("ltx25 i2v graph");
        assert_eq!(i2v_graph["23"]["class_type"], "LTXVPreprocess");
        assert_eq!(i2v_graph["24"]["class_type"], "LTXVImgToVideoInplace");
        assert_eq!(i2v_graph["24"]["inputs"]["strength"], 0.75);
        assert_eq!(i2v_graph["10"]["inputs"]["video_latent"], json!(["24", 0]));

        // Missing audio VAE must fail validation.
        let incomplete = &models[..3];
        let missing_issues = validate_generation_request(&t2v_req, incomplete);
        assert!(
            missing_issues.iter().any(|i| i.severity == "error"
                && i.message.contains("ltx-2.5-audio-vae-bf16.safetensors")),
            "{missing_issues:?}"
        );
    }

    #[test]
    fn split_pipeline_validation_warns_when_companion_artifacts_missing() {
        let missing_models = vec![
            sample_model("anima\\2.9V8.safetensors", "diffusion_model", "anima"),
            sample_model("krea2\\lustify.safetensors", "checkpoint", "krea2"),
            sample_model(
                "moss_image\\mix.safetensors",
                "diffusion_model",
                "moss_image",
            ),
        ];
        for (wf, ckpt) in [
            ("t2i_anima_base", "anima\\2.9V8.safetensors"),
            ("t2i_krea2_base", "krea2\\lustify.safetensors"),
            ("t2i_moss_image", "moss_image\\mix.safetensors"),
        ] {
            let req = json!({
                "workflowId": wf, "mode": "txt2img", "prompt": "portrait",
                "negativePrompt": "", "checkpoint": ckpt, "width": 1024, "height": 1024,
                "steps": 12, "cfg": 4.0, "sampler": "euler", "scheduler": "simple",
                "batchSize": 1, "loras": []
            });
            let issues = validate_generation_request(&req, &missing_models);
            assert!(
                issues.iter().all(|i| i.severity != "error"),
                "{wf}: {issues:?}"
            );
            let dep_warnings: Vec<_> = issues
                .iter()
                .filter(|i| i.field == "dependencies")
                .collect();
            assert_eq!(dep_warnings.len(), 2, "{wf}: {dep_warnings:?}");
        }

        let complete_models = vec![
            sample_model("anima\\2.9V8.safetensors", "diffusion_model", "anima"),
            sample_model("qwen_3_06b_base.safetensors", "text_encoder", "anima"),
            sample_model("qwen_image_vae.safetensors", "vae", "anima"),
            sample_model("krea2\\lustify.safetensors", "checkpoint", "krea2"),
            sample_model("qwen3vl_4b_fp8_scaled.safetensors", "text_encoder", "krea2"),
            sample_model("ae.safetensors", "vae", "flux"),
            sample_model(
                "moss_image\\mix.safetensors",
                "diffusion_model",
                "moss_image",
            ),
            sample_model(
                "qwen3.5_9b_w4a8_gptq.safetensors",
                "text_encoder",
                "unknown",
            ),
            sample_model("flux2-vae_small.safetensors", "vae", "moss_image"),
        ];
        for (wf, ckpt) in [
            ("t2i_anima_base", "anima\\2.9V8.safetensors"),
            ("t2i_krea2_base", "krea2\\lustify.safetensors"),
            ("t2i_moss_image", "moss_image\\mix.safetensors"),
        ] {
            let req = json!({
                "workflowId": wf, "mode": "txt2img", "prompt": "portrait",
                "negativePrompt": "", "checkpoint": ckpt, "width": 1024, "height": 1024,
                "steps": 12, "cfg": 4.0, "sampler": "euler", "scheduler": "simple",
                "batchSize": 1, "loras": []
            });
            let issues = validate_generation_request(&req, &complete_models);
            assert!(
                issues.is_empty(),
                "{wf} should be clean when deps installed: {issues:?}"
            );
        }
    }

    #[test]
    fn lora_compatibility_validation_blocks_mismatch_and_warns_cross_pair() {
        let models = vec![
            sample_model("illustrious\\base.safetensors", "checkpoint", "illustrious"),
            sample_model("loras\\il_ok.safetensors", "lora", "illustrious"),
            sample_model("loras\\sdxl_pair.safetensors", "lora", "sdxl"),
            sample_model("loras\\pony_bad.safetensors", "lora", "pony"),
            sample_model("loras\\anima_bad.safetensors", "lora", "anima"),
        ];
        let base_req = |lora: &str| {
            json!({
                "workflowId": "t2i_illustrious_base", "mode": "txt2img", "prompt": "girl",
                "negativePrompt": "", "checkpoint": "illustrious\\base.safetensors",
                "width": 1024, "height": 1024, "steps": 20, "cfg": 6.0,
                "sampler": "euler", "scheduler": "normal", "batchSize": 1,
                "loras": [{ "name": lora, "strengthModel": 0.8, "strengthClip": 0.8 }]
            })
        };
        assert!(
            validate_generation_request(&base_req("loras\\il_ok.safetensors"), &models).is_empty()
        );
        let cross = validate_generation_request(&base_req("loras\\sdxl_pair.safetensors"), &models);
        assert_eq!(cross.len(), 1);
        assert_eq!(cross[0].severity, "warning");
        for bad in [
            "loras\\pony_bad.safetensors",
            "loras\\anima_bad.safetensors",
        ] {
            let errs = validate_generation_request(&base_req(bad), &models);
            assert!(
                errs.iter()
                    .any(|i| i.severity == "error" && i.field == "loras"),
                "{bad}: {errs:?}"
            );
        }
    }

    #[test]
    fn builds_krea2_for_both_checkpoint_and_diffusion_model() {
        for (cat, loader) in [
            ("checkpoint", "CheckpointLoaderSimple"),
            ("diffusion_model", "UNETLoader"),
        ] {
            let models = vec![
                sample_model(
                    "krea2\\lustify-v10-krea-turbo-fp8.safetensors",
                    cat,
                    "krea2",
                ),
                sample_model("qwen3vl_4b_fp8_scaled.safetensors", "text_encoder", "krea2"),
                sample_model("ae.safetensors", "vae", "flux"),
            ];
            let req = json!({
                "workflowId": "t2i_krea2_base", "mode": "txt2img", "prompt": "portrait",
                "negativePrompt": "", "checkpoint": "krea2\\lustify-v10-krea-turbo-fp8.safetensors",
                "width": 1024, "height": 1024, "steps": 8, "cfg": 1.0,
                "sampler": "euler", "scheduler": "simple", "batchSize": 1, "loras": []
            });
            let issues = validate_generation_request(&req, &models);
            assert!(issues.is_empty(), "{cat}: {issues:?}");
            let (_, graph) = build_comfy_prompt_graph(&req, None, None, &models, "kirea", 9, true)
                .expect("krea2 graph");
            assert_eq!(graph["28"]["class_type"], loader);
            assert_eq!(graph["30"]["inputs"]["type"], "krea2");
        }
    }

    #[test]
    fn video_graphs_parameterize_shift_conditioning_strength_and_fps() {
        let models = vec![
            sample_model(
                "wan2.1_t2v_1.3B.safetensors",
                "diffusion_model",
                "wan_video",
            ),
            sample_model("umt5_xxl_fp8.safetensors", "text_encoder", "wan_video"),
            sample_model("wan_2.1_vae.safetensors", "vae", "wan_video"),
            sample_model("ltxv-2b.safetensors", "checkpoint", "ltx_video"),
            sample_model("t5xxl_fp16.safetensors", "text_encoder", "flux"),
        ];

        // Wan: custom motionShift and fps within bounds
        let wan_req = json!({
            "workflowId": "t2v_wan21_1_3b", "mode": "t2v", "prompt": "drift",
            "negativePrompt": "", "checkpoint": "wan2.1_t2v_1.3B.safetensors",
            "width": 832, "height": 480, "steps": 24, "cfg": 6.0,
            "sampler": "uni_pc", "scheduler": "simple", "batchSize": 1, "loras": [],
            "video": { "durationSeconds": 2.0, "fps": 24, "motionShift": 11.5, "format": "mp4" }
        });
        let (_, wan_graph) =
            build_comfy_prompt_graph(&wan_req, None, None, &models, "kirea", 1, true)
                .expect("wan custom graph");
        assert_eq!(wan_graph["4"]["inputs"]["shift"], 11.5);
        assert_eq!(wan_graph["10"]["inputs"]["fps"], 24.0);

        // Wan: clamps out-of-range motionShift and fps
        let wan_clamp = json!({
            "workflowId": "t2v_wan21_1_3b", "mode": "t2v", "prompt": "drift",
            "negativePrompt": "", "checkpoint": "wan2.1_t2v_1.3B.safetensors",
            "width": 832, "height": 480, "steps": 24, "cfg": 6.0,
            "sampler": "uni_pc", "scheduler": "simple", "batchSize": 1, "loras": [],
            "video": { "durationSeconds": 2.0, "fps": 60, "motionShift": 99.0, "format": "mp4" }
        });
        let (_, wan_clamped) =
            build_comfy_prompt_graph(&wan_clamp, None, None, &models, "kirea", 1, true)
                .expect("wan clamped graph");
        assert_eq!(wan_clamped["4"]["inputs"]["shift"], 14.0);
        assert_eq!(wan_clamped["10"]["inputs"]["fps"], 30.0);

        // LTX T2V: custom fps propagates to both LTXVConditioning and CreateVideo
        let ltx_t2v = json!({
            "workflowId": "t2v_ltx_2b", "mode": "t2v", "prompt": "clouds",
            "negativePrompt": "", "checkpoint": "ltxv-2b.safetensors",
            "width": 768, "height": 512, "steps": 20, "cfg": 3.0,
            "sampler": "euler", "scheduler": "normal", "batchSize": 1, "loras": [],
            "video": { "durationSeconds": 2.0, "fps": 12, "format": "mp4" }
        });
        let (_, ltx_t2v_graph) =
            build_comfy_prompt_graph(&ltx_t2v, None, None, &models, "kirea", 2, true)
                .expect("ltx t2v custom graph");
        assert_eq!(ltx_t2v_graph["6"]["inputs"]["frame_rate"], 12.0);
        assert_eq!(ltx_t2v_graph["9"]["inputs"]["fps"], 12.0);

        // LTX I2V: custom conditioningStrength and fps (clamped low end too)
        let ltx_i2v = json!({
            "workflowId": "i2v_ltx_2b", "mode": "i2v", "prompt": "animate",
            "negativePrompt": "", "checkpoint": "ltxv-2b.safetensors",
            "width": 768, "height": 512, "steps": 20, "cfg": 3.0,
            "sampler": "euler", "scheduler": "normal", "batchSize": 1, "loras": [],
            "inputImagePath": "in.png",
            "video": { "durationSeconds": 2.0, "fps": 4, "conditioningStrength": 0.65, "format": "mp4" }
        });
        let (_, ltx_i2v_graph) =
            build_comfy_prompt_graph(&ltx_i2v, Some("in.png"), None, &models, "kirea", 3, true)
                .expect("ltx i2v custom graph");
        assert_eq!(ltx_i2v_graph["7"]["inputs"]["strength"], 0.65);
        assert_eq!(ltx_i2v_graph["10"]["inputs"]["fps"], 8.0);
    }

    #[test]
    fn moss_turbo_skips_slg_and_zeroes_negative_at_cfg_one() {
        let models = vec![
            sample_model(
                "moss_image\\mix.safetensors",
                "diffusion_model",
                "moss_image",
            ),
            sample_model(
                "qwen3.5_9b_w4a8_gptq.safetensors",
                "text_encoder",
                "moss_image",
            ),
            sample_model("flux2-vae_small.safetensors", "vae", "moss_image"),
            sample_model(
                "moss_image\\moss_image_sft_4_steps_lora_v2.safetensors",
                "lora",
                "moss_image",
            ),
            sample_model(
                "moss_image\\moss_image_color_depth_control.safetensors",
                "lora",
                "moss_image",
            ),
        ];

        // Turbo CFG 1.0: skips SkipLayerGuidanceDiTSimple & uses ConditioningZeroOut
        let turbo_req = json!({
            "workflowId": "t2i_moss_image_turbo", "mode": "txt2img", "prompt": "ceramic bowl",
            "negativePrompt": "worst quality", "checkpoint": "moss_image\\mix.safetensors",
            "width": 1024, "height": 1024, "steps": 4, "cfg": 1.0,
            "sampler": "euler", "scheduler": "simple", "batchSize": 1, "loras": []
        });
        let (_, turbo_graph) =
            build_comfy_prompt_graph(&turbo_req, None, None, &models, "kirea", 42, true)
                .expect("moss turbo graph");
        assert!(
            turbo_graph.get("31").is_none(),
            "SLG must be skipped at CFG 1.0"
        );
        assert_eq!(turbo_graph["33"]["class_type"], "ConditioningZeroOut");

        // SFT CFG 2.5: keeps SkipLayerGuidanceDiTSimple & encodes negative prompt
        let sft_req = json!({
            "workflowId": "t2i_moss_image", "mode": "txt2img", "prompt": "ceramic bowl",
            "negativePrompt": "worst quality", "checkpoint": "moss_image\\mix.safetensors",
            "width": 1024, "height": 1024, "steps": 20, "cfg": 2.5,
            "sampler": "euler", "scheduler": "simple", "batchSize": 1, "loras": []
        });
        let (_, sft_graph) =
            build_comfy_prompt_graph(&sft_req, None, None, &models, "kirea", 43, true)
                .expect("moss sft graph");
        assert_eq!(sft_graph["31"]["class_type"], "SkipLayerGuidanceDiTSimple");
        assert_eq!(sft_graph["33"]["class_type"], "CLIPTextEncode");

        // Depth control: uses EmptyFlux2LatentImage (32-ch FLUX.2 latent) instead of EmptyLatentImage
        let depth_req = json!({
            "workflowId": "i2i_moss_image_depth_control", "mode": "img2img", "prompt": "architecture",
            "negativePrompt": "", "checkpoint": "moss_image\\mix.safetensors",
            "width": 1024, "height": 1024, "steps": 12, "cfg": 2.5,
            "sampler": "er_sde", "scheduler": "beta", "batchSize": 1, "loras": [],
            "inputImagePath": "depth.png"
        });
        let (_, depth_graph) = build_comfy_prompt_graph(
            &depth_req,
            Some("depth.png"),
            None,
            &models,
            "kirea",
            44,
            true,
        )
        .expect("moss depth graph");
        assert_eq!(depth_graph["49"]["class_type"], "EmptyFlux2LatentImage");

        // Layout workflow: does not leave orphaned empty CLIPTextEncode node 27
        let layout_req = json!({
            "workflowId": "t2i_moss_image_layout", "mode": "txt2img", "prompt": "studio",
            "layoutJson": "[]", "negativePrompt": "", "checkpoint": "moss_image\\mix.safetensors",
            "width": 1024, "height": 1024, "steps": 12, "cfg": 2.5,
            "sampler": "euler", "scheduler": "simple", "batchSize": 1, "loras": []
        });
        let (_, layout_graph) =
            build_comfy_prompt_graph(&layout_req, None, None, &models, "kirea", 45, true)
                .expect("moss layout graph");
        assert!(layout_graph.get("27").is_none());
        assert_eq!(layout_graph["3"]["inputs"]["positive"][0], "52");
    }

    #[test]
    fn validates_prompt_and_negative_length_limit_clearly() {
        let models = vec![sample_model(
            "illustrious\\demo.safetensors",
            "checkpoint",
            "illustrious",
        )];
        let too_long = "a".repeat(10_050);
        let req = json!({
            "workflowId": "t2i_sdxl_base", "mode": "txt2img",
            "prompt": too_long, "negativePrompt": too_long,
            "checkpoint": "illustrious\\demo.safetensors",
            "width": 1024, "height": 1024, "steps": 20, "cfg": 6.0,
            "sampler": "euler", "scheduler": "normal", "batchSize": 1, "loras": []
        });
        let issues = validate_generation_request(&req, &models);
        let p_err = issues
            .iter()
            .find(|i| i.field == "prompt")
            .expect("prompt error");
        let n_err = issues
            .iter()
            .find(|i| i.field == "negativePrompt")
            .expect("negative error");
        assert!(p_err.message.contains("10,000-character limit"));
        assert!(p_err.message.contains("10050"));
        assert!(n_err.message.contains("10,000-character limit"));
    }

    #[test]
    fn expanded_anima_with_lora_emits_no_block_remap_warning() {
        let models = vec![
            sample_model("anima\\2.9V8.safetensors", "checkpoint", "anima"),
            sample_model("anima\\DeltaMix 3.8B V8.safetensors", "checkpoint", "anima"),
            sample_model("anima\\rimixao5050.safetensors", "lora", "anima"),
        ];
        for ckpt in [
            "anima\\2.9V8.safetensors",
            "anima\\DeltaMix 3.8B V8.safetensors",
        ] {
            let req = json!({
                "workflowId": "t2i_anima_base", "mode": "txt2img",
                "prompt": "1girl, cafe", "negativePrompt": "lowres",
                "checkpoint": ckpt,
                "width": 832, "height": 1216, "steps": 30, "cfg": 4.5,
                "sampler": "er_sde", "scheduler": "sgm_uniform", "batchSize": 1,
                "loras": [{ "name": "anima\\rimixao5050.safetensors", "strengthModel": 0.7, "strengthClip": 0.7 }]
            });
            let issues = validate_generation_request(&req, &models);
            assert!(
                issues.iter().all(|i| i.field != "loras"),
                "expected no LoRA warning for {ckpt}, got {issues:?}"
            );
        }
    }
}
