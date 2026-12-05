use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, EnumDisplayMonitors, GetMonitorInfoW, InvalidateRect, HDC, HMONITOR,
    MONITORINFO,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::config::{log_err, log_info, Config};
use crate::d3d;
use crate::media::{self, WallpaperFit};

pub const FX_OVERLAY_CLASS: PCWSTR = w!("WallpickFxOverlayWnd");
static FX_CANCEL: AtomicBool = AtomicBool::new(false);

const WALLFX_VS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/wallfx_vs.cso"));
const WALLFX_PS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/wallfx_ps.cso"));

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
    bg_color: [f32; 4],
}

struct DesktopHost {
    parent: HWND,
    def_view: Option<HWND>,
    rect: RECT,
    kind: &'static str,
}

struct MonitorView {
    vp: D3D11_VIEWPORT,
    scissor: RECT,
    w: f32,
    h: f32,
    old_idx: usize,
    crop_old: [f32; 4],
    crop_new: [f32; 4],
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

fn apply_seq_path(base_dir: &Path) -> PathBuf {
    base_dir.join("thumbs").join("apply_seq.txt")
}

fn read_apply_ticket(base_dir: &Path) -> u64 {
    std::fs::read_to_string(apply_seq_path(base_dir))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

fn claim_apply_ticket(base_dir: &Path) -> u64 {
    let _ = std::fs::create_dir_all(base_dir.join("thumbs"));
    let _guard = unsafe {
        CreateMutexW(None, false, w!("Local\\wallpick_ticket_v1"))
            .ok()
            .map(|h| {
                let wres = WaitForSingleObject(h, 2000);
                let owned = wres == WAIT_OBJECT_0 || wres == WAIT_ABANDONED;
                MutexGuard { handle: h, owned }
            })
    };
    let next = read_apply_ticket(base_dir).wrapping_add(1).max(1);
    let _ = std::fs::write(apply_seq_path(base_dir), next.to_string());
    next
}

fn is_superseded(base_dir: &Path, ticket: u64) -> bool {
    let latest = read_apply_ticket(base_dir);
    latest != 0 && latest != ticket
}

unsafe extern "system" fn fx_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_CLOSE | WM_DISPLAYCHANGE => {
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

unsafe fn ensure_z_order(hwnd: HWND, def_view: Option<HWND>) {
    if let Some(dv) = def_view {
        if GetWindow(hwnd, GW_HWNDPREV).ok() != Some(dv) {
            let _ = SetWindowPos(
                hwnd,
                dv,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

struct WorkerSearch {
    progman: HWND,
    workerw: Option<HWND>,
}

unsafe extern "system" fn find_workerw_behind_defview(top: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut WorkerSearch);
    if top == ctx.progman {
        return BOOL(1);
    }
    if let Ok(dv) = FindWindowExW(top, HWND::default(), w!("SHELLDLL_DefView"), PCWSTR::null()) {
        if !dv.0.is_null() {
            if let Ok(ww) = FindWindowExW(HWND::default(), top, w!("WorkerW"), PCWSTR::null()) {
                if !ww.0.is_null() {
                    ctx.workerw = Some(ww);
                    return BOOL(0);
                }
            }
        }
    }
    BOOL(1)
}

unsafe fn resolve_desktop_host() -> Result<DesktopHost, String> {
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

    let mut search = WorkerSearch {
        progman,
        workerw: None,
    };
    let _ = EnumWindows(
        Some(find_workerw_behind_defview),
        LPARAM(&mut search as *mut WorkerSearch as isize),
    );

    if search.workerw.is_none() {
        let progman_has_child_ww =
            FindWindowExW(progman, HWND::default(), w!("WorkerW"), PCWSTR::null())
                .map(|h| !h.0.is_null())
                .unwrap_or(false);
        if !progman_has_child_ww {
            let _ = SendMessageTimeoutW(
                progman,
                0x052C,
                WPARAM(0),
                LPARAM(0),
                SMTO_NORMAL,
                1000,
                Some(&mut msg_res),
            );
            let _ = EnumWindows(
                Some(find_workerw_behind_defview),
                LPARAM(&mut search as *mut WorkerSearch as isize),
            );
        }
    }

    if let Some(workerw) = search.workerw {
        if !IsWindowVisible(workerw).as_bool() {
            let _ = ShowWindow(workerw, SW_SHOWNOACTIVATE);
        }
        let mut wr = RECT::default();
        if GetWindowRect(workerw, &mut wr).is_ok() && wr.right > wr.left && wr.bottom > wr.top {
            return Ok(DesktopHost {
                parent: workerw,
                def_view: None,
                rect: wr,
                kind: "workerw",
            });
        }
    }

    let def_view = FindWindowExW(progman, HWND::default(), w!("SHELLDLL_DefView"), PCWSTR::null())
        .map_err(|e| format!("FindWindowExW(SHELLDLL_DefView): {e}"))?;
    let mut pr = RECT::default();
    GetWindowRect(progman, &mut pr).map_err(|e| format!("GetWindowRect(Progman): {e}"))?;
    Ok(DesktopHost {
        parent: progman,
        def_view: Some(def_view),
        rect: pr,
        kind: "progman",
    })
}

unsafe extern "system" fn cancel_fx_enum_proc(top: HWND, _lparam: LPARAM) -> BOOL {
    if let Ok(child) = FindWindowExW(top, HWND::default(), FX_OVERLAY_CLASS, PCWSTR::null()) {
        if !child.0.is_null() {
            let _ = PostMessageW(child, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    BOOL(1)
}

unsafe fn cancel_active_transition() {
    if let Ok(top) = FindWindowW(FX_OVERLAY_CLASS, PCWSTR::null()) {
        if !top.0.is_null() {
            let _ = PostMessageW(top, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    let _ = EnumWindows(Some(cancel_fx_enum_proc), LPARAM(0));
}

unsafe extern "system" fn enum_monitor_rects(
    hmon: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<RECT>);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(hmon, &mut mi).as_bool() {
        list.push(mi.rcMonitor);
    }
    BOOL(1)
}

unsafe fn get_monitor_rects(fallback: RECT) -> Vec<RECT> {
    let mut rects: Vec<RECT> = Vec::new();
    let _ = EnumDisplayMonitors(
        HDC::default(),
        None,
        Some(enum_monitor_rects),
        LPARAM(&mut rects as *mut Vec<RECT> as isize),
    );
    if rects.is_empty() {
        rects.push(fallback);
    }
    rects
}

fn rect_eq(a: RECT, b: RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

fn span_slice(base: [f32; 4], lx: i32, ly: i32, mw: u32, mh: u32, sw: u32, sh: u32) -> [f32; 4] {
    let sw_f = sw.max(1) as f32;
    let sh_f = sh.max(1) as f32;
    let u0 = lx as f32 / sw_f;
    let v0 = ly as f32 / sh_f;
    let us = mw as f32 / sw_f;
    let vs = mh as f32 / sh_f;
    [
        base[0] + u0 * base[2],
        base[1] + v0 * base[3],
        us * base[2],
        vs * base[3],
    ]
}

unsafe fn build_monitor_views(
    host_hwnd: HWND,
    host_rect: RECT,
    sw: u32,
    sh: u32,
    rects: &[RECT],
    rect_old_idx: &[usize],
    old_orig_dims: &[(u32, u32)],
    nw: u32,
    nh: u32,
    fit: WallpaperFit,
) -> Vec<MonitorView> {
    let mut origin = POINT { x: 0, y: 0 };
    if !ClientToScreen(host_hwnd, &mut origin).as_bool() {
        origin = POINT {
            x: host_rect.left,
            y: host_rect.top,
        };
    }

    let span_new = media::cover_crop(nw, nh, sw, sh);
    let mut views = Vec::with_capacity(rects.len());

    for (i, &mr) in rects.iter().enumerate() {
        let lx = (mr.left - origin.x).clamp(0, sw as i32);
        let ly = (mr.top - origin.y).clamp(0, sh as i32);
        let rx = (mr.right - origin.x).clamp(lx, sw as i32);
        let ry = (mr.bottom - origin.y).clamp(ly, sh as i32);
        let mw = (rx - lx) as u32;
        let mh = (ry - ly) as u32;
        if mw == 0 || mh == 0 {
            continue;
        }
        let old_idx = rect_old_idx.get(i).copied().unwrap_or(0);
        let (ow, oh) = old_orig_dims.get(old_idx).copied().unwrap_or((sw, sh));
        let (crop_old, crop_new) = if fit == WallpaperFit::Span {
            let span_old = media::cover_crop(ow, oh, sw, sh);
            (
                span_slice(span_old, lx, ly, mw, mh, sw, sh),
                span_slice(span_new, lx, ly, mw, mh, sw, sh),
            )
        } else {
            let max_cap = sw.max(sh);
            let (eff_ow, eff_oh) = if matches!(fit, WallpaperFit::Center | WallpaperFit::Tile) {
                media::windows_transcoded_dims(ow, oh, max_cap)
            } else {
                (ow, oh)
            };
            let (eff_nw, eff_nh) = if matches!(fit, WallpaperFit::Center | WallpaperFit::Tile) {
                media::windows_transcoded_dims(nw, nh, max_cap)
            } else {
                (nw, nh)
            };
            (
                media::fit_crop_at(eff_ow, eff_oh, mr.left, mr.top, mw, mh, fit),
                media::fit_crop_at(eff_nw, eff_nh, mr.left, mr.top, mw, mh, fit),
            )
        };
        views.push(MonitorView {
            vp: D3D11_VIEWPORT {
                TopLeftX: lx as f32,
                TopLeftY: ly as f32,
                Width: mw as f32,
                Height: mh as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            },
            scissor: RECT {
                left: lx,
                top: ly,
                right: rx,
                bottom: ry,
            },
            w: mw as f32,
            h: mh as f32,
            old_idx,
            crop_old,
            crop_new,
        });
    }

    if views.is_empty() {
        let (ow, oh) = old_orig_dims.first().copied().unwrap_or((sw, sh));
        views.push(MonitorView {
            vp: D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: sw as f32,
                Height: sh as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            },
            scissor: RECT {
                left: 0,
                top: 0,
                right: sw as i32,
                bottom: sh as i32,
            },
            w: sw as f32,
            h: sh as f32,
            old_idx: 0,
            crop_old: {
                let (ew, eh) = if matches!(fit, WallpaperFit::Center | WallpaperFit::Tile) {
                    media::windows_transcoded_dims(ow, oh, sw.max(sh))
                } else {
                    (ow, oh)
                };
                media::fit_crop_at(ew, eh, 0, 0, sw, sh, fit)
            },
            crop_new: {
                let (ew, eh) = if matches!(fit, WallpaperFit::Center | WallpaperFit::Tile) {
                    media::windows_transcoded_dims(nw, nh, sw.max(sh))
                } else {
                    (nw, nh)
                };
                media::fit_crop_at(ew, eh, 0, 0, sw, sh, fit)
            },
        });
    }

    views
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
    ticket: u64,
) -> Result<(bool, Option<PathBuf>), String> {
    FX_CANCEL.store(false, Ordering::SeqCst);
    if is_superseded(base_dir, ticket) {
        return Ok((false, None));
    }

    let (is_outline, field_path, line_path) = pick_maps(base_dir, new_path)?;
    let host = unsafe { resolve_desktop_host()? };
    let sw = (host.rect.right - host.rect.left).max(1) as u32;
    let sh = (host.rect.bottom - host.rect.top).max(1) as u32;
    let mon_rects = unsafe { get_monitor_rects(host.rect) };
    let (style, per_mon_wps) = media::query_desktop_state(mon_rects.len() > 1);

    let mut unique_old_paths: Vec<PathBuf> = vec![old_path.to_path_buf()];
    let mut rect_old_idx: Vec<usize> = Vec::with_capacity(mon_rects.len());
    for &mr in &mon_rects {
        let matched = per_mon_wps
            .iter()
            .find(|(r, _)| rect_eq(*r, mr))
            .map(|(_, p)| p);
        if let Some(mp) = matched {
            if let Some(pos) = unique_old_paths.iter().position(|u| u == mp) {
                rect_old_idx.push(pos);
            } else {
                unique_old_paths.push(mp.clone());
                rect_old_idx.push(unique_old_paths.len() - 1);
            }
        } else {
            rect_old_idx.push(0);
        }
    }

    let (old_decoded, new_res, field_res, line_res) = std::thread::scope(|s| {
        let old_handles: Vec<_> = unique_old_paths
            .iter()
            .map(|p| s.spawn(move || media::load_rgba_with_orig_size(p)))
            .collect();
        let h_new = s.spawn(|| media::load_rgba_with_orig_size(new_path));
        let h_field = s.spawn(|| media::load_rgba(&field_path));
        let h_line = s.spawn(|| media::load_rgba(&line_path));
        let olds: Vec<_> = old_handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|_| Err("old decode panicked".into())))
            .collect();
        (
            olds,
            h_new.join().unwrap_or_else(|_| Err("new decode panicked".into())),
            h_field.join().unwrap_or_else(|_| Err("field decode panicked".into())),
            h_line.join().unwrap_or_else(|_| Err("line decode panicked".into())),
        )
    });

    let mut old_imgs = Vec::with_capacity(old_decoded.len());
    let mut old_orig_dims = Vec::with_capacity(old_decoded.len());
    for (idx, res) in old_decoded.into_iter().enumerate() {
        match res {
            Ok((w, h, ow, oh, rgba)) => {
                old_orig_dims.push((ow, oh));
                old_imgs.push(Some((w, h, rgba)));
            }
            Err(e) => {
                if idx == 0 {
                    return Err(e);
                }
                log_err(&format!("per-monitor old decode fallback: {e}"));
                old_orig_dims.push(old_orig_dims[0]);
                old_imgs.push(None);
            }
        }
    }

    let (nw, nh, orig_nw, orig_nh, new_rgba) = new_res?;
    let (fw, fh, field_rgba) = field_res?;
    let (lw, lh, line_rgba) = line_res?;
    let (ember, ink) = media::extract_ember_ink(nw, nh, &new_rgba, cfg.outline_color);

    if is_superseded(base_dir, ticket) {
        return Ok((false, None));
    }

    let seed = (SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| (d.as_nanos() % 100_000) as f32)
        .unwrap_or(17.0))
        / 1000.0;

    unsafe {
        let hinst = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(fx_wnd_proc),
            hInstance: HINSTANCE(hinst.0),
            lpszClassName: FX_OVERLAY_CLASS,
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);

        let parent_ex = GetWindowLongPtrW(host.parent, GWL_EXSTYLE) as u32;
        let mut ex_style = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT;
        if (parent_ex & WS_EX_NOREDIRECTIONBITMAP.0) != 0 {
            ex_style |= WS_EX_NOREDIRECTIONBITMAP;
        }

        let hwnd = CreateWindowExW(
            ex_style,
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

        struct HwndGuard {
            hwnd: HWND,
            parent: HWND,
        }
        impl Drop for HwndGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                    let _ = InvalidateRect(self.parent, None, true);
                }
            }
        }
        let _guard = HwndGuard {
            hwnd,
            parent: host.parent,
        };

        SetWindowLongPtrW(
            hwnd,
            GWL_STYLE,
            (WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN).0 as isize,
        );
        SetParent(hwnd, host.parent).map_err(|e| format!("SetParent({}): {e}", host.kind))?;
        let insert_after = host.def_view.unwrap_or(HWND_TOP);
        SetWindowPos(
            hwnd,
            insert_after,
            0,
            0,
            sw as i32,
            sh as i32,
            SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
        )
        .map_err(|e| format!("SetWindowPos({}): {e}", host.kind))?;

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

        let mut vs: Option<ID3D11VertexShader> = None;
        let mut ps: Option<ID3D11PixelShader> = None;
        core.device
            .CreateVertexShader(WALLFX_VS, None, Some(&mut vs))
            .map_err(|e| format!("CreateVS: {e}"))?;
        core.device
            .CreatePixelShader(WALLFX_PS, None, Some(&mut ps))
            .map_err(|e| format!("CreatePS: {e}"))?;
        let vs = vs.unwrap();
        let ps = ps.unwrap();

        let cb = d3d::create_constant_buffer::<FxUniforms>(&core.device)?;
        let rs = d3d::create_cull_none_rasterizer(&core.device, true)?;
        let samp_lin = d3d::create_sampler(&core.device, D3D11_FILTER_MIN_MAG_MIP_LINEAR)?;
        let samp_pt = d3d::create_sampler(&core.device, D3D11_FILTER_MIN_MAG_MIP_POINT)?;

        let mut old_srvs: Vec<ID3D11ShaderResourceView> = Vec::with_capacity(old_imgs.len());
        for (idx, opt_img) in old_imgs.into_iter().enumerate() {
            if let Some((w, h, rgba)) = opt_img {
                old_srvs.push(d3d::create_texture_srv(&core.device, w, h, &rgba)?);
            } else if idx > 0 {
                old_srvs.push(old_srvs[0].clone());
            }
        }
        let new_srv = d3d::create_texture_srv(&core.device, nw, nh, &new_rgba)?;
        let field_srv = d3d::create_texture_srv(&core.device, fw, fh, &field_rgba)?;
        let line_srv = d3d::create_texture_srv(&core.device, lw, lh, &line_rgba)?;

        // Release 30-90 MB of CPU pixel buffers immediately after GPU upload
        drop(new_rgba);
        drop(field_rgba);
        drop(line_rgba);

        struct D3dFlushGuard(ID3D11DeviceContext);
        impl Drop for D3dFlushGuard {
            fn drop(&mut self) {
                unsafe {
                    self.0.ClearState();
                    self.0.Flush();
                }
            }
        }
        let _flush_guard = D3dFlushGuard(core.ctx.clone());

        let views = build_monitor_views(
            host.parent,
            host.rect,
            sw,
            sh,
            &mon_rects,
            &rect_old_idx,
            &old_orig_dims,
            orig_nw,
            orig_nh,
            style.fit,
        );
        let mode_f = if is_outline { 1.0 } else { 0.0 };
        let bg_color = [
            style.bg_rgb[0],
            style.bg_rgb[1],
            style.bg_rgb[2],
            if style.fit == WallpaperFit::Tile { 1.0 } else { 0.0 },
        ];
        let clear_rgba = [style.bg_rgb[0], style.bg_rgb[1], style.bg_rgb[2], 1.0];
        let multi_view = views.len() > 1;

        // Bind invariant pipeline state once before the frame loop
        core.ctx.RSSetState(&rs);
        core.ctx.VSSetShader(&vs, None);
        core.ctx.PSSetShader(&ps, None);
        core.ctx
            .PSSetSamplers(0, Some(&[Some(samp_lin.clone()), Some(samp_pt.clone())]));
        core.ctx
            .IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        core.ctx.PSSetConstantBuffers(0, Some(&[Some(cb.clone())]));
        if !multi_view {
            let mv = &views[0];
            let old_srv = old_srvs.get(mv.old_idx).unwrap_or(&old_srvs[0]);
            core.ctx.RSSetViewports(Some(&[mv.vp]));
            core.ctx.RSSetScissorRects(Some(&[mv.scissor]));
            core.ctx.PSSetShaderResources(
                0,
                Some(&[
                    Some(old_srv.clone()),
                    Some(new_srv.clone()),
                    Some(field_srv.clone()),
                    Some(line_srv.clone()),
                ]),
            );
        }

        let draw_frame = |t: f32| -> Result<(), String> {
            core.ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            if multi_view {
                core.ctx.ClearRenderTargetView(&rtv, &clear_rgba);
            }

            for mv in &views {
                let uniforms = FxUniforms {
                    p0: [t, mode_f, mv.w, mv.h],
                    p1: [fw as f32, fh as f32, lw as f32, lh as f32],
                    p2: [0.9, 1.5, 16.0, seed],
                    crop_old: mv.crop_old,
                    crop_new: mv.crop_new,
                    ember,
                    ink,
                    bg_color,
                };
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                core.ctx
                    .Map(&cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))
                    .map_err(|e| format!("Map CB: {e}"))?;
                std::ptr::copy_nonoverlapping(&uniforms, mapped.pData as *mut FxUniforms, 1);
                core.ctx.Unmap(&cb, 0);

                if multi_view {
                    let old_srv = old_srvs.get(mv.old_idx).unwrap_or(&old_srvs[0]);
                    core.ctx.RSSetViewports(Some(&[mv.vp]));
                    core.ctx.RSSetScissorRects(Some(&[mv.scissor]));
                    core.ctx.PSSetShaderResources(
                        0,
                        Some(&[
                            Some(old_srv.clone()),
                            Some(new_srv.clone()),
                            Some(field_srv.clone()),
                            Some(line_srv.clone()),
                        ]),
                    );
                }
                core.ctx.Draw(3, 0);
            }

            let hr = swap_chain.Present(1, DXGI_PRESENT(0));
            if d3d::is_occluded(hr) {
                std::thread::sleep(Duration::from_millis(16));
                return Ok(());
            }
            if d3d::is_device_lost(hr) {
                return Err(format!("GPU device lost/reset during Present: {hr:?}"));
            }
            hr.ok().map_err(|e| format!("Present: {e}"))
        };

        if is_superseded(base_dir, ticket) {
            return Ok((false, None));
        }

        // 1. Commit two opaque t=0.0 frames to DWM
        draw_frame(0.0)?;
        draw_frame(0.0)?;

        // 2. Stage and apply SPI_SETDESKWALLPAPER concurrently while animation runs
        let spi_done = Arc::new(AtomicBool::new(false));
        let spi_flag = spi_done.clone();
        let bg_base = base_dir.to_path_buf();
        let bg_new = new_path.to_path_buf();
        let spi_t0 = Instant::now();
        let spi_handle = std::thread::spawn(move || {
            let res = (|| -> Result<(bool, Option<PathBuf>), String> {
                if is_superseded(&bg_base, ticket) {
                    return Ok((false, None));
                }
                let staged = media::prepare_system_apply_path(&bg_base, &bg_new)?;
                if is_superseded(&bg_base, ticket) {
                    return Ok((false, Some(staged)));
                }
                media::set_desktop_wallpaper(&staged)?;
                Ok((true, Some(staged)))
            })();
            spi_flag.store(true, Ordering::SeqCst);
            res
        });

        media::save_current_wallpaper(base_dir, new_path);

        // 3. Play animation with throttled disk ticket checks (instant cancel via FX_CANCEL)
        let dur_ms = cfg.transition_duration_ms(is_outline);
        let duration = Duration::from_millis(dur_ms);
        let t_start = Instant::now();
        let mut last_ticket_check = t_start;
        let mut spi_done_at: Option<Instant> = None;
        let mut spi_ms: u128 = 0;
        let mut canceled_early = false;

        loop {
            pump_messages();
            if FX_CANCEL.load(Ordering::SeqCst) {
                canceled_early = true;
                break;
            }
            if last_ticket_check.elapsed() >= Duration::from_millis(150) {
                last_ticket_check = Instant::now();
                if is_superseded(base_dir, ticket) {
                    canceled_early = true;
                    break;
                }
            }
            if spi_done_at.is_none() && spi_done.load(Ordering::SeqCst) {
                spi_done_at = Some(Instant::now());
                spi_ms = spi_t0.elapsed().as_millis();
            }

            ensure_z_order(hwnd, host.def_view);

            let t =
                ((Instant::now() - t_start).as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0);
            if let Err(e) = draw_frame(t) {
                log_err(&format!("fx frame interrupted (completing cleanly): {e}"));
                canceled_early = true;
                break;
            }
            ensure_z_order(hwnd, host.def_view);

            if t >= 1.0 {
                // Fill second swapchain buffer with crisp final frame, then hold at 0% GPU
                let _ = draw_frame(1.0);
                break;
            }
        }

        // 4. Hold static final frame until Explorer settles without spinning the GPU
        if !canceled_early {
            let mut last_settle_check = Instant::now();
            loop {
                pump_messages();
                if FX_CANCEL.load(Ordering::SeqCst) {
                    break;
                }
                if last_settle_check.elapsed() >= Duration::from_millis(150) {
                    last_settle_check = Instant::now();
                    if is_superseded(base_dir, ticket) {
                        break;
                    }
                }
                if spi_done_at.is_none() && spi_done.load(Ordering::SeqCst) {
                    spi_done_at = Some(Instant::now());
                    spi_ms = spi_t0.elapsed().as_millis();
                }
                let settled = spi_done_at
                    .map(|done| done.elapsed() >= Duration::from_millis(900))
                    .unwrap_or(false);
                if settled || spi_t0.elapsed() >= Duration::from_secs(6) {
                    break;
                }
                ensure_z_order(hwnd, host.def_view);
                std::thread::sleep(Duration::from_millis(16));
            }
        }

        let (spi_ok, staged_opt) = match spi_handle.join() {
            Ok(Ok(pair)) => pair,
            Ok(Err(e)) => {
                log_err(&format!("background SPI failed: {e}"));
                (false, None)
            }
            Err(_) => {
                log_err("background SPI thread panicked");
                (false, None)
            }
        };

        log_info(&format!(
            "fx complete host={} fit={:?} mode={} monitors={} canvas={}x{} dur={}ms spi={}ms canceled={} superseded={} target={}",
            host.kind,
            style.fit,
            if is_outline { "outline" } else { "contagion" },
            views.len(),
            sw,
            sh,
            dur_ms,
            spi_ms,
            FX_CANCEL.load(Ordering::SeqCst),
            is_superseded(base_dir, ticket),
            new_path.display()
        ));
        Ok((spi_ok, staged_opt))
    }
}

pub fn apply_wallpaper(base_dir: &Path, cfg: &Config, target_path: &Path) -> Result<(), String> {
    if !target_path.is_file() {
        let msg = format!("target wallpaper not found: {}", target_path.display());
        log_err(&msg);
        return Err(msg);
    }

    let my_ticket = claim_apply_ticket(base_dir);

    unsafe {
        cancel_active_transition();
    }

    let _mutex_guard = unsafe {
        match CreateMutexW(None, false, w!("Local\\wallpick_apply_v1")) {
            Ok(h) => {
                let wait_t0 = Instant::now();
                let mut owned = false;
                loop {
                    if is_superseded(base_dir, my_ticket) {
                        let _ = CloseHandle(h);
                        log_info(&format!(
                            "apply skipped (superseded while queued, ticket={my_ticket})"
                        ));
                        return Ok(());
                    }
                    let wres = WaitForSingleObject(h, 100);
                    if wres == WAIT_OBJECT_0 || wres == WAIT_ABANDONED {
                        owned = true;
                        break;
                    }
                    cancel_active_transition();
                    if wait_t0.elapsed() > Duration::from_secs(6) {
                        break;
                    }
                }
                Some(MutexGuard { handle: h, owned })
            }
            Err(_) => None,
        }
    };

    if is_superseded(base_dir, my_ticket) {
        log_info(&format!(
            "apply skipped (superseded before start, ticket={my_ticket})"
        ));
        return Ok(());
    }

    let old_path = media::current_wallpaper_path(base_dir);

    let mut desktop_applied = false;
    let mut staged_path: Option<PathBuf> = None;
    if let Some(old) = old_path {
        match run_gpu_transition(base_dir, cfg, &old, target_path, my_ticket) {
            Ok((applied, staged)) => {
                desktop_applied = applied;
                staged_path = staged;
            }
            Err(e) => log_err(&format!("GPU transition failed (falling back): {e}")),
        }
    }

    if is_superseded(base_dir, my_ticket) {
        log_info(&format!("apply superseded after fx (ticket={my_ticket})"));
        return Ok(());
    }

    let final_staged = match staged_path {
        Some(p) => p,
        None => media::prepare_system_apply_path(base_dir, target_path)?,
    };

    if !desktop_applied {
        media::set_desktop_wallpaper(&final_staged)?;
        log_info(&format!("fallback SPI apply OK: {}", final_staged.display()));
    }

    media::save_current_wallpaper(base_dir, target_path);
    drop(_mutex_guard);

    let lock_copy = media::prepare_lockscreen_copy(base_dir, &final_staged);
    if let Ok(exe) = std::env::current_exe() {
        if let Err(e) = Command::new(exe).arg("--lockscreen").arg(&lock_copy).spawn() {
            log_err(&format!("failed to spawn --lockscreen: {e}"));
        }
    }

    Ok(())
}