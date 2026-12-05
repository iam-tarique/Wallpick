use std::process::Command;
use std::time::Duration;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, GetMessageW,
    PostMessageW, RegisterClassExW, TranslateMessage, HWND_MESSAGE, MSG, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_APP, WM_HOTKEY, WNDCLASSEXW,
};

use crate::carousel::CAROUSEL_CLASS;
use crate::config::{log_err, log_info};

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

pub fn run_daemon() -> Result<(), String> {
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

        log_info("hotkey daemon ready (Ctrl+Alt+W)");

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if (msg.message == WM_HOTKEY && msg.wParam.0 as i32 == HOTKEY_ID)
                || msg.message == WM_TOGGLE_PICKER
            {
                if let Ok(existing) = FindWindowW(CAROUSEL_CLASS, PCWSTR::null()) {
                    if !existing.0.is_null() {
                        let _ = PostMessageW(existing, WM_TOGGLE_PICKER, WPARAM(0), LPARAM(0));
                        continue;
                    }
                }
                if let Ok(exe) = std::env::current_exe() {
                    if let Err(e) = Command::new(exe).arg("--picker").spawn() {
                        log_err(&format!("failed to spawn --picker: {e}"));
                    }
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