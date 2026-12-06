use crate::paths::AppPaths;
use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use uuid::Uuid;
use zip::write::SimpleFileOptions;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AndroidVersion {
    Android9,
    Android12,
}

impl AndroidVersion {
    pub fn api_level(&self) -> u32 {
        match self {
            Self::Android9 => 28,
            Self::Android12 => 31,
        }
    }

    pub fn system_image_id(&self) -> &'static str {
        match self {
            Self::Android9 => "system-images;android-28;default;x86_64",
            Self::Android12 => "system-images;android-31;default;x86_64",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Android9 => "Android 9 (Pie · API 28 · Pixel 2 XL)",
            Self::Android12 => "Android 12 (S · API 31 · Pixel 8 Monet)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstanceStatus {
    Stopped,
    Booting,
    Running,
    FallbackSafeMode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstanceInfo {
    pub id: String,
    pub name: String,
    pub android_version: AndroidVersion,
    pub cpu_cores: u8,
    pub ram_mb: u32,
    pub resolution: String,
    pub dpi: u32,
    pub adb_port: u16,
    pub is_linked_clone: bool,
    pub parent_id: Option<String>,
    pub installed_packages: Vec<String>,
    #[serde(default)]
    pub writable_system_mod: bool,
    #[serde(default)]
    pub custom_kernel_path: Option<String>,
    #[serde(default)]
    pub custom_ramdisk_path: Option<String>,
    #[serde(default)]
    pub susfs_enabled: bool,
    pub created_at: DateTime<Utc>,
    pub disk_usage_mb: u64,
}

pub struct InstanceManager {
    paths: AppPaths,
}

impl InstanceManager {
    pub fn new(paths: AppPaths) -> Self {
        Self { paths }
    }

    pub fn list_instances(&self) -> Result<Vec<InstanceInfo>> {
        let mut items = Vec::new();
        if !self.paths.instances_dir.exists() {
            return Ok(items);
        }

        for entry in fs::read_dir(&self.paths.instances_dir)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                let meta_path = entry.path().join("instance.json");
                if meta_path.exists() {
                    if let Ok(raw) = fs::read_to_string(&meta_path) {
                        if let Ok(mut info) = serde_json::from_str::<InstanceInfo>(&raw) {
                            info.disk_usage_mb = compute_dir_size_mb(&entry.path());
                            items.push(info);
                        }
                    }
                }
            }
        }
        items.sort_by_key(|i| i.created_at);
        Ok(items)
    }

    pub fn create_instance(
        &self,
        name: &str,
        android_version: AndroidVersion,
        cpu_cores: u8,
        ram_mb: u32,
        resolution: &str,
        dpi: u32,
    ) -> Result<InstanceInfo> {
        let existing = self.list_instances()?;
        let next_port = 5554 + (existing.len() as u16) * 2;
        let id = format!("ld_{}", &Uuid::new_v4().simple().to_string()[..8]);
        let dir = self.paths.instances_dir.join(&id);
        fs::create_dir_all(&dir)?;

        let info = InstanceInfo {
            id: id.clone(),
            name: name.trim().to_string(),
            android_version,
            cpu_cores,
            ram_mb,
            resolution: resolution.to_string(),
            dpi,
            adb_port: next_port,
            is_linked_clone: false,
            parent_id: None,
            installed_packages: Vec::new(),
            writable_system_mod: false,
            custom_kernel_path: None,
            custom_ramdisk_path: None,
            susfs_enabled: false,
            created_at: Utc::now(),
            disk_usage_mb: 0,
        };

        self.write_avd_config(&dir, &info)?;
        self.save_instance_meta(&dir, &info)?;
        Ok(info)
    }

    /// Creates a space-saving Linked Clone using QCOW2 backing file chains
    /// via emulator's qemu-img tool.
    pub fn linked_clone(&self, source_id: &str, new_name: &str) -> Result<InstanceInfo> {
        let source_dir = self.paths.instances_dir.join(source_id);
        let source_meta: InstanceInfo = serde_json::from_str(&fs::read_to_string(
            source_dir.join("instance.json"),
        )?)?;

        let existing = self.list_instances()?;
        let next_port = 5554 + (existing.len() as u16) * 2;
        let clone_id = format!("ld_{}", &Uuid::new_v4().simple().to_string()[..8]);
        let clone_dir = self.paths.instances_dir.join(&clone_id);
        fs::create_dir_all(&clone_dir)?;

        let base_disk = source_dir.join("userdata-qemu.img.qcow2");
        let clone_disk = clone_dir.join("userdata-qemu.img.qcow2");
        let qemu_img = self.paths.qemu_img_exe();

        if base_disk.exists() && qemu_img.exists() {
            let status = Command::new(&qemu_img)
                .args([
                    "create",
                    "-f",
                    "qcow2",
                    "-F",
                    "qcow2",
                    "-b",
                    &base_disk.to_string_lossy(),
                    &clone_disk.to_string_lossy(),
                ])
                .status()?;
            if !status.success() {
                return Err(anyhow!("qemu-img failed to create linked clone disk"));
            }
        }

        let clone_info = InstanceInfo {
            id: clone_id,
            name: new_name.trim().to_string(),
            android_version: source_meta.android_version,
            cpu_cores: source_meta.cpu_cores,
            ram_mb: source_meta.ram_mb,
            resolution: source_meta.resolution.clone(),
            dpi: source_meta.dpi,
            adb_port: next_port,
            is_linked_clone: true,
            parent_id: Some(source_id.to_string()),
            installed_packages: source_meta.installed_packages,
            writable_system_mod: source_meta.writable_system_mod,
            custom_kernel_path: source_meta.custom_kernel_path,
            custom_ramdisk_path: source_meta.custom_ramdisk_path,
            susfs_enabled: source_meta.susfs_enabled,
            created_at: Utc::now(),
            disk_usage_mb: 12,
        };

        self.write_avd_config(&clone_dir, &clone_info)?;
        self.save_instance_meta(&clone_dir, &clone_info)?;
        Ok(clone_info)
    }

    pub fn set_writable_system_mod(&self, id: &str, enabled: bool) -> Result<InstanceInfo> {
        let dir = self.paths.instances_dir.join(id);
        let mut info = self.load_instance(id)?;
        info.writable_system_mod = enabled;
        self.save_instance_meta(&dir, &info)?;
        Ok(info)
    }

    pub fn set_kernelsu_artifacts(
        &self,
        id: &str,
        kernel_path: Option<String>,
        ramdisk_path: Option<String>,
        susfs_enabled: bool,
    ) -> Result<InstanceInfo> {
        let dir = self.paths.instances_dir.join(id);
        let mut info = self.load_instance(id)?;
        info.custom_kernel_path = kernel_path;
        info.custom_ramdisk_path = ramdisk_path;
        info.susfs_enabled = susfs_enabled;
        self.save_instance_meta(&dir, &info)?;
        Ok(info)
    }

    pub fn rename_instance(&self, id: &str, new_name: &str) -> Result<()> {
        let dir = self.paths.instances_dir.join(id);
        let mut info = self.load_instance(id)?;
        info.name = new_name.trim().to_string();
        self.save_instance_meta(&dir, &info)
    }

    pub fn delete_instance(&self, id: &str) -> Result<()> {
        let dir = self.paths.instances_dir.join(id);
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn backup_instance(&self, id: &str, dest_archive: Option<&Path>) -> Result<PathBuf> {
        let src_dir = self.paths.instances_dir.join(id);
        if !src_dir.exists() {
            return Err(anyhow!("Instance {id} does not exist"));
        }
        let out_path = dest_archive
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.paths.backups_dir.join(format!("{id}.ldbak")));

        let file = File::create(&out_path)?;
        let mut zip = zip::ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

        for entry in fs::read_dir(&src_dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_file() {
                let name = path.file_name().unwrap().to_string_lossy();
                zip.start_file(name, options)?;
                let mut f = File::open(&path)?;
                io::copy(&mut f, &mut zip)?;
            }
        }
        zip.finish()?;
        Ok(out_path)
    }

    pub fn restore_instance(&self, archive_path: &Path) -> Result<InstanceInfo> {
        let file = File::open(archive_path)?;
        let mut archive = zip::ZipArchive::new(file)?;
        let restored_id = format!("ld_{}", &Uuid::new_v4().simple().to_string()[..8]);
        let dest_dir = self.paths.instances_dir.join(&restored_id);
        fs::create_dir_all(&dest_dir)?;

        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            let Some(rel) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
                continue;
            };
            let target = dest_dir.join(rel);
            let mut out = File::create(&target)?;
            io::copy(&mut entry, &mut out)?;
        }

        let mut info: InstanceInfo = serde_json::from_str(&fs::read_to_string(
            dest_dir.join("instance.json"),
        )?)?;
        info.id = restored_id;
        info.name = format!("{} (Restored)", info.name);
        self.write_avd_config(&dest_dir, &info)?;
        self.save_instance_meta(&dest_dir, &info)?;
        Ok(info)
    }

    pub fn load_instance(&self, id: &str) -> Result<InstanceInfo> {
        let meta_path = self.paths.instances_dir.join(id).join("instance.json");
        let raw = fs::read_to_string(&meta_path)
            .with_context(|| format!("Missing instance metadata at {}", meta_path.display()))?;
        let info: InstanceInfo = serde_json::from_str(&raw)?;
        let _ = self.ensure_avd_ini(&info);
        Ok(info)
    }

    pub fn save_instance_meta(&self, dir: &Path, info: &InstanceInfo) -> Result<()> {
        fs::write(dir.join("instance.json"), serde_json::to_string_pretty(info)?)?;
        Ok(())
    }

    /// Writes `<instances_dir>/<id>.ini` so `emulator.exe -avd <id>` with
    /// `ANDROID_AVD_HOME=<instances_dir>` can resolve the AVD directory on Windows,
    /// and ensures `config.ini` contains required AOSP keys.
    pub fn ensure_avd_ini(&self, info: &InstanceInfo) -> Result<()> {
        let dir = self.paths.instances_dir.join(&info.id);
        let ini_path = self.paths.instances_dir.join(format!("{}.ini", info.id));
        let avd_ini = format!(
            "avd.ini.encoding=UTF-8\n\
             path={path}\n\
             path.rel={id}\n\
             target=android-{api}\n",
            path = dir.to_string_lossy(),
            id = info.id,
            api = info.android_version.api_level(),
        );
        fs::write(ini_path, avd_ini)?;

        let cfg_path = dir.join("config.ini");
        let needs_cfg_heal = match fs::read_to_string(&cfg_path) {
            Ok(raw) => !raw.contains("disk.dataPartition.size") || !raw.contains("abi.type="),
            Err(_) => true,
        };
        if needs_cfg_heal {
            self.write_avd_config_only(&dir, info)?;
        }
        Ok(())
    }

    fn write_avd_config(&self, dir: &Path, info: &InstanceInfo) -> Result<()> {
        self.write_avd_config_only(dir, info)?;
        self.ensure_avd_ini(info)?;
        Ok(())
    }

    fn write_avd_config_only(&self, dir: &Path, info: &InstanceInfo) -> Result<()> {
        let (width, height) = info
            .resolution
            .split_once('x')
            .unwrap_or(("1600", "900"));
        let sys_img_rel = info.android_version.system_image_id().replace(';', "/");
        let config_ini = format!(
            "AvdId={id}\n\
             abi.type=x86_64\n\
             avd.ini.displayname={name}\n\
             disk.dataPartition.size=4096M\n\
             hw.cpu.arch=x86_64\n\
             hw.cpu.ncore={cores}\n\
             hw.ramSize={ram}\n\
             hw.lcd.width={width}\n\
             hw.lcd.height={height}\n\
             hw.lcd.density={dpi}\n\
             hw.gpu.enabled=yes\n\
             hw.gpu.mode=auto\n\
             hw.keyboard=yes\n\
             hw.mainKeys=no\n\
             image.sysdir.1={sys_img_rel}/\n\
             PlayStore.enabled=false\n\
             sdcard.size=512M\n\
             skin.dynamic=yes\n\
             skin.name={width}x{height}\n\
             tag.display=Default Android System Image\n\
             tag.id=default\n\
             vm.heapSize=512\n",
            id = info.id,
            name = info.name,
            cores = info.cpu_cores,
            ram = info.ram_mb,
            dpi = info.dpi,
        );
        fs::write(dir.join("config.ini"), config_ini)?;
        Ok(())
    }
}

fn compute_dir_size_mb(dir: &Path) -> u64 {
    let mut bytes = 0u64;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
            } else if p.is_dir() {
                bytes += compute_dir_size_mb(&p) * 1024 * 1024;
            }
        }
    }
    (bytes / (1024 * 1024)).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_info_deserializes_legacy_json_with_defaults() {
        let legacy_json = r#"{
            "id": "ld_12345678",
            "name": "Pixel 8 Main",
            "android_version": "android12",
            "cpu_cores": 4,
            "ram_mb": 4096,
            "resolution": "1600x900",
            "dpi": 320,
            "adb_port": 5554,
            "is_linked_clone": false,
            "parent_id": null,
            "installed_packages": [],
            "created_at": "2026-01-01T00:00:00Z",
            "disk_usage_mb": 1200
        }"#;
        let parsed: InstanceInfo = serde_json::from_str(legacy_json).unwrap();
        assert!(!parsed.writable_system_mod);
        assert!(parsed.custom_kernel_path.is_none());
        assert!(parsed.custom_ramdisk_path.is_none());
        assert!(!parsed.susfs_enabled);
    }
}
