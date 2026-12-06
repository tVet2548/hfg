# LiteDroid

Lightweight Windows Android Emulator built completely in **Rust** and **Slint UI** on top of the AOSP Emulator engine — with zero Electron, zero WebView, and zero VirtualBox dependencies.

## Architecture

- `crates/litedroid-core` — Hardware auto-adapt (`hardware_probe.rs`), zero-crash first-run path/config healing (`paths.rs`, `config.rs`), resumable Google SDK downloader (`sdk_manager.rs`), QCOW2 linked-clone instance lifecycle (`instance.rs`), multi-layer fallback emulator launcher & Win32 HWND embedding (`emulator_engine.rs`), ADB bridge (`adb.rs`), Pixel 2 XL / Pixel 8 Monet patcher (`rom_patcher.rs`), and dynamic package resolver (`package_registry.rs`).
- `crates/litedroid-manager` (`LiteDroidManager.exe`) — First-Time Setup Wizard & Multi-Instance Manager compiled from standalone `.slint` files (`ui/wizard.slint`, `ui/manager.slint`).
- `crates/litedroid-player` (`LiteDroidPlayer.exe --instance <id>`) — Independent player window with embedded AOSP 3D surface HWND, sidebar controls, interactive keymapper (`ui/keymapper.slint`), Multi-Sync, Eco Mode, and Boss Key.
- `config/packages.json` — Dynamic package & SDK source manifest (zero hardcoded download URLs in Rust; resolves latest `x86_64` `.zip`/`.apk` assets via GitHub Releases API and supports local `.zip`/`.apk` installation via ADB + `chmod 0644/0755`).
- `installer/` — Inno Setup (`litedroid.iss`) and NSIS (`litedroid.nsi`) scripts generating `LiteDroid_Setup.exe` & `Uninstall.exe` with optional user-data preservation.
- `.github/workflows/build.yml` — Automated Windows CI producing both `LiteDroid-Portable-win64.zip` and `LiteDroid_Setup.exe`.

## Build on Windows

```powershell
.\scripts\bootstrap-build.ps1
```
