use crate::comfy_client::ComfyApiClient;
use crate::hardware_stats::{
    detect_hardware_stats_fresh, process_tree_memory_mb, GpuStats, ProcessTreeMemory,
};
use crate::native_runtime::{self, CliFlagSupport, RuntimeProcess};
use crate::settings_context;
use crate::settings_store::AppSettings;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore};

const IDLE_RECLAIM_TICK: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ResourceProfile {
    Eco,
    Adaptive,
    Performance,
    Custom,
}

impl ResourceProfile {
    pub(crate) fn from_settings(settings: &AppSettings) -> Self {
        if let Some(raw) = settings
            .extra
            .get("resourceProfile")
            .and_then(Value::as_str)
        {
            return Self::parse(raw);
        }
        match settings.performance_profile.as_str() {
            "memory_saver" => Self::Eco,
            "quality" => Self::Performance,
            _ => Self::Adaptive,
        }
    }

    pub(crate) fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "eco" | "memory_saver" => Self::Eco,
            "performance" | "quality" => Self::Performance,
            "custom" => Self::Custom,
            _ => Self::Adaptive,
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Eco => "eco",
            Self::Adaptive => "adaptive",
            Self::Performance => "performance",
            Self::Custom => "custom",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResourceConfig {
    /// "auto" | "low" | "normal" | "high" | "cpu"
    pub(crate) vram_mode: String,
    pub(crate) reserve_vram_mb: u64,
    pub(crate) idle_unload_seconds: u64,
    pub(crate) auto_stop_idle_seconds: u64,
    pub(crate) max_ram_usage_pct: f64,
    pub(crate) max_vram_usage_pct: f64,
    pub(crate) auto_unload_on_pressure: bool,
    pub(crate) auto_unload_before_training: bool,
    pub(crate) disable_smart_memory: bool,
    pub(crate) oom_auto_retry: bool,
}

impl Default for ResourceConfig {
    fn default() -> Self {
        Self::for_profile(ResourceProfile::Adaptive, 16_376)
    }
}

impl ResourceConfig {
    pub(crate) fn for_profile(profile: ResourceProfile, vram_total_mb: u64) -> Self {
        match profile {
            ResourceProfile::Eco => {
                let reserve = if vram_total_mb > 0 && vram_total_mb <= 8_500 {
                    1_024
                } else {
                    2_048
                };
                Self {
                    vram_mode: "low".into(),
                    reserve_vram_mb: reserve,
                    idle_unload_seconds: 60,
                    auto_stop_idle_seconds: 300,
                    max_ram_usage_pct: 75.0,
                    max_vram_usage_pct: 80.0,
                    auto_unload_on_pressure: true,
                    auto_unload_before_training: true,
                    disable_smart_memory: true,
                    oom_auto_retry: true,
                }
            }
            ResourceProfile::Adaptive => {
                let (mode, reserve) = if vram_total_mb > 0 && vram_total_mb < 8_000 {
                    ("low", 1_024)
                } else if vram_total_mb >= 15_500 {
                    ("normal", 1_536)
                } else {
                    ("normal", 1_280)
                };
                Self {
                    vram_mode: mode.into(),
                    reserve_vram_mb: reserve,
                    idle_unload_seconds: 180,
                    auto_stop_idle_seconds: 0,
                    max_ram_usage_pct: 86.0,
                    max_vram_usage_pct: 88.0,
                    auto_unload_on_pressure: true,
                    auto_unload_before_training: true,
                    disable_smart_memory: false,
                    oom_auto_retry: true,
                }
            }
            ResourceProfile::Performance => {
                let mode = if vram_total_mb >= 15_500 {
                    "high"
                } else {
                    "normal"
                };
                Self {
                    vram_mode: mode.into(),
                    reserve_vram_mb: 768,
                    idle_unload_seconds: 600,
                    auto_stop_idle_seconds: 0,
                    max_ram_usage_pct: 90.0,
                    max_vram_usage_pct: 94.0,
                    auto_unload_on_pressure: true,
                    auto_unload_before_training: true,
                    disable_smart_memory: false,
                    oom_auto_retry: true,
                }
            }
            ResourceProfile::Custom => Self::for_profile(ResourceProfile::Adaptive, vram_total_mb),
        }
    }

    pub(crate) fn from_settings(
        settings: &AppSettings,
        vram_total_mb: u64,
    ) -> (ResourceProfile, Self) {
        let profile = ResourceProfile::from_settings(settings);
        let base = Self::for_profile(profile, vram_total_mb);
        if profile != ResourceProfile::Custom {
            return (profile, base);
        }
        let Some(raw) = settings
            .extra
            .get("resourceConfig")
            .and_then(Value::as_object)
        else {
            return (profile, base);
        };
        let vram_mode = raw
            .get("vramMode")
            .and_then(Value::as_str)
            .filter(|m| matches!(*m, "auto" | "low" | "normal" | "high" | "cpu"))
            .unwrap_or(&base.vram_mode)
            .to_string();
        let reserve_vram_mb = raw
            .get("reserveVramMb")
            .and_then(Value::as_u64)
            .unwrap_or(base.reserve_vram_mb)
            .clamp(0, 12_288);
        let idle_unload_seconds = raw
            .get("idleUnloadSeconds")
            .and_then(Value::as_u64)
            .unwrap_or(base.idle_unload_seconds)
            .clamp(0, 86_400);
        let auto_stop_idle_seconds = raw
            .get("autoStopIdleSeconds")
            .and_then(Value::as_u64)
            .unwrap_or(base.auto_stop_idle_seconds)
            .clamp(0, 86_400);
        let max_ram_usage_pct = raw
            .get("maxRamUsagePct")
            .and_then(Value::as_f64)
            .unwrap_or(base.max_ram_usage_pct)
            .clamp(50.0, 98.0);
        let max_vram_usage_pct = raw
            .get("maxVramUsagePct")
            .and_then(Value::as_f64)
            .unwrap_or(base.max_vram_usage_pct)
            .clamp(50.0, 98.0);
        let auto_unload_on_pressure = raw
            .get("autoUnloadOnPressure")
            .and_then(Value::as_bool)
            .unwrap_or(base.auto_unload_on_pressure);
        let auto_unload_before_training = raw
            .get("autoUnloadBeforeTraining")
            .and_then(Value::as_bool)
            .unwrap_or(base.auto_unload_before_training);
        let disable_smart_memory = raw
            .get("disableSmartMemory")
            .and_then(Value::as_bool)
            .unwrap_or(base.disable_smart_memory);
        let oom_auto_retry = raw
            .get("oomAutoRetry")
            .and_then(Value::as_bool)
            .unwrap_or(base.oom_auto_retry);
        (
            profile,
            Self {
                vram_mode,
                reserve_vram_mb,
                idle_unload_seconds,
                auto_stop_idle_seconds,
                max_ram_usage_pct,
                max_vram_usage_pct,
                auto_unload_on_pressure,
                auto_unload_before_training,
                disable_smart_memory,
                oom_auto_retry,
            },
        )
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ComfyLaunchPlan {
    pub(crate) profile: String,
    pub(crate) args: Vec<String>,
    pub(crate) reserve_vram_gb: f64,
    pub(crate) vram_mode: String,
    pub(crate) rationale: String,
}

pub(crate) fn plan_comfy_launch_args(
    profile: ResourceProfile,
    config: &ResourceConfig,
    vram_total_mb: u64,
    flags: &CliFlagSupport,
) -> ComfyLaunchPlan {
    let mut args = Vec::new();
    let effective_mode = match config.vram_mode.as_str() {
        "auto" => {
            if vram_total_mb > 0 && vram_total_mb < 8_000 {
                "low"
            } else if vram_total_mb >= 15_500 && profile == ResourceProfile::Performance {
                "high"
            } else {
                "normal"
            }
        }
        other => other,
    };

    match effective_mode {
        "low" if flags.lowvram => args.push("--lowvram".into()),
        "high" if flags.highvram => args.push("--highvram".into()),
        "cpu" if flags.cpu => args.push("--cpu".into()),
        "normal" if flags.normalvram => args.push("--normalvram".into()),
        _ => {}
    }

    if config.disable_smart_memory && flags.disable_smart_memory {
        args.push("--disable-smart-memory".into());
    }

    let reserve_gb = if config.reserve_vram_mb == 0 {
        0.0
    } else {
        let max_safe = if vram_total_mb > 0 {
            ((vram_total_mb as f64) / 1024.0 * 0.45).max(0.5)
        } else {
            4.0
        };
        (((config.reserve_vram_mb as f64) / 1024.0).min(max_safe) * 10.0).round() / 10.0
    };
    if reserve_gb > 0.0 && flags.reserve_vram && effective_mode != "cpu" {
        args.push("--reserve-vram".into());
        args.push(format!("{reserve_gb:.1}"));
    }

    let rationale = format!(
        "Profile '{}' selected '{}' VRAM mode (GPU {} MiB), {:.1} GiB reserve, smart-memory {}.",
        profile.as_str(),
        effective_mode,
        vram_total_mb,
        reserve_gb,
        if config.disable_smart_memory {
            "disabled"
        } else {
            "enabled"
        }
    );
    ComfyLaunchPlan {
        profile: profile.as_str().to_string(),
        args,
        reserve_vram_gb: reserve_gb,
        vram_mode: effective_mode.to_string(),
        rationale,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MemoryPressureLevel {
    Nominal,
    Elevated,
    Critical,
}

pub(crate) fn evaluate_memory_pressure(
    ram_used_pct: f64,
    vram_used_pct: f64,
    config: &ResourceConfig,
) -> (MemoryPressureLevel, Option<String>) {
    let ram_crit = (config.max_ram_usage_pct + 7.0).min(97.0);
    let vram_crit = (config.max_vram_usage_pct + 5.0).min(97.5);
    if vram_used_pct >= vram_crit {
        return (
            MemoryPressureLevel::Critical,
            Some(format!(
                "VRAM usage is {vram_used_pct:.1}% (critical threshold {vram_crit:.1}%)."
            )),
        );
    }
    if ram_used_pct >= ram_crit {
        return (
            MemoryPressureLevel::Critical,
            Some(format!(
                "System RAM usage is {ram_used_pct:.1}% (critical threshold {ram_crit:.1}%)."
            )),
        );
    }
    if vram_used_pct >= config.max_vram_usage_pct {
        return (
            MemoryPressureLevel::Elevated,
            Some(format!(
                "VRAM usage is {vram_used_pct:.1}% (threshold {:.1}%).",
                config.max_vram_usage_pct
            )),
        );
    }
    if ram_used_pct >= config.max_ram_usage_pct {
        return (
            MemoryPressureLevel::Elevated,
            Some(format!(
                "System RAM usage is {ram_used_pct:.1}% (threshold {:.1}%).",
                config.max_ram_usage_pct
            )),
        );
    }
    (MemoryPressureLevel::Nominal, None)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreWorkloadReclaimAction {
    None,
    /// Free transient caches while keeping loaded model weights resident.
    CacheTrim(&'static str),
    /// Unload loaded models and clear transient caches.
    FullUnload(&'static str),
}

pub(crate) fn is_heavy_offload_model(
    model_path: &str,
    model_size_bytes: u64,
    vram_total_mb: u64,
) -> bool {
    if vram_total_mb == 0 {
        return false;
    }
    let threshold_bytes = (vram_total_mb.saturating_mul(1024 * 1024) / 100).saturating_mul(55);
    if model_size_bytes > 0 && model_size_bytes >= threshold_bytes {
        return true;
    }
    if vram_total_mb <= 17_000 {
        let lower = model_path.to_ascii_lowercase();
        if [
            "krea2",
            "krea-turbo",
            "krea_turbo",
            "flux",
            "qwen-image",
            "qwen_image",
            "moss",
            "wan2",
            "ltx",
        ]
        .iter()
        .any(|needle| lower.contains(needle))
        {
            return true;
        }
    }
    false
}

pub(crate) fn decide_pre_workload_reclaim(
    profile: ResourceProfile,
    cfg: &ResourceConfig,
    pressure: MemoryPressureLevel,
    model_changed: bool,
    heavy_model_switch: bool,
    residency: &str,
    is_training: bool,
) -> PreWorkloadReclaimAction {
    if is_training && cfg.auto_unload_before_training {
        return PreWorkloadReclaimAction::FullUnload("pre_training_unload");
    }
    if model_changed && heavy_model_switch {
        return PreWorkloadReclaimAction::FullUnload("heavy_model_switch");
    }
    if model_changed && profile == ResourceProfile::Eco {
        return PreWorkloadReclaimAction::FullUnload("eco_model_switch");
    }
    if cfg.auto_unload_on_pressure {
        match pressure {
            MemoryPressureLevel::Critical => {
                return PreWorkloadReclaimAction::FullUnload("critical_memory_pressure");
            }
            MemoryPressureLevel::Elevated if model_changed => {
                return PreWorkloadReclaimAction::FullUnload("adaptive_model_switch_pressure");
            }
            MemoryPressureLevel::Elevated if residency == "resident" => {
                return PreWorkloadReclaimAction::CacheTrim("elevated_cache_trim");
            }
            _ => {}
        }
    }
    PreWorkloadReclaimAction::None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WorkloadKind {
    ImageGeneration,
    VideoGeneration,
    LoraTraining,
}

impl WorkloadKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::ImageGeneration => "image_generation",
            Self::VideoGeneration => "video_generation",
            Self::LoraTraining => "lora_training",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ActiveWorkload {
    pub(crate) kind: String,
    pub(crate) label: String,
    pub(crate) started_at: String,
}

struct ResourceState {
    active_workload: Option<ActiveWorkload>,
    active_model: Option<String>,
    active_model_bytes: u64,
    model_residency: &'static str, // "empty" | "resident" | "unloading"
    last_activity_at: Option<Instant>,
    last_model_switch_at: Option<String>,
    last_reclaim_at: Option<String>,
    last_reclaim_reason: Option<String>,
    unload_count: u64,
    reclaim_count: u64,
    oom_recovery_count: u64,
    last_launch_plan: Option<ComfyLaunchPlan>,
}

impl Default for ResourceState {
    fn default() -> Self {
        Self {
            active_workload: None,
            active_model: None,
            active_model_bytes: 0,
            model_residency: "empty",
            last_activity_at: None,
            last_model_switch_at: None,
            last_reclaim_at: None,
            last_reclaim_reason: None,
            unload_count: 0,
            reclaim_count: 0,
            oom_recovery_count: 0,
            last_launch_plan: None,
        }
    }
}

#[derive(Clone)]
pub(crate) struct ResourceEngine {
    // Single-slot GPU execution scheduler: prevents ComfyUI image/video jobs and
    // sd-scripts LoRA training from colliding on VRAM.
    gpu_semaphore: Arc<Semaphore>,
    state: Arc<Mutex<ResourceState>>,
}

pub(crate) struct WorkloadLease {
    _permit: OwnedSemaphorePermit,
    state: Arc<Mutex<ResourceState>>,
}

impl Drop for WorkloadLease {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.state.try_lock() {
            guard.active_workload = None;
            guard.last_activity_at = Some(Instant::now());
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResourceSnapshot {
    pub(crate) profile: String,
    pub(crate) config: ResourceConfig,
    pub(crate) pressure: MemoryPressureLevel,
    pub(crate) pressure_reason: Option<String>,
    pub(crate) hardware: GpuStats,
    pub(crate) kirea_process: ProcessTreeMemory,
    pub(crate) comfy_process: Option<ProcessTreeMemory>,
    pub(crate) active_workload: Option<ActiveWorkload>,
    pub(crate) active_model: Option<String>,
    pub(crate) model_residency: String,
    pub(crate) idle_seconds: u64,
    pub(crate) unload_count: u64,
    pub(crate) reclaim_count: u64,
    pub(crate) oom_recovery_count: u64,
    pub(crate) last_reclaim_at: Option<String>,
    pub(crate) last_reclaim_reason: Option<String>,
    pub(crate) last_model_switch_at: Option<String>,
    pub(crate) last_launch_plan: Option<ComfyLaunchPlan>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReclaimResult {
    pub(crate) reclaimed: bool,
    pub(crate) stopped_comfy: bool,
    pub(crate) reason: String,
    pub(crate) vram_freed_mb: i64,
    pub(crate) ram_freed_mb: i64,
    pub(crate) before_vram_free_mb: u64,
    pub(crate) after_vram_free_mb: u64,
    pub(crate) before_ram_free_mb: u64,
    pub(crate) after_ram_free_mb: u64,
}

impl ResourceEngine {
    pub(crate) fn new() -> Self {
        Self {
            gpu_semaphore: Arc::new(Semaphore::new(1)),
            state: Arc::new(Mutex::new(ResourceState::default())),
        }
    }

    pub(crate) fn try_acquire_lease(
        &self,
        kind: WorkloadKind,
        label: String,
    ) -> Result<WorkloadLease, String> {
        let permit = Arc::clone(&self.gpu_semaphore)
            .try_acquire_owned()
            .map_err(|_| {
                "Another GPU workload is currently active. Wait for it to finish or cancel it before starting."
                    .to_string()
            })?;
        if let Ok(mut guard) = self.state.try_lock() {
            guard.active_workload = Some(ActiveWorkload {
                kind: kind.as_str().to_string(),
                label,
                started_at: crate::time_util::chrono_now(),
            });
            guard.last_activity_at = Some(Instant::now());
        }
        Ok(WorkloadLease {
            _permit: permit,
            state: Arc::clone(&self.state),
        })
    }

    pub(crate) async fn acquire_lease(
        &self,
        kind: WorkloadKind,
        label: String,
    ) -> Result<WorkloadLease, String> {
        let permit = Arc::clone(&self.gpu_semaphore)
            .acquire_owned()
            .await
            .map_err(|_| "Resource scheduler shut down.".to_string())?;
        {
            let mut guard = self.state.lock().await;
            guard.active_workload = Some(ActiveWorkload {
                kind: kind.as_str().to_string(),
                label,
                started_at: crate::time_util::chrono_now(),
            });
            guard.last_activity_at = Some(Instant::now());
        }
        Ok(WorkloadLease {
            _permit: permit,
            state: Arc::clone(&self.state),
        })
    }

    pub(crate) async fn record_launch_plan(&self, plan: ComfyLaunchPlan) {
        let mut guard = self.state.lock().await;
        guard.last_launch_plan = Some(plan);
    }

    pub(crate) async fn record_model_resident(&self, model: &str, model_bytes: u64) {
        let trimmed = model.trim();
        let mut guard = self.state.lock().await;
        if !trimmed.is_empty() && guard.active_model.as_deref() != Some(trimmed) {
            if guard.active_model.is_some() {
                guard.last_model_switch_at = Some(crate::time_util::chrono_now());
            }
            guard.active_model = Some(trimmed.to_string());
        }
        if model_bytes > 0 {
            guard.active_model_bytes = model_bytes;
        }
        guard.model_residency = if trimmed.is_empty() {
            guard.model_residency
        } else {
            "resident"
        };
        guard.last_activity_at = Some(Instant::now());
    }

    pub(crate) async fn post_workload_trim_if_needed(
        &self,
        app: &AppHandle,
        process: &RuntimeProcess,
        client: &ComfyApiClient,
        was_heavy_model: bool,
    ) {
        if !was_heavy_model {
            return;
        }
        let hw = detect_hardware_stats_fresh(&[]).await;
        if (hw.vram_used_pct >= 88.0 || hw.system_ram_used_pct >= 88.0)
            && client.free_memory(false, true).await.is_ok()
        {
            let mut guard = self.state.lock().await;
            guard.reclaim_count = guard.reclaim_count.saturating_add(1);
            guard.last_reclaim_at = Some(crate::time_util::chrono_now());
            guard.last_reclaim_reason = Some("heavy_post_cache_trim".to_string());
            process.append_log(&format!(
                "[resource] Post-workload cache trim after heavy model (VRAM {:.1}%, RAM {:.1}%).",
                hw.vram_used_pct, hw.system_ram_used_pct
            ));
            let _ = app.emit("resource-updated", json_event("heavy_post_cache_trim"));
        }
    }

    pub(crate) async fn record_oom_recovery(&self) {
        let mut guard = self.state.lock().await;
        guard.oom_recovery_count = guard.oom_recovery_count.saturating_add(1);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn prepare_for_workload(
        &self,
        app: &AppHandle,
        process: &RuntimeProcess,
        settings: &AppSettings,
        client: Option<&ComfyApiClient>,
        incoming_model: Option<&str>,
        incoming_model_bytes: u64,
        is_training: bool,
    ) -> Result<(Option<String>, bool), String> {
        let hw = detect_hardware_stats_fresh(&[]).await;
        let (profile, cfg) = ResourceConfig::from_settings(settings, hw.vram_total_mb);
        let (pressure, reason) =
            evaluate_memory_pressure(hw.system_ram_used_pct, hw.vram_used_pct, &cfg);

        let (prev_model, prev_bytes, residency) = {
            let guard = self.state.lock().await;
            (
                guard.active_model.clone(),
                guard.active_model_bytes,
                guard.model_residency,
            )
        };
        let model_changed = incoming_model
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .is_some_and(|next| prev_model.as_deref().is_some_and(|prev| prev != next));
        let prev_heavy = prev_model
            .as_deref()
            .is_some_and(|m| is_heavy_offload_model(m, prev_bytes, hw.vram_total_mb));
        let next_heavy = incoming_model
            .is_some_and(|m| is_heavy_offload_model(m, incoming_model_bytes, hw.vram_total_mb));
        let heavy_model_switch = model_changed && (prev_heavy || next_heavy);

        let action = decide_pre_workload_reclaim(
            profile,
            &cfg,
            pressure,
            model_changed,
            heavy_model_switch,
            residency,
            is_training,
        );

        if action != PreWorkloadReclaimAction::None {
            let own_client;
            let resolved_client = match client {
                Some(c) => Some(c),
                None => {
                    own_client =
                        ComfyApiClient::new(&settings.comfy_host, settings.comfy_port).ok();
                    own_client.as_ref()
                }
            };
            if let Some(api) = resolved_client {
                if api.get_system_stats().await.is_ok() {
                    match action {
                        PreWorkloadReclaimAction::FullUnload(reclaim_reason) => {
                            if api.free_memory(true, true).await.is_ok() {
                                let mut guard = self.state.lock().await;
                                guard.model_residency = "empty";
                                guard.active_model = None;
                                guard.active_model_bytes = 0;
                                guard.unload_count = guard.unload_count.saturating_add(1);
                                guard.reclaim_count = guard.reclaim_count.saturating_add(1);
                                guard.last_reclaim_at = Some(crate::time_util::chrono_now());
                                guard.last_reclaim_reason = Some(reclaim_reason.to_string());
                                process.append_log(&format!(
                                    "[resource] Reclaimed ComfyUI memory ({reclaim_reason}{}).",
                                    reason
                                        .as_deref()
                                        .map(|r| format!(": {r}"))
                                        .unwrap_or_default()
                                ));
                                let _ = app.emit("resource-updated", json_event(reclaim_reason));
                                return Ok((Some(reclaim_reason.to_string()), next_heavy));
                            }
                        }
                        PreWorkloadReclaimAction::CacheTrim(reclaim_reason) => {
                            if api.free_memory(false, true).await.is_ok() {
                                let mut guard = self.state.lock().await;
                                guard.reclaim_count = guard.reclaim_count.saturating_add(1);
                                guard.last_reclaim_at = Some(crate::time_util::chrono_now());
                                guard.last_reclaim_reason = Some(reclaim_reason.to_string());
                                process.append_log(&format!(
                                    "[resource] Trimmed ComfyUI cache while keeping model resident ({reclaim_reason}{}).",
                                    reason
                                        .as_deref()
                                        .map(|r| format!(": {r}"))
                                        .unwrap_or_default()
                                ));
                                let _ = app.emit("resource-updated", json_event(reclaim_reason));
                                return Ok((Some(reclaim_reason.to_string()), next_heavy));
                            }
                        }
                        PreWorkloadReclaimAction::None => {}
                    }
                }
            }
        }
        Ok((None, next_heavy))
    }

    pub(crate) async fn reclaim_now(
        &self,
        app: &AppHandle,
        process: &RuntimeProcess,
        reason: &str,
        stop_owned_comfy: bool,
    ) -> Result<ReclaimResult, String> {
        let (store, defaults, _) = settings_context(app)?;
        let settings = store.load(&defaults).map_err(|e| e.to_string())?;
        let before = detect_hardware_stats_fresh(&[]).await;
        let mut reclaimed = false;
        let mut stopped_comfy = false;

        {
            let mut guard = self.state.lock().await;
            guard.model_residency = "unloading";
        }

        if let Ok(client) = ComfyApiClient::new(&settings.comfy_host, settings.comfy_port) {
            if client.get_system_stats().await.is_ok()
                && client.free_memory(true, true).await.is_ok()
            {
                reclaimed = true;
            }
        }

        if stop_owned_comfy {
            let (pid, owned) = native_runtime::process_snapshot(process)?;
            if owned && pid.is_some() {
                native_runtime::stop_owned_runtime(process);
                stopped_comfy = true;
                reclaimed = true;
                if let Ok(state) = native_runtime::make_runtime_state(app, process, false).await {
                    let _ = app.emit("runtime-changed", state);
                }
            }
        }

        // Allow CUDA / OS allocator a short beat to return pages before re-measuring.
        tokio::time::sleep(Duration::from_millis(350)).await;
        let after = detect_hardware_stats_fresh(&[]).await;

        {
            let mut guard = self.state.lock().await;
            guard.model_residency = "empty";
            if reclaimed || stopped_comfy {
                guard.active_model = None;
                guard.active_model_bytes = 0;
                guard.unload_count = guard.unload_count.saturating_add(1);
                guard.reclaim_count = guard.reclaim_count.saturating_add(1);
                guard.last_reclaim_at = Some(crate::time_util::chrono_now());
                guard.last_reclaim_reason = Some(reason.to_string());
            }
        }

        process.append_log(&format!(
            "[resource] Reclaim ({reason}): reclaimed={reclaimed}, stopped_comfy={stopped_comfy}, VRAM free {} -> {} MiB, RAM free {} -> {} MiB.",
            before.vram_free_mb, after.vram_free_mb, before.system_ram_free_mb, after.system_ram_free_mb
        ));
        let _ = app.emit("resource-updated", json_event(reason));

        Ok(ReclaimResult {
            reclaimed,
            stopped_comfy,
            reason: reason.to_string(),
            vram_freed_mb: after.vram_free_mb as i64 - before.vram_free_mb as i64,
            ram_freed_mb: after.system_ram_free_mb as i64 - before.system_ram_free_mb as i64,
            before_vram_free_mb: before.vram_free_mb,
            after_vram_free_mb: after.vram_free_mb,
            before_ram_free_mb: before.system_ram_free_mb,
            after_ram_free_mb: after.system_ram_free_mb,
        })
    }

    pub(crate) fn spawn_idle_reclaimer(&self, app: AppHandle) {
        let engine = self.clone();
        tauri::async_runtime::spawn(async move {
            let mut interval = tokio::time::interval(IDLE_RECLAIM_TICK);
            interval.tick().await;
            loop {
                interval.tick().await;
                if let Some(tag_intel) =
                    app.try_state::<crate::tag_intelligence::TagIntelligenceState>()
                {
                    let _ = tag_intel.release_llm(false).await;
                }
                let Ok((store, defaults, _)) = settings_context(&app) else {
                    continue;
                };
                let Ok(settings) = store.load(&defaults) else {
                    continue;
                };
                let Some(process) = app.try_state::<RuntimeProcess>() else {
                    continue;
                };

                let (idle_elapsed, has_workload, residency) = {
                    let guard = engine.state.lock().await;
                    (
                        guard.last_activity_at.map(|t| t.elapsed()),
                        guard.active_workload.is_some(),
                        guard.model_residency,
                    )
                };
                if has_workload {
                    continue;
                }
                let Some(elapsed) = idle_elapsed else {
                    continue;
                };

                let hw = crate::hardware_stats::detect_hardware_stats(&[]).await;
                let (_profile, cfg) = ResourceConfig::from_settings(&settings, hw.vram_total_mb);

                if cfg.auto_stop_idle_seconds > 0 && elapsed.as_secs() >= cfg.auto_stop_idle_seconds
                {
                    if let Ok((Some(_), true)) = native_runtime::process_snapshot(process.inner()) {
                        let _ = engine
                            .reclaim_now(&app, process.inner(), "idle_auto_stop", true)
                            .await;
                        continue;
                    }
                }

                if cfg.idle_unload_seconds > 0
                    && residency == "resident"
                    && elapsed.as_secs() >= cfg.idle_unload_seconds
                {
                    let _ = engine
                        .reclaim_now(&app, process.inner(), "idle_unload", false)
                        .await;
                }
            }
        });
    }

    pub(crate) async fn snapshot(
        &self,
        app: &AppHandle,
        process: &RuntimeProcess,
    ) -> Result<ResourceSnapshot, String> {
        let (store, defaults, _) = settings_context(app)?;
        let settings = store.load(&defaults).map_err(|e| e.to_string())?;
        let hardware = crate::hardware_stats::detect_hardware_stats(&[
            settings.output_directory.clone(),
            settings.download_directory.clone(),
            settings.external_comfy_path.clone(),
        ])
        .await;
        let (profile, config) = ResourceConfig::from_settings(&settings, hardware.vram_total_mb);
        let (pressure, pressure_reason) = evaluate_memory_pressure(
            hardware.system_ram_used_pct,
            hardware.vram_used_pct,
            &config,
        );
        let kirea_process = process_tree_memory_mb(std::process::id());
        let comfy_process = native_runtime::process_snapshot(process)
            .ok()
            .and_then(|(pid, _owned)| pid)
            .map(process_tree_memory_mb);

        let guard = self.state.lock().await;
        let idle_seconds = if guard.active_workload.is_some() {
            0
        } else {
            guard
                .last_activity_at
                .map(|t| t.elapsed().as_secs())
                .unwrap_or(0)
        };

        Ok(ResourceSnapshot {
            profile: profile.as_str().to_string(),
            config,
            pressure,
            pressure_reason,
            hardware,
            kirea_process,
            comfy_process,
            active_workload: guard.active_workload.clone(),
            active_model: guard.active_model.clone(),
            model_residency: guard.model_residency.to_string(),
            idle_seconds,
            unload_count: guard.unload_count,
            reclaim_count: guard.reclaim_count,
            oom_recovery_count: guard.oom_recovery_count,
            last_reclaim_at: guard.last_reclaim_at.clone(),
            last_reclaim_reason: guard.last_reclaim_reason.clone(),
            last_model_switch_at: guard.last_model_switch_at.clone(),
            last_launch_plan: guard.last_launch_plan.clone(),
        })
    }
}

fn json_event(reason: &str) -> serde_json::Value {
    serde_json::json!({
        "reason": reason,
        "at": crate::time_util::chrono_now(),
    })
}

#[tauri::command]
pub(crate) async fn get_resource_snapshot(
    app: AppHandle,
    engine: State<'_, ResourceEngine>,
    process: State<'_, RuntimeProcess>,
) -> Result<ResourceSnapshot, String> {
    engine.snapshot(&app, process.inner()).await
}

#[tauri::command]
pub(crate) async fn reclaim_resources(
    app: AppHandle,
    engine: State<'_, ResourceEngine>,
    process: State<'_, RuntimeProcess>,
    stop_owned: Option<bool>,
) -> Result<ReclaimResult, String> {
    engine
        .reclaim_now(&app, process.inner(), "manual", stop_owned.unwrap_or(false))
        .await
}

#[tauri::command]
pub(crate) async fn get_resource_profile_plan(
    app: AppHandle,
    profile: Option<String>,
) -> Result<ComfyLaunchPlan, String> {
    let (store, defaults, _) = settings_context(&app)?;
    let settings = store.load(&defaults).map_err(|e| e.to_string())?;
    let hw = crate::hardware_stats::detect_hardware_stats(&[]).await;
    let parsed_profile = profile
        .as_deref()
        .map(ResourceProfile::parse)
        .unwrap_or_else(|| ResourceProfile::from_settings(&settings));
    let config = if parsed_profile == ResourceProfile::Custom {
        ResourceConfig::from_settings(&settings, hw.vram_total_mb).1
    } else {
        ResourceConfig::for_profile(parsed_profile, hw.vram_total_mb)
    };
    let flags = native_runtime::active_layout(&settings)
        .map(|l| native_runtime::detect_cli_flag_support(&l.comfy_dir))
        .unwrap_or_default();
    Ok(plan_comfy_launch_args(
        parsed_profile,
        &config,
        hw.vram_total_mb,
        &flags,
    ))
}

#[cfg(test)]
mod tests {
    use super::{
        decide_pre_workload_reclaim, evaluate_memory_pressure, is_heavy_offload_model,
        plan_comfy_launch_args, MemoryPressureLevel, PreWorkloadReclaimAction, ResourceConfig,
        ResourceEngine, ResourceProfile, WorkloadKind,
    };
    use crate::native_runtime::CliFlagSupport;

    fn all_flags() -> CliFlagSupport {
        CliFlagSupport {
            disable_auto_launch: true,
            disable_manager_ui: true,
            user_directory: true,
            database_url: true,
            disable_smart_memory: true,
            reserve_vram: true,
            fast: true,
            lowvram: true,
            normalvram: true,
            highvram: true,
            cpu: true,
            extra_model_paths_config: true,
        }
    }

    #[test]
    fn profile_launch_plans_adapt_to_vram_without_hardcoded_4gb_reserve() {
        let flags = all_flags();
        let eco_8gb = ResourceConfig::for_profile(ResourceProfile::Eco, 8_192);
        let plan_eco = plan_comfy_launch_args(ResourceProfile::Eco, &eco_8gb, 8_192, &flags);
        assert!(plan_eco.args.contains(&"--lowvram".to_string()));
        assert!(plan_eco
            .args
            .contains(&"--disable-smart-memory".to_string()));
        assert_eq!(plan_eco.reserve_vram_gb, 1.0);

        let adaptive_16gb = ResourceConfig::for_profile(ResourceProfile::Adaptive, 16_376);
        let plan_adapt =
            plan_comfy_launch_args(ResourceProfile::Adaptive, &adaptive_16gb, 16_376, &flags);
        assert!(plan_adapt.args.contains(&"--normalvram".to_string()));
        assert!(!plan_adapt
            .args
            .contains(&"--disable-smart-memory".to_string()));
        assert_eq!(plan_adapt.reserve_vram_gb, 1.5);

        let perf_16gb = ResourceConfig::for_profile(ResourceProfile::Performance, 16_376);
        let plan_perf =
            plan_comfy_launch_args(ResourceProfile::Performance, &perf_16gb, 16_376, &flags);
        assert!(plan_perf.args.contains(&"--highvram".to_string()));
        assert_eq!(plan_perf.reserve_vram_gb, 0.8);
    }

    #[test]
    fn evaluates_nominal_elevated_and_critical_memory_pressure() {
        let cfg = ResourceConfig::for_profile(ResourceProfile::Adaptive, 16_376);
        assert_eq!(cfg.max_ram_usage_pct, 86.0);
        assert_eq!(
            evaluate_memory_pressure(83.5, 40.0, &cfg).0,
            MemoryPressureLevel::Nominal
        );
        assert_eq!(
            evaluate_memory_pressure(87.5, 40.0, &cfg).0,
            MemoryPressureLevel::Elevated
        );
        assert_eq!(
            evaluate_memory_pressure(50.0, 96.0, &cfg).0,
            MemoryPressureLevel::Critical
        );
    }

    #[test]
    fn pre_workload_reclaim_unloads_before_training() {
        let cfg = ResourceConfig::for_profile(ResourceProfile::Adaptive, 16_376);
        assert_eq!(
            decide_pre_workload_reclaim(
                ResourceProfile::Adaptive,
                &cfg,
                MemoryPressureLevel::Nominal,
                false,
                false,
                "resident",
                true,
            ),
            PreWorkloadReclaimAction::FullUnload("pre_training_unload")
        );
    }

    #[test]
    fn pre_workload_reclaim_trims_cache_on_same_model_elevated_pressure() {
        let cfg = ResourceConfig::for_profile(ResourceProfile::Adaptive, 16_376);
        assert_eq!(
            decide_pre_workload_reclaim(
                ResourceProfile::Adaptive,
                &cfg,
                MemoryPressureLevel::Elevated,
                false,
                false,
                "resident",
                false,
            ),
            PreWorkloadReclaimAction::CacheTrim("elevated_cache_trim")
        );
    }

    #[test]
    fn pre_workload_reclaim_unloads_on_model_switch_under_eco_or_pressure() {
        let eco_cfg = ResourceConfig::for_profile(ResourceProfile::Eco, 16_376);
        assert_eq!(
            decide_pre_workload_reclaim(
                ResourceProfile::Eco,
                &eco_cfg,
                MemoryPressureLevel::Nominal,
                true,
                false,
                "resident",
                false,
            ),
            PreWorkloadReclaimAction::FullUnload("eco_model_switch")
        );
        let adaptive_cfg = ResourceConfig::for_profile(ResourceProfile::Adaptive, 16_376);
        assert_eq!(
            decide_pre_workload_reclaim(
                ResourceProfile::Adaptive,
                &adaptive_cfg,
                MemoryPressureLevel::Elevated,
                true,
                false,
                "resident",
                false,
            ),
            PreWorkloadReclaimAction::FullUnload("adaptive_model_switch_pressure")
        );
    }

    #[test]
    fn pre_workload_reclaim_unloads_on_heavy_model_switch_even_under_adaptive() {
        let adaptive_cfg = ResourceConfig::for_profile(ResourceProfile::Adaptive, 16_376);
        assert!(is_heavy_offload_model(
            "krea2\\lustify-v10-krea-turbo-fp8.safetensors",
            12_000_000_000,
            16_376
        ));
        assert!(is_heavy_offload_model(
            "krea2\\lustify-v10-krea-turbo-fp8.safetensors",
            0,
            16_376
        ));
        assert!(!is_heavy_offload_model(
            "illustrious\\Animixy.safetensors",
            6_500_000_000,
            16_376
        ));
        assert_eq!(
            decide_pre_workload_reclaim(
                ResourceProfile::Adaptive,
                &adaptive_cfg,
                MemoryPressureLevel::Nominal,
                true,
                true,
                "resident",
                false,
            ),
            PreWorkloadReclaimAction::FullUnload("heavy_model_switch")
        );
        assert_eq!(
            decide_pre_workload_reclaim(
                ResourceProfile::Adaptive,
                &adaptive_cfg,
                MemoryPressureLevel::Nominal,
                false,
                true,
                "resident",
                false,
            ),
            PreWorkloadReclaimAction::None
        );
    }

    #[test]
    fn pre_workload_reclaim_unloads_on_critical_pressure_and_skips_nominal() {
        let cfg = ResourceConfig::for_profile(ResourceProfile::Adaptive, 16_376);
        assert_eq!(
            decide_pre_workload_reclaim(
                ResourceProfile::Adaptive,
                &cfg,
                MemoryPressureLevel::Critical,
                false,
                false,
                "resident",
                false,
            ),
            PreWorkloadReclaimAction::FullUnload("critical_memory_pressure")
        );
        assert_eq!(
            decide_pre_workload_reclaim(
                ResourceProfile::Adaptive,
                &cfg,
                MemoryPressureLevel::Nominal,
                false,
                false,
                "resident",
                false,
            ),
            PreWorkloadReclaimAction::None
        );
    }

    #[tokio::test]
    async fn workload_leases_serialize_and_release_cleanly() {
        let engine = ResourceEngine::new();
        let lease1 = engine
            .acquire_lease(WorkloadKind::ImageGeneration, "job-1".into())
            .await
            .expect("lease 1");
        let blocked = tokio::time::timeout(
            std::time::Duration::from_millis(50),
            engine.acquire_lease(WorkloadKind::LoraTraining, "train-1".into()),
        )
        .await;
        assert!(blocked.is_err(), "second GPU lease must wait while held");
        drop(lease1);
        let _lease2 = tokio::time::timeout(
            std::time::Duration::from_millis(200),
            engine.acquire_lease(WorkloadKind::LoraTraining, "train-1".into()),
        )
        .await
        .expect("no timeout")
        .expect("lease 2");
    }
}
