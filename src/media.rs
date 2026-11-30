use std::collections::HashSet;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use windows::core::{IUnknown, Interface, HSTRING, PCWSTR};
use windows::Storage::{IStorageFile, StorageFile};
use windows::System::UserProfile::LockScreen;
use windows::Win32::Foundation::RECT;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};
use windows::Win32::UI::Shell::{
    DesktopWallpaper, IDesktopWallpaper, DWPOS_CENTER, DWPOS_FILL, DWPOS_FIT, DWPOS_SPAN,
    DWPOS_STRETCH, DWPOS_TILE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_GETDESKWALLPAPER,
    SPI_SETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

use crate::config::{log_err, log_info};

const THUMB_W: u32 = 480;
const THUMB_H: u32 = 270;
const MAX_GPU_TEX_DIM: u32 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallpaperFit {
    Fill,
    Fit,
    Stretch,
    Center,
    Tile,
    Span,
}

#[derive(Clone, Copy, Debug)]
pub struct WallpaperStyle {
    pub fit: WallpaperFit,
    pub bg_rgb: [f32; 3],
}

impl Default for WallpaperStyle {
    fn default() -> Self {
        Self {
            fit: WallpaperFit::Fill,
            bg_rgb: [0.0, 0.0, 0.0],
        }
    }
}

pub struct DecodedThumb {
    pub path: PathBuf,
    pub name_lower: String,
    pub mtime: Option<SystemTime>,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub fn get_desktop_wallpaper_style() -> WallpaperStyle {
    let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
    let res = unsafe {
        let wp: Result<IDesktopWallpaper, _> =
            CoCreateInstance(&DesktopWallpaper, Option::<&IUnknown>::None, CLSCTX_ALL);
        wp.map(|w| {
            let fit = match w.GetPosition() {
                Ok(p) if p == DWPOS_FIT => WallpaperFit::Fit,
                Ok(p) if p == DWPOS_STRETCH => WallpaperFit::Stretch,
                Ok(p) if p == DWPOS_CENTER => WallpaperFit::Center,
                Ok(p) if p == DWPOS_TILE => WallpaperFit::Tile,
                Ok(p) if p == DWPOS_SPAN => WallpaperFit::Span,
                Ok(p) if p == DWPOS_FILL => WallpaperFit::Fill,
                _ => WallpaperFit::Fill,
            };
            let bg_rgb = match w.GetBackgroundColor() {
                Ok(c) => {
                    let v = c.0;
                    [
                        (v & 0xFF) as f32 / 255.0,
                        ((v >> 8) & 0xFF) as f32 / 255.0,
                        ((v >> 16) & 0xFF) as f32 / 255.0,
                    ]
                }
                Err(_) => [0.0, 0.0, 0.0],
            };
            WallpaperStyle { fit, bg_rgb }
        })
    };
    if com_ok {
        unsafe {
            CoUninitialize();
        }
    }
    res.unwrap_or_default()
}

pub fn get_monitor_wallpapers() -> Vec<(RECT, PathBuf)> {
    let mut out = Vec::new();
    let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
    unsafe {
        let wp: Result<IDesktopWallpaper, _> =
            CoCreateInstance(&DesktopWallpaper, Option::<&IUnknown>::None, CLSCTX_ALL);
        if let Ok(w) = wp {
            if let Ok(count) = w.GetMonitorDevicePathCount() {
                for idx in 0..count {
                    let Ok(id_pw) = w.GetMonitorDevicePathAt(idx) else {
                        continue;
                    };
                    if !id_pw.0.is_null() {
                        let id_pcw = PCWSTR(id_pw.0);
                        if let Ok(rect) = w.GetMonitorRECT(id_pcw) {
                            if let Ok(wp_pw) = w.GetWallpaper(id_pcw) {
                                if !wp_pw.0.is_null() {
                                    if let Ok(s) = wp_pw.to_string() {
                                        let trimmed = s.trim();
                                        if !trimmed.is_empty() {
                                            let p = PathBuf::from(trimmed);
                                            if p.is_file() && !is_staged_wallpaper_name(&p) {
                                                out.push((rect, p));
                                            }
                                        }
                                    }
                                    CoTaskMemFree(Some(wp_pw.0 as *const c_void));
                                }
                            }
                        }
                        CoTaskMemFree(Some(id_pw.0 as *const c_void));
                    }
                }
            }
        }
    }
    if com_ok {
        unsafe {
            CoUninitialize();
        }
    }
    out
}

pub fn is_candidate_image(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "jpg" | "jpeg" | "png" | "webp" | "bmp" | "gif"
    )
}

pub fn list_wallpapers(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_candidate_image(p))
        .collect();
    files.sort_by(|a, b| {
        let sa = a.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        let sb = b.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        sa.cmp(&sb)
    });
    files
}

fn decode_oriented_image(path: &Path) -> Result<DynamicImage, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("stat {}: {e}", path.display()))?;
    if meta.len() == 0 {
        return Err(format!("empty image file: {}", path.display()));
    }

    let mut decoder = ImageReader::open(path)
        .map_err(|e| format!("open {}: {e}", path.display()))?
        .with_guessed_format()
        .map_err(|e| format!("guess format {}: {e}", path.display()))?
        .into_decoder()
        .map_err(|e| format!("decoder {}: {e}", path.display()))?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder)
        .map_err(|e| format!("decode {}: {e}", path.display()))?;
    img.apply_orientation(orientation);

    if img.width() == 0 || img.height() == 0 {
        return Err(format!("zero-dimension image: {}", path.display()));
    }
    Ok(img)
}

pub fn load_rgba_with_orig_size(path: &Path) -> Result<(u32, u32, u32, u32, Vec<u8>), String> {
    let mut img = decode_oriented_image(path)?;
    let (orig_w, orig_h) = (img.width(), img.height());
    if MAX_GPU_TEX_DIM > 0 && (orig_w > MAX_GPU_TEX_DIM || orig_h > MAX_GPU_TEX_DIM) {
        img = img.resize(MAX_GPU_TEX_DIM, MAX_GPU_TEX_DIM, FilterType::Triangle);
    }
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return Err(format!("invalid decoded dimensions: {}", path.display()));
    }
    Ok((w, h, orig_w, orig_h, rgba.into_raw()))
}

pub fn load_rgba(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let (w, h, _, _, rgba) = load_rgba_with_orig_size(path)?;
    Ok((w, h, rgba))
}

pub fn thumb_path_for(thumbs_dir: &Path, src: &Path) -> PathBuf {
    let name = src.file_name().unwrap_or_default().to_string_lossy();
    thumbs_dir.join(format!("{name}.jpg"))
}

pub fn ensure_thumbnail(thumbs_dir: &Path, src: &Path) -> Result<PathBuf, String> {
    let _ = std::fs::create_dir_all(thumbs_dir);
    let dst = thumb_path_for(thumbs_dir, src);

    if let (Ok(sm), Ok(dm)) = (std::fs::metadata(src), std::fs::metadata(&dst)) {
        if sm.len() == 0 {
            return Err(format!("empty source image: {}", src.display()));
        }
        if dm.len() > 0 {
            if let (Ok(st), Ok(dt)) = (sm.modified(), dm.modified()) {
                if dt >= st {
                    return Ok(dst);
                }
            }
        }
    }

    let img = decode_oriented_image(src)?;
    let resized = img.resize_to_fill(THUMB_W, THUMB_H, FilterType::Triangle).to_rgb8();
    let tmp = thumbs_dir.join(format!(
        "{}.{}.tmp.jpg",
        src.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    resized
        .save_with_format(&tmp, ImageFormat::Jpeg)
        .map_err(|e| format!("thumb save {}: {e}", tmp.display()))?;
    let _ = std::fs::rename(&tmp, &dst).or_else(|_| {
        let _ = std::fs::remove_file(&dst);
        std::fs::rename(&tmp, &dst)
    });
    Ok(dst)
}

/// Decodes missing/changed thumbnails in parallel across CPU cores while reusing cached entries.
pub fn refresh_decoded_thumbs(
    base_dir: &Path,
    wall_dir: &Path,
    cache: &mut Vec<DecodedThumb>,
) {
    let thumbs_dir = base_dir.join("thumbs");
    let _ = std::fs::create_dir_all(&thumbs_dir);
    let files = list_wallpapers(wall_dir);

    let mut old_map = std::collections::HashMap::with_capacity(cache.len());
    for item in cache.drain(..) {
        old_map.insert(item.path.clone(), item);
    }

    let mut slots: Vec<Option<DecodedThumb>> = (0..files.len()).map(|_| None).collect();
    let mut to_decode: Vec<(usize, PathBuf, Option<SystemTime>)> = Vec::new();

    for (idx, path) in files.iter().enumerate() {
        let mtime = std::fs::metadata(path).ok().and_then(|m| m.modified().ok());
        if let Some(existing) = old_map.remove(path) {
            if existing.mtime == mtime {
                slots[idx] = Some(existing);
                continue;
            }
        }
        to_decode.push((idx, path.clone(), mtime));
    }

    if !to_decode.is_empty() {
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .min(to_decode.len())
            .max(1);
        let chunk_size = to_decode.len().div_ceil(threads);
        let decoded_all: Vec<(usize, Option<DecodedThumb>)> = std::thread::scope(|s| {
            let mut handles = Vec::new();
            for chunk in to_decode.chunks(chunk_size) {
                let td = &thumbs_dir;
                handles.push(s.spawn(move || {
                    let mut local = Vec::with_capacity(chunk.len());
                    for (idx, path, mtime) in chunk {
                        let res = ensure_thumbnail(td, path).and_then(|tp| load_rgba(&tp));
                        match res {
                            Ok((width, height, rgba)) => {
                                let name_lower = path
                                    .file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .to_ascii_lowercase();
                                local.push((
                                    *idx,
                                    Some(DecodedThumb {
                                        path: path.clone(),
                                        name_lower,
                                        mtime: *mtime,
                                        width,
                                        height,
                                        rgba,
                                    }),
                                ));
                            }
                            Err(e) => {
                                log_err(&format!("thumb skip {}: {e}", path.display()));
                                local.push((*idx, None));
                            }
                        }
                    }
                    local
                }));
            }
            let mut merged = Vec::with_capacity(to_decode.len());
            for h in handles {
                if let Ok(v) = h.join() {
                    merged.extend(v);
                }
            }
            merged
        });

        for (idx, item) in decoded_all {
            slots[idx] = item;
        }
    }

    cache.extend(slots.into_iter().flatten());
}

pub fn warm_thumbnails(base_dir: &Path, wall_dir: &Path) -> (usize, usize) {
    let thumbs_dir = base_dir.join("thumbs");
    let _ = std::fs::create_dir_all(&thumbs_dir);
    let files = list_wallpapers(wall_dir);
    let mut valid_thumbs = HashSet::new();
    for f in &files {
        let tp = thumb_path_for(&thumbs_dir, f);
        if let Some(name) = tp.file_name() {
            valid_thumbs.insert(name.to_os_string());
        }
    }

    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(files.len().max(1));
    let chunk_size = files.len().max(1).div_ceil(threads);
    let (ok, failed) = if files.is_empty() {
        (0, 0)
    } else {
        std::thread::scope(|s| {
            let mut handles = Vec::new();
            for chunk in files.chunks(chunk_size) {
                let td = &thumbs_dir;
                handles.push(s.spawn(move || {
                    let mut ok_c = 0usize;
                    let mut fail_c = 0usize;
                    for f in chunk {
                        match ensure_thumbnail(td, f) {
                            Ok(_) => ok_c += 1,
                            Err(e) => {
                                fail_c += 1;
                                log_err(&format!("warm-thumbs skipped {}: {e}", f.display()));
                            }
                        }
                    }
                    (ok_c, fail_c)
                }));
            }
            let (mut ok_t, mut fail_t) = (0usize, 0usize);
            for h in handles {
                if let Ok((o, f)) = h.join() {
                    ok_t += o;
                    fail_t += f;
                }
            }
            (ok_t, fail_t)
        })
    };

    if let Ok(rd) = std::fs::read_dir(&thumbs_dir) {
        for entry in rd.flatten() {
            let fname = entry.file_name();
            let s = fname.to_string_lossy();
            if s.starts_with("applied_wallpaper_") || s.starts_with("lockscreen_target") {
                continue;
            }
            if s.ends_with(".jpg") && !valid_thumbs.contains(&fname) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    log_info(&format!(
        "warm-thumbs complete: {ok} ready, {failed} skipped in {}",
        wall_dir.display()
    ));
    (ok, failed)
}

pub fn get_registry_wallpaper_path() -> Option<PathBuf> {
    let mut buf = [0u16; 1024];
    unsafe {
        if SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let s = String::from_utf16_lossy(&buf[..len]);
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(PathBuf::from(trimmed));
            }
        }
    }
    None
}

fn is_staged_wallpaper_name(path: &Path) -> bool {
    path.file_name()
        .map(|n| {
            let s = n.to_string_lossy().to_ascii_lowercase();
            s == "applied_wallpaper_a.bmp" || s == "applied_wallpaper_b.bmp"
        })
        .unwrap_or(false)
}

/// If the file is WebP/GIF or its extension mismatches real magic bytes, write a clean BMP
/// ping-ponging between applied_wallpaper_a.bmp and applied_wallpaper_b.bmp.
pub fn prepare_system_apply_path(base_dir: &Path, src: &Path) -> Result<PathBuf, String> {
    let meta = std::fs::metadata(src).map_err(|e| format!("stat {}: {e}", src.display()))?;
    if meta.len() == 0 {
        return Err(format!("empty wallpaper file: {}", src.display()));
    }

    let reader = ImageReader::open(src)
        .map_err(|e| format!("open {}: {e}", src.display()))?
        .with_guessed_format()
        .map_err(|e| format!("guess format {}: {e}", src.display()))?;
    let real_fmt = reader.format();
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let natively_safe = match real_fmt {
        Some(ImageFormat::Jpeg) => ext == "jpg" || ext == "jpeg",
        Some(ImageFormat::Png) => ext == "png",
        Some(ImageFormat::Bmp) => ext == "bmp",
        _ => false,
    };

    if natively_safe {
        return Ok(src.to_path_buf());
    }

    let img = decode_oriented_image(src)?.to_rgb8();
    let thumbs_dir = base_dir.join("thumbs");
    let _ = std::fs::create_dir_all(&thumbs_dir);

    let prev_reg = get_registry_wallpaper_path();
    let use_b = prev_reg
        .as_deref()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().eq_ignore_ascii_case("applied_wallpaper_a.bmp"))
        .unwrap_or(false);
    let staged = thumbs_dir.join(if use_b {
        "applied_wallpaper_b.bmp"
    } else {
        "applied_wallpaper_a.bmp"
    });

    img.save_with_format(&staged, ImageFormat::Bmp)
        .map_err(|e| format!("write staged bmp {}: {e}", staged.display()))?;
    log_info(&format!(
        "staged {} ({:?}) -> {}",
        src.display(),
        real_fmt,
        staged.display()
    ));
    Ok(staged)
}

/// Copies or converts the image to a uniquely named JPEG/PNG for async Lock Screen sync.
/// A fresh path on every switch prevents Windows' Lock Screen cache (OriginalFile_*)
/// from reusing stale images when a static filename is overwritten.
pub fn prepare_lockscreen_copy(base_dir: &Path, staged_path: &Path) -> PathBuf {
    let thumbs_dir = base_dir.join("thumbs");
    let _ = std::fs::create_dir_all(&thumbs_dir);

    let now = std::time::SystemTime::now();
    let ms = now
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let pid = std::process::id();

    if let Ok(entries) = std::fs::read_dir(&thumbs_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let s = name.to_string_lossy();
            if !s.starts_with("lockscreen_target") {
                continue;
            }
            let is_legacy = s.starts_with("lockscreen_target.");
            let is_old = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|m| now.duration_since(m).ok())
                .map(|age| age.as_secs() >= 5)
                .unwrap_or(true);
            if is_legacy || is_old {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    if let Ok(reader) = image::ImageReader::open(staged_path) {
        if let Ok(reader) = reader.with_guessed_format() {
            match reader.format() {
                Some(image::ImageFormat::Jpeg) => {
                    let dst = thumbs_dir.join(format!("lockscreen_target_{ms}_{pid}.jpg"));
                    if std::fs::copy(staged_path, &dst).is_ok() {
                        return dst;
                    }
                }
                Some(image::ImageFormat::Png) => {
                    let dst = thumbs_dir.join(format!("lockscreen_target_{ms}_{pid}.png"));
                    if std::fs::copy(staged_path, &dst).is_ok() {
                        return dst;
                    }
                }
                _ => {
                    if let Ok(img) = decode_oriented_image(staged_path) {
                        let dst = thumbs_dir.join(format!("lockscreen_target_{ms}_{pid}.jpg"));
                        if img.to_rgb8().save_with_format(&dst, image::ImageFormat::Jpeg).is_ok() {
                            return dst;
                        }
                    }
                }
            }
        }
    }

    let ext = staged_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("jpg");
    let dst = thumbs_dir.join(format!("lockscreen_target_{ms}_{pid}.{ext}"));
    if std::fs::copy(staged_path, &dst).is_ok() {
        dst
    } else {
        staged_path.to_path_buf()
    }
}

/// Resolves the true active desktop wallpaper (respecting external Windows Settings changes).
pub fn current_wallpaper_path(base_dir: &Path) -> Option<PathBuf> {
    let reg = get_registry_wallpaper_path();
    if let Some(ref rp) = reg {
        if rp.is_file() && !is_staged_wallpaper_name(rp) {
            return Some(rp.clone());
        }
    }

    let cur_txt = base_dir.join("current.txt");
    if let Ok(s) = std::fs::read_to_string(&cur_txt) {
        let p = PathBuf::from(s.trim().trim_start_matches('\u{feff}'));
        if p.is_file() {
            return Some(p);
        }
    }

    if let Some(rp) = reg {
        if rp.is_file() {
            return Some(rp);
        }
    }

    if let Ok(appdata) = std::env::var("APPDATA") {
        let tw = PathBuf::from(appdata).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
        if tw.is_file() {
            return Some(tw);
        }
    }
    None
}

pub fn save_current_wallpaper(base_dir: &Path, original_path: &Path) {
    let cur_txt = base_dir.join("current.txt");
    if let Err(e) = std::fs::write(&cur_txt, original_path.to_string_lossy().as_bytes()) {
        log_err(&format!("failed writing current.txt: {e}"));
    }
}

pub fn set_desktop_wallpaper(path: &Path) -> Result<(), String> {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let cleaned = abs.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    let mut wide: Vec<u16> = cleaned.encode_utf16().collect();
    wide.push(0);
    unsafe {
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            Some(wide.as_ptr() as *mut c_void),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
        .map_err(|e| format!("SPI_SETDESKWALLPAPER({cleaned}): {e}"))
    }
}

pub fn set_lock_screen(path: &Path) -> Result<(), String> {
    let mut temp_to_remove: Option<PathBuf> = None;
    let is_prepared = path
        .file_name()
        .map(|n| n.to_string_lossy().starts_with("lockscreen_target_"))
        .unwrap_or(false);

    let target_path = if is_prepared {
        path.to_path_buf()
    } else {
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let pid = std::process::id();
        let tmp_dir = std::env::temp_dir();
        let reader = image::ImageReader::open(path)
            .map_err(|e| format!("open lockscreen image {}: {e}", path.display()))?
            .with_guessed_format()
            .map_err(|e| format!("probe lockscreen format {}: {e}", path.display()))?;
        let staged = match reader.format() {
            Some(image::ImageFormat::Jpeg) => {
                let dst = tmp_dir.join(format!("wallpick_lockscreen_{ms}_{pid}.jpg"));
                std::fs::copy(path, &dst).map_err(|e| format!("copy lockscreen jpg: {e}"))?;
                dst
            }
            Some(image::ImageFormat::Png) => {
                let dst = tmp_dir.join(format!("wallpick_lockscreen_{ms}_{pid}.png"));
                std::fs::copy(path, &dst).map_err(|e| format!("copy lockscreen png: {e}"))?;
                dst
            }
            _ => {
                let img = decode_oriented_image(path)?;
                let dst = tmp_dir.join(format!("wallpick_lockscreen_{ms}_{pid}.jpg"));
                img.to_rgb8()
                    .save_with_format(&dst, image::ImageFormat::Jpeg)
                    .map_err(|e| format!("encode lockscreen jpg: {e}"))?;
                dst
            }
        };
        temp_to_remove = Some(staged.clone());
        staged
    };

    let abs = std::fs::canonicalize(&target_path).unwrap_or(target_path);
    let cleaned = abs.to_string_lossy().trim_start_matches(r"\\?\").to_string();

    let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
    let res = (|| -> Result<(), String> {
        let hpath = HSTRING::from(&cleaned);
        let file = StorageFile::GetFileFromPathAsync(&hpath)
            .map_err(|e| format!("GetFileFromPathAsync: {e}"))?
            .get()
            .map_err(|e| format!("GetFileFromPathAsync.get: {e}"))?;
        let ifile: IStorageFile = file
            .cast()
            .map_err(|e| format!("cast IStorageFile: {e}"))?;
        LockScreen::SetImageFileAsync(&ifile)
            .map_err(|e| format!("SetImageFileAsync: {e}"))?
            .get()
            .map_err(|e| {
                let code = e.code().0 as u32;
                if code == 0x8007_0005 {
                    format!("SetImageFileAsync denied by Windows policy/Spotlight ({e})")
                } else {
                    format!("SetImageFileAsync.get: {e}")
                }
            })?;
        Ok(())
    })();
    if com_ok {
        unsafe {
            CoUninitialize();
        }
    }
    if let Some(tmp) = temp_to_remove {
        let _ = std::fs::remove_file(tmp);
    }
    res
}

/// Matches Windows Explorer's TranscodedWallpaper downscale cap:
/// if min(w, h) exceeds the virtual screen's longest side, Windows scales
/// the image down proportionally so min(w, h) == max_cap before Center/Tile framing.
pub fn windows_transcoded_dims(iw: u32, ih: u32, max_cap: u32) -> (u32, u32) {
    let min_side = iw.min(ih);
    if max_cap > 0 && min_side > max_cap {
        let scale = max_cap as f32 / min_side as f32;
        let tw = ((iw as f32) * scale).floor().max(1.0) as u32;
        let th = ((ih as f32) * scale).floor().max(1.0) as u32;
        (tw, th)
    } else {
        (iw.max(1), ih.max(1))
    }
}

pub fn cover_crop(iw: u32, ih: u32, sw: u32, sh: u32) -> [f32; 4] {
    let (iw, ih, sw, sh) = (
        iw.max(1) as f32,
        ih.max(1) as f32,
        sw.max(1) as f32,
        sh.max(1) as f32,
    );
    let s = (sw / iw).max(sh / ih);
    let w = sw / (iw * s);
    let h = sh / (ih * s);
    [(1.0 - w) * 0.5, (1.0 - h) * 0.5, w, h]
}

pub fn fit_crop_at(
    iw: u32,
    ih: u32,
    mr_left: i32,
    mr_top: i32,
    sw: u32,
    sh: u32,
    fit: WallpaperFit,
) -> [f32; 4] {
    let (iw_f, ih_f, sw_f, sh_f) = (
        iw.max(1) as f32,
        ih.max(1) as f32,
        sw.max(1) as f32,
        sh.max(1) as f32,
    );
    match fit {
        WallpaperFit::Fill | WallpaperFit::Span => cover_crop(iw, ih, sw, sh),
        WallpaperFit::Stretch => [0.0, 0.0, 1.0, 1.0],
        WallpaperFit::Fit => {
            let s = (sw_f / iw_f).min(sh_f / ih_f);
            let w = sw_f / (iw_f * s);
            let h = sh_f / (ih_f * s);
            [(1.0 - w) * 0.5, (1.0 - h) * 0.5, w, h]
        }
        WallpaperFit::Center => {
            let w = sw_f / iw_f;
            let h = sh_f / ih_f;
            [(1.0 - w) * 0.5, (1.0 - h) * 0.5, w, h]
        }
        WallpaperFit::Tile => [
            mr_left as f32 / iw_f,
            mr_top as f32 / ih_f,
            sw_f / iw_f,
            sh_f / ih_f,
        ],
    }
}

fn rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = 0.5 * (max + min);
    let d = max - min;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
    let mut h = if (max - r).abs() < 1e-6 {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < 1e-6 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h /= 6.0;
    (h, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h * 6.0) % 2.0 - 1.0).abs());
    let m = l - c * 0.5;
    let (r, g, b) = match (h * 6.0) as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [
        (r + m).clamp(0.0, 1.0),
        (g + m).clamp(0.0, 1.0),
        (b + m).clamp(0.0, 1.0),
    ]
}

pub fn extract_ember_ink(
    w: u32,
    h: u32,
    rgba: &[u8],
    outline_override: Option<[f32; 3]>,
) -> ([f32; 4], [f32; 4]) {
    let needed = (w as usize)
        .checked_mul(h as usize)
        .and_then(|px| px.checked_mul(4))
        .unwrap_or(usize::MAX);
    if w == 0 || h == 0 || rgba.len() < needed {
        let ink = outline_override.unwrap_or([0.95, 0.95, 0.95]);
        return ([0.95, 0.55, 0.25, 1.0], [ink[0], ink[1], ink[2], 1.0]);
    }

    let step_x = (w / 96).max(1);
    let step_y = (h / 54).max(1);
    let mut best_chroma = -1.0f32;
    let mut best_hsl = (0.08f32, 0.8f32, 0.65f32);
    let mut best_luma = -1.0f32;
    let mut best_ink = [0.95f32, 0.95, 0.95];

    let mut y = 0;
    while y < h {
        let mut x = 0;
        while x < w {
            let idx = ((y * w + x) * 4) as usize;
            let r = rgba[idx] as f32 / 255.0;
            let g = rgba[idx + 1] as f32 / 255.0;
            let b = rgba[idx + 2] as f32 / 255.0;
            let (hh, ss, ll) = rgb_to_hsl(r, g, b);
            let chroma = ss * (1.0 - (2.0 * ll - 1.0).abs());
            if chroma > best_chroma {
                best_chroma = chroma;
                best_hsl = (hh, ss, ll);
            }
            let lum = 0.299 * r + 0.587 * g + 0.114 * b;
            if lum > best_luma {
                best_luma = lum;
                best_ink = [r, g, b];
            }
            x += step_x;
        }
        y += step_y;
    }

    let lifted = hsl_to_rgb(
        best_hsl.0,
        best_hsl.1.max(0.55),
        best_hsl.2.clamp(0.62, 0.82),
    );
    let ink_rgb = if let Some(ov) = outline_override {
        [
            best_ink[0] * 0.45 + ov[0] * 0.55,
            best_ink[1] * 0.45 + ov[1] * 0.55,
            best_ink[2] * 0.45 + ov[2] * 0.55,
        ]
    } else {
        best_ink
    };

    (
        [lifted[0], lifted[1], lifted[2], 1.0],
        [ink_rgb[0], ink_rgb[1], ink_rgb[2], 1.0],
    )
}