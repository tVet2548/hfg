use crate::paths::AppPaths;
use serde::{Deserialize, Serialize};
use std::fs;
use tracing::warn;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HypervisorType {
    Whpx,
    Aehd,
    SoftwareFallback,
}

impl HypervisorType {
    pub fn emulator_accel_flag(&self) -> &'static str {
        match self {
            Self::Whpx => "on",
            Self::Aehd => "on",
            Self::SoftwareFallback => "off",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Whpx => "WHPX (Windows Hypervisor)",
            Self::Aehd => "AEHD (Android Emulator Hypervisor)",
            Self::SoftwareFallback => "Software Fallback (No VT-x/WHPX)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuBackend {
    AngleIndirect,
    Host,
    SwangleIndirect,
    SwiftshaderIndirect,
}

impl GpuBackend {
    pub fn emulator_gpu_flag(&self) -> &'static str {
        match self {
            Self::AngleIndirect => "angle_indirect",
            Self::Host => "host",
            Self::SwangleIndirect => "swangle_indirect",
            Self::SwiftshaderIndirect => "swiftshader_indirect",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::AngleIndirect => "ANGLE Direct3D 11 (angle_indirect)",
            Self::Host => "OpenGL Host Native (host)",
            Self::SwangleIndirect => "SwANGLE Software (swangle_indirect)",
            Self::SwiftshaderIndirect => "SwiftShader Software (swiftshader_indirect)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HardwareProfile {
    Light,
    Balanced,
    Performance,
}

impl HardwareProfile {
    pub fn spec(&self) -> (u8, u32, &'static str) {
        match self {
            Self::Light => (2, 2048, "1280x720"),
            Self::Balanced => (4, 4096, "1600x900"),
            Self::Performance => (6, 6144, "1920x1080"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub first_run_completed: bool,
    pub selected_profile: HardwareProfile,
    pub gpu_backend: GpuBackend,
    pub hypervisor: HypervisorType,
    pub auto_fallback_enabled: bool,
    pub last_fallback_notice: Option<String>,
    pub boss_key_shortcut: String,
    pub eco_mode_fps_cap: u32,
    pub manifest_update_url: Option<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            first_run_completed: false,
            selected_profile: HardwareProfile::Balanced,
            gpu_backend: GpuBackend::AngleIndirect,
            hypervisor: HypervisorType::Whpx,
            auto_fallback_enabled: true,
            last_fallback_notice: None,
            boss_key_shortcut: "Ctrl+Alt+H".to_string(),
            eco_mode_fps_cap: 15,
            manifest_update_url: None,
        }
    }
}

impl AppSettings {
    /// Zero-crash loader: creates default settings.json if missing or corrupted.
    pub fn load_or_heal(paths: &AppPaths) -> Self {
        if !paths.settings_file.exists() {
            let defaults = Self::default();
            let _ = defaults.save(paths);
            return defaults;
        }

        match fs::read_to_string(&paths.settings_file) {
            Ok(raw) => match serde_json::from_str::<Self>(&raw) {
                Ok(parsed) => parsed,
                Err(err) => {
                    warn!("Corrupted settings.json ({}); regenerating safe defaults", err);
                    let backup = paths.config_dir.join("settings.corrupt.bak");
                    let _ = fs::copy(&paths.settings_file, backup);
                    let defaults = Self::default();
                    let _ = defaults.save(paths);
                    defaults
                }
            },
            Err(err) => {
                warn!("Unable to read settings.json ({}); using defaults", err);
                let defaults = Self::default();
                let _ = defaults.save(paths);
                defaults
            }
        }
    }

    pub fn save(&self, paths: &AppPaths) -> anyhow::Result<()> {
        let json = serde_json::to_string_pretty(self)?;
        fs::write(&paths.settings_file, json)?;
        Ok(())
    }
}
