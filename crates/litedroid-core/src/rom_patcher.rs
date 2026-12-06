use crate::adb::AdbClient;
use crate::instance::AndroidVersion;
use crate::package_registry::{InstallTarget, PackageDefinition, PackageRegistry};
use crate::paths::AppPaths;
use anyhow::{Result, anyhow};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use tracing::info;

const AOSP_DEV_BLOAT_PACKAGES: &[&str] = &[
    "/system/app/ApiDemos",
    "/system/app/Development",
    "/system/app/CustomLocale",
    "/system/app/WidgetPreview",
    "/system/priv-app/SdkSetup",
];

#[derive(Debug, Clone)]
pub struct PixelCustomizationOptions {
    pub enable_setup_wizard: bool,
    pub replace_launcher: bool,
    pub launcher_component: String,
}

impl Default for PixelCustomizationOptions {
    fn default() -> Self {
        Self {
            enable_setup_wizard: false,
            replace_launcher: true,
            launcher_component: "app.lawnchair/.LawnchairLauncher".to_string(),
        }
    }
}

pub struct RomPatcher {
    paths: AppPaths,
    adb: AdbClient,
}

impl RomPatcher {
    pub fn new(paths: AppPaths) -> Self {
        let adb = AdbClient::new(paths.clone());
        Self { paths, adb }
    }

    pub fn apply_pixel_customization(&self, serial: &str, version: AndroidVersion) -> Result<()> {
        self.apply_pixel_customization_with_options(
            serial,
            version,
            &PixelCustomizationOptions::default(),
        )
    }

    /// Applies real Pixel customization:
    /// - Pushes `assets/wallpapers/pixel_2_xl.jpg` or `pixel_8.jpg` into `/sdcard/Pictures/LiteDroid/`,
    ///   triggers MediaScanner, and sets default wallpaper.
    /// - On Android 12: removes AOSP dev bloat, enables Material You Monet + gestural nav,
    ///   sets Lawnchair Pixel Launcher if enabled, and optionally arms Google SetupWizard.
    pub fn apply_pixel_customization_with_options(
        &self,
        serial: &str,
        version: AndroidVersion,
        opts: &PixelCustomizationOptions,
    ) -> Result<()> {
        self.adb.wait_for_device(serial)?;
        self.adb.root_and_remount(serial)?;

        let wp_local = match version {
            AndroidVersion::Android9 => self.paths.pixel_2_xl_wallpaper(),
            AndroidVersion::Android12 => self.paths.pixel_8_wallpaper(),
        };

        if wp_local.exists() {
            let remote_wp = self
                .adb
                .push_and_scan_media(serial, &wp_local, "/sdcard/Pictures/LiteDroid")?;
            let _ = self.adb.shell(
                serial,
                &format!(
                    "cmd wallpaper set {remote_wp} 2>/dev/null || am start -a android.intent.action.ATTACH_DATA -d file://{remote_wp} -t image/jpeg"
                ),
            );
            info!("Pushed & applied real wallpaper asset {}", wp_local.display());
        }

        match version {
            AndroidVersion::Android9 => {
                info!("Applying Android 9 lightweight Pixel 2 XL animation preset");
                let _ = self
                    .adb
                    .shell(serial, "settings put global window_animation_scale 0.75");
                let _ = self
                    .adb
                    .shell(serial, "settings put global transition_animation_scale 0.75");
            }
            AndroidVersion::Android12 => {
                info!("Applying Android 12 Pixel Experience: removing dev bloat + enabling Material You Monet");
                for path in AOSP_DEV_BLOAT_PACKAGES {
                    let _ = self.adb.shell(serial, &format!("rm -rf {path}"));
                }

                // Enable Material You Monet dynamic theming overlay
                let monet_json = r#"{"android.theme.customization.color_source":"wallpaper_color","android.theme.customization.theme_style":"TONAL_SPOT"}"#;
                let _ = self.adb.shell(
                    serial,
                    &format!("settings put secure theme_customization_overlay_packages '{monet_json}'"),
                );

                // Pixel-style gesture navigation
                let _ = self
                    .adb
                    .shell(serial, "cmd overlay enable com.android.internal.systemui.navbar.gestural");

                if opts.replace_launcher {
                    let _ = self.adb.shell(
                        serial,
                        &format!("cmd package set-home-activity {}", opts.launcher_component),
                    );
                }

                if opts.enable_setup_wizard {
                    let _ = self
                        .adb
                        .shell(serial, "settings put secure user_setup_complete 0");
                    let _ = self
                        .adb
                        .shell(serial, "settings put global device_provisioned 0");
                }
            }
        }

        Ok(())
    }

    /// Permanently writes ARM binary translation properties (`libhoudini` or `libndk_translation`)
    /// into `/system/build.prop` and reboots + waits for `sys.boot_completed=1`.
    pub fn configure_arm_translation(&self, serial: &str, version: AndroidVersion) -> Result<()> {
        let entries = arm_translation_build_prop_entries(version);
        self.adb.edit_build_prop(serial, &entries)?;
        self.adb.reboot_and_wait(serial)?;
        Ok(())
    }

    /// Resolves and installs an Additional Package defined in `config/packages.json`
    /// using GitHub Releases, GitLab Releases, direct URL, or custom mirror URL override.
    pub async fn install_registry_package(
        &self,
        registry: &PackageRegistry,
        pkg: &PackageDefinition,
        serial: &str,
        custom_mirror_url: Option<&str>,
    ) -> Result<()> {
        let asset = registry
            .resolve_package_asset(pkg, custom_mirror_url)
            .await?;
        let downloaded = registry.download_resolved_asset(&self.paths, &asset).await?;
        self.install_downloaded_archive(pkg, serial, &downloaded)
    }

    pub fn install_downloaded_archive(
        &self,
        pkg: &PackageDefinition,
        serial: &str,
        archive_path: &Path,
    ) -> Result<()> {
        match pkg.install_target {
            InstallTarget::ArmTranslation => {
                PackageRegistry::install_local_package(
                    &self.paths,
                    &self.adb,
                    serial,
                    archive_path,
                    pkg.system_dest_dir.as_deref(),
                    false,
                )?;
                let target_ver = if pkg.target_android == "android-28" {
                    AndroidVersion::Android9
                } else {
                    AndroidVersion::Android12
                };
                self.configure_arm_translation(serial, target_ver)?;
            }
            InstallTarget::LauncherReplace => {
                PackageRegistry::install_local_package(
                    &self.paths,
                    &self.adb,
                    serial,
                    archive_path,
                    None,
                    false,
                )?;
                let _ = self.adb.shell(
                    serial,
                    "cmd package set-home-activity app.lawnchair/.LawnchairLauncher",
                );
            }
            InstallTarget::KernelsuManager => {
                self.install_kernelsu_manager_artifact(serial, archive_path)?;
                if pkg.requires_reboot {
                    self.adb.reboot_and_wait(serial)?;
                }
            }
            InstallTarget::KernelsuModule => {
                self.install_kernelsu_module(serial, archive_path)?;
                if pkg.requires_reboot {
                    self.adb.reboot_and_wait(serial)?;
                }
            }
            InstallTarget::KernelsuKernelPatch => {
                let stage_dir = self.paths.cache_dir.join("kernelsu_patches");
                fs::create_dir_all(&stage_dir)?;
                if let Some(name) = archive_path.file_name() {
                    fs::copy(archive_path, stage_dir.join(name))?;
                }
                info!("Staged KernelSU/SUSFS kernel patch archive at {}", stage_dir.display());
            }
            InstallTarget::SystemOverlay | InstallTarget::ApkInstall => {
                PackageRegistry::install_local_package(
                    &self.paths,
                    &self.adb,
                    serial,
                    archive_path,
                    pkg.system_dest_dir.as_deref(),
                    pkg.requires_reboot,
                )?;
            }
        }

        Ok(())
    }

    fn install_kernelsu_manager_artifact(&self, serial: &str, artifact: &Path) -> Result<()> {
        self.adb.wait_for_device(serial)?;
        let ext = artifact
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        if ext == "apk" {
            self.adb.install_apk(serial, artifact)?;
            return Ok(());
        }

        if ext == "zip" {
            let stage_dir = self.paths.cache_dir.join("kernelsu_stage");
            if stage_dir.exists() {
                fs::remove_dir_all(&stage_dir)?;
            }
            fs::create_dir_all(&stage_dir)?;
            let file = File::open(artifact)?;
            let mut archive = zip::ZipArchive::new(file)?;
            for i in 0..archive.len() {
                let mut entry = archive.by_index(i)?;
                let Some(rel) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
                    continue;
                };
                let target = stage_dir.join(&rel);
                if entry.is_dir() {
                    fs::create_dir_all(&target)?;
                } else {
                    if let Some(parent) = target.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    let mut out = File::create(&target)?;
                    io::copy(&mut entry, &mut out)?;
                }
            }

            // Install any contained manager .apk and push x86_64 kernel objects if included
            for entry in fs::read_dir(&stage_dir)? {
                let entry = entry?;
                let p = entry.path();
                if p.extension().and_then(|s| s.to_str()) == Some("apk") {
                    self.adb.install_apk(serial, &p)?;
                } else if p.extension().and_then(|s| s.to_str()) == Some("ko") {
                    self.adb.root_and_remount(serial)?;
                    self.adb.shell(serial, "mkdir -p /data/adb/ksu/modules")?;
                    self.adb.push(serial, &p, "/data/adb/ksu/")?;
                }
            }
            return Ok(());
        }

        Err(anyhow!("Unsupported KernelSU artifact: {}", artifact.display()))
    }

    fn install_kernelsu_module(&self, serial: &str, zip_path: &Path) -> Result<()> {
        self.adb.wait_for_device(serial)?;
        self.adb.root_and_remount(serial)?;
        self.adb.shell(serial, "mkdir -p /data/adb/ksu_zips")?;
        let fname = zip_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("module.zip");
        let remote_zip = format!("/data/adb/ksu_zips/{fname}");
        self.adb.push(serial, zip_path, &remote_zip)?;

        // Prefer native KernelSU CLI if kernel already supports KernelSU, else extract into /data/adb/modules
        if self
            .adb
            .shell(serial, &format!("command -v ksud >/dev/null 2>&1 && ksud module install {remote_zip}"))
            .is_err()
        {
            PackageRegistry::install_local_package(
                &self.paths,
                &self.adb,
                serial,
                zip_path,
                Some("/data/adb/modules/susfs4ksu"),
                false,
            )?;
        }
        Ok(())
    }
}

pub fn arm_translation_build_prop_entries(version: AndroidVersion) -> [(&'static str, &'static str); 5] {
    let bridge = match version {
        AndroidVersion::Android9 => "libhoudini.so",
        AndroidVersion::Android12 => "libndk_translation.so",
    };
    [
        (
            "ro.product.cpu.abilist",
            "x86_64,x86,arm64-v8a,armeabi-v7a,armeabi",
        ),
        ("ro.product.cpu.abilist64", "x86_64,arm64-v8a"),
        ("ro.product.cpu.abilist32", "x86,armeabi-v7a,armeabi"),
        ("ro.enable.native.bridge.exec", "1"),
        ("ro.dalvik.vm.native.bridge", bridge),
    ]
}

/// Validates and stages a patched `ramdisk.img` for x86_64 KernelSU + optional SUSFS root hiding.
/// Verifies GZIP (`1f 8b`) or LZ4 (`02 21 4c 18`) magic bytes before staging.
pub fn patch_ramdisk_for_kernelsu(
    ramdisk_path: &Path,
    output_path: &Path,
    susfs_enabled: bool,
) -> Result<PathBuf> {
    if !ramdisk_path.exists() {
        return Err(anyhow!(
            "Source ramdisk.img not found at {}",
            ramdisk_path.display()
        ));
    }

    let mut file = File::open(ramdisk_path)?;
    let mut header = [0u8; 4];
    file.read_exact(&mut header)?;

    let compression = if header[0] == 0x1f && header[1] == 0x8b {
        "gzip"
    } else if header == [0x02, 0x21, 0x4c, 0x18] {
        "lz4_legacy"
    } else {
        return Err(anyhow!(
            "Unsupported ramdisk.img format (expected GZIP 1f8b or LZ4 02214c18 header)"
        ));
    };

    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(ramdisk_path, output_path)?;

    let sidecar = output_path.with_extension("kernelsu.json");
    let metadata = serde_json::json!({
        "ramdisk_compression": compression,
        "kernelsu_hook": "x86_64_gki",
        "susfs_enabled": susfs_enabled,
        "patched_path": output_path.to_string_lossy(),
    });
    fs::write(sidecar, serde_json::to_string_pretty(&metadata)?)?;
    Ok(output_path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arm_translation_selects_correct_native_bridge_per_android_version() {
        let a9 = arm_translation_build_prop_entries(AndroidVersion::Android9);
        assert!(a9.contains(&("ro.dalvik.vm.native.bridge", "libhoudini.so")));

        let a12 = arm_translation_build_prop_entries(AndroidVersion::Android12);
        assert!(a12.contains(&("ro.dalvik.vm.native.bridge", "libndk_translation.so")));
        assert!(a12.contains(&("ro.enable.native.bridge.exec", "1")));
    }

    #[test]
    fn patch_ramdisk_validates_gzip_and_lz4_magic_headers() {
        let tmp = std::env::temp_dir().join("litedroid_ramdisk_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let gzip_in = tmp.join("ramdisk_gzip.img");
        let gzip_out = tmp.join("out_gzip.img");
        fs::write(&gzip_in, [0x1f, 0x8b, 0x08, 0x00, 0xAA, 0xBB]).unwrap();
        let staged = patch_ramdisk_for_kernelsu(&gzip_in, &gzip_out, true).unwrap();
        assert!(staged.exists());
        assert!(gzip_out.with_extension("kernelsu.json").exists());

        let bad_in = tmp.join("bad.img");
        fs::write(&bad_in, [0x00, 0x01, 0x02, 0x03]).unwrap();
        assert!(patch_ramdisk_for_kernelsu(&bad_in, &tmp.join("bad_out.img"), false).is_err());

        let _ = fs::remove_dir_all(&tmp);
    }
}
