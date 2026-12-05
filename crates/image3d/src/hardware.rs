//! Hardware capability detection for NVIDIA (CUDA) and AMD Radeon (DirectML) GPUs on Windows.

use crate::error::Image3dError;
use crate::types::{GpuAdapterInfo, GpuBackendKind, HardwareReport};
use std::process::Command;

/// Default safety headroom reserved above model minimum VRAM (1 GiB).
pub const DEFAULT_VRAM_SAFETY_MARGIN_MB: u64 = 1024;
/// Minimum system RAM recommended for mesh extraction + UV baking.
pub const MIN_SYSTEM_RAM_MB: u64 = 8192;

#[derive(Debug, Clone)]
pub struct HardwareCapabilityService {
    pub vram_safety_margin_mb: u64,
}

impl Default for HardwareCapabilityService {
    fn default() -> Self {
        Self {
            vram_safety_margin_mb: DEFAULT_VRAM_SAFETY_MARGIN_MB,
        }
    }
}

impl HardwareCapabilityService {
    pub fn new(vram_safety_margin_mb: u64) -> Self {
        Self {
            vram_safety_margin_mb,
        }
    }

    /// Detect host GPU adapters, VRAM capacity, and system RAM without starting Python.
    pub fn probe_host(&self) -> HardwareReport {
        let os = std::env::consts::OS.to_string();
        let arch = std::env::consts::ARCH.to_string();
        let system_ram_mb = probe_system_ram_mb();

        let mut adapters = Vec::new();

        // 1. Probe NVIDIA GPUs via `nvidia-smi` (provides live total & free VRAM).
        if let Some(mut nv_adapters) = probe_nvidia_smi() {
            adapters.append(&mut nv_adapters);
        }

        // 2. On Windows, also probe Display Class 64-bit `qwMemorySize` registry entries
        //    so AMD Radeon RX GPUs (and NVIDIA GPUs if nvidia-smi isn't on PATH) report accurate >4GB VRAM.
        #[cfg(target_os = "windows")]
        {
            if let Some(win_adapters) = probe_windows_display_adapters() {
                for wa in win_adapters {
                    let already_listed = adapters
                        .iter()
                        .any(|a| a.name.eq_ignore_ascii_case(&wa.name));
                    if !already_listed {
                        adapters.push(wa);
                    }
                }
            }
        }

        // Select best discrete adapter by highest total VRAM, preferring CUDA when tied.
        let selected_adapter = adapters
            .iter()
            .max_by_key(|a| {
                let cuda_bonus = if a.backend == GpuBackendKind::Cuda {
                    1_u64
                } else {
                    0_u64
                };
                (a.is_discrete as u64, a.vram_total_mb, cuda_bonus)
            })
            .cloned();

        let preferred_backend = selected_adapter
            .as_ref()
            .map(|a| a.backend)
            .unwrap_or(GpuBackendKind::None);

        let (compatible, reason) = match &selected_adapter {
            None => (
                false,
                Some(
                    "No compatible NVIDIA (CUDA) or AMD Radeon (DirectML) GPU detected on this host."
                        .to_string(),
                ),
            ),
            Some(gpu) if gpu.vram_total_mb < 6144 => (
                false,
                Some(format!(
                    "Detected GPU `{}` has {} MB VRAM; at least 6144 MB VRAM is required for local 3D generation.",
                    gpu.name, gpu.vram_total_mb
                )),
            ),
            Some(_) if system_ram_mb > 0 && system_ram_mb < MIN_SYSTEM_RAM_MB => (
                false,
                Some(format!(
                    "Detected {} MB system RAM; at least {} MB is required.",
                    system_ram_mb, MIN_SYSTEM_RAM_MB
                )),
            ),
            Some(_) => (true, None),
        };

        HardwareReport {
            os,
            arch,
            system_ram_mb,
            adapters,
            selected_adapter,
            preferred_backend,
            compatible,
            reason,
        }
    }

    /// Enforce that the detected GPU satisfies `model_min_vram_mb + vram_safety_margin_mb`.
    pub fn check_vram_budget(
        &self,
        report: &HardwareReport,
        model_min_vram_mb: u64,
    ) -> Result<(), Image3dError> {
        let Some(gpu) = &report.selected_adapter else {
            return Err(Image3dError::HardwareUnsupported(
                report
                    .reason
                    .clone()
                    .unwrap_or_else(|| "no supported GPU adapter found".into()),
            ));
        };

        if gpu.backend == GpuBackendKind::None {
            return Err(Image3dError::HardwareUnsupported(format!(
                "GPU `{}` does not support CUDA or Windows DirectML",
                gpu.name
            )));
        }

        let required_with_margin = model_min_vram_mb.saturating_add(self.vram_safety_margin_mb);
        let effective_available = gpu.vram_free_mb.max(gpu.vram_total_mb * 85 / 100);

        if gpu.vram_total_mb < model_min_vram_mb || effective_available < required_with_margin {
            return Err(Image3dError::InsufficientVram {
                gpu_name: gpu.name.clone(),
                required_mb: required_with_margin,
                available_mb: gpu.vram_free_mb,
            });
        }
        Ok(())
    }
}

fn probe_nvidia_smi() -> Option<Vec<GpuAdapterInfo>> {
    let output = Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,memory.total,memory.free,driver_version",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut list = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
        if parts.len() >= 4 {
            let name = parts[0].to_string();
            let total = parts[1].parse::<u64>().unwrap_or(0);
            let free = parts[2].parse::<u64>().unwrap_or(total);
            let driver = Some(parts[3].to_string());
            if total > 0 {
                list.push(GpuAdapterInfo {
                    name,
                    vendor: "NVIDIA".to_string(),
                    vram_total_mb: total,
                    vram_free_mb: free,
                    driver_version: driver,
                    backend: GpuBackendKind::Cuda,
                    is_discrete: true,
                });
            }
        }
    }
    if list.is_empty() { None } else { Some(list) }
}

#[cfg(target_os = "windows")]
fn probe_windows_display_adapters() -> Option<Vec<GpuAdapterInfo>> {
    // Query 64-bit `HardwareInformation.qwMemorySize` from Display Class registry via PowerShell JSON
    // (avoids 32-bit 4GB truncation in Win32_VideoController.AdapterRAM).
    let ps_script = r#"
$items = @()
$keys = Get-ChildItem 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}' -ErrorAction SilentlyContinue
foreach ($k in $keys) {
  if ($k.PSChildName -match '^\d{4}$') {
    $p = Get-ItemProperty $k.PSPath -ErrorAction SilentlyContinue
    if ($null -ne $p.DriverDesc) {
      $mem = $p.'HardwareInformation.qwMemorySize'
      if ($mem -is [byte[]]) { $mem = [BitConverter]::ToUInt64($mem, 0) }
      $items += [PSCustomObject]@{
        name = [string]$p.DriverDesc
        provider = [string]$p.ProviderName
        driver = [string]$p.DriverVersion
        vram_bytes = [uint64]($mem | ForEach-Object { $_ })
      }
    }
  }
}
$items | ConvertTo-Json -Compress
"#;

    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps_script])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return None;
    }
    let val: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    let arr = match val {
        serde_json::Value::Array(a) => a,
        obj @ serde_json::Value::Object(_) => vec![obj],
        _ => return None,
    };

    let mut out = Vec::new();
    for entry in arr {
        let name = entry
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if name.is_empty() || name.to_ascii_lowercase().contains("basic display") {
            continue;
        }
        let provider = entry
            .get("provider")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let driver = entry
            .get("driver")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from);
        let vram_bytes = entry
            .get("vram_bytes")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let vram_mb = vram_bytes / (1024 * 1024);

        let lower = name.to_ascii_lowercase();
        let vendor = if lower.contains("nvidia") || provider.to_ascii_lowercase().contains("nvidia")
        {
            "NVIDIA".to_string()
        } else if lower.contains("amd")
            || lower.contains("radeon")
            || provider.to_ascii_lowercase().contains("advanced micro")
        {
            "AMD".to_string()
        } else if lower.contains("intel") {
            "Intel".to_string()
        } else {
            provider
        };

        let backend = if vendor == "NVIDIA" {
            GpuBackendKind::Cuda
        } else if vendor == "AMD" || vendor == "Intel" {
            GpuBackendKind::Directml
        } else {
            GpuBackendKind::None
        };

        let is_discrete = vram_mb >= 4096
            && !lower.contains("radeon(tm) graphics")
            && !lower.contains("uhd graphics")
            && !lower.contains("iris");

        out.push(GpuAdapterInfo {
            name,
            vendor,
            vram_total_mb: vram_mb,
            vram_free_mb: vram_mb * 88 / 100,
            driver_version: driver,
            backend,
            is_discrete,
        });
    }
    if out.is_empty() { None } else { Some(out) }
}

fn probe_system_ram_mb() -> u64 {
    #[cfg(target_os = "windows")]
    {
        let out = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory",
            ])
            .output()
            .ok();
        if let Some(o) = out
            && o.status.success()
            && let Ok(bytes) = String::from_utf8_lossy(&o.stdout).trim().parse::<u64>()
        {
            return bytes / (1024 * 1024);
        }
    }
    16384
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vram_budget_rejects_underpowered_gpu() {
        let svc = HardwareCapabilityService::new(1024);
        let report = HardwareReport {
            os: "windows".into(),
            arch: "x86_64".into(),
            system_ram_mb: 32768,
            adapters: vec![],
            selected_adapter: Some(GpuAdapterInfo {
                name: "Entry GPU 4GB".into(),
                vendor: "NVIDIA".into(),
                vram_total_mb: 4096,
                vram_free_mb: 3800,
                driver_version: None,
                backend: GpuBackendKind::Cuda,
                is_discrete: true,
            }),
            preferred_backend: GpuBackendKind::Cuda,
            compatible: false,
            reason: None,
        };
        let err = svc.check_vram_budget(&report, 6656).unwrap_err();
        assert_eq!(err.code(), "insufficient_vram");
    }

    #[test]
    fn vram_budget_accepts_16gb_radeon_or_24gb_nvidia() {
        let svc = HardwareCapabilityService::new(1024);
        let report = HardwareReport {
            os: "windows".into(),
            arch: "x86_64".into(),
            system_ram_mb: 32768,
            adapters: vec![],
            selected_adapter: Some(GpuAdapterInfo {
                name: "AMD Radeon RX 7800 XT".into(),
                vendor: "AMD".into(),
                vram_total_mb: 16368,
                vram_free_mb: 14400,
                driver_version: Some("32.0.32029.2010".into()),
                backend: GpuBackendKind::Directml,
                is_discrete: true,
            }),
            preferred_backend: GpuBackendKind::Directml,
            compatible: true,
            reason: None,
        };
        svc.check_vram_budget(&report, 6656).unwrap();
    }
}
