use std::path::Path;
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    RegisterClassExW, TranslateMessage, HWND_MESSAGE, MSG, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP,
    WM_HOTKEY, WNDCLASSEXW,
};

use crate::carousel::{self, PickerCache};
use crate::config::{log_err, log_info, Config};

pub const DAEMON_CLASS: PCWSTR = w!("WallpickDaemonMsgWnd");
pub const HOTKEY_ID: i32 = 1;
pub const WM_TOGGLE_PICKER: u32 = WM_APP + 1;

unsafe extern "system" fn daemon_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub fn run_daemon(base_dir: &Path) -> Result<(), String> {
    unsafe {
        let _mutex = CreateMutexW(None, false, w!("Local\\wallpick_hotkey_daemon_v1"))
            .map_err(|e| format!("CreateMutexW: {e}"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            log_info("hotkey daemon already running; exiting duplicate");
            return Ok(());
        }

        let hinst = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(daemon_wnd_proc),
            hInstance: HINSTANCE(hinst.0),
            lpszClassName: DAEMON_CLASS,
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);

        let daemon_hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            DAEMON_CLASS,
            w!("wallpick_daemon"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            HINSTANCE(hinst.0),
            None,
        )
        .map_err(|e| format!("CreateWindowExW(daemon): {e}"))?;

        // Retry hotkey registration for early-boot reliability before Explorer shell settles
        let mut bound = false;
        let mut last_err = String::new();
        for attempt in 1..=15 {
            match RegisterHotKey(
                daemon_hwnd,
                HOTKEY_ID,
                MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                b'W' as u32,
            ) {
                Ok(()) => {
                    bound = true;
                    if attempt > 1 {
                        log_info(&format!("RegisterHotKey succeeded on attempt {attempt}"));
                    }
                    break;
                }
                Err(e) => {
                    last_err = format!("RegisterHotKey(Ctrl+Alt+W): {e}");
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
        }
        if !bound {
            let _ = DestroyWindow(daemon_hwnd);
            return Err(last_err);
        }

        // Pre-warm compiled carousel shader + decoded thumbnails in RAM so Ctrl+Alt+W opens instantly
        let t0 = Instant::now();
        let cfg_init = Config::load(base_dir);
        let mut cache = PickerCache::new(base_dir, &cfg_init.wallpaper_dir)?;
        log_info(&format!(
            "hotkey daemon ready (Ctrl+Alt+W) | pre-cached {} thumbs in {} ms",
            cache.thumbs.len(),
            t0.elapsed().as_millis()
        ));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if (msg.message == WM_HOTKEY && msg.wParam.0 as i32 == HOTKEY_ID)
                || msg.message == WM_TOGGLE_PICKER
            {
                let cfg = Config::load(base_dir);
                if let Err(e) = carousel::run_picker_with_cache(base_dir, &cfg, &mut cache) {
                    log_err(&format!("carousel error: {e}"));
                }
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = UnregisterHotKey(daemon_hwnd, HOTKEY_ID);
        let _ = DestroyWindow(daemon_hwnd);
    }
    Ok(())
}