use anyhow::Result;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunMode {
    Portable,
    Installed,
}

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub mode: RunMode,
    pub exe_dir: PathBuf,
    pub data_root: PathBuf,
    pub config_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub sdk_dir: PathBuf,
    pub instances_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub backups_dir: PathBuf,
    pub settings_file: PathBuf,
    pub packages_file: PathBuf,
}

impl AppPaths {
    /// Detects Portable vs Installed mode and guarantees all base directories exist
    /// on first boot without crashing even when config/logs/sdk are completely absent.
    pub fn discover_and_init() -> Result<Self> {
        let exe_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
        let exe_dir = exe_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));

        let portable_flag = exe_dir.join("portable.flag");
        let local_data = exe_dir.join("data");
        let uninstall_marker = exe_dir.join("unins000.exe");

        // Portable mode is active if portable.flag exists, ./data already exists,
        // or the binary was extracted without running the Windows installer.
        let mode = if portable_flag.exists() || local_data.exists() || !uninstall_marker.exists() {
            RunMode::Portable
        } else {
            RunMode::Installed
        };

        let data_root = match mode {
            RunMode::Portable => local_data,
            RunMode::Installed => dirs::data_local_dir()
                .unwrap_or_else(|| exe_dir.join("data"))
                .join("LiteDroid"),
        };

        let config_dir = data_root.join("config");
        let logs_dir = data_root.join("logs");
        let sdk_dir = data_root.join("sdk");
        let instances_dir = data_root.join("instances");
        let cache_dir = data_root.join("cache");
        let backups_dir = data_root.join("backups");

        for dir in [
            &data_root,
            &config_dir,
            &logs_dir,
            &sdk_dir,
            &instances_dir,
            &cache_dir,
            &backups_dir,
        ] {
            if !dir.exists() {
                fs::create_dir_all(dir)?;
            }
        }

        // Prefer user config/packages.json, or seed from bundled config/packages.json next to exe
        let settings_file = config_dir.join("settings.json");
        let packages_file = config_dir.join("packages.json");
        let bundled_packages = exe_dir.join("config").join("packages.json");
        if !packages_file.exists() && bundled_packages.exists() {
            let _ = fs::copy(&bundled_packages, &packages_file);
        }

        Ok(Self {
            mode,
            exe_dir,
            data_root,
            config_dir,
            logs_dir,
            sdk_dir,
            instances_dir,
            cache_dir,
            backups_dir,
            settings_file,
            packages_file,
        })
    }

    /// Returns LiteDroid's managed SDK directory if populated, or falls back to
    /// an existing host Android SDK (`ANDROID_SDK_ROOT`, `ANDROID_HOME`, or
    /// `%LOCALAPPDATA%\Android\Sdk`) when `emulator.exe` already exists there.
    pub fn effective_sdk_dir(&self) -> PathBuf {
        let emu_bin = if cfg!(windows) {
            "emulator.exe"
        } else {
            "emulator"
        };
        if self.sdk_dir.join("emulator").join(emu_bin).exists() {
            return self.sdk_dir.clone();
        }

        let mut candidates = Vec::new();
        if let Some(val) = std::env::var_os("ANDROID_SDK_ROOT") {
            candidates.push(PathBuf::from(val));
        }
        if let Some(val) = std::env::var_os("ANDROID_HOME") {
            candidates.push(PathBuf::from(val));
        }
        if let Some(local_app) = dirs::data_local_dir() {
            candidates.push(local_app.join("Android").join("Sdk"));
        }

        for cand in candidates {
            if cand.join("emulator").join(emu_bin).exists() {
                return cand;
            }
        }

        self.sdk_dir.clone()
    }

    pub fn adb_exe(&self) -> PathBuf {
        let bin = if cfg!(windows) { "adb.exe" } else { "adb" };
        self.effective_sdk_dir().join("platform-tools").join(bin)
    }

    pub fn emulator_exe(&self) -> PathBuf {
        let bin = if cfg!(windows) {
            "emulator.exe"
        } else {
            "emulator"
        };
        self.effective_sdk_dir().join("emulator").join(bin)
    }

    pub fn qemu_img_exe(&self) -> PathBuf {
        let bin = if cfg!(windows) {
            "qemu-img.exe"
        } else {
            "qemu-img"
        };
        self.effective_sdk_dir().join("emulator").join(bin)
    }

    pub fn player_exe(&self) -> PathBuf {
        let bin = if cfg!(windows) {
            "LiteDroidPlayer.exe"
        } else {
            "litedroid-player"
        };
        self.exe_dir.join(bin)
    }

    pub fn wallpapers_dir(&self) -> PathBuf {
        let bundled = self.exe_dir.join("assets").join("wallpapers");
        if bundled.exists() {
            bundled
        } else {
            self.data_root.join("assets").join("wallpapers")
        }
    }

    pub fn pixel_2_xl_wallpaper(&self) -> PathBuf {
        self.wallpapers_dir().join("pixel_2_xl.jpg")
    }

    pub fn pixel_8_wallpaper(&self) -> PathBuf {
        self.wallpapers_dir().join("pixel_8.jpg")
    }

    pub fn is_system_image_ready(&self, system_image_id: &str) -> bool {
        let rel = system_image_id.replace(';', "/");
        self.effective_sdk_dir()
            .join(rel)
            .join("system.img")
            .exists()
    }

    pub fn is_sdk_ready(&self) -> bool {
        self.adb_exe().exists() && self.emulator_exe().exists()
    }
}
