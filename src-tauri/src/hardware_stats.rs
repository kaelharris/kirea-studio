use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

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
    #[serde(rename = "systemRamTotalMB")]
    pub(crate) system_ram_total_mb: u64,
    #[serde(rename = "systemRamFreeMB")]
    pub(crate) system_ram_free_mb: u64,
    #[serde(rename = "diskFreeGB")]
    pub(crate) disk_free_gb: BTreeMap<String, f64>,
    pub(crate) recommended_max_batch: u32,
    pub(crate) advisories: Vec<String>,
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

pub(crate) async fn detect_hardware_stats(paths_to_check: &[String]) -> GpuStats {
    let (system_ram_total_mb, system_ram_free_mb) = system_ram_mb();
    let mut all_paths = Vec::with_capacity(paths_to_check.len() + 2);
    if let Ok(cwd) = std::env::current_dir() {
        all_paths.push(cwd.to_string_lossy().into_owned());
    }
    if let Some(home) = std::env::var_os("USERPROFILE") {
        all_paths.push(PathBuf::from(home).to_string_lossy().into_owned());
    }
    all_paths.extend(paths_to_check.iter().cloned());
    let disk_free_gb = get_disk_free_gb_map(&all_paths);

    let mut available = false;
    let mut name = "No NVIDIA GPU detected".to_string();
    let mut driver_version = "N/A".to_string();
    let mut cuda_version = "N/A".to_string();
    let mut vram_total_mb = 0_u64;
    let mut vram_free_mb = 0_u64;
    let mut vram_used_mb = 0_u64;

    if let Some(csv) = run_nvidia_smi(&[
        "--query-gpu=name,driver_version,memory.total,memory.free,memory.used",
        "--format=csv,noheader,nounits",
    ])
    .await
    {
        if let Some(first_line) = csv.lines().map(str::trim).find(|line| !line.is_empty()) {
            let parts: Vec<&str> = first_line.split(',').map(str::trim).collect();
            if parts.len() >= 5 {
                available = true;
                if !parts[0].is_empty() {
                    name = parts[0].to_string();
                }
                if !parts[1].is_empty() {
                    driver_version = parts[1].to_string();
                }
                vram_total_mb = parts[2].parse::<u64>().unwrap_or(0);
                vram_free_mb = parts[3].parse::<u64>().unwrap_or(0);
                vram_used_mb = parts[4].parse::<u64>().unwrap_or(0);
            }
        }
        if let Some(full) = run_nvidia_smi(&[]).await {
            if let Some(idx) = full.find("CUDA Version:") {
                let tail = full[idx + "CUDA Version:".len()..].trim_start();
                let ver: String = tail
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '.')
                    .collect();
                if !ver.is_empty() {
                    cuda_version = ver;
                }
            }
        }
    }

    let mut advisories = Vec::new();
    if !available {
        advisories
            .push("nvidia-smi unavailable. GPU acceleration cannot be verified locally.".into());
    } else {
        if vram_total_mb >= 15_500 {
            advisories.push(format!(
                "{name} ({} GB VRAM): Optimal for SDXL 1024px and SD 1.5; keep concurrent active jobs at 1.",
                ((vram_total_mb as f64) / 1024.0).round() as u64
            ));
        } else if vram_total_mb >= 8_000 {
            advisories.push(format!(
                "{name} ({} GB VRAM): Use Balanced or Memory Saver profile for SDXL.",
                ((vram_total_mb as f64) / 1024.0).round() as u64
            ));
        } else {
            advisories.push(format!(
                "Low VRAM ({vram_total_mb} MB): Prefer Memory Saver profile and 512–768px dimensions."
            ));
        }
        if vram_free_mb > 0 && vram_free_mb < 6_000 {
            advisories.push(format!(
                "Only {:.1} GB VRAM is currently free; close GPU-heavy desktop windows if OOM occurs.",
                vram_free_mb as f64 / 1024.0
            ));
        }
    }

    if system_ram_total_mb > 0 && system_ram_free_mb < 8_000 {
        advisories.push(format!(
            "System RAM free is {:.1} GB of {:.0} GB; large text encoders (e.g. T5-XXL) may swap to disk.",
            system_ram_free_mb as f64 / 1024.0,
            system_ram_total_mb as f64 / 1024.0
        ));
    }

    let recommended_max_batch = if vram_total_mb >= 15_500 {
        4
    } else if vram_total_mb >= 10_000 {
        2
    } else {
        1
    };

    GpuStats {
        available,
        name,
        driver_version,
        cuda_version,
        vram_total_mb,
        vram_free_mb,
        vram_used_mb,
        system_ram_total_mb,
        system_ram_free_mb,
        disk_free_gb,
        recommended_max_batch,
        advisories,
    }
}

#[cfg(test)]
mod tests {
    use super::get_disk_free_gb_map;

    #[test]
    fn reports_disk_free_space_for_existing_root() {
        let temp = std::env::temp_dir().to_string_lossy().into_owned();
        let map = get_disk_free_gb_map(&[temp]);
        assert!(!map.is_empty());
        assert!(map.values().all(|gb| *gb >= 0.0));
    }
}
