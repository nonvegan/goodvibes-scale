#![cfg_attr(windows, windows_subsystem = "windows")]
// Elsewhere only the tests and the demo run, without the Bluetooth half.
#![cfg_attr(not(windows), allow(dead_code))]

mod app;
#[cfg(windows)]
mod ble;
mod body;
mod db;
mod demo;
mod dial;
mod link;
mod notify;
mod protocol;
#[cfg(windows)]
mod tray;
mod trend;

use db::Db;
use eframe::egui;
use link::{Phase, Shared};
use std::path::PathBuf;

fn data_folder() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    base.unwrap_or_else(std::env::temp_dir).join("ScaleApp")
}

/// `--quit`, for the installer: ask a running copy to stop. Exit code 1 if one is still there.
#[cfg(windows)]
fn quit_running_copy() -> i32 {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{EVENT_MODIFY_STATE, OpenEventW, SetEvent};
    use windows::core::w;
    let running = || {
        unsafe { OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\ScaleAppOpen")) }
            .map(|h| unsafe { CloseHandle(h) })
            .is_ok()
    };
    if let Ok(quit) = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\ScaleAppQuit")) } {
        let _ = unsafe { SetEvent(quit) };
        let _ = unsafe { CloseHandle(quit) };
    }
    for _ in 0..50 {
        if !running() {
            return 0;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    1
}

/// False when another copy is already running.
#[cfg(windows)]
fn first_copy(ctx: std::sync::mpsc::Receiver<egui::Context>) -> bool {
    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
    use windows::core::w;
    // One named event does both jobs: it shows a copy is running, and wakes its window.
    let Ok(event) = (unsafe { CreateEventW(None, false, false, w!("Local\\ScaleAppOpen")) }) else {
        return true;
    };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let _ = unsafe { SetEvent(event) };
        return false;
    }
    if let Ok(quit) = unsafe { CreateEventW(None, false, false, w!("Local\\ScaleAppQuit")) } {
        let quit = quit.0 as usize;
        std::thread::spawn(move || {
            unsafe { WaitForSingleObject(windows::Win32::Foundation::HANDLE(quit as *mut _), INFINITE) };
            // Every save is already committed.
            std::process::exit(0);
        });
    }
    let raw = event.0 as usize;
    std::thread::spawn(move || {
        let Ok(ctx) = ctx.recv() else { return };
        let event = windows::Win32::Foundation::HANDLE(raw as *mut _);
        while unsafe { WaitForSingleObject(event, INFINITE) } == WAIT_OBJECT_0 {
            tray::Tray::ask_to_open();
            ctx.request_repaint();
        }
    });
    true
}

fn main() {
    if let Err(e) = start() {
        // There is no console to print to.
        #[cfg(windows)]
        rfd::MessageDialog::new().set_title("Scale could not start").set_description(e.to_string()).show();
        #[cfg(not(windows))]
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn start() -> Result<(), Box<dyn std::error::Error>> {
    let has = |flag: &str| std::env::args().any(|a| a == flag);
    let demo = has("--demo");
    #[cfg(windows)]
    if has("--quit") {
        std::process::exit(quit_running_copy());
    }
    // Started with Windows: go straight to the tray.
    let hidden = has("--hidden");
    #[cfg(windows)]
    let (ctx_tx, ctx_rx) = std::sync::mpsc::channel();
    #[cfg(windows)]
    if !demo && !first_copy(ctx_rx) {
        return Ok(());
    }
    let folder = data_folder();
    std::fs::create_dir_all(&folder)?;
    #[cfg(windows)]
    let log = {
        let log = std::sync::Arc::new(link::Log::open(folder.join("scale-app.log")));
        let for_panic = log.clone();
        std::panic::set_hook(Box::new(move |p| for_panic.line(&format!("crash: {p}"))));
        log.line(concat!("started, version ", env!("CARGO_PKG_VERSION")));
        log
    };
    let path = folder.join("readings.db");
    let db = if demo { demo::database()? } else { Db::open(&path)? };

    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-128.png"))?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Scale")
            .with_icon(icon)
            .with_inner_size([980.0, 760.0])
            .with_min_inner_size([950.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Scale",
        options,
        Box::new(move |cc| {
            let phase = match (demo, cfg!(windows)) {
                (true, _) => Phase::Demo,
                (_, true) => Phase::Searching,
                _ => Phase::Unsupported,
            };
            let shared = Shared::new(cc.egui_ctx.clone(), phase);
            #[cfg(windows)]
            {
                let _ = ctx_tx.send(cc.egui_ctx.clone());
                if let Err(e) = notify::setup(&cc.egui_ctx, &folder) {
                    log.line(&format!("notifications: {e}"));
                }
                if !demo {
                    let shared = shared.clone();
                    std::thread::spawn(move || ble::run(&path, &shared, &log));
                }
            }
            Ok(Box::new(app::App::new(cc, db, shared, folder, hidden)))
        }),
    )?;
    Ok(())
}
