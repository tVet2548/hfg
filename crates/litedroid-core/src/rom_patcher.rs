use crate::adb::AdbClient;
use crate::instance::AndroidVersion;
use crate::package_registry::{PackageDefinition, PackageRegistry};
use crate::paths::AppPaths;
use anyhow::Result;
use std::path::Path;
use tracing::info;

const AOSP_DEV_BLOAT_PACKAGES: &[&str] = &[
    "/system/app/ApiDemos",
    "/system/app/Development",
    "/system/app/CustomLocale",
    "/system/app/WidgetPreview",
    "/system/priv-app/SdkSetup",
];

pub struct RomPatcher {
    paths: AppPaths,
    adb: AdbClient,
}

impl RomPatcher {
    pub fn new(paths: AppPaths) -> Self {
        let adb = AdbClient::new(paths.clone());
        Self { paths, adb }
    }

    /// Applies clean, license-safe Pixel customization for Android 9 or Android 12.
    pub fn apply_pixel_customization(&self, serial: &str, version: AndroidVersion) -> Result<()> {
        self.adb.wait_for_device(serial)?;
        self.adb.root_and_remount(serial)?;

        match version {
            AndroidVersion::Android9 => {
                info!("Applying Android 9 lightweight Pixel 2 XL wallpaper preset");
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

                // Pixel-style gesture navigation & smooth 60fps defaults
                let _ = self
                    .adb
                    .shell(serial, "cmd overlay enable com.android.internal.systemui.navbar.gestural");
            }
        }

        Ok(())
    }

    /// Resolves and installs an Additional Package defined in config/packages.json
    /// via GitHub Releases API (x86_64) or local archive, setting chmod 0644/0755.
    pub async fn install_registry_package(
        &self,
        registry: &PackageRegistry,
        pkg: &PackageDefinition,
        serial: &str,
    ) -> Result<()> {
        let asset = registry.resolve_github_latest(pkg).await?;
        let downloaded = registry.download_resolved_asset(&self.paths, &asset).await?;
        self.install_downloaded_archive(pkg, serial, &downloaded)
    }

    pub fn install_downloaded_archive(
        &self,
        pkg: &PackageDefinition,
        serial: &str,
        archive_path: &Path,
    ) -> Result<()> {
        PackageRegistry::install_local_package(
            &self.paths,
            &self.adb,
            serial,
            archive_path,
            pkg.system_dest_dir.as_deref(),
        )?;

        if pkg.id == "libhoudini_android9" || pkg.id == "libndk_translation_android12" {
            let _ = self.adb.shell(
                serial,
                "setprop ro.product.cpu.abilist x86_64,x86,arm64-v8a,armeabi-v7a,armeabi",
            );
            let _ = self.adb.shell(
                serial,
                "setprop ro.product.cpu.abilist64 x86_64,arm64-v8a",
            );
        }

        Ok(())
    }
}
