#![windows_subsystem = "windows"]

use litedroid_core::adb::AdbClient;
use litedroid_core::package_registry::{PackageRegistry, PackageSourceKind};
use litedroid_core::rom_patcher::RomPatcher;
use litedroid_core::sdk_manager::{SdkManager, select_best_spec};
use litedroid_core::{
    AndroidVersion, AppPaths, AppSettings, HardwareProfile, InstanceManager, probe_hardware,
};
use slint::{ModelRc, SharedString, VecModel};
use std::collections::HashSet;
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use tracing::{error, info};

slint::include_modules!();

fn main() -> anyhow::Result<()> {
    // 1. Zero-Crash First Boot: guarantee folders & default config exist before anything else
    let paths = AppPaths::discover_and_init()?;
    let file_appender = tracing_appender::rolling::daily(&paths.logs_dir, "litedroid-manager.log");
    let (non_blocking, _guard) = tracing_appender::non_blocking(file_appender);
    let _ = tracing_subscriber::fmt()
        .with_writer(non_blocking)
        .with_ansi(false)
        .try_init();

    let mut settings = AppSettings::load_or_heal(&paths);
    let hw = probe_hardware();

    if !settings.first_run_completed {
        settings.selected_profile = hw.recommended_profile;
        settings.gpu_backend = hw.recommended_gpu_backend;
        settings.hypervisor = hw.recommended_hypervisor;
        let _ = settings.save(&paths);
    }

    let rt = tokio::runtime::Runtime::new()?;
    let settings_arc = Arc::new(Mutex::new(settings.clone()));
    let running_ids: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));

    // 2. If SDK/Images are not ready on first boot, open First-Time Setup Wizard
    let show_wizard = !settings.first_run_completed || !paths.is_sdk_ready();
    if show_wizard {
        let wizard = FirstRunWizard::new()?;
        wizard.set_hardware_summary(SharedString::from(format!(
            "{} ({}C/{}T · {} MB RAM) · GPU: {} · AVX2: {}",
            hw.cpu_brand,
            hw.physical_cores,
            hw.logical_threads,
            hw.total_ram_mb,
            hw.gpu_name,
            if hw.supports_avx2 { "Yes" } else { "No (Legacy Safe Mode)" }
        )));
        wizard.set_recommended_mode(SharedString::from(format!(
            "{:?} · {} · {}",
            hw.recommended_profile,
            hw.recommended_hypervisor.label(),
            hw.recommended_gpu_backend.label()
        )));

        let wizard_weak = wizard.as_weak();
        let paths_c = paths.clone();
        let settings_c = settings_arc.clone();
        let rt_handle = rt.handle().clone();

        wizard.on_start_setup(move || {
            let Some(w) = wizard_weak.upgrade() else { return; };
            w.set_is_downloading(true);
            w.set_current_step_label(SharedString::from("Fetching Google SDK repository2-3.xml & sys-img2-3.xml..."));

            let paths_inner = paths_c.clone();
            let settings_inner = settings_c.clone();
            let w_weak = wizard_weak.clone();

            rt_handle.spawn(async move {
                let setup_result: anyhow::Result<()> = async {
                    let registry = PackageRegistry::load(&paths_inner)?;
                    let sdk = SdkManager::new()?;
                    let specs = sdk
                        .fetch_repository_index(&registry.manifest.sdk_sources)
                        .await?;

                    let wanted = [
                        &registry.manifest.sdk_sources.cmdline_tools_pkg,
                        &registry.manifest.sdk_sources.platform_tools_pkg,
                        &registry.manifest.sdk_sources.emulator_pkg,
                        &registry.manifest.sdk_sources.android_31_image_pkg,
                    ];
                    let total_steps = wanted.len().max(1) as f32;

                    for (i, pkg_id) in wanted.iter().enumerate() {
                        let spec = select_best_spec(&specs, pkg_id.as_str()).ok_or_else(|| {
                            anyhow::anyhow!("Package '{pkg_id}' not found in Google XML repository")
                        })?;

                        sdk.download_with_resume(&paths_inner, spec, &paths_inner.sdk_dir, |prog| {
                            let frac = if prog.total_bytes > 0 {
                                (prog.downloaded_bytes as f32 / prog.total_bytes as f32).clamp(0.0, 1.0)
                            } else {
                                0.5
                            };
                            let overall = (i as f32 + frac) / total_steps;
                            let msg = format!("{}: {}", prog.stage, prog.component);
                            let w2 = w_weak.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(ui) = w2.upgrade() {
                                    ui.set_download_progress(overall);
                                    ui.set_current_step_label(SharedString::from(msg));
                                }
                            });
                        })
                        .await?;
                    }
                    Ok(())
                }
                .await;

                match setup_result {
                    Ok(()) if paths_inner.is_sdk_ready() => {
                        if let Ok(mut st) = settings_inner.lock() {
                            st.first_run_completed = true;
                            let _ = st.save(&paths_inner);
                        }
                        let w3 = w_weak.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = w3.upgrade() {
                                ui.set_download_progress(1.0);
                                ui.set_setup_complete(true);
                                ui.set_is_downloading(false);
                                ui.set_current_step_label(SharedString::from("Setup complete. Click Open Manager."));
                            }
                        });
                    }
                    Ok(()) => {
                        error!(
                            "SDK extraction finished, but emulator.exe/adb.exe missing at {}",
                            paths_inner.sdk_dir.display()
                        );
                        let w3 = w_weak.clone();
                        let msg = format!(
                            "SDK download finished but emulator.exe missing in {}",
                            paths_inner.sdk_dir.display()
                        );
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = w3.upgrade() {
                                ui.set_is_downloading(false);
                                ui.set_current_step_label(SharedString::from(msg));
                            }
                        });
                    }
                    Err(err) => {
                        error!("SDK setup failed: {err}");
                        let w3 = w_weak.clone();
                        let msg = format!("Setup failed: {err}");
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = w3.upgrade() {
                                ui.set_is_downloading(false);
                                ui.set_current_step_label(SharedString::from(msg));
                            }
                        });
                    }
                }
            });
        });

        let wizard_weak_close = wizard.as_weak();
        let paths_skip = paths.clone();
        let settings_skip = settings_arc.clone();
        wizard.on_skip_to_manager(move || {
            if let Ok(mut st) = settings_skip.lock() {
                st.first_run_completed = true;
                let _ = st.save(&paths_skip);
            }
            if let Some(w) = wizard_weak_close.upgrade() {
                let _ = w.hide();
            }
        });

        wizard.run()?;
    }

    // 3. Launch Multi-Instance Manager Window
    let manager = ManagerWindow::new()?;
    let inst_mgr = Arc::new(InstanceManager::new(paths.clone()));

    // Ensure at least one default Pixel 8 Android 12 instance exists on fresh start
    if inst_mgr.list_instances()?.is_empty() {
        let (cores, ram, res) = hw.recommended_profile.spec();
        let _ = inst_mgr.create_instance("Pixel 8 Main", AndroidVersion::Android12, cores, ram, res, 320);
    }

    let refresh_ui = {
        let inst_mgr = inst_mgr.clone();
        let running = running_ids.clone();
        let mgr_weak = manager.as_weak();
        move || {
            if let (Ok(list), Some(ui)) = (inst_mgr.list_instances(), mgr_weak.upgrade()) {
                let run_set = running.lock().unwrap();
                let rows: Vec<InstanceRow> = list
                    .into_iter()
                    .map(|i| InstanceRow {
                        id: SharedString::from(i.id.clone()),
                        name: SharedString::from(i.name),
                        android_label: SharedString::from(i.android_version.display_name()),
                        spec_label: SharedString::from(format!("{}C · {} MB · {}", i.cpu_cores, i.ram_mb, i.resolution)),
                        disk_label: SharedString::from(format!("{} MB", i.disk_usage_mb)),
                        is_running: run_set.contains(&i.id),
                        is_linked_clone: i.is_linked_clone,
                        is_writable_system: i.writable_system_mod,
                    })
                    .collect();
                ui.set_instances(ModelRc::from(Rc::new(VecModel::from(rows))));
            }
        }
    };

    manager.set_run_mode_label(SharedString::from(match paths.mode {
        litedroid_core::RunMode::Portable => "Portable Mode (./data)",
        litedroid_core::RunMode::Installed => "Installed Mode (%LOCALAPPDATA%)",
    }));
    manager.set_hardware_summary(SharedString::from(format!(
        "{} · {} · {}",
        hw.cpu_brand,
        hw.recommended_hypervisor.label(),
        hw.recommended_gpu_backend.label()
    )));

    let populate_packages = {
        let paths_c = paths.clone();
        let mgr_weak = manager.as_weak();
        move || {
            if let (Ok(reg), Some(ui)) = (PackageRegistry::load(&paths_c), mgr_weak.upgrade()) {
                let pkg_rows: Vec<PackageRow> = reg
                    .manifest
                    .packages
                    .iter()
                    .map(|p| {
                        let kind_label = match p.source_kind {
                            PackageSourceKind::GithubRelease => "github_release",
                            PackageSourceKind::GitlabRelease => "gitlab_release",
                            PackageSourceKind::DirectUrl => "direct_url",
                            PackageSourceKind::LocalOnly => "local_only",
                        };
                        let source = p
                            .repo
                            .clone()
                            .or_else(|| p.direct_url.clone())
                            .unwrap_or_else(|| "local .zip/.apk".to_string());
                        PackageRow {
                            id: SharedString::from(p.id.clone()),
                            name: SharedString::from(p.name.clone()),
                            target_android: SharedString::from(p.target_android.clone()),
                            description: SharedString::from(p.description.clone()),
                            source_kind: SharedString::from(kind_label),
                            source_label: SharedString::from(source),
                        }
                    })
                    .collect();
                ui.set_packages(ModelRc::from(Rc::new(VecModel::from(pkg_rows))));
            }
        }
    };
    populate_packages();

    refresh_ui();

    // Wire Manager Actions
    {
        let mgr_c = inst_mgr.clone();
        let refresh = refresh_ui.clone();
        let hw_prof = hw.recommended_profile;
        let ui_weak = manager.as_weak();
        manager.on_create_android9(move || {
            let (cores, ram, res) = hw_prof.spec();
            let count = mgr_c.list_instances().map(|v| v.len() + 1).unwrap_or(1);
            if mgr_c.create_instance(&format!("Pixel 2 XL #{count}"), AndroidVersion::Android9, cores, ram, res, 320).is_ok() {
                refresh();
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_status_message(SharedString::from("Created Android 9 (Pixel 2 XL) instance."));
                }
            }
        });
    }

    {
        let mgr_c = inst_mgr.clone();
        let refresh = refresh_ui.clone();
        let hw_prof = hw.recommended_profile;
        let ui_weak = manager.as_weak();
        manager.on_create_android12(move || {
            let (cores, ram, res) = hw_prof.spec();
            let count = mgr_c.list_instances().map(|v| v.len() + 1).unwrap_or(1);
            if mgr_c.create_instance(&format!("Pixel 8 #{count}"), AndroidVersion::Android12, cores, ram, res, 320).is_ok() {
                refresh();
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_status_message(SharedString::from("Created Android 12 (Pixel 8 Monet) instance."));
                }
            }
        });
    }

    {
        let mgr_c = inst_mgr.clone();
        let paths_c = paths.clone();
        let running = running_ids.clone();
        let refresh = refresh_ui.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = manager.as_weak();
        manager.on_start_instance(move |id| {
            let id_str = id.to_string();
            let Ok(inst) = mgr_c.load_instance(&id_str) else {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_status_message(SharedString::from(format!("Instance {id_str} not found.")));
                }
                return;
            };

            let sys_img_id = inst.android_version.system_image_id().to_string();
            let writable = inst.writable_system_mod;

            // Fast path: SDK & target Android system image are already present
            if paths_c.is_sdk_ready() && paths_c.is_system_image_ready(&sys_img_id) {
                info!("Spawning LiteDroidPlayer.exe --instance {} (writable_system={})", id_str, writable);
                let mut cmd = Command::new(paths_c.player_exe());
                cmd.args(["--instance", &id_str]);
                if writable {
                    cmd.arg("--writable-system");
                }
                match cmd.spawn() {
                    Ok(_) => {
                        running.lock().unwrap().insert(id_str.clone());
                        refresh();
                        if let Some(ui) = ui_weak.upgrade() {
                            ui.set_status_message(SharedString::from(format!("Launched LiteDroidPlayer for {id_str}")));
                        }
                    }
                    Err(e) => {
                        if let Some(ui) = ui_weak.upgrade() {
                            ui.set_status_message(SharedString::from(format!("Failed launching LiteDroidPlayer: {e}")));
                        }
                    }
                }
                return;
            }

            // Auto-bootstrap missing SDK tools or system image instead of failing with os error 3
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_status_message(SharedString::from(format!(
                    "Downloading missing Android SDK / {} before launch...",
                    inst.android_version.display_name()
                )));
            }

            let paths_inner = paths_c.clone();
            let running_inner = running.clone();
            let w = ui_weak.clone();
            rt_h.spawn(async move {
                let dl_res: anyhow::Result<()> = async {
                    let registry = PackageRegistry::load(&paths_inner)?;
                    let sdk = SdkManager::new()?;
                    let specs = sdk
                        .fetch_repository_index(&registry.manifest.sdk_sources)
                        .await?;

                    let mut needed: Vec<String> = Vec::new();
                    if !paths_inner.adb_exe().exists() {
                        needed.push(registry.manifest.sdk_sources.platform_tools_pkg.clone());
                    }
                    if !paths_inner.emulator_exe().exists() {
                        needed.push(registry.manifest.sdk_sources.emulator_pkg.clone());
                    }
                    if !paths_inner.is_system_image_ready(&sys_img_id) {
                        needed.push(sys_img_id.clone());
                    }

                    for pkg_id in needed {
                        let spec = select_best_spec(&specs, &pkg_id).ok_or_else(|| {
                            anyhow::anyhow!("Missing package '{pkg_id}' in Google SDK XML")
                        })?;
                        sdk.download_with_resume(&paths_inner, spec, &paths_inner.sdk_dir, |prog| {
                            let pct = if prog.total_bytes > 0 {
                                ((prog.downloaded_bytes as f64 / prog.total_bytes as f64) * 100.0).min(100.0) as u32
                            } else {
                                0
                            };
                            let msg = format!("{}: {} ({}%)", prog.stage, prog.component, pct);
                            let w2 = w.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(ui) = w2.upgrade() {
                                    ui.set_status_message(SharedString::from(msg));
                                }
                            });
                        })
                        .await?;
                    }
                    Ok(())
                }
                .await;

                match dl_res {
                    Ok(()) => {
                        let mut cmd = Command::new(paths_inner.player_exe());
                        cmd.args(["--instance", &id_str]);
                        if writable {
                            cmd.arg("--writable-system");
                        }
                        let status_msg = match cmd.spawn() {
                            Ok(_) => {
                                running_inner.lock().unwrap().insert(id_str.clone());
                                format!("SDK ready. Launched LiteDroidPlayer for {id_str}.")
                            }
                            Err(e) => format!("SDK downloaded, but failed to start LiteDroidPlayer: {e}"),
                        };
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = w.upgrade() {
                                ui.set_status_message(SharedString::from(status_msg));
                            }
                        });
                    }
                    Err(err) => {
                        error!("Auto SDK download failed for {id_str}: {err}");
                        let msg = format!("Cannot start {id_str} (SDK download failed): {err}");
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = w.upgrade() {
                                ui.set_status_message(SharedString::from(msg));
                            }
                        });
                    }
                }
            });
        });
    }

    {
        let mgr_c = inst_mgr.clone();
        let refresh = refresh_ui.clone();
        let ui_weak = manager.as_weak();
        manager.on_toggle_writable_system(move |id| {
            let id_str = id.to_string();
            if let Ok(inst) = mgr_c.load_instance(&id_str) {
                let next = !inst.writable_system_mod;
                if mgr_c.set_writable_system_mod(&id_str, next).is_ok() {
                    refresh();
                    if let Some(ui) = ui_weak.upgrade() {
                        ui.set_status_message(SharedString::from(format!(
                            "Instance {id_str}: -writable-system ROM Mod {}",
                            if next { "ENABLED" } else { "DISABLED" }
                        )));
                    }
                }
            }
        });
    }

    {
        let mgr_c = inst_mgr.clone();
        let paths_c = paths.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = manager.as_weak();
        manager.on_apply_pixel_rom(move |id| {
            let id_str = id.to_string();
            let mgr_inner = mgr_c.clone();
            let paths_inner = paths_c.clone();
            let w = ui_weak.clone();
            rt_h.spawn_blocking(move || {
                let msg = match mgr_inner.load_instance(&id_str) {
                    Ok(inst) => {
                        let serial = format!("emulator-{}", inst.adb_port);
                        let patcher = RomPatcher::new(paths_inner);
                        match patcher.apply_pixel_customization(&serial, inst.android_version) {
                            Ok(()) => format!("Applied Pixel wallpaper + ROM customization to {}.", inst.name),
                            Err(e) => format!("Pixel ROM patch failed on {serial}: {e}"),
                        }
                    }
                    Err(e) => format!("Failed loading instance {id_str}: {e}"),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = w.upgrade() {
                        ui.set_status_message(SharedString::from(msg));
                    }
                });
            });
        });
    }

    {
        let mgr_c = inst_mgr.clone();
        let refresh = refresh_ui.clone();
        let ui_weak = manager.as_weak();
        manager.on_clone_instance(move |id| {
            let id_str = id.to_string();
            let name = format!("Clone of {id_str}");
            match mgr_c.linked_clone(&id_str, &name) {
                Ok(_) => {
                    refresh();
                    if let Some(ui) = ui_weak.upgrade() {
                        ui.set_status_message(SharedString::from("Created space-saving QCOW2 Linked Clone."));
                    }
                }
                Err(err) => {
                    if let Some(ui) = ui_weak.upgrade() {
                        ui.set_status_message(SharedString::from(format!("Clone error: {err}")));
                    }
                }
            }
        });
    }

    {
        let mgr_c = inst_mgr.clone();
        let ui_weak = manager.as_weak();
        manager.on_backup_instance(move |id| {
            let id_str = id.to_string();
            match mgr_c.backup_instance(&id_str, None) {
                Ok(out) => {
                    if let Some(ui) = ui_weak.upgrade() {
                        ui.set_status_message(SharedString::from(format!("Backed up to {}", out.display())));
                    }
                }
                Err(err) => {
                    if let Some(ui) = ui_weak.upgrade() {
                        ui.set_status_message(SharedString::from(format!("Backup failed: {err}")));
                    }
                }
            }
        });
    }

    {
        let mgr_c = inst_mgr.clone();
        let refresh = refresh_ui.clone();
        manager.on_delete_instance(move |id| {
            let _ = mgr_c.delete_instance(&id);
            refresh();
        });
    }

    {
        let paths_c = paths.clone();
        let inst_c = inst_mgr.clone();
        let ui_weak = manager.as_weak();
        manager.on_install_local_package(move || {
            if let Some(file) = rfd::FileDialog::new()
                .add_filter("Android Package / Overlay", &["zip", "apk"])
                .pick_file()
            {
                let serial = inst_c
                    .list_instances()
                    .ok()
                    .and_then(|v| v.first().map(|i| format!("emulator-{}", i.adb_port)))
                    .unwrap_or_else(|| "emulator-5554".to_string());
                let adb = AdbClient::new(paths_c.clone());
                let res = PackageRegistry::install_local_package(
                    &paths_c,
                    &adb,
                    &serial,
                    &file,
                    Some("/system"),
                    true,
                );
                if let Some(ui) = ui_weak.upgrade() {
                    let msg = match res {
                        Ok(()) => format!("Installed {} onto {serial} + chmod + rebooted.", file.display()),
                        Err(e) => format!("Local install failed: {e}"),
                    };
                    ui.set_status_message(SharedString::from(msg));
                }
            }
        });
    }

    {
        let paths_c = paths.clone();
        let inst_c = inst_mgr.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = manager.as_weak();
        manager.on_install_registry_package(move |pkg_id, mirror_url| {
            let id_str = pkg_id.to_string();
            let mirror_str = mirror_url.trim().to_string();
            let paths_inner = paths_c.clone();
            let inst_inner = inst_c.clone();
            let w = ui_weak.clone();
            rt_h.spawn(async move {
                let serial = inst_inner
                    .list_instances()
                    .ok()
                    .and_then(|v| v.first().map(|i| format!("emulator-{}", i.adb_port)))
                    .unwrap_or_else(|| "emulator-5554".to_string());
                let mirror_opt = if mirror_str.is_empty() {
                    None
                } else {
                    Some(mirror_str.as_str())
                };
                let status = match PackageRegistry::load(&paths_inner) {
                    Ok(reg) => {
                        if let Some(pkg) = reg.manifest.packages.iter().find(|p| p.id == id_str) {
                            let patcher = RomPatcher::new(paths_inner.clone());
                            match patcher
                                .install_registry_package(&reg, pkg, &serial, mirror_opt)
                                .await
                            {
                                Ok(()) => format!("Installed {} onto {serial} successfully.", pkg.name),
                                Err(e) => format!("Install {} failed: {e}", pkg.name),
                            }
                        } else {
                            format!("Package {id_str} not found in packages.json")
                        }
                    }
                    Err(e) => format!("Failed to read packages.json: {e}"),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = w.upgrade() {
                        ui.set_status_message(SharedString::from(status));
                    }
                });
            });
        });
    }

    {
        let mgr_c = inst_mgr.clone();
        let paths_c = paths.clone();
        let running = running_ids.clone();
        let refresh = refresh_ui.clone();
        let ui_weak = manager.as_weak();
        manager.on_start_all(move || {
            if !paths_c.is_sdk_ready() {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_status_message(SharedString::from(
                        "SDK chưa sẵn sàng (thiếu emulator.exe/adb.exe). Hãy bấm Start từng máy để tự tải SDK.",
                    ));
                }
                return;
            }
            if let Ok(list) = mgr_c.list_instances() {
                let mut count = 0usize;
                for inst in list {
                    let mut cmd = Command::new(paths_c.player_exe());
                    cmd.args(["--instance", &inst.id]);
                    if inst.writable_system_mod {
                        cmd.arg("--writable-system");
                    }
                    if cmd.spawn().is_ok() {
                        running.lock().unwrap().insert(inst.id);
                        count += 1;
                    }
                }
                refresh();
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_status_message(SharedString::from(format!("Launched {count} LiteDroidPlayer instances.")));
                }
            }
        });
    }

    {
        let paths_c = paths.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = manager.as_weak();
        manager.on_refresh_packages_manifest(move || {
            let paths_inner = paths_c.clone();
            let w = ui_weak.clone();
            rt_h.spawn(async move {
                let msg = match PackageRegistry::load(&paths_inner) {
                    Ok(mut reg) => match reg.refresh_manifest_from_remote(&paths_inner).await {
                        Ok(n) => format!("Updated packages.json ({n} packages)."),
                        Err(e) => format!("Manifest refresh skipped: {e}"),
                    },
                    Err(e) => format!("Failed to load packages.json: {e}"),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = w.upgrade() {
                        ui.set_status_message(SharedString::from(msg));
                    }
                });
            });
        });
    }

    {
        let paths_c = paths.clone();
        let settings_c = settings_arc.clone();
        let ui_weak = manager.as_weak();
        manager.on_apply_hardware_preset(move |preset| {
            let prof = match preset.as_str() {
                "light" => HardwareProfile::Light,
                "performance" => HardwareProfile::Performance,
                _ => HardwareProfile::Balanced,
            };
            if let Ok(mut st) = settings_c.lock() {
                st.selected_profile = prof;
                let _ = st.save(&paths_c);
            }
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_status_message(SharedString::from(format!("Applied {:?} hardware preset.", prof)));
            }
        });
    }

    manager.run()?;
    Ok(())
}
