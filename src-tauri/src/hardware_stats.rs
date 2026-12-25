use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::process::Command;

const GPU_CACHE_TTL: Duration = Duration::from_millis(2500);

static CACHED_CUDA_VERSION: OnceLock<String> = OnceLock::new();
static HARDWARE_CACHE: OnceLock<Mutex<Option<(Instant, CachedGpuSample)>>> = OnceLock::new();
static CPU_SAMPLE: OnceLock<Mutex<Option<CpuCounters>>> = OnceLock::new();

#[derive(Clone, Copy)]
struct CpuCounters {
    idle: u64,
    kernel: u64,
    user: u64,
}

#[derive(Clone, Default)]
struct CachedGpuSample {
    available: bool,
    name: String,
    driver_version: String,
    vram_total_mb: u64,
    vram_free_mb: u64,
    vram_used_mb: u64,
    gpu_utilization_pct: Option<f64>,
    gpu_temp_c: Option<f64>,
    gpu_power_w: Option<f64>,
    external_gpu_apps: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProcessTreeMemory {
    pub(crate) root_pid: u32,
    pub(crate) process_count: u32,
    pub(crate) working_set_mb: f64,
    pub(crate) private_mb: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GpuStats {
    pub(crate) available: bool,
    pub(crate) name: String,
    pub(crate) driver_version: String,
    pub(crate) cuda_version: String,
    #[serde(rename = "vramTotalMB")]
    pub(crate) vram_total_mb: u64,
    #[serde(rename = "vramFreeMB")]
    pub(crate) vram_free_mb: u64,
    #[serde(rename = "vramUsedMB")]
    pub(crate) vram_used_mb: u64,
    #[serde(rename = "vramUsedPct")]
    pub(crate) vram_used_pct: f64,
    #[serde(rename = "systemRamTotalMB")]
    pub(crate) system_ram_total_mb: u64,
    #[serde(rename = "systemRamFreeMB")]
    pub(crate) system_ram_free_mb: u64,
    #[serde(rename = "systemRamUsedPct")]
    pub(crate) system_ram_used_pct: f64,
    #[serde(rename = "cpuUsagePct")]
    pub(crate) cpu_usage_pct: Option<f64>,
    #[serde(rename = "gpuUtilizationPct")]
    pub(crate) gpu_utilization_pct: Option<f64>,
    #[serde(rename = "gpuTempC")]
    pub(crate) gpu_temp_c: Option<f64>,
    #[serde(rename = "gpuPowerW")]
    pub(crate) gpu_power_w: Option<f64>,
    #[serde(rename = "diskFreeGB")]
    pub(crate) disk_free_gb: BTreeMap<String, f64>,
    pub(crate) recommended_max_batch: u32,
    pub(crate) advisories: Vec<String>,
    pub(crate) external_gpu_apps: Vec<String>,
    pub(crate) external_vram_warning: Option<String>,
}

#[cfg(windows)]
fn system_ram_mb() -> (u64, u64) {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    if ok == 0 {
        return (0, 0);
    }
    let mib = 1024 * 1024;
    (status.ullTotalPhys / mib, status.ullAvailPhys / mib)
}

#[cfg(not(windows))]
fn system_ram_mb() -> (u64, u64) {
    (0, 0)
}

#[cfg(windows)]
fn filetime_to_u64(ft: windows_sys::Win32::Foundation::FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

#[cfg(windows)]
pub(crate) fn sample_cpu_usage_pct() -> Option<f64> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::GetSystemTimes;

    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    if ok == 0 {
        return None;
    }
    let current = CpuCounters {
        idle: filetime_to_u64(idle),
        kernel: filetime_to_u64(kernel),
        user: filetime_to_u64(user),
    };
    let slot = CPU_SAMPLE.get_or_init(|| Mutex::new(None));
    let mut guard = slot.lock().ok()?;
    let prev = guard.replace(current)?;
    let idle_delta = current.idle.saturating_sub(prev.idle);
    let kernel_delta = current.kernel.saturating_sub(prev.kernel);
    let user_delta = current.user.saturating_sub(prev.user);
    let total = kernel_delta.saturating_add(user_delta);
    if total == 0 {
        return None;
    }
    let busy = total.saturating_sub(idle_delta);
    Some(((busy as f64 / total as f64) * 1000.0).round() / 10.0)
}

#[cfg(not(windows))]
pub(crate) fn sample_cpu_usage_pct() -> Option<f64> {
    None
}

#[cfg(windows)]
pub(crate) fn process_tree_memory_mb(root_pid: u32) -> ProcessTreeMemory {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    let mut children: Vec<(u32, u32)> = Vec::new();
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if !snap.is_null() && snap != (-1isize as _) {
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = unsafe { Process32FirstW(snap, &mut entry) };
        while ok != 0 {
            children.push((entry.th32ProcessID, entry.th32ParentProcessID));
            ok = unsafe { Process32NextW(snap, &mut entry) };
        }
        unsafe { CloseHandle(snap) };
    }

    let mut tree = HashSet::new();
    tree.insert(root_pid);
    let mut changed = true;
    while changed {
        changed = false;
        for &(pid, parent_pid) in &children {
            if tree.contains(&parent_pid) && tree.insert(pid) {
                changed = true;
            }
        }
    }

    let mut total_ws = 0_u64;
    let mut total_priv = 0_u64;
    let mut count = 0_u32;
    for pid in tree {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            continue;
        }
        let mut counters = PROCESS_MEMORY_COUNTERS_EX {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        let ok = unsafe {
            GetProcessMemoryInfo(
                handle,
                &mut counters as *mut _ as *mut _,
                std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            )
        };
        unsafe { CloseHandle(handle) };
        if ok != 0 {
            count += 1;
            total_ws = total_ws.saturating_add(counters.WorkingSetSize as u64);
            total_priv = total_priv.saturating_add(counters.PrivateUsage as u64);
        }
    }

    let round1 = |bytes: u64| ((bytes as f64 / 1_048_576.0) * 10.0).round() / 10.0;
    ProcessTreeMemory {
        root_pid,
        process_count: count,
        working_set_mb: round1(total_ws),
        private_mb: round1(total_priv),
    }
}

#[cfg(not(windows))]
pub(crate) fn process_tree_memory_mb(root_pid: u32) -> ProcessTreeMemory {
    ProcessTreeMemory {
        root_pid,
        process_count: 0,
        working_set_mb: 0.0,
        private_mb: 0.0,
    }
}

#[cfg(windows)]
pub(crate) fn disk_free_bytes(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let mut wide: Vec<u16> = dir.as_os_str().encode_wide().collect();
    wide.push(0);
    let mut free_available = 0_u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        None
    } else {
        Some(free_available)
    }
}

#[cfg(not(windows))]
pub(crate) fn disk_free_bytes(_dir: &Path) -> Option<u64> {
    None
}

pub(crate) fn drive_root_key(path: &Path) -> (String, PathBuf) {
    let text = path.to_string_lossy();
    let bytes = text.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' {
        let root = format!("{}:\\", (bytes[0] as char).to_ascii_uppercase());
        return (root.clone(), PathBuf::from(root));
    }
    let root = path
        .ancestors()
        .last()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| path.to_path_buf());
    (root.to_string_lossy().to_ascii_uppercase(), root)
}

pub(crate) fn get_disk_free_gb_map(target_paths: &[String]) -> BTreeMap<String, f64> {
    let mut result = BTreeMap::new();
    let mut seen = HashSet::new();
    for raw in target_paths {
        if raw.trim().is_empty() {
            continue;
        }
        let path = PathBuf::from(raw);
        let (key, root) = drive_root_key(&path);
        if !seen.insert(key.clone()) {
            continue;
        }
        let check_dir = if path.exists() { path } else { root };
        if let Some(free_bytes) = disk_free_bytes(&check_dir) {
            let gb = (free_bytes as f64 / (1024_f64 * 1024_f64 * 1024_f64) * 100.0).round() / 100.0;
            result.insert(key, gb);
        }
    }
    result
}

async fn run_nvidia_smi(args: &[&str]) -> Option<String> {
    let mut command = Command::new("nvidia-smi");
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        command.creation_flags(0x0800_0000);
    }
    let output = tokio::time::timeout(Duration::from_secs(4), command.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn parse_optional_f64(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("N/A")
        || trimmed.contains("Not Supported")
    {
        return None;
    }
    trimmed.parse::<f64>().ok().filter(|v| v.is_finite())
}

const IGNORED_GPU_APPS: &[&str] = &[
    "explorer.exe",
    "dwm.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
    "shellhost.exe",
    "shellexperiencehost.exe",
    "textinputhost.exe",
    "crossdeviceresume.exe",
    "chxsmartscreen.exe",
    "nvidia overlay.exe",
    "nvcontainer.exe",
    "msedgewebview2.exe",
    "kirea-studio.exe",
    "brave.exe",
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "antigravity ide.exe",
    "cefviewwing.exe",
    "code.exe",
    "electron.exe",
    "hermes.exe",
];

pub(crate) fn parse_external_gpu_apps(csv: &str, ignored_pids: &HashSet<u32>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for line in csv.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Some((pid_raw, path_raw)) = line.split_once(',') else {
            continue;
        };
        if let Ok(pid) = pid_raw.trim().parse::<u32>() {
            if ignored_pids.contains(&pid) {
                continue;
            }
        }
        let cleaned = path_raw.trim().trim_matches('"');
        if cleaned.is_empty() || cleaned.eq_ignore_ascii_case("[Not Found]") {
            continue;
        }
        let basename = cleaned.rsplit(['\\', '/']).next().unwrap_or(cleaned).trim();
        let lower = basename.to_ascii_lowercase();
        if lower.is_empty() || IGNORED_GPU_APPS.contains(&lower.as_str()) {
            continue;
        }
        if seen.insert(lower) {
            apps.push(basename.to_string());
        }
    }
    apps
}

pub(crate) fn build_external_vram_warning(
    vram_total_mb: u64,
    vram_free_mb: u64,
    vram_used_mb: u64,
    comfy_running: bool,
    external_apps: &[String],
) -> Option<String> {
    if vram_total_mb == 0 {
        return None;
    }
    if !external_apps.is_empty()
        && (vram_free_mb < 6_000 || (!comfy_running && vram_used_mb >= 4_000))
    {
        return Some(format!(
            "Another application ({}) is occupying the GPU ({:.1} GB used, {:.1} GB free of {:.0} GB). Close or pause it before generating to prevent slowdowns or OOM.",
            external_apps.join(", "),
            vram_used_mb as f64 / 1024.0,
            vram_free_mb as f64 / 1024.0,
            vram_total_mb as f64 / 1024.0,
        ));
    }
    if !comfy_running && vram_used_mb >= 4_500 && vram_free_mb < 6_000 {
        return Some(format!(
            "External GPU memory usage is high ({:.1} GB used, only {:.1} GB VRAM free while ComfyUI is stopped). Close other GPU applications before generating.",
            vram_used_mb as f64 / 1024.0,
            vram_free_mb as f64 / 1024.0,
        ));
    }
    None
}

async fn sample_gpu_cached(force_refresh: bool) -> (CachedGpuSample, String) {
    let cache = HARDWARE_CACHE.get_or_init(|| Mutex::new(None));
    if !force_refresh {
        if let Ok(guard) = cache.lock() {
            if let Some((at, ref sample)) = *guard {
                if at.elapsed() < GPU_CACHE_TTL {
                    let cuda = CACHED_CUDA_VERSION
                        .get()
                        .cloned()
                        .unwrap_or_else(|| "N/A".to_string());
                    return (sample.clone(), cuda);
                }
            }
        }
    }

    let mut sample = CachedGpuSample {
        name: "No NVIDIA GPU detected".to_string(),
        driver_version: "N/A".to_string(),
        ..Default::default()
    };

    if let Some(csv) = run_nvidia_smi(&[
        "--query-gpu=name,driver_version,memory.total,memory.free,memory.used,utilization.gpu,temperature.gpu,power.draw",
        "--format=csv,noheader,nounits",
    ])
    .await
    {
        if let Some(first_line) = csv.lines().map(str::trim).find(|line| !line.is_empty()) {
            let parts: Vec<&str> = first_line.split(',').map(str::trim).collect();
            if parts.len() >= 5 {
                sample.available = true;
                if !parts[0].is_empty() {
                    sample.name = parts[0].to_string();
                }
                if !parts[1].is_empty() {
                    sample.driver_version = parts[1].to_string();
                }
                sample.vram_total_mb = parts[2].parse::<u64>().unwrap_or(0);
                sample.vram_free_mb = parts[3].parse::<u64>().unwrap_or(0);
                sample.vram_used_mb = parts[4].parse::<u64>().unwrap_or(0);
                if parts.len() >= 6 {
                    sample.gpu_utilization_pct = parse_optional_f64(parts[5]);
                }
                if parts.len() >= 7 {
                    sample.gpu_temp_c = parse_optional_f64(parts[6]);
                }
                if parts.len() >= 8 {
                    sample.gpu_power_w = parse_optional_f64(parts[7]);
                }
            }
        }
        // Only query compute apps when VRAM usage is elevated or headroom is tight.
        if sample.available && (sample.vram_used_mb >= 3_000 || sample.vram_free_mb < 6_000) {
            if let Some(apps_csv) =
                run_nvidia_smi(&["--query-compute-apps=pid,process_name", "--format=csv,noheader"])
                    .await
            {
                let mut ignored = HashSet::new();
                ignored.insert(std::process::id());
                sample.external_gpu_apps = parse_external_gpu_apps(&apps_csv, &ignored);
            }
        }
        // Only query full nvidia-smi once per process to extract CUDA Version.
        if sample.available && CACHED_CUDA_VERSION.get().is_none() {
            if let Some(full) = run_nvidia_smi(&[]).await {
                if let Some(idx) = full.find("CUDA Version:") {
                    let tail = full[idx + "CUDA Version:".len()..].trim_start();
                    let ver: String = tail
                        .chars()
                        .take_while(|c| c.is_ascii_digit() || *c == '.')
                        .collect();
                    if !ver.is_empty() {
                        let _ = CACHED_CUDA_VERSION.set(ver);
                    }
                }
            }
        }
    }

    if let Ok(mut guard) = cache.lock() {
        *guard = Some((Instant::now(), sample.clone()));
    }
    let cuda = CACHED_CUDA_VERSION
        .get()
        .cloned()
        .unwrap_or_else(|| "N/A".to_string());
    (sample, cuda)
}

pub(crate) fn compute_used_pct(total: u64, free: u64, used_override: Option<u64>) -> f64 {
    if total == 0 {
        return 0.0;
    }
    let used = used_override.unwrap_or_else(|| total.saturating_sub(free));
    (((used as f64 / total as f64) * 1000.0).round() / 10.0).clamp(0.0, 100.0)
}

pub(crate) async fn detect_hardware_stats(paths_to_check: &[String]) -> GpuStats {
    detect_hardware_stats_inner(paths_to_check, false).await
}

pub(crate) async fn detect_hardware_stats_fresh(paths_to_check: &[String]) -> GpuStats {
    detect_hardware_stats_inner(paths_to_check, true).await
}

async fn detect_hardware_stats_inner(paths_to_check: &[String], force_refresh: bool) -> GpuStats {
    let (system_ram_total_mb, system_ram_free_mb) = system_ram_mb();
    let system_ram_used_pct = compute_used_pct(system_ram_total_mb, system_ram_free_mb, None);
    let cpu_usage_pct = sample_cpu_usage_pct();

    let mut all_paths = Vec::with_capacity(paths_to_check.len() + 2);
    if let Ok(cwd) = std::env::current_dir() {
        all_paths.push(cwd.to_string_lossy().into_owned());
    }
    if let Some(home) = std::env::var_os("USERPROFILE") {
        all_paths.push(PathBuf::from(home).to_string_lossy().into_owned());
    }
    all_paths.extend(paths_to_check.iter().cloned());
    let disk_free_gb = get_disk_free_gb_map(&all_paths);

    let (sample, cuda_version) = sample_gpu_cached(force_refresh).await;
    let vram_used_pct = compute_used_pct(
        sample.vram_total_mb,
        sample.vram_free_mb,
        Some(sample.vram_used_mb),
    );

    let mut advisories = Vec::new();
    if !sample.available {
        advisories
            .push("nvidia-smi unavailable. GPU acceleration cannot be verified locally.".into());
    } else {
        if sample.vram_total_mb >= 15_500 {
            advisories.push(format!(
                "{} ({} GB VRAM): Optimal for SDXL / Anima / Flux workflows; concurrent heavy jobs are serialized safely.",
                sample.name,
                ((sample.vram_total_mb as f64) / 1024.0).round() as u64
            ));
        } else if sample.vram_total_mb >= 8_000 {
            advisories.push(format!(
                "{} ({} GB VRAM): Adaptive or Eco profile recommended for SDXL.",
                sample.name,
                ((sample.vram_total_mb as f64) / 1024.0).round() as u64
            ));
        } else {
            advisories.push(format!(
                "Low VRAM ({} MB): Eco profile enabled with aggressive offloading.",
                sample.vram_total_mb
            ));
        }
        if sample.vram_free_mb > 0 && sample.vram_free_mb < 4_000 {
            advisories.push(format!(
                "Only {:.1} GB VRAM is free; Kirea will auto-reclaim resident models before heavy switches.",
                sample.vram_free_mb as f64 / 1024.0
            ));
        }
    }

    if system_ram_total_mb > 0 && system_ram_free_mb < 6_000 {
        advisories.push(format!(
            "System RAM free is {:.1} GB of {:.0} GB; large text encoders may page to disk.",
            system_ram_free_mb as f64 / 1024.0,
            system_ram_total_mb as f64 / 1024.0
        ));
    }

    let recommended_max_batch = if sample.vram_total_mb >= 15_500 {
        4
    } else if sample.vram_total_mb >= 10_000 {
        2
    } else {
        1
    };

    let external_vram_warning = build_external_vram_warning(
        sample.vram_total_mb,
        sample.vram_free_mb,
        sample.vram_used_mb,
        false,
        &sample.external_gpu_apps,
    );
    if let Some(ref warning) = external_vram_warning {
        advisories.insert(0, warning.clone());
    }

    GpuStats {
        available: sample.available,
        name: sample.name,
        driver_version: sample.driver_version,
        cuda_version,
        vram_total_mb: sample.vram_total_mb,
        vram_free_mb: sample.vram_free_mb,
        vram_used_mb: sample.vram_used_mb,
        vram_used_pct,
        system_ram_total_mb,
        system_ram_free_mb,
        system_ram_used_pct,
        cpu_usage_pct,
        gpu_utilization_pct: sample.gpu_utilization_pct,
        gpu_temp_c: sample.gpu_temp_c,
        gpu_power_w: sample.gpu_power_w,
        disk_free_gb,
        recommended_max_batch,
        advisories,
        external_gpu_apps: sample.external_gpu_apps,
        external_vram_warning,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        compute_used_pct, get_disk_free_gb_map, parse_optional_f64, process_tree_memory_mb,
    };

    #[test]
    fn reports_disk_free_space_for_existing_root() {
        let temp = std::env::temp_dir().to_string_lossy().into_owned();
        let map = get_disk_free_gb_map(&[temp]);
        assert!(!map.is_empty());
        assert!(map.values().all(|gb| *gb >= 0.0));
    }

    #[test]
    fn computes_usage_percentages_and_parses_metrics() {
        assert_eq!(compute_used_pct(16000, 4000, Some(12000)), 75.0);
        assert_eq!(compute_used_pct(0, 0, None), 0.0);
        assert_eq!(parse_optional_f64("62.5"), Some(62.5));
        assert_eq!(parse_optional_f64("N/A"), None);
        assert_eq!(parse_optional_f64("[Not Supported]"), None);
    }

    #[test]
    fn measures_current_process_tree_memory_without_subprocess() {
        let mem = process_tree_memory_mb(std::process::id());
        assert!(mem.process_count >= 1);
        assert!(mem.working_set_mb > 0.0);
    }

    #[test]
    fn detects_external_gpu_apps_and_builds_vram_warning() {
        use super::{build_external_vram_warning, parse_external_gpu_apps};
        use std::collections::HashSet;

        let csv = "\
10584, C:\\Windows\\explorer.exe
21056, C:\\Program Files\\BraveSoftware\\brave.exe
756036, C:\\Users\\Harris\\AppData\\Local\\hermes\\tools\\llama-server.exe
99999, C:\\Tools\\ollama.exe
4242, C:\\Tools\\python.exe
";
        let mut ignored = HashSet::new();
        ignored.insert(4242);
        let apps = parse_external_gpu_apps(csv, &ignored);
        assert_eq!(apps, vec!["llama-server.exe", "ollama.exe"]);

        let warn = build_external_vram_warning(16_376, 2_269, 13_793, false, &apps)
            .expect("expected warning when external app uses GPU");
        assert!(warn.contains("llama-server.exe"));
        assert!(warn.contains("2.2 GB free"));

        assert!(build_external_vram_warning(16_376, 14_100, 1_900, false, &[]).is_none());
        let unknown_warn = build_external_vram_warning(16_376, 3_200, 13_000, false, &[])
            .expect("expected high-usage warning even without named app");
        assert!(unknown_warn.contains("External GPU memory usage is high"));
    }
}
