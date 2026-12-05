# Wallpick

![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078D4?logo=windows11&logoColor=white)
![Language](https://img.shields.io/badge/built%20with-Rust-orange?logo=rust)
![Graphics](https://img.shields.io/badge/Direct3D%2011-DirectComposition-512BD4)
![License](https://img.shields.io/badge/license-MIT-green)

**Native Windows 10/11 wallpaper carousel picker and GPU shader transition engine**, built in Rust with Direct3D 11 and DirectComposition.

Press `Ctrl + Alt + W`, pick a wallpaper, and watch it transition **inside Windows' desktop layer (`Progman`)**—behind open windows, desktop icons, and the taskbar, with zero flicker and no NVIDIA overlay triggers.

Both shader transitions (**Contagion** and **Outline**) are Windows ports of [`diegoMalagrida/pocket-dots`](https://github.com/diegoMalagrida/pocket-dots).

https://github.com/user-attachments/assets/336706be-4cb8-47d5-bb7f-6e385ffa5de5

## Contents

- [Features](#features)
- [Install](#install)
- [Controls](#controls)
- [Configuration](#configuration)
- [Outline Masks](#outline-masks)
- [CLI and Internals](#cli-and-internals)
- [Build from Source](#build-from-source)
- [Troubleshooting](#troubleshooting)
- [Uninstall](#uninstall)
- [Credits and License](#credits-and-license)

---

## Features

- **Lightweight DirectComposition overlay (`Ctrl + Alt + W`):** Rounded cards, drop shadows, **~1.6 MB idle daemon RAM**, and **0% idle CPU/GPU usage** (the picker launches on demand and releases GPU memory on close).
- **Real-time filename search:** Start typing immediately to filter wallpapers; `Backspace` edits, first `Esc` clears search, second `Esc` closes the picker.
- **Two precompiled HLSL transitions:**
  - **Contagion** (`1800 ms`, default): Organic 4 px pixel colonies with palette-derived glowing fronts.
  - **Outline** (`2000 ms`, automatic when a mask exists): Two-pen contour trace around the foreground subject, fill-in, and outward background dissolve.
- **Desktop + Lock Screen sync:** Updates the desktop immediately and syncs the Windows Lock Screen asynchronously. Supports JPG, PNG, WebP, BMP, and GIF (including mismatched file extensions).
- **Minimal footprint:** ~1.4 MB binary with shaders compiled in at build time, portable folder layout, zero registry edits, hot-reloaded `config.ini`.
- **Optional AI cutout generator:** `scripts/update-masks.ps1` runs `rembg` (`birefnet-general-lite`) in an isolated `uv` environment—no global Python install or `PATH` changes.

---

## Install

### Requirements

- **OS:** Windows 10 / 11 (x64)
- **Wallpapers:** A folder containing `.jpg`, `.jpeg`, `.png`, `.webp`, `.bmp`, or `.gif` files
- **Lock Screen sync (optional):** Set **Settings -> Personalization -> Lock screen -> Personalize your lock screen** to **Picture** (not Windows Spotlight)
- **Recommended fit mode:** Set **Settings -> Personalization -> Background -> Choose a fit** to **Fill** for optimal shader framing and transition consistency (single- and multi-monitor resolutions work automatically out of the box)

### Quickstart

1. Download **`wallpick-v1.0.3-win64.zip`** from [Releases](https://github.com/iam-tarique/Wallpick/releases/latest) (optional: verify against `SHA256SUMS.txt` with `Get-FileHash .\wallpick-v1.0.3-win64.zip -Algorithm SHA256`).
2. Extract the full archive to a permanent folder (e.g., `C:\Tools\wallpick`). Keep `wallpick.exe` and `spread\` together.
3. Run the one-time setup script from that directory:

```powershell
cd C:\Tools\wallpick
powershell -ExecutionPolicy Bypass -File .\scripts\setup.ps1
```

Setup prompts for your wallpaper folder (defaults to `%USERPROFILE%\Pictures\Wallpapers`), autostart (`wallpick-hotkey.lnk` in `shell:startup`), and whether to generate Outline cutouts now (`y/N`). It writes `config.ini`, warms the thumbnail cache, and starts the hotkey daemon.

4. Press **`Ctrl + Alt + W`** anywhere to open the picker.

<details>
<summary><b>Non-interactive setup & autostart management</b></summary>

**One-command unattended setup:**
```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\setup.ps1 -WallpaperDir "C:\path\to\wallpapers" -AutoStart -NonInteractive
```

Add `-GenerateMasks` to also generate Outline cutouts during unattended setup.

**Toggle autostart later (without resetting `config.ini`):**
```powershell
# Enable autostart
$s = (New-Object -ComObject WScript.Shell).CreateShortcut("$([Environment]::GetFolderPath('Startup'))\wallpick-hotkey.lnk")
$s.TargetPath = "C:\Tools\wallpick\wallpick.exe"
$s.Arguments = "--hotkey"
$s.WorkingDirectory = "C:\Tools\wallpick"
$s.Save()

# Disable autostart
Remove-Item "$([Environment]::GetFolderPath('Startup'))\wallpick-hotkey.lnk"
```

Running `wallpick.exe` with no arguments opens the picker once and exits without leaving a background daemon running.

</details>

---

## Controls

| Input | Action |
| --- | --- |
| `Ctrl + Alt + W` | Toggle picker open / closed |
| `Left` / `Up` / `Right` / `Down` / `Mouse wheel` | Browse wallpapers |
| `Home` / `End` | Jump to first / last wallpaper |
| Type characters / `Backspace` | Filter by filename |
| `Enter` or click focused card | Apply wallpaper + sync Lock Screen |
| `Esc` | Clear search (1st press), close picker (2nd press) |
| Right-click or click outside | Dismiss picker |

---

## Configuration

`setup.ps1` generates `config.ini` next to `wallpick.exe` (template in `config.ini.example`). Changes reload automatically on the next `Ctrl + Alt + W` press—no daemon restart required.

```ini
wallpaper_dir = %USERPROFILE%\Pictures\Wallpapers
card_width = 440
card_height = 248
card_gap = 26
duration_ms = 1800
outline_color = auto
```

| Key | Description | Default | Range |
| --- | --- | --- | --- |
| `wallpaper_dir` | Wallpaper folder (top-level scan; expands `%USERPROFILE%`, `%HOMEPATH%`, `%LOCALAPPDATA%`, `%APPDATA%`) | `%USERPROFILE%\Pictures\Wallpapers` | Existing path |
| `card_width` | Carousel card width (px) | `440` | `160` - `960` |
| `card_height` | Carousel card height (px) | `248` | `90` - `540` |
| `card_gap` | Gap between cards (px) | `26` | `4` - `120` |
| `duration_ms` | Transition duration in ms (`1800` runs Contagion at `1800` ms and Outline at `2000` ms; custom values apply to both) | `1800` | `300` - `6000` |
| `outline_color` | Outline trace color (`RRGGBB`, `#RRGGBB`, or `auto` from wallpaper palette) | `auto` | Hex or `auto` |

To change your wallpaper folder later, edit `wallpaper_dir` in `config.ini` directly (re-running `setup.ps1` resets custom card/duration settings to defaults).

---

## Outline Masks

Wallpapers play **Contagion** by default. If `masks\<name>-campo.png` and `masks\<name>-linea.png` exist for `<name>.<ext>`, Wallpick automatically plays **Outline**.

```powershell
cd C:\Tools\wallpick
powershell -ExecutionPolicy Bypass -File .\scripts\update-masks.ps1
```

- **Incremental:** Only processes new wallpapers not already in `masks\` or `masks\skipped.txt` (images without a clear foreground subject are logged in `skipped.txt` so they aren't re-evaluated). If zero new wallpapers exist, nothing is downloaded.
- **Flags:** `-Limit <N>` processes at most `N` new images; `-Force` regenerates all masks and re-checks `skipped.txt`.
- **Per-wallpaper overrides:** To force a masked wallpaper back to Contagion, delete its `<name>-campo.png` and `<name>-linea.png` and append its full filename (e.g., `sunset.jpg`) to `masks\skipped.txt`.

### Network & Disk Footprint (`update-masks.ps1`)

`setup.ps1` (unless you opt into Outline cutouts) and `uninstall.ps1` make zero network requests. Only `update-masks.ps1` downloads dependencies when new wallpapers need masks:

| Component | Source | Destination | Size | Cleanup |
| --- | --- | --- | --- | --- |
| Portable `uv` (if not on `PATH`) | `github.com/astral-sh/uv` | `%TEMP%\wallpick-maskgen\uvbin` | ~15 MB | Deleted on exit |
| `rembg`, `onnxruntime`, `opencv-python-headless`, `pillow`, `numpy` | PyPI via `uv` | `%TEMP%\wallpick-maskgen\cache` | ~500-750 MB | Deleted on exit |
| Python 3.12 (if none found by `uv`) | `uv` managed | `%APPDATA%\uv\python` | ~115-155 MB | Kept for reuse |
| `birefnet-general-lite` weights | `rembg` | `%USERPROFILE%\.rembg\models` | ~170-220 MB | Kept for reuse |

---

## CLI and Internals

### Command-Line Flags

| Command | Behavior |
| --- | --- |
| `wallpick.exe` | Open picker standalone (delegates to daemon if running) |
| `wallpick.exe --hotkey` | Run single-instance background hotkey listener (`Ctrl + Alt + W`) |
| `wallpick.exe --picker` | Launch the carousel picker directly (spawned on demand by `--hotkey`) |
| `wallpick.exe --warm-thumbs` | Build `480x270` JPG previews in `thumbs\` and prune deleted entries |
| `wallpick.exe --apply <path>` | Run transition shader and apply wallpaper + Lock Screen sync |
| `wallpick.exe --lockscreen <path>` | Sync image to Windows Lock Screen |

### Directory Layout

| Path | Role |
| --- | --- |
| `wallpick.exe` | Main executable (~1.4 MB, includes compiled HLSL shaders) |
| `shaders\` | HLSL shader sources (`wallfx.hlsl`, `carousel.hlsl`) — compiled into `wallpick.exe` at build time (not required at runtime) |
| `spread\` | 12 pre-baked spread map pairs (`spread-N.png`, `spread-N-liso.png`) |
| `scripts\` | `setup.ps1`, `uninstall.ps1`, `update-masks.ps1`, `update-masks.py` |
| `config.ini` | User configuration (created by `setup.ps1`) |
| `thumbs\` | Cached `480x270` card previews plus `applied_wallpaper_*` staging files (Lock Screen copies auto-delete after sync) |
| `masks\` | Generated `-campo.png` / `-linea.png` distance/edge maps and `skipped.txt` |
| `wallpick.log` | Runtime log (auto-rotated above 256 KB) |

To rebuild thumbnails from scratch without removing active staging files:
```powershell
Get-ChildItem ".\thumbs\*.jpg" -Exclude "applied_wallpaper_*", "lockscreen_target*" | Remove-Item -Force
Start-Process .\wallpick.exe -ArgumentList "--warm-thumbs" -Wait
```

---

## Build from Source

Requires Windows 10/11 (x64), [Git](https://git-scm.com/download/win), and [Rust](https://rustup.rs/) (`x86_64-pc-windows-msvc` or `x86_64-pc-windows-gnu`).

```powershell
git clone https://github.com/iam-tarique/Wallpick.git
cd Wallpick
cargo build --release
Copy-Item .\target\release\wallpick.exe .\wallpick.exe
powershell -ExecutionPolicy Bypass -File .\scripts\setup.ps1
```

---

## Troubleshooting

| Symptom | Fix |
| --- | --- |
| `Ctrl + Alt + W` does nothing | Verify `wallpick.exe` is running (`Get-Process wallpick`) or re-run `setup.ps1`. Check if another app already bound `Ctrl + Alt + W` |
| Picker opens empty | Confirm `wallpaper_dir` in `config.ini` points to an existing folder with supported image formats |
| Log reports `missing spread maps` | Keep `spread\` in the same directory as `wallpick.exe` |
| Outline transition never triggers | Run `.\scripts\update-masks.ps1` and check that `<name>-campo.png` and `<name>-linea.png` exist in `masks\` |
| Lock Screen doesn't update | Switch **Settings -> Personalization -> Lock screen** from Windows Spotlight to **Picture**, then inspect `wallpick.log` |

---

## Uninstall

```powershell
cd C:\Tools\wallpick
powershell -ExecutionPolicy Bypass -File .\scripts\uninstall.ps1
```

This stops `wallpick.exe` and removes the startup shortcut. Delete `C:\Tools\wallpick` afterward. To also purge the ~0.3 GB cached cutout model and `uv` Python runtime (skip the second line if you use `uv` elsewhere):

```powershell
Remove-Item "$env:USERPROFILE\.rembg", "$env:USERPROFILE\.u2net" -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item "$env:APPDATA\uv\python" -Recurse -Force -ErrorAction SilentlyContinue
```

---

## Credits and License

- Transition shaders ported from [`diegoMalagrida/pocket-dots`](https://github.com/diegoMalagrida/pocket-dots).
- Subject cutouts powered by [`rembg`](https://github.com/danielgatis/rembg) (`birefnet-general-lite`) via [`uv`](https://github.com/astral-sh/uv).

Licensed under the [MIT License](LICENSE).