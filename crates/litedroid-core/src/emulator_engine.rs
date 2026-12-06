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
            let mut cmd = self.build_command(instance, hypervisor, gpu, hw, safe_boot, embed_hwnd);
            info!(
                "Boot attempt #{} for {} (hypervisor={:?}, gpu={:?}, legacy_no_avx2={})",
                idx + 1,
                instance.id,
                hypervisor,
                gpu,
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

    fn build_command(
        &self,
        instance: &InstanceInfo,
        hypervisor: HypervisorType,
        gpu: GpuBackend,
        hw: &HardwareReport,
        safe_boot: bool,
        embed_hwnd: Option<isize>,
    ) -> Command {
        let mut cmd = Command::new(self.paths.emulator_exe());
        cmd.env("ANDROID_AVD_HOME", &self.paths.instances_dir)
            .env("ANDROID_SDK_ROOT", &self.paths.sdk_dir)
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
            .arg("-writable-system")
            .arg("-no-boot-anim")
            .arg("-qt-hide-window");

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
        EnumWindows, GWL_STYLE, GetWindowThreadProcessId, SWP_NOZORDER, SWP_SHOWWINDOW,
        SetParent, SetWindowLongW, SetWindowPos, WS_CHILD, WS_VISIBLE,
    };

    struct SearchCtx {
        target_pid: u32,
        found: Option<HWND>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut SearchCtx);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == ctx.target_pid {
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
