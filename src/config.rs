use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug)]
pub struct Config {
    pub wallpaper_dir: PathBuf,
    pub card_width: u32,
    pub card_height: u32,
    pub card_gap: u32,
    pub duration_ms: u64,
    pub outline_color: Option<[f32; 3]>,
}

pub fn app_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("shaders").exists() {
                return dir.to_path_buf();
            }
            // Dev mode: target/release/wallpick.exe -> workspace root
            if let Some(target_dir) = dir.parent() {
                if let Some(ws) = target_dir.parent() {
                    if ws.join("shaders").exists() {
                        return ws.to_path_buf();
                    }
                }
            }
            return dir.to_path_buf();
        }
    }
    PathBuf::from(".")
}

pub fn log_line(level: &str, msg: &str) {
    let path = app_dir().join("wallpick.log");
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > 256 * 1024 {
            let _ = std::fs::write(&path, b"");
        }
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{secs}] [{level}] {msg}");
    }
}

pub fn log_info(msg: &str) {
    log_line("INFO", msg);
}

pub fn log_err(msg: &str) {
    log_line("ERROR", msg);
}

fn default_wallpaper_dir() -> PathBuf {
    let home = std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join("Pictures").join("Wallpapers")
}

fn expand_env(raw: &str) -> String {
    let mut out = raw.to_string();
    for key in ["USERPROFILE", "HOMEPATH", "LOCALAPPDATA", "APPDATA"] {
        let token = format!("%{key}%");
        if out.to_ascii_uppercase().contains(&token) {
            if let Ok(val) = std::env::var(key) {
                let mut res = String::with_capacity(out.len() + val.len());
                let upper_out = out.to_ascii_uppercase();
                let mut i = 0;
                while let Some(pos) = upper_out[i..].find(&token) {
                    res.push_str(&out[i..i + pos]);
                    res.push_str(&val);
                    i += pos + token.len();
                }
                res.push_str(&out[i..]);
                out = res;
            }
        }
    }
    out
}

fn parse_hex_color(s: &str) -> Option<[f32; 3]> {
    let t = s.trim().trim_start_matches('#');
    if t.is_empty() || t.eq_ignore_ascii_case("auto") {
        return None;
    }
    if t.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&t[0..2], 16).ok()?;
    let g = u8::from_str_radix(&t[2..4], 16).ok()?;
    let b = u8::from_str_radix(&t[4..6], 16).ok()?;
    Some([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0])
}

impl Config {
    pub fn load(base_dir: &Path) -> Self {
        let mut cfg = Self {
            wallpaper_dir: default_wallpaper_dir(),
            card_width: 440,
            card_height: 248,
            card_gap: 26,
            duration_ms: 1800,
            outline_color: None,
        };

        let ini_path = base_dir.join("config.ini");
        let Ok(raw) = std::fs::read_to_string(&ini_path) else {
            return cfg;
        };

        // Strip UTF-8 BOM from Notepad edits
        let text = raw.trim_start_matches('\u{feff}');
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') || line.starts_with('[') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().trim_matches('"');
            match key.as_str() {
                "wallpaper_dir" => {
                    if !val.is_empty() && !val.contains("CHANGE_ME") && !val.contains("YOUR_NAME") {
                        let raw_p = PathBuf::from(expand_env(val));
                        let p = if raw_p.is_absolute() {
                            raw_p
                        } else {
                            base_dir.join(raw_p)
                        };
                        if p.is_dir() {
                            cfg.wallpaper_dir = p;
                        }
                    }
                }
                "card_width" => {
                    if let Ok(n) = val.parse::<u32>() {
                        cfg.card_width = n.clamp(160, 960);
                    }
                }
                "card_height" => {
                    if let Ok(n) = val.parse::<u32>() {
                        cfg.card_height = n.clamp(90, 540);
                    }
                }
                "card_gap" => {
                    if let Ok(n) = val.parse::<u32>() {
                        cfg.card_gap = n.clamp(4, 120);
                    }
                }
                "duration_ms" => {
                    if let Ok(n) = val.parse::<u64>() {
                        cfg.duration_ms = n.clamp(300, 6000);
                    }
                }
                "outline_color" => {
                    cfg.outline_color = parse_hex_color(val);
                }
                _ => {}
            }
        }
        cfg
    }

    pub fn transition_duration_ms(&self, is_outline: bool) -> u64 {
        // 1:1 pocket-dots defaults: 1800ms contagion, 2000ms outline
        if is_outline && self.duration_ms == 1800 {
            2000
        } else {
            self.duration_ms
        }
    }
}