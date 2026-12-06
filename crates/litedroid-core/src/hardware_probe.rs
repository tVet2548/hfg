use crate::config::{GpuBackend, HardwareProfile, HypervisorType};
use serde::{Deserialize, Serialize};
use sysinfo::System;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CpuVendor {
    Intel,
    Amd,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GpuVendor {
    Nvidia,
    AmdRadeon,
    IntelIntegrated,
    MicrosoftBasicOrUnknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareReport {
    pub cpu_brand: String,
    pub cpu_vendor: CpuVendor,
    pub physical_cores: usize,
    pub logical_threads: usize,
    pub total_ram_mb: u64,
    pub supports_avx2: bool,
    pub supports_sse42: bool,
    pub legacy_ivy_bridge_mode: bool,
    pub whpx_available: bool,
    pub aehd_available: bool,
    pub gpu_name: String,
    pub gpu_vendor: GpuVendor,
    pub recommended_hypervisor: HypervisorType,
    pub recommended_gpu_backend: GpuBackend,
    pub recommended_profile: HardwareProfile,
    pub notes: Vec<String>,
}

pub fn probe_hardware() -> HardwareReport {
    let mut sys = System::new_all();
    sys.refresh_cpu_all();
    sys.refresh_memory();

    let cpu_brand = sys
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Generic x86_64 Processor".to_string());

    let brand_lower = cpu_brand.to_lowercase();
    let cpu_vendor = if brand_lower.contains("intel") {
        CpuVendor::Intel
    } else if brand_lower.contains("amd") || brand_lower.contains("ryzen") {
        CpuVendor::Amd
    } else {
        CpuVendor::Unknown
    };

    let logical_threads = sys.cpus().len().max(2);
    let physical_cores = sys.physical_core_count().unwrap_or(logical_threads / 2).max(2);
    let total_ram_mb = (sys.total_memory() / (1024 * 1024)).max(2048);

    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    let (supports_avx2, supports_sse42) = (
        std::is_x86_feature_detected!("avx2"),
        std::is_x86_feature_detected!("sse4.2"),
    );

    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    let (supports_avx2, supports_sse42) = (false, true);

    // Legacy Intel CPUs like Core i5-3475S (Ivy Bridge) lack AVX2 but work cleanly
    // when QEMU/AOSP flags avoid AVX2-only host CPU features.
    let legacy_ivy_bridge_mode = cpu_vendor == CpuVendor::Intel && !supports_avx2;

    let (whpx_available, aehd_available) = probe_hypervisors();
    let (gpu_name, gpu_vendor) = probe_primary_gpu();

    let mut notes = Vec::new();
    if legacy_ivy_bridge_mode {
        notes.push(
            "CPU Intel không có AVX2 (tương thích Ivy Bridge / i5-3475S): tự động dùng chế độ tương thích không AVX2."
                .to_string(),
        );
    }

    let recommended_hypervisor = if whpx_available {
        HypervisorType::Whpx
    } else if aehd_available {
        notes.push("WHPX chưa bật; tự động chuyển sang AEHD.".to_string());
        HypervisorType::Aehd
    } else {
        notes.push(
            "Chưa phát hiện WHPX hoặc AEHD; dùng Software Fallback để đảm bảo khởi động được."
                .to_string(),
        );
        HypervisorType::SoftwareFallback
    };

    let recommended_gpu_backend = match gpu_vendor {
        GpuVendor::Nvidia | GpuVendor::AmdRadeon => GpuBackend::AngleIndirect,
        GpuVendor::IntelIntegrated => {
            if legacy_ivy_bridge_mode {
                notes.push(
                    "GPU Intel đời cũ: ưu tiên ANGLE D3D11 và sẵn sàng fallback sang SwiftShader nếu driver lỗi."
                        .to_string(),
                );
            }
            GpuBackend::AngleIndirect
        }
        GpuVendor::MicrosoftBasicOrUnknown => {
            notes.push("Không nhận diện được GPU tăng tốc; chuyển sang swiftshader_indirect.".to_string());
            GpuBackend::SwiftshaderIndirect
        }
    };

    let recommended_profile = if total_ram_mb >= 16000 && physical_cores >= 6 {
        HardwareProfile::Performance
    } else if total_ram_mb >= 8000 && physical_cores >= 4 {
        HardwareProfile::Balanced
    } else {
        HardwareProfile::Light
    };

    HardwareReport {
        cpu_brand,
        cpu_vendor,
        physical_cores,
        logical_threads,
        total_ram_mb,
        supports_avx2,
        supports_sse42,
        legacy_ivy_bridge_mode,
        whpx_available,
        aehd_available,
        gpu_name,
        gpu_vendor,
        recommended_hypervisor,
        recommended_gpu_backend,
        recommended_profile,
        notes,
    }
}

#[cfg(target_os = "windows")]
fn probe_hypervisors() -> (bool, bool) {
    use std::path::Path;
    let sys_dir = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    let whpx_dll = Path::new(&sys_dir).join("System32").join("WinHvPlatform.dll");
    let whpx = whpx_dll.exists();

    let aehd_exists = std::fs::OpenOptions::new()
        .read(true)
        .open("\\\\.\\aehd")
        .is_ok();

    (whpx, aehd_exists)
}

#[cfg(not(target_os = "windows"))]
fn probe_hypervisors() -> (bool, bool) {
    (false, false)
}

#[cfg(target_os = "windows")]
fn probe_primary_gpu() -> (String, GpuVendor) {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    unsafe {
        if let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() {
            if let Ok(adapter) = factory.EnumAdapters1(0) {
                if let Ok(desc) = adapter.GetDesc1() {
                    let raw = &desc.Description;
                    let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
                    let name = String::from_utf16_lossy(&raw[..end]).trim().to_string();
                    let lower = name.to_lowercase();
                    let vendor = if lower.contains("nvidia") || desc.VendorId == 0x10DE {
                        GpuVendor::Nvidia
                    } else if lower.contains("amd") || lower.contains("radeon") || desc.VendorId == 0x1002 {
                        GpuVendor::AmdRadeon
                    } else if lower.contains("intel") || desc.VendorId == 0x8086 {
                        GpuVendor::IntelIntegrated
                    } else {
                        GpuVendor::MicrosoftBasicOrUnknown
                    };
                    return (name, vendor);
                }
            }
        }
    }
    ("Microsoft Basic Display Adapter".to_string(), GpuVendor::MicrosoftBasicOrUnknown)
}

#[cfg(not(target_os = "windows"))]
fn probe_primary_gpu() -> (String, GpuVendor) {
    ("Software / Generic Adapter".to_string(), GpuVendor::MicrosoftBasicOrUnknown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_hardware_returns_valid_profile_and_cores() {
        let report = probe_hardware();
        assert!(report.physical_cores >= 2);
        assert!(report.logical_threads >= 2);
        assert!(report.total_ram_mb >= 2048);
        assert!(!report.cpu_brand.is_empty());
    }
}

