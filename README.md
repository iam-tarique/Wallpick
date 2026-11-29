# wallpick

[![Release](https://img.shields.io/github/v/release/iam-tarique/wallpick?style=flat-square)](https://github.com/iam-tarique/wallpick/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%2011%20x64-0078d4?style=flat-square)](https://github.com/iam-tarique/wallpick/releases/latest)

Native Windows 11 wallpaper carousel picker and GPU shader transition engine written in **Rust + Direct3D 11 + DirectComposition** (~1.4 MB single binary).

Transitions render inside Windows 11's desktop layer (`Progman`, behind open windows, desktop icons, and the taskbar) with zero flicker, zero taskbar hiding, and zero NVIDIA fullscreen overlay triggers. Shader transitions are 1:1 ports of **Contagion** and **Outline** from [`diegoMalagrida/pocket-dots`](https://github.com/diegoMalagrida/pocket-dots).

---

## Features

- **Instant Transparent Carousel (`Ctrl + Alt + W`)**: Pre-cached in-process DirectComposition overlay with rounded cards, drop shadows, bold white focus rim, and 0% idle GPU/CPU usage.
- **Live Filename Search**: Type directly inside the picker to filter wallpapers in real time (auto-focuses the leftmost match); `Backspace` edits; 1st `Esc` clears search, 2nd `Esc` closes.
- **Two GPU Shader Transitions (`shaders/wallfx.hlsl`)**:
  - **Contagion** (`1800 ms`, default): Organic 4 px pixel colonies with palette-derived glowing ember fronts.
  - **Outline** (`2000 ms`, automatic when subject masks exist): Two-pen contour trace around the foreground subject, subject fill-in, and outward background dissolve.
- **Desktop + Lock Screen Sync**: Applies desktop wallpaper immediately and syncs the Windows Lock Screen asynchronously. Decodes JPG, PNG, WebP, BMP, and GIF by magic bytes (handles mismatched file extensions automatically).
- **Zero-Pollution AI Mask Generator**: `scripts/update-masks.ps1` runs `rembg` (`birefnet-general-lite`) inside a temporary `%TEMP%\wallpick-maskgen` `uv` environment and removes it on exit.

---

## Option 1: Download Prebuilt Binary (`.exe` Release ZIP)

> **Important:** `wallpick.exe` loads `shaders\` and `spread\` from its own folder. Keep all extracted files together.

1. Download **`wallpick-v1.0.0-win64.zip`** from [**Releases**](https://github.com/iam-tarique/wallpick/releases/latest) (compiled directly by GitHub Actions from this repository).
2. *(Optional)* Verify the SHA-256 hash against `SHA256SUMS.txt`:
   ```powershell
   Get-FileHash .\wallpick-v1.0.0-win64.zip -Algorithm SHA256
   ```
3. Extract the archive to a permanent folder (e.g. `C:\Tools\wallpick`).
4. Run the setup script from that folder:
   ```powershell
   cd C:\Tools\wallpick
   powershell -ExecutionPolicy Bypass -File .\scripts\setup.ps1
   ```
   `setup.ps1` prompts for your wallpaper folder (defaults to `%USERPROFILE%\Pictures\Wallpapers`), writes `config.ini`, optionally creates a login auto-start shortcut in `shell:startup`, warms thumbnails, and starts `wallpick.exe --hotkey`.
5. Press **`Ctrl + Alt + W`** anywhere to open the picker.

> **SmartScreen note:** Because this is an unsigned open-source binary, Windows SmartScreen may prompt on first launch. You can inspect the automated build under [Actions](https://github.com/iam-tarique/wallpick/actions) or build from source below.

---

## Option 2: Compile From Source

### Prerequisites
- Windows 11 (x64)
- [Git](https://git-scm.com/download/win)
- [Rust](https://rustup.rs/) — either:
  - **Lightweight GNU toolchain (no 6 GB MSVC Build Tools needed):**
    ```powershell
    Invoke-WebRequest https://win.rustup.rs/x86_64 -OutFile "$env:TEMP\rustup-init.exe"
    & "$env:TEMP\rustup-init.exe" -y --default-host x86_64-pc-windows-gnu --default-toolchain stable --profile minimal
    ```
  - **Or standard MSVC toolchain** if Visual Studio C++ Build Tools are already installed.

### Build & Install

```powershell
git clone https://github.com/iam-tarique/wallpick.git
cd wallpick
cargo build --release
Copy-Item .\target\release\wallpick.exe .\wallpick.exe
powershell -ExecutionPolicy Bypass -File .\scripts\setup.ps1
```

Press **`Ctrl + Alt + W`** anywhere to launch the picker.

---

## Optional: Generate AI Outline Masks

All wallpapers use **Contagion** by default. To enable the **Outline** transition for wallpapers with a clear foreground subject (characters, cars, portraits, objects):

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\update-masks.ps1
```

- Reads `wallpaper_dir` from `config.ini` automatically.
- Saves `<stem>-campo.png` and `<stem>-linea.png` into `masks\`.
- Wallpapers without a clear foreground subject are logged in `masks\skipped.txt` and keep using **Contagion**.
- Subsequent runs process only new wallpapers (use `-Force` to rebuild all or `-Limit N` to process `N` images).

---

## Controls

| Input | Action |
|---|---|
| `Ctrl + Alt + W` | Toggle wallpaper picker open/closed |
| `Left` / `Right` / `Up` / `Down` / Mouse Wheel | Browse wallpapers |
| `Home` / `End` | Jump to first / last wallpaper |
| Type any letters | Filter wallpapers by filename |
| `Backspace` | Delete search character |
| `Enter` or Click focused card | Apply wallpaper + sync Lock Screen |
| `Esc` | Clear search (1st press) / Close picker (2nd press) |
| Right-click or click outside | Dismiss picker |

---

## Configuration (`config.ini`)

Changes apply on the next `Ctrl + Alt + W` press—no restart required:

```ini
wallpaper_dir = %USERPROFILE%\Pictures\Wallpapers
card_width = 440
card_height = 248
card_gap = 26
duration_ms = 1800
outline_color = auto
```

- `duration_ms`: Contagion duration in milliseconds (at default `1800`, Outline runs at `2000 ms`).
- `outline_color`: `auto` derives the stroke from the wallpaper's lightest tone; set a hex value (e.g. `#e5e9f0`) to tint it.

---

## CLI Reference

| Command | Behavior |
|---|---|
| `wallpick.exe` | Open or toggle the carousel picker |
| `wallpick.exe --hotkey` | Run single-instance background daemon (`Ctrl + Alt + W`) |
| `wallpick.exe --apply <path>` | Play shader transition and update Desktop + Lock Screen |
| `wallpick.exe --warm-thumbs` | Pre-generate and prune `480x270` thumbnails in `thumbs\` |

---

## Uninstall

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\uninstall.ps1
```

Stops `wallpick.exe` and removes `shell:startup\wallpick-hotkey.lnk`. Delete the folder afterward. No registry keys are written by the installer.

---

## Project Structure

```text
wallpick/
├── src/
│   ├── main.rs             # CLI entrypoint & Per-Monitor V2 DPI setup
│   ├── hotkey.rs           # Single-instance daemon, boot retry & RAM thumb cache
│   ├── carousel.rs         # Transparent DirectComposition carousel picker
│   ├── fx.rs               # Progman desktop-layer transition & Z-order lock
│   ├── d3d.rs              # D3D11 device, HLSL compilation & pipeline helpers
│   ├── media.rs            # Magic-byte decoding, thumbnails, SPI & WinRT LockScreen
│   └── config.rs           # BOM-safe config.ini parser & rotating logger
├── shaders/
│   ├── carousel.hlsl       # Rounded SDF cards, soft shadows & focus rim
│   └── wallfx.hlsl         # Contagion & Outline pixel shaders
├── spread/                 # 12 pre-baked Contagion spread map pairs (24 PNGs)
├── scripts/
│   ├── setup.ps1           # Interactive installer & Startup shortcut setup
│   ├── uninstall.ps1       # Stop daemon & remove Startup shortcut
│   ├── update-masks.ps1    # Self-cleaning uv runner for Outline masks
│   └── update-masks.py     # BiRefNet cutout & signed-distance mask generator
└── .github/workflows/
    └── release.yml         # Automated release ZIP + SHA256SUMS.txt workflow
```

---

## Credits & License

- Shader transition design inspired by [`diegoMalagrida/pocket-dots`](https://github.com/diegoMalagrida/pocket-dots).
- Licensed under the [MIT License](LICENSE).