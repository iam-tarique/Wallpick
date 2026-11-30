use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use windows::core::{s, w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::config::{log_err, log_info, Config};
use crate::d3d;
use crate::hotkey::{DAEMON_CLASS, HOTKEY_ID, WM_TOGGLE_PICKER};
use crate::media::{self, DecodedThumb};

pub const CAROUSEL_CLASS: PCWSTR = w!("WallpickCarouselWnd");

pub struct PickerCache {
    pub thumbs: Vec<DecodedThumb>,
    pub vs_bytes: Vec<u8>,
    pub ps_bytes: Vec<u8>,
}

impl PickerCache {
    pub fn new(base_dir: &Path, wall_dir: &Path) -> Result<Self, String> {
        let shader_src = std::fs::read_to_string(base_dir.join("shaders").join("carousel.hlsl"))
            .map_err(|e| format!("read shaders/carousel.hlsl: {e}"))?;
        let (vs_bytes, ps_bytes) = unsafe {
            let vs = d3d::compile_shader(&shader_src, s!("VSMain"), s!("vs_5_0"))?;
            let ps = d3d::compile_shader(&shader_src, s!("PSMain"), s!("ps_5_0"))?;
            (vs, ps)
        };
        let mut thumbs = Vec::new();
        media::refresh_decoded_thumbs(base_dir, wall_dir, &mut thumbs);
        Ok(Self {
            thumbs,
            vs_bytes,
            ps_bytes,
        })
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CardUniforms {
    rect: [f32; 4],   // x, y, w, h (px)
    screen: [f32; 4], // screen_w, screen_h, corner_radius, shadow_pad
    style: [f32; 4],  // focus (0..1), fade_alpha, hover, unused
    border: [f32; 4], // r, g, b, strength
}

struct CardItem {
    path: PathBuf,
    name_lower: String,
    srv: ID3D11ShaderResourceView,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Opening,
    Open,
    Closing,
}

struct PickerState {
    items: Vec<CardItem>,
    filtered: Vec<usize>,
    search: String,
    selected: usize,
    scroll_pos: f32,
    hovered_slot: Option<usize>,
    phase: Phase,
    phase_start: Instant,
    chosen: Option<PathBuf>,
    win_w: f32,
    win_h: f32,
    card_w: f32,
    card_h: f32,
    card_gap: f32,
    focus_lift: f32,
    should_exit: bool,
    dirty: bool,
}

impl PickerState {
    fn rebuild_filter(&mut self, prefer_path: Option<&Path>) {
        let q = self.search.to_ascii_lowercase();
        self.filtered.clear();
        for (i, item) in self.items.iter().enumerate() {
            if q.is_empty() || item.name_lower.contains(&q) {
                self.filtered.push(i);
            }
        }
        self.dirty = true;
        if let Some(pref) = prefer_path {
            if let Some(pos) = self
                .filtered
                .iter()
                .position(|&idx| self.items[idx].path == pref)
            {
                self.selected = pos;
                self.scroll_pos = pos as f32;
                return;
            }
        }
        self.selected = 0;
        self.scroll_pos = 0.0;
    }

    fn move_sel(&mut self, delta: isize) {
        if self.filtered.is_empty() {
            return;
        }
        let max = (self.filtered.len() - 1) as isize;
        let next = (self.selected as isize + delta).clamp(0, max) as usize;
        if next != self.selected {
            self.selected = next;
            self.dirty = true;
        }
    }

    fn begin_close(&mut self, chosen: Option<PathBuf>) {
        if self.phase != Phase::Closing {
            self.chosen = chosen;
            self.phase = Phase::Closing;
            self.phase_start = Instant::now();
            self.dirty = true;
        }
    }

    fn reopen_from_closing(&mut self) {
        if self.phase == Phase::Closing && self.chosen.is_none() {
            let p_close = (Instant::now() - self.phase_start).as_secs_f32() / 0.110;
            let cur_fade = (1.0 - ease_in_cubic(p_close)).clamp(0.0, 1.0);
            self.phase = Phase::Opening;
            self.phase_start = Instant::now() - Duration::from_secs_f32(cur_fade * 0.210);
            self.dirty = true;
        }
    }

    fn card_rect(&self, slot: usize, pop_scale: f32) -> (f32, f32, f32, f32, f32) {
        let d = slot as f32 - self.scroll_pos;
        let ad = d.abs();
        let focus = (1.0 - ad).clamp(0.0, 1.0);
        let scale = (0.76 + 0.24 * (1.0 - (ad * 0.85).min(1.0))) * pop_scale;
        let stride = self.card_w * 0.88 + self.card_gap;
        let cx = self.win_w * 0.5 + d * stride;
        let cy = self.win_h * 0.5 - focus * self.focus_lift;
        let w = self.card_w * scale;
        let h = self.card_h * scale;
        (cx - w * 0.5, cy - h * 0.5, w, h, focus)
    }

    fn hit_test(&self, mx: f32, my: f32) -> Option<usize> {
        if self.filtered.is_empty() {
            return None;
        }
        let mut slots: Vec<usize> = (0..self.filtered.len()).collect();
        slots.sort_by(|&a, &b| {
            let da = (a as f32 - self.scroll_pos).abs();
            let db = (b as f32 - self.scroll_pos).abs();
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        });
        for slot in slots {
            let (x, y, w, h, _) = self.card_rect(slot, 1.0);
            if mx >= x && mx <= x + w && my >= y && my <= y + h {
                return Some(slot);
            }
        }
        None
    }
}

unsafe extern "system" fn carousel_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PickerState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;

    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_CLOSE | WM_DISPLAYCHANGE => {
            st.begin_close(None);
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            let active = (wparam.0 & 0xFFFF) as u32;
            if active == WA_INACTIVE
                && (st.phase == Phase::Open || st.phase_start.elapsed().as_millis() > 150)
            {
                st.begin_close(None);
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = VIRTUAL_KEY(wparam.0 as u16);
            match vk {
                VK_LEFT | VK_UP => st.move_sel(-1),
                VK_RIGHT | VK_DOWN => st.move_sel(1),
                VK_HOME => {
                    if st.selected != 0 {
                        st.selected = 0;
                        st.dirty = true;
                    }
                }
                VK_END => {
                    if !st.filtered.is_empty() {
                        let last = st.filtered.len() - 1;
                        if st.selected != last {
                            st.selected = last;
                            st.dirty = true;
                        }
                    }
                }
                VK_RETURN => {
                    if let Some(&idx) = st.filtered.get(st.selected) {
                        let p = st.items[idx].path.clone();
                        st.begin_close(Some(p));
                    }
                }
                VK_ESCAPE => {
                    if !st.search.is_empty() {
                        let cur_path = st
                            .filtered
                            .get(st.selected)
                            .map(|&i| st.items[i].path.clone());
                        st.search.clear();
                        st.rebuild_filter(cur_path.as_deref());
                    } else {
                        st.begin_close(None);
                    }
                }
                VK_BACK => {
                    if !st.search.is_empty() {
                        let cur_path = st
                            .filtered
                            .get(st.selected)
                            .map(|&i| st.items[i].path.clone());
                        st.search.pop();
                        if st.search.is_empty() {
                            st.rebuild_filter(cur_path.as_deref());
                        } else {
                            st.rebuild_filter(None);
                        }
                    }
                }
                _ => {}
            }
            return LRESULT(0);
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wparam.0 as u32) {
                if !ch.is_control() {
                    // Only accept character if at least 1 wallpaper matches (prevents blank invisible state)
                    let mut candidate = st.search.to_ascii_lowercase();
                    candidate.push(ch.to_ascii_lowercase());
                    if st.items.iter().any(|it| it.name_lower.contains(&candidate)) {
                        st.search.push(ch);
                        st.rebuild_filter(None);
                    }
                }
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as u16) as i16;
            if delta > 0 {
                st.move_sel(-1);
            } else if delta < 0 {
                st.move_sel(1);
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let mx = (lparam.0 & 0xFFFF) as u16 as i16 as f32;
            let my = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32;
            let hit = st.hit_test(mx, my);
            if hit != st.hovered_slot {
                st.hovered_slot = hit;
                st.dirty = true;
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let mx = (lparam.0 & 0xFFFF) as u16 as i16 as f32;
            let my = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32;
            match st.hit_test(mx, my) {
                Some(slot) => {
                    if slot == st.selected && (st.scroll_pos - slot as f32).abs() < 0.35 {
                        if let Some(&idx) = st.filtered.get(slot) {
                            let p = st.items[idx].path.clone();
                            st.begin_close(Some(p));
                        }
                    } else {
                        st.selected = slot;
                        st.dirty = true;
                    }
                }
                None => st.begin_close(None),
            }
            return LRESULT(0);
        }
        WM_RBUTTONDOWN => {
            st.begin_close(None);
            return LRESULT(0);
        }
        _ => {}
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn ease_out_cubic(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(3)
}

fn ease_in_cubic(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * x
}

pub fn run_picker_with_cache(
    base_dir: &Path,
    cfg: &Config,
    cache: &mut PickerCache,
) -> Result<(), String> {
    let open_t0 = Instant::now();
    media::refresh_decoded_thumbs(base_dir, &cfg.wallpaper_dir, &mut cache.thumbs);
    if cache.thumbs.is_empty() {
        let msg = format!("no decodable wallpapers in {}", cfg.wallpaper_dir.display());
        log_err(&msg);
        return Err(msg);
    }

    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return Err("GetMonitorInfoW failed".into());
        }

        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        let dpi_scale = (dpi_x as f32 / 96.0).clamp(0.75, 3.0);

        let work_w = (mi.rcWork.right - mi.rcWork.left).max(320);
        let work_h = (mi.rcWork.bottom - mi.rcWork.top).max(240);

        let mut card_w = (cfg.card_width as f32) * dpi_scale;
        let mut card_h = (cfg.card_height as f32) * dpi_scale;
        let max_card_w = (work_w as f32) * 0.72;
        let max_card_h = (work_h as f32) * 0.60;
        let fit_ratio = (max_card_w / card_w).min(max_card_h / card_h).min(1.0);
        card_w *= fit_ratio;
        card_h *= fit_ratio;
        let ui_scale = dpi_scale * fit_ratio;
        let card_gap = (cfg.card_gap as f32) * ui_scale;
        let corner_radius = (14.0 * ui_scale).clamp(6.0, 28.0);
        let shadow_pad = (40.0 * ui_scale).clamp(20.0, 80.0);
        let focus_lift = 10.0 * ui_scale;

        let margin_y = (40.0 * dpi_scale).round() as i32;
        let band_h = ((card_h + 200.0 * ui_scale).round() as i32)
            .min((work_h - margin_y).max(240))
            .max(240);
        let win_x = mi.rcWork.left;
        let win_y = mi.rcWork.top + (work_h - band_h) / 2;

        let hinst = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(carousel_wnd_proc),
            hInstance: HINSTANCE(hinst.0),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CAROUSEL_CLASS,
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            CAROUSEL_CLASS,
            w!("wallpick"),
            WS_POPUP,
            win_x,
            win_y,
            work_w,
            band_h,
            None,
            None,
            HINSTANCE(hinst.0),
            None,
        )
        .map_err(|e| format!("CreateWindowExW(carousel): {e}"))?;

        struct CarouselHwndGuard(HWND);
        impl Drop for CarouselHwndGuard {
            fn drop(&mut self) {
                unsafe {
                    SetWindowLongPtrW(self.0, GWLP_USERDATA, 0);
                    let _ = DestroyWindow(self.0);
                }
            }
        }
        let _hwnd_guard = CarouselHwndGuard(hwnd);

        let core = d3d::create_device()?;

        let mut items = Vec::with_capacity(cache.thumbs.len());
        for th in &cache.thumbs {
            match d3d::create_texture_srv(&core.device, th.width, th.height, &th.rgba) {
                Ok(srv) => items.push(CardItem {
                    path: th.path.clone(),
                    name_lower: th.name_lower.clone(),
                    srv,
                }),
                Err(e) => log_err(&format!("carousel tex skip {}: {e}", th.path.display())),
            }
        }
        if items.is_empty() {
            return Err("no GPU textures created".into());
        }

        let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: work_w as u32,
            Height: band_h as u32,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: BOOL(0),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };
        let swap_chain = core
            .factory
            .CreateSwapChainForComposition(&core.device, &sc_desc, None)
            .map_err(|e| format!("CreateSwapChainForComposition: {e}"))?;

        let dcomp: IDCompositionDevice = DCompositionCreateDevice(&core.dxgi_dev)
            .map_err(|e| format!("DCompositionCreateDevice: {e}"))?;
        let target = dcomp
            .CreateTargetForHwnd(hwnd, true)
            .map_err(|e| format!("CreateTargetForHwnd: {e}"))?;
        let visual = dcomp
            .CreateVisual()
            .map_err(|e| format!("CreateVisual: {e}"))?;
        let effect = dcomp
            .CreateEffectGroup()
            .map_err(|e| format!("CreateEffectGroup: {e}"))?;
        effect
            .SetOpacity2(0.0)
            .map_err(|e| format!("SetOpacity2: {e}"))?;
        visual
            .SetEffect(&effect)
            .map_err(|e| format!("SetEffect: {e}"))?;
        visual
            .SetContent(&swap_chain)
            .map_err(|e| format!("SetContent: {e}"))?;
        target
            .SetRoot(&visual)
            .map_err(|e| format!("SetRoot: {e}"))?;
        dcomp.Commit().map_err(|e| format!("Commit: {e}"))?;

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
            .CreateVertexShader(&cache.vs_bytes, None, Some(&mut vs))
            .map_err(|e| format!("CreateVS: {e}"))?;
        core.device
            .CreatePixelShader(&cache.ps_bytes, None, Some(&mut ps))
            .map_err(|e| format!("CreatePS: {e}"))?;
        let vs = vs.unwrap();
        let ps = ps.unwrap();

        let cb = d3d::create_constant_buffer::<CardUniforms>(&core.device)?;
        let rs = d3d::create_cull_none_rasterizer(&core.device)?;
        let bs = d3d::create_premultiplied_blend(&core.device)?;
        let samp = d3d::create_sampler(&core.device, D3D11_FILTER_MIN_MAG_MIP_LINEAR)?;

        let cur_wp = media::current_wallpaper_path(base_dir);
        let mut state = Box::new(PickerState {
            items,
            filtered: Vec::new(),
            search: String::new(),
            selected: 0,
            scroll_pos: 0.0,
            hovered_slot: None,
            phase: Phase::Opening,
            phase_start: Instant::now(),
            chosen: None,
            win_w: work_w as f32,
            win_h: band_h as f32,
            card_w,
            card_h,
            card_gap,
            focus_lift,
            should_exit: false,
            dirty: true,
        });
        state.rebuild_filter(cur_wp.as_deref());

        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            (&mut *state as *mut PickerState) as isize,
        );
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(hwnd);

        log_info(&format!(
            "carousel opened in {} ms ({} items, dpi={}x)",
            open_t0.elapsed().as_millis(),
            state.items.len(),
            dpi_scale
        ));

        let vp = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: work_w as f32,
            Height: band_h as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };

        let mut last_tick = Instant::now();
        let mut last_opacity = -1.0f32;
        let mut launched = false;
        let cull_pad = shadow_pad + 10.0;

        loop {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if (msg.message == WM_HOTKEY && msg.wParam.0 as i32 == HOTKEY_ID)
                    || msg.message == WM_TOGGLE_PICKER
                {
                    if state.phase == Phase::Closing {
                        state.reopen_from_closing();
                        launched = false;
                        let _ = SetForegroundWindow(hwnd);
                        let _ = SetFocus(hwnd);
                    } else {
                        state.begin_close(None);
                    }
                    continue;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            let now = Instant::now();
            let dt = (now - last_tick).as_secs_f32().min(0.05);
            last_tick = now;

            let target_pos = state.selected as f32;
            let scrolling = (target_pos - state.scroll_pos).abs() >= 0.001;
            if scrolling {
                let k = 1.0 - (-16.0 * dt).exp();
                state.scroll_pos += (target_pos - state.scroll_pos) * k;
                if (target_pos - state.scroll_pos).abs() < 0.001 {
                    state.scroll_pos = target_pos;
                }
                state.dirty = true;
            }

            if state.phase == Phase::Closing && !launched {
                if let Some(ref chosen) = state.chosen {
                    if let Ok(exe) = std::env::current_exe() {
                        if let Err(e) = Command::new(exe).arg("--apply").arg(chosen).spawn() {
                            log_err(&format!("failed to spawn --apply: {e}"));
                        } else {
                            log_info(&format!("carousel confirmed: {}", chosen.display()));
                        }
                    }
                    launched = true;
                }
            }

            let (fade, pop_scale) = match state.phase {
                Phase::Opening => {
                    let p = (now - state.phase_start).as_secs_f32() / 0.210;
                    state.dirty = true;
                    if p >= 1.0 {
                        state.phase = Phase::Open;
                        (1.0, 1.0)
                    } else {
                        let e = ease_out_cubic(p);
                        (e, 0.92 + 0.08 * e)
                    }
                }
                Phase::Open => (1.0, 1.0),
                Phase::Closing => {
                    let p = (now - state.phase_start).as_secs_f32() / 0.110;
                    state.dirty = true;
                    if p >= 1.0 {
                        state.should_exit = true;
                        (0.0, 0.94)
                    } else {
                        let e = 1.0 - ease_in_cubic(p);
                        (e, 0.94 + 0.06 * e)
                    }
                }
            };

            if (fade - last_opacity).abs() > 1e-4 {
                let _ = effect.SetOpacity2(fade);
                let _ = dcomp.Commit();
                last_opacity = fade;
            }

            if state.should_exit {
                break;
            }

            if state.dirty {
                state.dirty = false;

                core.ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
                core.ctx.ClearRenderTargetView(&rtv, &[0.0, 0.0, 0.0, 0.0]);
                core.ctx.RSSetViewports(Some(&[vp]));
                core.ctx.RSSetState(&rs);
                core.ctx.OMSetBlendState(&bs, None, 0xFFFF_FFFF);
                core.ctx.VSSetShader(&vs, None);
                core.ctx.PSSetShader(&ps, None);
                core.ctx.PSSetSamplers(0, Some(&[Some(samp.clone())]));
                core.ctx
                    .IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);

                let mut order: Vec<usize> = (0..state.filtered.len()).collect();
                order.sort_by(|&a, &b| {
                    let da = (a as f32 - state.scroll_pos).abs();
                    let db = (b as f32 - state.scroll_pos).abs();
                    db.partial_cmp(&da).unwrap_or(std::cmp::Ordering::Equal)
                });

                for slot in order {
                    let (x, y, w, h, focus) = state.card_rect(slot, pop_scale);
                    if x + w + cull_pad < 0.0 || x - cull_pad > state.win_w {
                        continue;
                    }
                    let item = &state.items[state.filtered[slot]];
                    let hover = if state.hovered_slot == Some(slot) { 1.0 } else { 0.0 };
                    let uniforms = CardUniforms {
                        rect: [x, y, w, h],
                        screen: [state.win_w, state.win_h, corner_radius, shadow_pad],
                        style: [focus, fade, hover, 0.0],
                        border: [
                            1.0,
                            1.0,
                            1.0,
                            if hover > 0.5 && focus < 0.5 { 0.45 } else { 1.0 },
                        ],
                    };
                    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                    if core
                        .ctx
                        .Map(&cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))
                        .is_ok()
                    {
                        std::ptr::copy_nonoverlapping(
                            &uniforms,
                            mapped.pData as *mut CardUniforms,
                            1,
                        );
                        core.ctx.Unmap(&cb, 0);
                    }
                    core.ctx.VSSetConstantBuffers(0, Some(&[Some(cb.clone())]));
                    core.ctx.PSSetConstantBuffers(0, Some(&[Some(cb.clone())]));
                    core.ctx
                        .PSSetShaderResources(0, Some(&[Some(item.srv.clone())]));
                    core.ctx.Draw(4, 0);
                }

                let hr = swap_chain.Present(1, DXGI_PRESENT(0));
                if d3d::is_device_lost(hr) {
                    log_err(&format!("carousel GPU device lost/reset: {hr:?}"));
                    break;
                }
                if d3d::is_occluded(hr) {
                    std::thread::sleep(Duration::from_millis(16));
                }
            } else if state.phase == Phase::Open && !scrolling {
                // Zero CPU/GPU spin when carousel is open and stationary
                let _ = WaitMessage();
                last_tick = Instant::now();
            }
        }

        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);

        let _ = visual.SetContent(None::<&windows::core::IUnknown>);
        let _ = target.SetRoot(
            None::<&windows::Win32::Graphics::DirectComposition::IDCompositionVisual>,
        );
        let _ = dcomp.Commit();
        let _ = dcomp.WaitForCommitCompletion();
        core.ctx.ClearState();
        core.ctx.Flush();
        drop(state);
        drop(rtv);
        drop(backbuf);
        drop(effect);
        drop(visual);
        drop(target);
        drop(dcomp);
        drop(swap_chain);
        drop(cb);
        drop(rs);
        drop(bs);
        drop(samp);
        drop(vs);
        drop(ps);
        drop(core);
    }

    Ok(())
}

/// Standalone `wallpick.exe` invocation: delegates to resident daemon if running, otherwise opens directly.
pub fn run_picker_standalone(base_dir: &Path, cfg: &Config) -> Result<(), String> {
    unsafe {
        if let Ok(daemon) = FindWindowExW(HWND_MESSAGE, HWND::default(), DAEMON_CLASS, PCWSTR::null())
        {
            if !daemon.0.is_null() {
                let _ = PostMessageW(daemon, WM_TOGGLE_PICKER, WPARAM(0), LPARAM(0));
                return Ok(());
            }
        }
        if let Ok(existing) = FindWindowW(CAROUSEL_CLASS, PCWSTR::null()) {
            if !existing.0.is_null() {
                let _ = PostMessageW(existing, WM_CLOSE, WPARAM(0), LPARAM(0));
                return Ok(());
            }
        }
    }

    let mut cache = PickerCache::new(base_dir, &cfg.wallpaper_dir)?;
    run_picker_with_cache(base_dir, cfg, &mut cache)
}