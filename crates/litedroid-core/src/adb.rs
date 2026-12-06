use crate::paths::AppPaths;
use anyhow::{Result, anyhow};
use std::path::Path;
use std::process::Command;

pub struct AdbClient {
    paths: AppPaths,
}

impl AdbClient {
    pub fn new(paths: AppPaths) -> Self {
        Self { paths }
    }

    pub fn run(&self, serial: &str, args: &[&str]) -> Result<String> {
        let adb = self.paths.adb_exe();
        let output = Command::new(&adb)
            .arg("-s")
            .arg(serial)
            .args(args)
            .output()?;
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
}
