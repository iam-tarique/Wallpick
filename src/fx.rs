use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::core::{s, w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::config::{log_err, log_info, Config};
use crate::d3d;
use crate::media;

pub const FX_OVERLAY_CLASS: PCWSTR = w!("WallpickFxOverlayWnd");
static FX_CANCEL: AtomicBool = AtomicBool::new(false);

#[repr(C)]
#[derive(Clone, Copy)]
struct FxUniforms {
    p0: [f32; 4],
    p1: [f32; 4],
    p2: [f32; 4],
    crop_old: [f32; 4],
    crop_new: [f32; 4],
    ember: [f32; 4],
    ink: [f32; 4],
}

struct MutexGuard {
    handle: HANDLE,
    owned: bool,
}

impl Drop for MutexGuard {
    fn drop(&mut self) {
        unsafe {
            if self.owned {
                let _ = ReleaseMutex(self.handle);
            }
            let _ = CloseHandle(self.handle);
        }
    }
}

unsafe extern "system" fn fx_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_CLOSE => {
            FX_CANCEL.store(true, Ordering::SeqCst);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn pump_messages() {
    let mut msg = MSG::default();
    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}

unsafe fn ensure_below_defview(hwnd: HWND, def_view: HWND) {
    if GetWindow(hwnd, GW_HWNDPREV).ok() != Some(def_view) {
        let _ = SetWindowPos(
            hwnd,
            def_view,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

fn pick_maps(base_dir: &Path, new_path: &Path) -> Result<(bool, PathBuf, PathBuf), String> {
    if let Some(stem) = new_path.file_stem().and_then(|s| s.to_str()) {
        let campo = base_dir.join("masks").join(format!("{stem}-campo.png"));
        let linea = base_dir.join("masks").join(format!("{stem}-linea.png"));
        if campo.is_file() && linea.is_file() {
            return Ok((true, campo, linea));
        }
    }

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as usize)
        .unwrap_or(0);
    let idx = nanos % 12;
    let field = base_dir.join("spread").join(format!("spread-{idx}.png"));
    let line = base_dir.join("spread").join(format!("spread-{idx}-liso.png"));
    if field.is_file() && line.is_file() {
        Ok((false, field, line))
    } else {
        Err(format!(
            "missing spread maps: {} / {}",
            field.display(),
            line.display()
        ))
    }
}

fn run_gpu_transition(
    base_dir: &Path,
    cfg: &Config,
    old_path: &Path,
    new_path: &Path,
    staged_path: &Path,
) -> Result<bool, String> {
    FX_CANCEL.store(false, Ordering::SeqCst);
    let (is_outline, field_path, line_path) = pick_maps(base_dir, new_path)?;
    let (ow, oh, old_rgba) = media::load_rgba(old_path)?;
    let (nw, nh, new_rgba) = media::load_rgba(new_path)?;
    let (fw, fh, field_rgba) = media::load_rgba(&field_path)?;
    let (lw, lh, line_rgba) = media::load_rgba(&line_path)?;
    let (ember, ink) = media::extract_ember_ink(nw, nh, &new_rgba, cfg.outline_color);

    let shader_src = std::fs::read_to_string(base_dir.join("shaders").join("wallfx.hlsl"))
        .map_err(|e| format!("read shaders/wallfx.hlsl: {e}"))?;

    let seed = (SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| (d.as_nanos() % 100_000) as f32)
        .unwrap_or(17.0))
        / 1000.0;

    unsafe {
        let progman = FindWindowW(w!("Progman"), PCWSTR::null())
            .map_err(|e| format!("FindWindowW(Progman): {e}"))?;
        let mut msg_res: usize = 0;
        let _ = SendMessageTimeoutW(
            progman,
            0x052C,
            WPARAM(0xD),
            LPARAM(1),
            SMTO_NORMAL,
            1000,
            Some(&mut msg_res),
        );
        let def_view =
            FindWindowExW(progman, HWND::default(), w!("SHELLDLL_DefView"), PCWSTR::null())
                .map_err(|e| format!("FindWindowExW(SHELLDLL_DefView): {e}"))?;

        let mut pr = RECT::default();
        GetWindowRect(progman, &mut pr).map_err(|e| format!("GetWindowRect(Progman): {e}"))?;
        let sw = (pr.right - pr.left).max(1) as u32;
        let sh = (pr.bottom - pr.top).max(1) as u32;

        let hinst = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(fx_wnd_proc),
            hInstance: HINSTANCE(hinst.0),
            lpszClassName: FX_OVERLAY_CLASS,
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP,
            FX_OVERLAY_CLASS,
            w!("wallpick_fx"),
            WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
            0,
            0,
            sw as i32,
            sh as i32,
            None,
            None,
            HINSTANCE(hinst.0),
            None,
        )
        .map_err(|e| format!("CreateWindowExW: {e}"))?;

        struct HwndGuard(HWND);
        impl Drop for HwndGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = DestroyWindow(self.0);
                }
            }
        }
        let _guard = HwndGuard(hwnd);

        SetWindowLongPtrW(
            hwnd,
            GWL_STYLE,
            (WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN).0 as isize,
        );
        SetParent(hwnd, progman).map_err(|e| format!("SetParent(Progman): {e}"))?;
        SetWindowPos(
            hwnd,
            def_view,
            0,
            0,
            sw as i32,
            sh as i32,
            SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
        )
        .map_err(|e| format!("SetWindowPos(below DefView): {e}"))?;

        let core = d3d::create_device()?;
        let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: sw,
            Height: sh,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: BOOL(0),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: 0,
        };
        let swap_chain = core
            .factory
            .CreateSwapChainForHwnd(&core.device, hwnd, &sc_desc, None, None)
            .map_err(|e| format!("CreateSwapChainForHwnd: {e}"))?;

        let backbuf: ID3D11Texture2D = swap_chain
            .GetBuffer(0)
            .map_err(|e| format!("GetBuffer: {e}"))?;
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        core.device
            .CreateRenderTargetView(&backbuf, None, Some(&mut rtv))
            .map_err(|e| format!("CreateRenderTargetView: {e}"))?;
        let rtv = rtv.unwrap();

        let vs_bytes = d3d::compile_shader(&shader_src, s!("VSMain"), s!("vs_5_0"))?;
        let ps_bytes = d3d::compile_shader(&shader_src, s!("PSMain"), s!("ps_5_0"))?;
        let mut vs: Option<ID3D11VertexShader> = None;
        let mut ps: Option<ID3D11PixelShader> = None;
        core.device
            .CreateVertexShader(&vs_bytes, None, Some(&mut vs))
            .map_err(|e| format!("CreateVS: {e}"))?;
        core.device
            .CreatePixelShader(&ps_bytes, None, Some(&mut ps))
            .map_err(|e| format!("CreatePS: {e}"))?;
        let vs = vs.unwrap();
        let ps = ps.unwrap();

        let cb = d3d::create_constant_buffer::<FxUniforms>(&core.device)?;
        let rs = d3d::create_cull_none_rasterizer(&core.device)?;
        let samp_lin = d3d::create_sampler(&core.device, D3D11_FILTER_MIN_MAG_MIP_LINEAR)?;
        let samp_pt = d3d::create_sampler(&core.device, D3D11_FILTER_MIN_MAG_MIP_POINT)?;

        let old_srv = d3d::create_texture_srv(&core.device, ow, oh, &old_rgba)?;
        let new_srv = d3d::create_texture_srv(&core.device, nw, nh, &new_rgba)?;
        let field_srv = d3d::create_texture_srv(&core.device, fw, fh, &field_rgba)?;
        let line_srv = d3d::create_texture_srv(&core.device, lw, lh, &line_rgba)?;

        let vp = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: sw as f32,
            Height: sh as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let crop_old = media::cover_crop(ow, oh, sw, sh);
        let crop_new = media::cover_crop(nw, nh, sw, sh);
        let mode_f = if is_outline { 1.0 } else { 0.0 };

        let draw_frame = |t: f32| -> Result<(), String> {
            let uniforms = FxUniforms {
                p0: [t, mode_f, sw as f32, sh as f32],
                p1: [fw as f32, fh as f32, lw as f32, lh as f32],
                p2: [0.9, 1.5, 16.0, seed],
                crop_old,
                crop_new,
                ember,
                ink,
            };
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            core.ctx
                .Map(&cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))
                .map_err(|e| format!("Map CB: {e}"))?;
            std::ptr::copy_nonoverlapping(&uniforms, mapped.pData as *mut FxUniforms, 1);
            core.ctx.Unmap(&cb, 0);

            core.ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            core.ctx.RSSetViewports(Some(&[vp]));
            core.ctx.RSSetState(&rs);
            core.ctx.VSSetShader(&vs, None);
            core.ctx.PSSetShader(&ps, None);
            core.ctx.PSSetConstantBuffers(0, Some(&[Some(cb.clone())]));
            core.ctx.PSSetShaderResources(
                0,
                Some(&[
                    Some(old_srv.clone()),
                    Some(new_srv.clone()),
                    Some(field_srv.clone()),
                    Some(line_srv.clone()),
                ]),
            );
            core.ctx
                .PSSetSamplers(0, Some(&[Some(samp_lin.clone()), Some(samp_pt.clone())]));
            core.ctx
                .IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            core.ctx.Draw(3, 0);

            swap_chain
                .Present(1, DXGI_PRESENT(0))
                .ok()
                .map_err(|e| format!("Present: {e}"))
        };

        // 1. Commit two opaque t=0.0 frames (exact old wallpaper) to DWM
        draw_frame(0.0)?;
        draw_frame(0.0)?;

        // 2. Fire SPI_SETDESKWALLPAPER underneath with 1ms sub-frame Z-lock
        let spi_done = Arc::new(AtomicBool::new(false));
        let spi_flag = spi_done.clone();
        let target = staged_path.to_path_buf();
        let spi_t0 = Instant::now();
        let spi_handle = std::thread::spawn(move || {
            let r = media::set_desktop_wallpaper(&target);
            spi_flag.store(true, Ordering::SeqCst);
            r
        });

        while !spi_done.load(Ordering::SeqCst) {
            pump_messages();
            ensure_below_defview(hwnd, def_view);
            if spi_t0.elapsed() > Duration::from_secs(5) {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let spi_done_at = Instant::now();
        ensure_below_defview(hwnd, def_view);

        // Save current.txt immediately so reopening the picker right away pre-selects the new wallpaper
        media::save_current_wallpaper(base_dir, new_path);

        // 3. Play full 1:1 pocket-dots shader (1800ms contagion / 2000ms outline)
        let dur_ms = cfg.transition_duration_ms(is_outline);
        let duration = Duration::from_millis(dur_ms);
        let t_start = Instant::now();

        loop {
            pump_messages();
            if FX_CANCEL.load(Ordering::SeqCst) {
                break;
            }
            ensure_below_defview(hwnd, def_view);

            let t =
                ((Instant::now() - t_start).as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0);
            draw_frame(t)?;

            if t >= 1.0 && spi_done_at.elapsed() >= Duration::from_millis(900) {
                break;
            }
        }

        let spi_ok = match spi_handle.join() {
            Ok(Ok(())) => true,
            Ok(Err(e)) => {
                log_err(&format!("background SPI failed: {e}"));
                false
            }
            Err(_) => {
                log_err("background SPI thread panicked");
                false
            }
        };

        log_info(&format!(
            "fx complete mode={} dur={}ms canceled={} target={}",
            if is_outline { "outline" } else { "contagion" },
            dur_ms,
            FX_CANCEL.load(Ordering::SeqCst),
            new_path.display()
        ));
        Ok(spi_ok)
    }
}

pub fn apply_wallpaper(base_dir: &Path, cfg: &Config, target_path: &Path) -> Result<(), String> {
    if !target_path.is_file() {
        let msg = format!("target wallpaper not found: {}", target_path.display());
        log_err(&msg);
        return Err(msg);
    }

    // If an earlier transition is currently playing, tell it to finish early and wait cleanly on mutex
    unsafe {
        if let Ok(progman) = FindWindowW(w!("Progman"), PCWSTR::null()) {
            if let Ok(prev_fx) =
                FindWindowExW(progman, HWND::default(), FX_OVERLAY_CLASS, PCWSTR::null())
            {
                if !prev_fx.0.is_null() {
                    let _ = PostMessageW(prev_fx, WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
        }
    }

    let _mutex_guard = unsafe {
        CreateMutexW(None, false, w!("Local\\wallpick_apply_v1"))
            .ok()
            .map(|h| {
                let wres = WaitForSingleObject(h, 4000);
                let owned = wres == WAIT_OBJECT_0 || wres == WAIT_ABANDONED;
                MutexGuard { handle: h, owned }
            })
    };

    let staged_path = media::prepare_system_apply_path(base_dir, target_path)?;
    let old_path = media::current_wallpaper_path(base_dir);

    let mut desktop_applied = false;
    if let Some(old) = old_path {
        match run_gpu_transition(base_dir, cfg, &old, target_path, &staged_path) {
            Ok(applied) => desktop_applied = applied,
            Err(e) => log_err(&format!("GPU transition failed (falling back): {e}")),
        }
    }

    if !desktop_applied {
        media::set_desktop_wallpaper(&staged_path)?;
        log_info(&format!("fallback SPI apply OK: {}", staged_path.display()));
    }

    media::save_current_wallpaper(base_dir, target_path);

    // Spawn Lock Screen sync detached so --apply exits immediately at animation end (0ms tail lag)
    let lock_copy = media::prepare_lockscreen_copy(base_dir, &staged_path);
    if let Ok(exe) = std::env::current_exe() {
        if let Err(e) = Command::new(exe).arg("--lockscreen").arg(&lock_copy).spawn() {
            log_err(&format!("failed to spawn --lockscreen: {e}"));
        }
    }

    Ok(())
}