#![windows_subsystem = "windows"]

mod carousel;
mod config;
mod d3d;
mod fx;
mod hotkey;
mod media;

use std::path::PathBuf;

use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwareness, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, PROCESS_PER_MONITOR_DPI_AWARE,
};
use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_NOREMOVE};

use crate::config::{app_dir, log_err, log_info, Config};

fn main() {
    unsafe {
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_err() {
            let _ = SetProcessDpiAwareness(PROCESS_PER_MONITOR_DPI_AWARE);
        }
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
    }

    let base_dir = app_dir();
    let args: Vec<String> = std::env::args().skip(1).collect();

    let result = match args.first().map(|s| s.as_str()) {
        Some("--hotkey") => hotkey::run_daemon(),
        Some("--picker") => {
            let cfg = Config::load(base_dir);
            carousel::run_picker(base_dir, &cfg)
        }
        Some("--warm-thumbs") => {
            let cfg = Config::load(base_dir);
            media::warm_thumbnails(base_dir, &cfg.wallpaper_dir);
            Ok(())
        }
        Some("--apply") => {
            if let Some(p) = args.get(1) {
                let cfg = Config::load(base_dir);
                fx::apply_wallpaper(base_dir, &cfg, &PathBuf::from(p))
            } else {
                Err("--apply requires a wallpaper path".into())
            }
        }
        Some("--lockscreen") => {
            if let Some(p) = args.get(1) {
                match media::set_lock_screen(&PathBuf::from(p)) {
                    Ok(()) => {
                        log_info("lock screen synced OK");
                        Ok(())
                    }
                    Err(e) => {
                        log_err(&format!("lock screen sync failed: {e}"));
                        Ok(())
                    }
                }
            } else {
                Err("--lockscreen requires an image path".into())
            }
        }
        None => {
            let cfg = Config::load(base_dir);
            carousel::run_picker_standalone(base_dir, &cfg)
        }
        Some(other) => Err(format!("unknown argument: {other}")),
    };

    if let Err(e) = result {
        log_err(&e);
        std::process::exit(1);
    }
}