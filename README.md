

# Wallpick

Native Windows 11 wallpaper picker and shader transition engine written in Rust + Direct3D 11 + DirectComposition.

Transitions render inside Windows 11's desktop layer (`Progman`), behind open windows, desktop icons, and the taskbar with zero flicker and no NVIDIA overlay triggers. Both effects (**Contagion** and **Outline**) are Windows ports of the transitions from [pocket-dots](https://github.com/diegoMalagrida/pocket-dots).

https://github.com/user-attachments/assets/336706be-4cb8-47d5-bb7f-6e385ffa5de5

## Features

- `Ctrl + Alt + W` toggles a transparent carousel on the active monitor (0% idle GPU/CPU, pre-cached thumbnails)
- Type anywhere in the picker to filter wallpapers by filename (`Backspace` to edit, `Esc` to clear then close)
- **Contagion** (default): 4 px pixel-colony dissolve with palette-derived ember glow
- **Outline** (optional cutout masks): traces the foreground subject, fills it in, then dissolves the background
- Syncs both desktop wallpaper and Windows Lock Screen (JPG, PNG, WebP, BMP, GIF; handles mismatched extensions)
- ~1.4 MB single binary with zero registry edits

## Install

### Download release (`.exe`)

1. Download `wallpick-v1.0.0-win64.zip` from [Releases](https://github.com/iam-tarique/Wallpick/releases/latest).
2. Extract it to a permanent folder (e.g. `C:\Tools\wallpick`). Keep `wallpick.exe`, `shaders\`, and `spread\` in the same folder.
3. Run setup:
```powershell
cd C:\Tools\wallpick
powershell -ExecutionPolicy Bypass -File .\scripts\setup.ps1
```
4. Press `Ctrl + Alt + W`.

*(Optional)* Verify `SHA256SUMS.txt`:
```powershell
Get-FileHash .\wallpick-v1.0.0-win64.zip -Algorithm SHA256
```

### Build from source

Requires Windows 11 (x64), [Git](https://git-scm.com/download/win), and [Rust](https://rustup.rs/) (`x86_64-pc-windows-gnu` or MSVC):

```powershell
git clone https://github.com/iam-tarique/Wallpick.git
cd Wallpick
cargo build --release
Copy-Item .\target\release\wallpick.exe .\wallpick.exe
powershell -ExecutionPolicy Bypass -File .\scripts\setup.ps1
```

## Outline Transition

All wallpapers use **Contagion** out of the box. **Outline** only triggers on wallpapers that have a cutout mask in `masks\`:

```powershell
cd C:\Tools\wallpick
powershell -ExecutionPolicy Bypass -File .\scripts\update-masks.ps1
```

## Adding new wallpapers

1. Drop new `.jpg`, `.jpeg`, `.png`, `.webp`, `.bmp`, or `.gif` files into your `wallpaper_dir` folder (`config.ini`).
2. Press `Ctrl + Alt + W` — new wallpapers show up immediately (no restart needed).
3. New wallpapers use **Contagion** automatically. To generate **Outline** cutouts for the new ones, run:
```powershell
cd C:\Tools\wallpick
powershell -ExecutionPolicy Bypass -File .\scripts\update-masks.ps1
```

### Requirements & storage
- **Internet & temporary space:** Requires internet access and temporary disk space (`%TEMP%\wallpick-maskgen`) only while running — `uv` (if not already installed), Python 3.12, `rembg` (`birefnet-general-lite`), and ONNX dependencies are fetched on demand and **deleted automatically on exit**. No permanent Python runtime or global packages are installed.
- **Permanent space kept:** Only the small `<name>-campo.png` and `<name>-linea.png` mask files in `masks\` (for subject wallpapers) and `masks\skipped.txt` (for non-subject wallpapers that stay on Contagion).
- **Incremental runs:** Already-masked and already-skipped wallpapers are cached and skipped automatically; pass `-Force` to regenerate everything or `-Limit N` to cap how many new images run in one batch.

| Component | What Gets Fetched / Run | Temporary Footprint | Permanent Footprint |
| :--- | :--- | :--- | :--- |
| `uv` & Python 3.12 | Standalone `uv` + Python 3.12 in `%TEMP%\wallpick-maskgen` | ~115–155 MB | 0 MB (deleted on exit) |
| Python packages | `rembg`, `onnxruntime`, `opencv-python-headless`, `pillow`, `numpy` | ~500–750 MB | 0 MB (deleted on exit) |
| BiRefNet model | `birefnet-general-lite` weights for subject cutouts | ~170–220 MB | 0 MB (temp cache cleared on exit) |
| Output masks | `<name>-campo.png` & `<name>-linea.png` in `masks\` + `skipped.txt` | ~1.7–2.9 MB | Only generated masks & `skipped.txt` |

| Input | Action |
| --- | --- |
| `Ctrl + Alt + W` | Toggle picker |
| `Left` / `Right` / `Up` / `Down` / Scroll | Browse |
| `Home` / `End` | First / last wallpaper |
| Type letters / `Backspace` | Filter by filename |
| `Enter` / Click focused card | Apply wallpaper |
| `Esc` | Clear search, then close |
| Right-click / Click outside | Close |

## Config (`config.ini`)

Reloads on the next `Ctrl + Alt + W` press without restarting the daemon:

```ini
wallpaper_dir = %USERPROFILE%\Pictures\Wallpapers
card_width = 440
card_height = 248
card_gap = 26
duration_ms = 1800
outline_color = auto
```

## Uninstall

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\uninstall.ps1
```

Stops `wallpick.exe` and removes `shell:startup\wallpick-hotkey.lnk`. Delete the folder afterward.

## Credits & License

Transition shaders ported from [diegoMalagrida/pocket-dots](https://github.com/diegoMalagrida/pocket-dots). MIT License.
