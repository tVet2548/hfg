use crate::paths::AppPaths;
use anyhow::{Result, anyhow};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

pub struct AdbClient {
    paths: AppPaths,
}

impl AdbClient {
    pub fn new(paths: AppPaths) -> Self {
        Self { paths }
    }

    pub fn run(&self, serial: &str, args: &[&str]) -> Result<String> {
        let adb = self.paths.adb_exe();
        let mut cmd = Command::new(&adb);
        cmd.arg("-s").arg(serial).args(args);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let output = cmd.output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(anyhow!("adb {:?} failed: {}", args, stderr.trim()));
        }
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    pub fn wait_for_device(&self, serial: &str) -> Result<()> {
        self.run(serial, &["wait-for-device"])?;
        Ok(())
    }

    pub fn root_and_remount(&self, serial: &str) -> Result<()> {
        let _ = self.run(serial, &["root"]);
        let _ = self.run(serial, &["wait-for-device"]);
        self.run(serial, &["remount"])?;
        Ok(())
    }

    pub fn push(&self, serial: &str, local: &Path, remote: &str) -> Result<()> {
        let local_str = local.to_string_lossy().to_string();
        self.run(serial, &["push", &local_str, remote])?;
        Ok(())
    }

    /// Pushes a media asset (wallpaper, screenshot, etc.) into `remote_dir` on Android
    /// and notifies MediaScanner so gallery/wallpaper pickers see it immediately.
    pub fn push_and_scan_media(
        &self,
        serial: &str,
        local_file: &Path,
        remote_dir: &str,
    ) -> Result<String> {
        let file_name = local_file
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| anyhow!("Invalid local media file name"))?;
        let remote_path = format!("{}/{}", remote_dir.trim_end_matches('/'), file_name);
        self.shell(serial, &format!("mkdir -p {remote_dir}"))?;
        self.push(serial, local_file, &remote_path)?;
        let _ = self.shell(
            serial,
            &format!("am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d file://{remote_path}"),
        );
        Ok(remote_path)
    }

    /// Persistently edits `/system/build.prop` instead of volatile `setprop`:
    /// removes pre-existing keys matching `entries` and appends updated `key=value` lines
    /// with `0644` permissions.
    pub fn edit_build_prop(&self, serial: &str, entries: &[(&str, &str)]) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        self.root_and_remount(serial)?;
        let _ = self.shell(serial, "cp /system/build.prop /system/build.prop.bak");

        for (key, value) in entries {
            let cmd = format!(
                "grep -v '^{key}=' /system/build.prop > /system/build.prop.tmp && mv /system/build.prop.tmp /system/build.prop && printf '%s=%s\\n' '{key}' '{value}' >> /system/build.prop"
            );
            self.shell(serial, &cmd)?;
        }
        self.shell(serial, "chmod 0644 /system/build.prop")?;
        Ok(())
    }

    pub fn shell(&self, serial: &str, cmd: &str) -> Result<String> {
        self.run(serial, &["shell", cmd])
    }

    pub fn install_apk(&self, serial: &str, apk: &Path) -> Result<()> {
        let apk_str = apk.to_string_lossy().to_string();
        self.run(serial, &["install", "-r", "-g", &apk_str])?;
        Ok(())
    }

    pub fn keyevent(&self, serial: &str, keycode: u32) -> Result<()> {
        let code = keycode.to_string();
        self.shell(serial, &format!("input keyevent {code}"))?;
        Ok(())
    }

    pub fn tap(&self, serial: &str, x: i32, y: i32) -> Result<()> {
        self.shell(serial, &format!("input tap {x} {y}"))?;
        Ok(())
    }

    pub fn screencap(&self, serial: &str, dest_png: &Path) -> Result<()> {
        let remote_tmp = "/sdcard/litedroid_cap.png";
        self.shell(serial, &format!("screencap -p {remote_tmp}"))?;
        let dest_str = dest_png.to_string_lossy().to_string();
        self.run(serial, &["pull", remote_tmp, &dest_str])?;
        let _ = self.shell(serial, &format!("rm -f {remote_tmp}"));
        Ok(())
    }

    pub fn set_orientation(&self, serial: &str, landscape: bool) -> Result<()> {
        self.shell(serial, "settings put system accelerometer_rotation 0")?;
        let rot = if landscape { 1 } else { 0 };
        self.shell(serial, &format!("settings put system user_rotation {rot}"))?;
        Ok(())
    }

    pub fn reboot(&self, serial: &str) -> Result<()> {
        self.run(serial, &["reboot"])?;
        Ok(())
    }

    /// Reboots the Android VM and polls `sys.boot_completed` until `1` (max 120s).
    pub fn reboot_and_wait(&self, serial: &str) -> Result<()> {
        self.reboot(serial)?;
        std::thread::sleep(Duration::from_secs(3));
        self.wait_for_device(serial)?;

        let start = Instant::now();
        let timeout = Duration::from_secs(120);
        while start.elapsed() < timeout {
            if let Ok(out) = self.shell(serial, "getprop sys.boot_completed") {
                if out.trim() == "1" {
                    return Ok(());
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }

        Err(anyhow!(
            "Timed out waiting for Android sys.boot_completed=1 on {serial}"
        ))
    }
}
