use crate::config::{AppSettings, GpuBackend, HypervisorType};
use crate::hardware_probe::HardwareReport;
use crate::instance::InstanceInfo;
use crate::paths::AppPaths;
use anyhow::Result;
use std::fs;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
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

    /// Runs `emulator.exe -accel-check` to verify whether WHPX or AEHD is truly usable
    /// on the host Windows OS (not just whether WinHvPlatform.dll exists).
    pub fn check_emulator_accel(&self) -> bool {
        let emu = self.paths.emulator_exe();
        if !emu.exists() {
            return false;
        }
        let mut cmd = Command::new(&emu);
        cmd.env("ANDROID_SDK_ROOT", self.paths.effective_sdk_dir())
            .arg("-accel-check");
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        match cmd.output() {
            Ok(out) => {
                let text = format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                let lower = text.to_lowercase();
                let usable = lower.contains("is installed and usable")
                    || (out.status.success() && !lower.contains("accel:\n0") && !lower.contains("accel: 0"));
                info!("emulator -accel-check -> usable={}: {}", usable, text.trim());
                usable
            }
            Err(err) => {
                warn!("emulator -accel-check failed to run: {}", err);
                false
            }
        }
    }

    /// Clears stale `.lock` files inside the AVD folder left behind by unexpected kills.
    pub fn cleanup_stale_locks(&self, instance_id: &str) {
        let avd_dir = self.paths.instances_dir.join(instance_id);
        if let Ok(entries) = fs::read_dir(&avd_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("lock") {
                    if path.is_dir() {
                        let _ = fs::remove_dir_all(&path);
                    } else {
                        let _ = fs::remove_file(&path);
                    }
                }
            }
        }
    }

    /// Launches the AOSP emulator with 4-layer crash-proof fallback resilience:
    /// Layer 1: Configured Hypervisor (when `-accel-check` passes) + Optimal GPU (`angle_indirect`/`host`)
    /// Layer 2: Configured Hypervisor + `swiftshader_indirect`
    /// Layer 3: Software CPU (`-accel off`) + `swiftshader_indirect` + `-no-snapshot-load`
    /// Layer 4: Ultra-Safe Rescue (`-accel off -gpu swiftshader_indirect -no-snapshot -no-audio -feature -Vulkan`)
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

        self.cleanup_stale_locks(&instance.id);
        let accel_usable = self.check_emulator_accel();

        // (hypervisor, gpu, safe_boot, ultra_safe)
        let mut attempts: Vec<(HypervisorType, GpuBackend, bool, bool)> = Vec::new();

        if accel_usable && settings.hypervisor != HypervisorType::SoftwareFallback {
            attempts.push((settings.hypervisor, settings.gpu_backend, false, false));
            if settings.auto_fallback_enabled {
                if settings.gpu_backend != GpuBackend::SwiftshaderIndirect {
                    attempts.push((settings.hypervisor, GpuBackend::SwiftshaderIndirect, false, false));
                }
                attempts.push((
                    HypervisorType::SoftwareFallback,
                    GpuBackend::SwiftshaderIndirect,
                    true,
                    false,
                ));
                attempts.push((
                    HypervisorType::SoftwareFallback,
                    GpuBackend::SwiftshaderIndirect,
                    true,
                    true,
                ));
            }
        } else {
            // Skip doomed `-accel on` attempts when WHPX/AEHD isn't active on the host
            attempts.push((
                HypervisorType::SoftwareFallback,
                GpuBackend::SwiftshaderIndirect,
                true,
                false,
            ));
            attempts.push((
                HypervisorType::SoftwareFallback,
                GpuBackend::SwiftshaderIndirect,
                true,
                true,
            ));
        }

        let mut last_err = None;
        for (idx, (hypervisor, gpu, safe_boot, ultra_safe)) in attempts.into_iter().enumerate() {
            let mut cmd = self.build_command_with_rescue(
                instance,
                hypervisor,
                gpu,
                hw,
                safe_boot,
                ultra_safe,
                force_writable_system,
                embed_hwnd,
            );
            info!(
                "Boot attempt #{} for {} (hypervisor={:?}, gpu={:?}, safe_boot={}, ultra_safe={}, writable_system={}, legacy_no_avx2={})",
                idx + 1,
                instance.id,
                hypervisor,
                gpu,
                safe_boot,
                ultra_safe,
                instance.writable_system_mod || force_writable_system,
                hw.legacy_ivy_bridge_mode
            );

            match cmd.spawn() {
                Ok(mut child) => {
                    let recent_errors = Arc::new(Mutex::new(Vec::<String>::new()));

                    // Drain stdout and stderr in background threads so Windows' 64KB pipe buffer never deadlocks
                    if let Some(stdout) = child.stdout.take() {
                        std::thread::spawn(move || {
                            let reader = BufReader::new(stdout);
                            for line in reader.lines().map_while(Result::ok) {
                                info!("[emu stdout] {}", line);
                            }
                        });
                    }
                    if let Some(stderr) = child.stderr.take() {
                        let err_buf = recent_errors.clone();
                        std::thread::spawn(move || {
                            let reader = BufReader::new(stderr);
                            for line in reader.lines().map_while(Result::ok) {
                                warn!("[emu stderr] {}", line);
                                if let Ok(mut buf) = err_buf.lock() {
                                    if buf.len() >= 12 {
                                        buf.remove(0);
                                    }
                                    buf.push(line);
                                }
                            }
                        });
                    }

                    // Monitor early startup for driver/hypervisor/QEMU crash
                    let start = Instant::now();
                    let mut crashed_early = false;
                    while start.elapsed() < Duration::from_millis(2200) {
                        if let Ok(Some(exit)) = child.try_wait() {
                            std::thread::sleep(Duration::from_millis(80));
                            let tail = recent_errors
                                .lock()
                                .map(|b| b.join(" | "))
                                .unwrap_or_default();
                            warn!(
                                "Emulator exited early on attempt #{} ({}): {}",
                                idx + 1,
                                exit,
                                tail
                            );
                            last_err = Some(anyhow::anyhow!(
                                "Emulator exited ({}): {}",
                                exit,
                                if tail.is_empty() { "early exit".to_string() } else { tail }
                            ));
                            crashed_early = true;
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(150));
                    }

                    if !crashed_early {
                        let fallback_triggered = idx > 0 || !accel_usable;
                        let fallback_reason = if fallback_triggered {
                            let msg = if !accel_usable {
                                "Máy chưa bật WHPX/AEHD; LiteDroid đã tự chạy Software Mode (-accel off -gpu swiftshader_indirect) để tránh crash."
                                    .to_string()
                            } else {
                                format!(
                                    "Tăng tốc phần cứng ban đầu gặp lỗi; LiteDroid đã tự hạ cấp an toàn sang {} + {} để đảm bảo vào màn hình Android.",
                                    hypervisor.label(),
                                    gpu.label()
                                )
                            };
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
        self.build_command_with_rescue(
            instance,
            hypervisor,
            gpu,
            hw,
            safe_boot,
            false,
            force_writable_system,
            embed_hwnd,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn build_command_with_rescue(
        &self,
        instance: &InstanceInfo,
        hypervisor: HypervisorType,
        gpu: GpuBackend,
        hw: &HardwareReport,
        safe_boot: bool,
        ultra_safe: bool,
        force_writable_system: bool,
        embed_hwnd: Option<isize>,
    ) -> Command {
        let effective_cores = if hypervisor == HypervisorType::SoftwareFallback {
            instance.cpu_cores.min(2)
        } else {
            instance.cpu_cores
        };
        let effective_ram = if hypervisor == HypervisorType::SoftwareFallback {
            instance.ram_mb.min(2048)
        } else {
            instance.ram_mb
        };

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
            .arg(effective_cores.to_string())
            .arg("-memory")
            .arg(effective_ram.to_string())
            .arg("-no-boot-anim");

        if instance.writable_system_mod || force_writable_system {
            cmd.arg("-writable-system");
        }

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

        if ultra_safe {
            cmd.args(["-no-snapshot", "-no-audio", "-feature", "-Vulkan"]);
        } else if hw.legacy_ivy_bridge_mode {
            // Avoid Vulkan initialization crashes on legacy Intel HD 2500/4000 drivers
            cmd.args(["-feature", "-Vulkan"]);
        }

        // Only pass -qemu -cpu IvyBridge in Layer 3 (non-ultra-safe); Layer 4 keeps clean AOSP defaults
        if !ultra_safe && hw.legacy_ivy_bridge_mode && hypervisor == HypervisorType::SoftwareFallback {
            cmd.args(["-qemu", "-cpu", "IvyBridge"]);
        }

        if let Some(hwnd) = embed_hwnd {
            cmd.env("LITEDROID_PARENT_HWND", hwnd.to_string());
        }

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }

        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        cmd
    }
}

/// On Windows, finds the AOSP QEMU window belonging to `child_pid` or any of its
/// child processes (`qemu-system-x86_64.exe`) and embeds it inside the Slint player's
/// container HWND using Win32 SetParent + GetClientRect + SetWindowPos.
#[cfg(target_os = "windows")]
pub fn embed_child_hwnd(parent_hwnd: isize, child_pid: u32, top_bar_px: i32, sidebar_px: i32) -> bool {
    use std::collections::HashSet;
    use windows::Win32::Foundation::{BOOL, CloseHandle, HWND, LPARAM, RECT};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GWL_STYLE, GetClientRect, GetWindowLongW, GetWindowThreadProcessId,
        IsWindowVisible, SWP_FRAMECHANGED, SWP_NOZORDER, SWP_SHOWWINDOW, SetParent,
        SetWindowLongW, SetWindowPos, WS_CAPTION, WS_CHILD, WS_MAXIMIZEBOX, WS_MINIMIZEBOX,
        WS_POPUP, WS_SYSMENU, WS_THICKFRAME, WS_VISIBLE,
    };

    if parent_hwnd == 0 {
        return false;
    }

    // Collect `child_pid` plus all descendant processes (emulator.exe spawns qemu-system-x86_64.exe)
    let mut pids = HashSet::new();
    pids.insert(child_pid);
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut relations = Vec::<(u32, u32)>::new();
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            if Process32FirstW(snap, &mut entry).is_ok() {
                loop {
                    relations.push((entry.th32ProcessID, entry.th32ParentProcessID));
                    if Process32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
            for _ in 0..4 {
                let mut added = false;
                for &(pid, ppid) in &relations {
                    if pids.contains(&ppid) && pids.insert(pid) {
                        added = true;
                    }
                }
                if !added {
                    break;
                }
            }
        }
    }

    struct SearchCtx {
        target_pids: HashSet<u32>,
        found: Option<HWND>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut SearchCtx);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if ctx.target_pids.contains(&pid) && IsWindowVisible(hwnd).as_bool() {
            ctx.found = Some(hwnd);
            return BOOL(0);
        }
        BOOL(1)
    }

    let mut ctx = SearchCtx {
        target_pids: pids,
        found: None,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut _ as isize));
        if let Some(child_hwnd) = ctx.found {
            let parent = HWND(parent_hwnd as *mut _);
            let mut client = RECT::default();
            let _ = GetClientRect(parent, &mut client);
            let view_w = (client.right - client.left - sidebar_px).max(320);
            let view_h = (client.bottom - client.top - top_bar_px).max(240);

            let _ = SetParent(child_hwnd, parent);
            let cur_style = GetWindowLongW(child_hwnd, GWL_STYLE) as u32;
            let clean_style = (cur_style
                & !(WS_POPUP.0
                    | WS_CAPTION.0
                    | WS_THICKFRAME.0
                    | WS_MINIMIZEBOX.0
                    | WS_MAXIMIZEBOX.0
                    | WS_SYSMENU.0))
                | WS_CHILD.0
                | WS_VISIBLE.0;
            let _ = SetWindowLongW(child_hwnd, GWL_STYLE, clean_style as i32);
            let _ = SetWindowPos(
                child_hwnd,
                HWND::default(),
                0,
                top_bar_px,
                view_w,
                view_h,
                SWP_NOZORDER | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
            );
            return true;
        }
    }
    false
}

#[cfg(not(target_os = "windows"))]
pub fn embed_child_hwnd(_parent_hwnd: isize, _child_pid: u32, _top_bar_px: i32, _sidebar_px: i32) -> bool {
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
    fn build_command_attaches_writable_system_kernelsu_and_safe_ivy_bridge_flags() {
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
            aehd_available: false,
            gpu_name: "Intel HD 2500".to_string(),
            gpu_vendor: GpuVendor::IntelIntegrated,
            recommended_hypervisor: HypervisorType::SoftwareFallback,
            recommended_gpu_backend: GpuBackend::SwiftshaderIndirect,
            recommended_profile: HardwareProfile::Balanced,
            notes: vec![],
        };

        let cmd_layer3 = engine.build_command_with_rescue(
            &inst,
            HypervisorType::SoftwareFallback,
            GpuBackend::SwiftshaderIndirect,
            &hw,
            true,
            false,
            false,
            None,
        );
        let args3: Vec<String> = cmd_layer3
            .get_args()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        assert!(args3.contains(&"-writable-system".to_string()));
        assert!(args3.contains(&"-no-snapshot-load".to_string()));
        assert!(args3.windows(2).any(|w| w[0] == "-feature" && w[1] == "-Vulkan"));
        assert!(args3.windows(2).any(|w| w[0] == "-kernel" && w[1].contains("kernel-ranchu-ksu")));
        assert!(args3.windows(2).any(|w| w[0] == "-ramdisk" && w[1].contains("ramdisk-ksu.img")));
        assert!(args3.windows(3).any(|w| w == ["-qemu", "-cpu", "IvyBridge"]));

        let cmd_layer4 = engine.build_command_with_rescue(
            &inst,
            HypervisorType::SoftwareFallback,
            GpuBackend::SwiftshaderIndirect,
            &hw,
            true,
            true,
            false,
            None,
        );
        let args4: Vec<String> = cmd_layer4
            .get_args()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        assert!(args4.contains(&"-no-snapshot".to_string()));
        assert!(args4.contains(&"-no-audio".to_string()));
        assert!(args4.windows(2).any(|w| w[0] == "-feature" && w[1] == "-Vulkan"));
        assert!(!args4.contains(&"-qemu".to_string()));
    }
}
