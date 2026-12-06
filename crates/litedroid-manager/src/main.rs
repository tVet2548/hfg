#![windows_subsystem = "windows"]

use litedroid_core::adb::AdbClient;
use litedroid_core::package_registry::PackageRegistry;
use litedroid_core::rom_patcher::RomPatcher;
use litedroid_core::sdk_manager::SdkManager;
use litedroid_core::{
    AndroidVersion, AppPaths, AppSettings, HardwareProfile, InstanceManager, probe_hardware,
};
use slint::{ModelRc, SharedString, VecModel};
use std::collections::HashSet;
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use tracing::info;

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
            w.set_current_step_label(SharedString::from("Fetching Google SDK repository manifest..."));

            let paths_inner = paths_c.clone();
            let settings_inner = settings_c.clone();
            let w_weak = wizard_weak.clone();

            rt_handle.spawn(async move {
                if let Ok(registry) = PackageRegistry::load(&paths_inner) {
                    if let Ok(sdk) = SdkManager::new() {
                        if let Ok(specs) = sdk.fetch_repository_index(&registry.manifest.sdk_sources).await {
                            let wanted = [
                                &registry.manifest.sdk_sources.platform_tools_pkg,
                                &registry.manifest.sdk_sources.emulator_pkg,
                                &registry.manifest.sdk_sources.android_31_image_pkg,
                            ];
                            let total_steps = wanted.len().max(1) as f32;
                            for (i, pkg_id) in wanted.iter().enumerate() {
                                if let Some(spec) = specs.iter().find(|s| s.package_path == **pkg_id) {
                                    let _ = sdk
                                        .download_with_resume(&paths_inner, spec, &paths_inner.sdk_dir, |prog| {
                                            let frac = if prog.total_bytes > 0 {
                                                prog.downloaded_bytes as f32 / prog.total_bytes as f32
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
                                        .await;
                                }
                            }
                        }
                    }
                }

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

    if let Ok(reg) = PackageRegistry::load(&paths) {
        let pkg_rows: Vec<PackageRow> = reg
            .manifest
            .packages
            .iter()
            .map(|p| PackageRow {
                id: SharedString::from(p.id.clone()),
                name: SharedString::from(p.name.clone()),
                target_android: SharedString::from(p.target_android.clone()),
                description: SharedString::from(p.description.clone()),
                source_label: SharedString::from(
                    p.github_repo
                        .clone()
                        .unwrap_or_else(|| "config/packages.json".to_string()),
                ),
            })
            .collect();
        manager.set_packages(ModelRc::from(Rc::new(VecModel::from(pkg_rows))));
    }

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
        let paths_c = paths.clone();
        let running = running_ids.clone();
        let refresh = refresh_ui.clone();
        let ui_weak = manager.as_weak();
        manager.on_start_instance(move |id| {
            let id_str = id.to_string();
            info!("Spawning LiteDroidPlayer.exe --instance {}", id_str);
            let _ = Command::new(paths_c.player_exe())
                .args(["--instance", &id_str])
                .spawn();
            running.lock().unwrap().insert(id_str.clone());
            refresh();
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_status_message(SharedString::from(format!("Launched LiteDroidPlayer for {id_str}")));
            }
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
        let ui_weak = manager.as_weak();
        manager.on_install_local_package(move || {
            if let Some(file) = rfd::FileDialog::new()
                .add_filter("Android Package / Overlay", &["zip", "apk"])
                .pick_file()
            {
                let adb = AdbClient::new(paths_c.clone());
                let res = PackageRegistry::install_local_package(
                    &paths_c,
                    &adb,
                    "emulator-5554",
                    &file,
                    Some("/system"),
                );
                if let Some(ui) = ui_weak.upgrade() {
                    let msg = match res {
                        Ok(()) => format!("Installed {} + chmod + rebooted.", file.display()),
                        Err(e) => format!("Local install failed: {e}"),
                    };
                    ui.set_status_message(SharedString::from(msg));
                }
            }
        });
    }

    {
        let paths_c = paths.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = manager.as_weak();
        manager.on_install_registry_package(move |pkg_id| {
            let id_str = pkg_id.to_string();
            let paths_inner = paths_c.clone();
            let w = ui_weak.clone();
            rt_h.spawn(async move {
                let status = match PackageRegistry::load(&paths_inner) {
                    Ok(reg) => {
                        if let Some(pkg) = reg.manifest.packages.iter().find(|p| p.id == id_str) {
                            let patcher = RomPatcher::new(paths_inner.clone());
                            match patcher.install_registry_package(&reg, pkg, "emulator-5554").await {
                                Ok(()) => format!("Installed {} successfully.", pkg.name),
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
