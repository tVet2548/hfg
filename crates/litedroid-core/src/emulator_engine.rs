use crate::config::{AppSettings, GpuBackend, HypervisorType};
use crate::hardware_probe::HardwareReport;
use crate::instance::InstanceInfo;
use crate::paths::AppPaths;
use anyhow::Result;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tracing::{info, warn};

#[derive(Debug, Clone)]
pub struct LaunchOutcome {
    pub pid: u32,
    pub adb_serial: String,
    pub used_gpu: GpuBackend,
    pub used_hypervisor: HypervisorType,
    pub fallback_triggered: bool,
    pub fallback_reason: Option<String>,
}

pub struct EmulatorEngine {
    paths: AppPaths,
}

impl EmulatorEngine {
    pub fn new(paths: AppPaths) -> Self {
        Self { paths }
    }

    /// Launches the AOSP emulator with multi-layer fallback resilience:
    /// Layer 1: Configured Hypervisor (WHPX/AEHD) + Optimal GPU (angle_indirect/host)
    /// Layer 2: AEHD/Host or WHPX + swangle_indirect
    /// Layer 3: Safe Software Compatibility (-accel off -gpu swangle_indirect -no-snapshot-load)
    pub fn launch_with_fallback(
        &self,
        instance: &InstanceInfo,
        settings: &mut AppSettings,
        hw: &HardwareReport,
        embed_hwnd: Option<isize>,
    ) -> Result<(Child, LaunchOutcome)> {
        self.launch_with_options(instance, settings, hw, embed_hwnd, false)
    }

    /// Launches the emulator with explicit control over `-writable-system` ROM modding mode.
    pub fn launch_with_options(
        &self,
        instance: &InstanceInfo,
        settings: &mut AppSettings,
        hw: &HardwareReport,
        embed_hwnd: Option<isize>,
        force_writable_system: bool,
    ) -> Result<(Child, LaunchOutcome)> {
        let emu_exe = self.paths.emulator_exe();
        if !emu_exe.exists() {
            return Err(anyhow::anyhow!(
                "Missing AOSP emulator binary at {}. Run First-Time Setup Wizard in LiteDroidManager or set ANDROID_SDK_ROOT.",
                emu_exe.display()
            ));
        }

        let mut attempts: Vec<(HypervisorType, GpuBackend, bool)> = vec![
            (settings.hypervisor, settings.gpu_backend, false),
        ];

        if settings.auto_fallback_enabled {
            if settings.gpu_backend != GpuBackend::SwangleIndirect {
                attempts.push((settings.hypervisor, GpuBackend::SwangleIndirect, false));
            }
            attempts.push((
                HypervisorType::SoftwareFallback,
                GpuBackend::SwangleIndirect,
                true,
            ));
        }

        let mut last_err = None;
        for (idx, (hypervisor, gpu, safe_boot)) in attempts.into_iter().enumerate() {
            let mut cmd = self.build_command(
                instance,
                hypervisor,
                gpu,
                hw,
                safe_boot,
                force_writable_system,
                embed_hwnd,
            );
            info!(
                "Boot attempt #{} for {} (hypervisor={:?}, gpu={:?}, writable_system={}, legacy_no_avx2={})",
                idx + 1,
                instance.id,
                hypervisor,
                gpu,
                instance.writable_system_mod || force_writable_system,
                hw.legacy_ivy_bridge_mode
            );

            match cmd.spawn() {
                Ok(mut child) => {
                    // Wait briefly to detect immediate driver/hypervisor crash on startup
                    let start = Instant::now();
                    let mut crashed_early = false;
                    while start.elapsed() < Duration::from_millis(1800) {
                        if let Ok(Some(exit)) = child.try_wait() {
                            warn!(
                                "Emulator exited early on attempt #{} with status {}",
                                idx + 1,
                                exit
                            );
                            crashed_early = true;
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(150));
                    }

                    if !crashed_early {
                        let fallback_triggered = idx > 0;
                        let fallback_reason = if fallback_triggered {
                            let msg = format!(
                                "Tăng tốc phần cứng ban đầu gặp lỗi; LiteDroid đã tự hạ cấp an toàn sang {} + {} để đảm bảo vào màn hình Android.",
                                hypervisor.label(),
                                gpu.label()
                            );
                            settings.gpu_backend = gpu;
                            settings.hypervisor = hypervisor;
                            settings.last_fallback_notice = Some(msg.clone());
                            let _ = settings.save(&self.paths);
                            Some(msg)
                        } else {
                            None
                        };

                        let pid = child.id();
                        return Ok((
                            child,
                            LaunchOutcome {
                                pid,
                                adb_serial: format!("emulator-{}", instance.adb_port),
                                used_gpu: gpu,
                                used_hypervisor: hypervisor,
                                fallback_triggered,
                                fallback_reason,
                            },
                        ));
                    }
                    last_err = Some(anyhow::anyhow!("Early exit on attempt #{}", idx + 1));
                }
                Err(err) => {
                    warn!("Spawn failed on attempt #{}: {}", idx + 1, err);
                    last_err = Some(err.into());
                }
            }
        }

        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("All emulator boot layers failed")))
    }

    pub fn build_command(
        &self,
        instance: &InstanceInfo,
        hypervisor: HypervisorType,
        gpu: GpuBackend,
        hw: &HardwareReport,
        safe_boot: bool,
        force_writable_system: bool,
        embed_hwnd: Option<isize>,
    ) -> Command {
        let mut cmd = Command::new(self.paths.emulator_exe());
        cmd.env("ANDROID_AVD_HOME", &self.paths.instances_dir)
            .env("ANDROID_SDK_ROOT", self.paths.effective_sdk_dir())
            .arg("-avd")
            .arg(&instance.id)
            .arg("-port")
            .arg(instance.adb_port.to_string())
            .arg("-gpu")
            .arg(gpu.emulator_gpu_flag())
            .arg("-accel")
            .arg(hypervisor.emulator_accel_flag())
            .arg("-cores")
            .arg(instance.cpu_cores.to_string())
            .arg("-memory")
            .arg(instance.ram_mb.to_string())
            .arg("-no-boot-anim");

        // Only hide the standalone Qt chrome when we have a real parent HWND to embed into
        if embed_hwnd.is_some() {
            cmd.arg("-qt-hide-window");
        }

        // Enable -writable-system only when ROM modding / Additional Packages mode is active
        if instance.writable_system_mod || force_writable_system {
            cmd.arg("-writable-system");
        }

        // Attach KernelSU + SUSFS x86_64 kernel/ramdisk overrides if patched for this instance
        if let Some(kernel_path) = instance
            .custom_kernel_path
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            cmd.arg("-kernel").arg(kernel_path);
        }
        if let Some(ramdisk_path) = instance
            .custom_ramdisk_path
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            cmd.arg("-ramdisk").arg(ramdisk_path);
        }

        if safe_boot {
            cmd.arg("-no-snapshot-load");
        }

        // Legacy Intel CPUs (e.g., Ivy Bridge Core i5-3475S) without AVX2
        if hw.legacy_ivy_bridge_mode {
            cmd.args(["-qemu", "-cpu", "IvyBridge,-avx2"]);
        }

        if let Some(hwnd) = embed_hwnd {
            cmd.env("LITEDROID_PARENT_HWND", hwnd.to_string());
        }

        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        cmd
    }
}

/// On Windows, finds the AOSP QEMU window belonging to `child_pid` and embeds it
/// inside the Slint player's container HWND using Win32 SetParent + SetWindowPos.
#[cfg(target_os = "windows")]
pub fn embed_child_hwnd(parent_hwnd: isize, child_pid: u32, width: i32, height: i32) -> bool {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GWL_STYLE, GetWindowThreadProcessId, IsWindowVisible, SWP_NOZORDER,
        SWP_SHOWWINDOW, SetParent, SetWindowLongW, SetWindowPos, WS_CHILD, WS_VISIBLE,
    };

    if parent_hwnd == 0 {
        return false;
    }

    struct SearchCtx {
        target_pid: u32,
        found: Option<HWND>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut SearchCtx);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == ctx.target_pid && IsWindowVisible(hwnd).as_bool() {
            ctx.found = Some(hwnd);
            return BOOL(0);
        }
        BOOL(1)
    }

    let mut ctx = SearchCtx {
        target_pid: child_pid,
        found: None,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut _ as isize));
        if let Some(child_hwnd) = ctx.found {
            let parent = HWND(parent_hwnd as *mut _);
            let _ = SetParent(child_hwnd, parent);
            let _ = SetWindowLongW(child_hwnd, GWL_STYLE, (WS_CHILD.0 | WS_VISIBLE.0) as i32);
            let _ = SetWindowPos(
                child_hwnd,
                HWND::default(),
                0,
                0,
                width,
                height,
                SWP_NOZORDER | SWP_SHOWWINDOW,
            );
            return true;
        }
    }
    false
}

#[cfg(not(target_os = "windows"))]
pub fn embed_child_hwnd(_parent_hwnd: isize, _child_pid: u32, _width: i32, _height: i32) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::HardwareProfile;
    use crate::hardware_probe::{CpuVendor, GpuVendor};
    use crate::instance::AndroidVersion;
    use chrono::Utc;
    use std::path::PathBuf;

    fn dummy_paths() -> AppPaths {
        let base = PathBuf::from(".");
        AppPaths {
            mode: crate::paths::RunMode::Portable,
            exe_dir: base.clone(),
            data_root: base.clone(),
            config_dir: base.clone(),
            logs_dir: base.clone(),
            sdk_dir: base.clone(),
            instances_dir: base.clone(),
            cache_dir: base.clone(),
            backups_dir: base.clone(),
            settings_file: base.join("settings.json"),
            packages_file: base.join("packages.json"),
        }
    }

    #[test]
    fn build_command_attaches_writable_system_and_kernelsu_artifacts() {
        let engine = EmulatorEngine::new(dummy_paths());
        let inst = InstanceInfo {
            id: "ld_test".to_string(),
            name: "Pixel 8 Root".to_string(),
            android_version: AndroidVersion::Android12,
            cpu_cores: 4,
            ram_mb: 4096,
            resolution: "1600x900".to_string(),
            dpi: 320,
            adb_port: 5554,
            is_linked_clone: false,
            parent_id: None,
            installed_packages: vec![],
            writable_system_mod: true,
            custom_kernel_path: Some("C:\\LiteDroid\\kernel-ranchu-ksu".to_string()),
            custom_ramdisk_path: Some("C:\\LiteDroid\\ramdisk-ksu.img".to_string()),
            susfs_enabled: true,
            created_at: Utc::now(),
            disk_usage_mb: 100,
        };
        let hw = HardwareReport {
            cpu_brand: "Intel Core i5-3475S".to_string(),
            cpu_vendor: CpuVendor::Intel,
            physical_cores: 4,
            logical_threads: 4,
            total_ram_mb: 8192,
            supports_avx2: false,
            supports_sse42: true,
            legacy_ivy_bridge_mode: true,
            whpx_available: false,
            aehd_available: true,
            gpu_name: "Intel HD 2500".to_string(),
            gpu_vendor: GpuVendor::IntelIntegrated,
            recommended_hypervisor: HypervisorType::Aehd,
            recommended_gpu_backend: GpuBackend::SwangleIndirect,
            recommended_profile: HardwareProfile::Balanced,
            notes: vec![],
        };

        let cmd = engine.build_command(
            &inst,
            HypervisorType::Aehd,
            GpuBackend::SwangleIndirect,
            &hw,
            false,
            false,
            None,
        );
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        assert!(args.contains(&"-writable-system".to_string()));
        assert!(args.windows(2).any(|w| w[0] == "-kernel" && w[1].contains("kernel-ranchu-ksu")));
        assert!(args.windows(2).any(|w| w[0] == "-ramdisk" && w[1].contains("ramdisk-ksu.img")));
        assert!(args.windows(3).any(|w| w == ["-qemu", "-cpu", "IvyBridge,-avx2"]));
    }
}
