#![windows_subsystem = "windows"]

use clap::Parser;
use litedroid_core::adb::AdbClient;
use litedroid_core::emulator_engine::{EmulatorEngine, embed_child_hwnd};
use litedroid_core::{AppPaths, AppSettings, InstanceManager, probe_hardware};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{Model, ModelRc, SharedString, VecModel};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use tracing::{error, info};

slint::include_modules!();

#[derive(Parser, Debug)]
#[command(name = "LiteDroidPlayer")]
struct Args {
    #[arg(long)]
    instance: String,
    #[arg(long, default_value_t = false)]
    writable_system: bool,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let paths = AppPaths::discover_and_init()?;

    let file_appender = tracing_appender::rolling::daily(
        &paths.logs_dir,
        format!("player-{}.log", args.instance),
    );
    let (non_blocking, _guard) = tracing_appender::non_blocking(file_appender);
    let _ = tracing_subscriber::fmt()
        .with_writer(non_blocking)
        .with_ansi(false)
        .try_init();

    let mut settings = AppSettings::load_or_heal(&paths);
    let hw = probe_hardware();
    let inst_mgr = InstanceManager::new(paths.clone());
    let instance = inst_mgr.load_instance(&args.instance)?;

    let player = PlayerWindow::new()?;
    player.set_instance_name(SharedString::from(instance.name.clone()));
    player.show()?;

    // Retrieve native Win32 HWND after .show() so SetParent embeds the AOSP viewport cleanly
    let parent_hwnd: Option<isize> = player
        .window()
        .window_handle()
        .window_handle()
        .ok()
        .and_then(|h| match h.as_ref() {
            RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
            _ => None,
        });

    let engine = EmulatorEngine::new(paths.clone());
    let (mut child_opt, adb_serial) = match engine.launch_with_options(
        &instance,
        &mut settings,
        &hw,
        parent_hwnd,
        args.writable_system,
    ) {
        Ok((child, outcome)) => {
            info!(
                "Player launched {} (pid={}, gpu={:?}, writable_system={}, fallback={})",
                instance.id,
                outcome.pid,
                outcome.used_gpu,
                args.writable_system || instance.writable_system_mod,
                outcome.fallback_triggered
            );
            player.set_backend_info(SharedString::from(format!(
                "{} · {}",
                outcome.used_hypervisor.label(),
                outcome.used_gpu.emulator_gpu_flag()
            )));

            if let Some(hwnd) = parent_hwnd {
                let pid = outcome.pid;
                let scale = player.window().scale_factor();
                let top_bar_px = (32.0 * scale).round() as i32;
                let sidebar_px = (74.0 * scale).round() as i32;
                std::thread::spawn(move || {
                    for _ in 0..30 {
                        std::thread::sleep(std::time::Duration::from_millis(500));
                        if embed_child_hwnd(hwnd, pid, top_bar_px, sidebar_px) {
                            break;
                        }
                    }
                });
            }

            (Some(child), outcome.adb_serial)
        }
        Err(err) => {
            error!("Failed to launch emulator for {}: {}", instance.id, err);
            player.set_backend_info(SharedString::from(format!("SDK/Launch Error: {err}")));
            (None, format!("emulator-{}", instance.adb_port))
        }
    };

    // Default FPS / MOBA keybindings overlay
    let initial_keys = vec![
        KeyBindingItem {
            id: SharedString::from("wasd"),
            key_label: SharedString::from("WASD"),
            x_ratio: 0.18,
            y_ratio: 0.72,
            kind: SharedString::from("dpad"),
        },
        KeyBindingItem {
            id: SharedString::from("fire"),
            key_label: SharedString::from("LMB"),
            x_ratio: 0.84,
            y_ratio: 0.68,
            kind: SharedString::from("tap"),
        },
    ];
    let key_model = Rc::new(VecModel::from(initial_keys));
    player.set_keybindings(ModelRc::from(key_model.clone()));

    let adb = Arc::new(AdbClient::new(paths.clone()));
    let serial = Arc::new(adb_serial);

    {
        let adb_c = adb.clone();
        let ser_c = serial.clone();
        player.on_action_home(move || {
            let _ = adb_c.keyevent(&ser_c, 3);
        });
    }
    {
        let adb_c = adb.clone();
        let ser_c = serial.clone();
        player.on_action_back(move || {
            let _ = adb_c.keyevent(&ser_c, 4);
        });
    }
    {
        let adb_c = adb.clone();
        let ser_c = serial.clone();
        player.on_action_recents(move || {
            let _ = adb_c.keyevent(&ser_c, 187);
        });
    }
    {
        let adb_c = adb.clone();
        let ser_c = serial.clone();
        player.on_action_vol_up(move || {
            let _ = adb_c.keyevent(&ser_c, 24);
        });
    }
    {
        let adb_c = adb.clone();
        let ser_c = serial.clone();
        player.on_action_vol_down(move || {
            let _ = adb_c.keyevent(&ser_c, 25);
        });
    }

    {
        let adb_c = adb.clone();
        let ser_c = serial.clone();
        let ui_weak = player.as_weak();
        player.on_action_rotate(move || {
            if let Some(ui) = ui_weak.upgrade() {
                let next = !ui.get_is_landscape();
                ui.set_is_landscape(next);
                let _ = adb_c.set_orientation(&ser_c, next);
            }
        });
    }

    {
        let adb_c = adb.clone();
        let ser_c = serial.clone();
        let shots_dir = paths.data_root.join("screenshots");
        player.on_action_screenshot(move || {
            let _ = std::fs::create_dir_all(&shots_dir);
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let _ = adb_c.screencap(&ser_c, &shots_dir.join(format!("shot_{ts}.png")));
        });
    }

    {
        let ui_weak = player.as_weak();
        player.on_action_record_toggle(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_recording(!ui.get_recording());
            }
        });
    }

    {
        let ui_weak = player.as_weak();
        player.on_action_keymap_toggle(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_keymap_visible(!ui.get_keymap_visible());
            }
        });
    }

    {
        let ui_weak = player.as_weak();
        player.on_action_eco_toggle(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_eco_mode(!ui.get_eco_mode());
            }
        });
    }

    {
        let ui_weak = player.as_weak();
        player.on_action_sync_toggle(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_sync_mode(!ui.get_sync_mode());
            }
        });
    }

    {
        let ui_weak = player.as_weak();
        let hidden = Arc::new(Mutex::new(false));
        player.on_action_boss_key(move || {
            if let Some(ui) = ui_weak.upgrade() {
                let mut h = hidden.lock().unwrap();
                *h = !*h;
                if *h {
                    let _ = ui.hide();
                } else {
                    let _ = ui.show();
                }
            }
        });
    }

    {
        let km = key_model.clone();
        player.on_add_key_binding(move |x, y| {
            let idx = km.row_count() + 1;
            km.push(KeyBindingItem {
                id: SharedString::from(format!("tap_{idx}")),
                key_label: SharedString::from(format!("K{idx}")),
                x_ratio: x,
                y_ratio: y,
                kind: SharedString::from("tap"),
            });
        });
    }

    player.run()?;
    if let Some(ref mut child) = child_opt {
        let pid = child.id();
        let _ = adb.run(&serial, &["emu", "kill"]);
        let mut exited = false;
        for _ in 0..12 {
            if let Ok(Some(_)) = child.try_wait() {
                exited = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        if !exited {
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x08000000;
                let _ = std::process::Command::new("taskkill")
                    .args(["/PID", &pid.to_string(), "/T", "/F"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .status();
            }
            let _ = child.kill();
        }
    }
    Ok(())
}
