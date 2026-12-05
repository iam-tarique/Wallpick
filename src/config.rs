use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

static APP_DIR: OnceLock<PathBuf> = OnceLock::new();

#[derive(Clone, Debug)]
pub struct Config {
    pub wallpaper_dir: PathBuf,
    pub card_width: u32,
    pub card_height: u32,
    pub card_gap: u32,
    pub duration_ms: u64,
    pub outline_color: Option<[f32; 3]>,
}

fn has_assets(dir: &Path) -> bool {
    dir.join("spread").exists() || dir.join("shaders").exists()
}

pub fn app_dir() -> &'static Path {
    APP_DIR
        .get_or_init(|| {
            if let Ok(exe) = std::env::current_exe() {
                if let Some(dir) = exe.parent() {
                    if has_assets(dir) {
                        return dir.to_path_buf();
                    }
                    // Dev mode: target/release/wallpick.exe -> workspace root
                    if let Some(ws) = dir.parent().and_then(|t| t.parent()) {
                        if has_assets(ws) {
                            return ws.to_path_buf();
                        }
                    }
                    return dir.to_path_buf();
                }
            }
            PathBuf::from(".")
        })
        .as_path()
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
        let upper_out = out.to_ascii_uppercase();
        if upper_out.contains(&token) {
            if let Ok(val) = std::env::var(key) {
                let mut res = String::with_capacity(out.len() + val.len());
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
    if t.len() != 6 || t.eq_ignore_ascii_case("auto") {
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

        let Ok(raw) = std::fs::read_to_string(base_dir.join("config.ini")) else {
            return cfg;
        };

        for line in raw.trim_start_matches('\u{feff}').lines() {
            let line = line.trim();
            if line.is_empty()
                || line.starts_with('#')
                || line.starts_with(';')
                || line.starts_with('[')
            {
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
                "outline_color" => cfg.outline_color = parse_hex_color(val),
                _ => {}
            }
        }
        cfg
    }

    pub fn transition_duration_ms(&self, is_outline: bool) -> u64 {
        if is_outline && self.duration_ms == 1800 {
            2000
        } else {
            self.duration_ms
        }
    }
}