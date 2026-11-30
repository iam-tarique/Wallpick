# Wallpick

![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078D4?logo=windows11&logoColor=white)
![Language](https://img.shields.io/badge/built%20with-Rust-orange?logo=rust)
![Graphics](https://img.shields.io/badge/Direct3D%2011-DirectComposition-512BD4)
![License](https://img.shields.io/badge/license-MIT-green)

**Native Windows 11 wallpaper carousel picker and GPU shader transition engine**, written in Rust + Direct3D 11 + DirectComposition.

Press `Ctrl + Alt + W`, pick a wallpaper, and watch it transition **inside Windows 11's desktop layer (`Progman`)**: behind open windows, desktop icons, and the taskbar, with zero flicker and no NVIDIA overlay triggers.

Both effects (**Contagion** and **Outline**) are Windows ports of the transitions from [`diegoMalagrida/pocket-dots`](https://github.com/diegoMalagrida/pocket-dots).

https://github.com/user-attachments/assets/336706be-4cb8-47d5-bb7f-6e385ffa5de5

---

## Table of contents

- [Features](#features)
- [Requirements](#requirements)
- [Install](#install)
- [Controls](#controls)
- [Configuration](#configuration-configini)
- [Change wallpaper Directory for Wallpick](#Changing-your-wallpaper-folder)
- [Adding new wallpapers](#adding-new-wallpapers)
- [Outline transition and mask generation](#outline-transition-and-mask-generation)
- [Managing your wallpapers](#managing-your-wallpapers)
- [What each command downloads](#what-each-command-downloads)
- [Files Wallpick creates](#files-wallpick-creates)
- [Command-line options](#command-line-options)
- [Build from source](#build-from-source)
- [Troubleshooting](#troubleshooting)
- [Uninstall](#uninstall)
- [What is in the release zip](#what-is-in-the-release-zip)
- [Credits and license](#credits-and-license)

---

## Features

- **Instant transparent carousel** (`Ctrl + Alt + W`): pre-cached DirectComposition overlay with rounded cards, drop shadows, a bold white focus rim, and **0% idle GPU/CPU usage**.
- **Live filename search**: just start typing to filter wallpapers in real time. The leftmost match is focused automatically. `Backspace` edits, the first `Esc` clears the search, the second `Esc` closes the picker.
- **Two GPU shader transitions** (`shaders/wallfx.hlsl`):
  - **Contagion** (default, `1800 ms`): organic 4 px pixel colonies with palette-derived glowing ember fronts.
  - **Outline** (`2000 ms`, automatic when a subject mask exists): a quiet two-pen contour trace around the foreground subject, subject fill-in, then an outward background dissolve.
- **Desktop + Lock Screen sync**: updates the desktop immediately and syncs the Windows Lock Screen asynchronously. Supports JPG, PNG, WebP, BMP and GIF, and handles files whose extension does not match their real format.
- **Tiny footprint**: about **1.4 MB** for `wallpick.exe` itself, no registry edits.
- **Hot-reloaded config**: edit `config.ini` and the changes apply on the next `Ctrl + Alt + W`, no restart needed.
- **Reliable autostart**: the hotkey daemon runs as a single instance and retries hotkey registration at login until the Windows shell is ready.
- **Optional AI mask generator**: `scripts/update-masks.ps1` runs `rembg` (`birefnet-general-lite`) through a temporary `uv` environment to create subject cutouts for the Outline effect. No global Python install, no PATH changes.

---

## Requirements

| What | Needed for |
| --- | --- |
| Windows 11 (x64) | Running Wallpick |
| A folder of wallpapers (`.jpg`, `.jpeg`, `.png`, `.webp`, `.bmp`, `.gif`) | The carousel |
| Lock screen set to **Picture** (not Windows Spotlight): **Settings -> Personalization -> Lock screen -> Personalize your lock screen** | Lock Screen sync only. Wallpaper changes work without it |
| Internet access and ~1.1 GB of free disk space during the run | **Only** `update-masks.ps1` when there are new wallpapers to mask (optional, Outline effect) |
| [Git](https://git-scm.com/download/win) and [Rust](https://rustup.rs/) (`x86_64-pc-windows-gnu` or MSVC) | **Only** when building from source |

---

## Install

### Option A: Download the release (recommended)

**1. Download `wallpick-v1.0.3-win64.zip`** from the [latest release](https://github.com/iam-tarique/Wallpick/releases/latest).

**2. (Optional) Verify the download.** Compare the printed hash with the one in `SHA256SUMS.txt` from the same release:

```powershell
Get-FileHash .\wallpick-v1.0.3-win64.zip -Algorithm SHA256
```

**3. Extract the zip to a permanent folder**, for example `C:\Tools\wallpick`.

> Keep `wallpick.exe`, `shaders\` and `spread\` together in the same folder. Wallpick looks for them next to the exe. The zip is about 5.5 MB because it includes those folders; the exe alone is about 1.4 MB.

**4. Open PowerShell in that folder:**

```powershell
cd C:\Tools\wallpick
```

**5. Decide where your wallpapers will live.**

Wallpick shows wallpapers from **one folder**. If you do not choose a different one, it uses this default folder:

```text
C:\Users\<your-name>\Pictures\Wallpapers
```

(This is `%USERPROFILE%\Pictures\Wallpapers`. If the folder does not exist, setup creates it for you.)

Pick the case that matches you:

| Your situation | What to do |
| --- | --- |
| **I will keep my wallpapers in the default folder above** | Nothing special. Press `Enter` when setup asks for the folder |
| **My wallpapers are in a different folder** (another drive, Downloads, etc.) | Paste the full path of that folder when setup asks for it |

> **Tip: how to get the full path of your folder.** Open the folder in File Explorer, click the address bar at the top, and press `Ctrl + C`. You can also right-click the folder and choose **Copy as path**. Quotes around the path are fine, setup removes them.

Not sure yet? Press `Enter` and use the default. You can change the folder later in one line, see [Changing your wallpaper folder](#changing-your-wallpaper-folder).

**6. Run setup:**

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\setup.ps1
```

Setup asks two questions. Answer them like this:

| Setup asks | What to type |
| --- | --- |
| `Wallpaper folder path [Enter for ...]` | Press `Enter` to use the default folder, **or** paste the full path of your own wallpaper folder |
| `Start wallpick hotkey daemon automatically on Windows login? (Y/n)` | Press `Enter` (or `Y`) so `Ctrl + Alt + W` works after every restart (recommended). Type `N` only if you prefer to start Wallpick yourself each time. Not sure what this means? Read the box right below |

When it finishes, you will see `[READY] wallpick is running`. Setup has saved your answers in `config.ini`, built the thumbnail cache, and started Wallpick.

> **Run setup only once.** Your answers are saved, so you never have to run it again to add or change wallpapers. Just drop images into your wallpaper folder and press `Ctrl + Alt + W`.

> **What is the autostart question about?** Wallpick does nothing while you are not using it. It just sits there, waiting for `Ctrl + Alt + W`, and uses almost no CPU or GPU until you press it. Windows has no way to notice a key press unless some program is running and listening, so Wallpick has to be *running* for the hotkey to work. The question is simply: **should Wallpick start by itself when you log in to Windows?**
>
> - **`Y` (recommended):** yes. `Ctrl + Alt + W` works right after every restart, and you never think about it again.
> - **`N`:** no. Wallpick works right after setup, but when you restart your PC or sign out it is no longer running, so `Ctrl + Alt + W` does nothing until you start it again yourself (command below). You have to do that **every time** after a restart.

If you answered `N`, start Wallpick again after each restart or login with this command (use your own install folder if it is not `C:\Tools\wallpick`):

```powershell
Start-Process "C:\Tools\wallpick\wallpick.exe" -ArgumentList "--hotkey"
```

Changed your mind later? See [Turn autostart on or off later](#turn-autostart-on-or-off-later) below.

**7. Press `Ctrl + Alt + W`** anywhere to open the picker. If the picker is empty, your wallpaper folder has no images yet. Add some and press `Ctrl + Alt + W` again.

<details>
<summary><b>Optional: skip the questions with one command</b></summary>

You do **not** need this. It is only a shortcut for people who want setup to ask nothing, and it is also a one-time command.

Replace `C:\path\to\your\wallpapers` with the folder where **you** keep your wallpapers (the path below is only a placeholder):

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\setup.ps1 -WallpaperDir "C:\path\to\your\wallpapers" -AutoStart -NonInteractive
```

| Flag | What it does |
| --- | --- |
| `-WallpaperDir <path>` | Wallpaper folder to use (skips the folder question) |
| `-AutoStart` | Create the Windows startup shortcut |
| `-NonInteractive` | Ask nothing. Uses the default folder unless `-WallpaperDir` is given, and only enables autostart if `-AutoStart` is given |

</details>

#### Turn autostart on or off later

You can change your autostart answer at any time without reinstalling. (Autostart only decides whether Wallpick starts by itself when you log in.) The commands below assume Wallpick is in `C:\Tools\wallpick`, change the path if yours is different.

**Turn autostart ON** (you answered `N` before and now want the hotkey after every login):

**Option 1: run setup again with `-AutoStart`.** Give it the same wallpaper folder you use now, because setup rewrites `config.ini` (any custom card size or duration goes back to defaults):

```powershell
cd C:\Tools\wallpick
```

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\setup.ps1 -WallpaperDir "C:\path\to\your\wallpapers" -AutoStart -NonInteractive
```

**Option 2: create only the startup shortcut** and leave `config.ini` untouched. Run these one by one in the same PowerShell window:

```powershell
$s = (New-Object -ComObject WScript.Shell).CreateShortcut("$([Environment]::GetFolderPath('Startup'))\wallpick-hotkey.lnk")
```

```powershell
$s.TargetPath = "C:\Tools\wallpick\wallpick.exe"
```

```powershell
$s.Arguments = "--hotkey"
```

```powershell
$s.WorkingDirectory = "C:\Tools\wallpick"
```

```powershell
$s.Save()
```

**Turn autostart OFF** (keep Wallpick installed, just stop it from starting at login):

```powershell
Remove-Item "$([Environment]::GetFolderPath('Startup'))\wallpick-hotkey.lnk"
```

This only removes the startup shortcut. The copy that is running right now keeps working until you restart or sign out.

> **Good to know:** if you want nothing running at all, double-click `wallpick.exe` (with no options). It opens the picker once and keeps nothing running afterwards. You can make a normal desktop shortcut to it and click that whenever you want to change your wallpaper. Only the `Ctrl + Alt + W` hotkey needs Wallpick to be running.

### Option B: Build from source

See [Build from source](#build-from-source).

---

## Controls

| Input | Action |
| --- | --- |
| `Ctrl + Alt + W` | Toggle the picker open / closed |
| `Left` / `Up` | Previous wallpaper |
| `Right` / `Down` | Next wallpaper |
| Mouse wheel | Browse wallpapers |
| `Home` / `End` | Jump to the first / last wallpaper |
| Type letters / `Backspace` | Live filter by filename |
| `Enter` or click the focused card | Apply wallpaper + sync Lock Screen |
| `Esc` | Clear search (1st press), close picker (2nd press) |
| Right-click or click outside | Dismiss the picker |

---

## Configuration (`config.ini`)

`setup.ps1` writes `config.ini` next to `wallpick.exe`. A template ships as `config.ini.example`. Changes are picked up on the next `Ctrl + Alt + W` press, without restarting the daemon.

```ini
wallpaper_dir = %USERPROFILE%\Pictures\Wallpapers
card_width = 440
card_height = 248
card_gap = 26
duration_ms = 1800
outline_color = auto
```

| Key | Meaning | Default | Allowed range |
| --- | --- | --- | --- |
| `wallpaper_dir` | Folder Wallpick scans for wallpapers. `%USERPROFILE%`, `%HOMEPATH%`, `%LOCALAPPDATA%` and `%APPDATA%` are expanded | `%USERPROFILE%\Pictures\Wallpapers` | Must be an existing folder, otherwise the default is used |
| `card_width` | Width of each carousel card, in pixels | `440` | `160` - `960` |
| `card_height` | Height of each carousel card, in pixels | `248` | `90` - `540` |
| `card_gap` | Gap between cards, in pixels | `26` | `4` - `120` |
| `duration_ms` | Transition length in milliseconds | `1800` | `300` - `6000` |
| `outline_color` | Colour of the Outline effect, as hex (`RRGGBB` or `#RRGGBB`), or `auto` to derive it from the wallpaper | `auto` | 6-digit hex or `auto` |

Notes:

- Values outside the allowed range are clamped automatically, so a typo cannot break the picker.
- With the default `duration_ms = 1800`, Contagion runs for 1800 ms and Outline for 2000 ms. If you set any other value, it is used for both.
- Lines starting with `#` or `;` are comments. Notepad's UTF-8 BOM is handled.

### Changing your wallpaper folder

You do not need to run `setup.ps1` again. Just edit one line in `config.ini`.

**1. Go to your Wallpick folder:**

```powershell
cd C:\Tools\wallpick
```

**2. Open the config in Notepad:**

```powershell
notepad config.ini
```

**3. Change only the `wallpaper_dir` line** to your folder, save, and close:

```ini
wallpaper_dir = C:\path\to\your\wallpapers
```

The new folder is used the next time you press `Ctrl + Alt + W`. No restart needed.

> Running `setup.ps1` again also works, but it rewrites the whole `config.ini` with default values, so any custom card size or duration you set will be reset.

---

## Adding new wallpapers

**1.** Drop new `.jpg`, `.jpeg`, `.png`, `.webp`, `.bmp` or `.gif` files into your `wallpaper_dir` folder.

**2.** Press `Ctrl + Alt + W`. New wallpapers show up immediately, no restart needed.

**3.** New wallpapers use **Contagion** automatically. To also generate **Outline** cutouts for them, run the mask generator (see below).

---

## Outline transition and mask generation

Every wallpaper uses **Contagion** out of the box. **Outline** only triggers on wallpapers that have a cutout mask in the `masks\` folder.

The mask generator looks for a clear foreground subject (a character, an object). Wallpapers without one (scenery, abstract art) are recorded in `masks\skipped.txt` and stay on Contagion, so they are not re-checked on later runs.

**1. Go to your Wallpick folder:**

```powershell
cd C:\Tools\wallpick
```

**2. Run the generator:**

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\update-masks.ps1
```

It is incremental and smart about downloads:

- It first counts how many wallpapers are new. **If there are none, it downloads nothing** and just refreshes the thumbnail cache.
- If `uv` is already installed on your PATH, it uses that and does not download `uv` again.
- Only the top level of `wallpaper_dir` is scanned (subfolders are ignored).

Flags:

| Flag | What it does |
| --- | --- |
| *(none)* | Only process wallpapers that have no mask and are not in `skipped.txt` |
| `-Limit N` | Process at most `N` new wallpapers in one run |
| `-Force` | Regenerate every mask and re-check skipped wallpapers |

Example, process only 10 new wallpapers:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\update-masks.ps1 -Limit 10
```

---

## Managing your wallpapers

Wallpick picks the transition by looking in `masks\`: if `<name>-campo.png` and `<name>-linea.png` exist for a wallpaper, it plays **Outline**, otherwise **Contagion**. Masks are named after the wallpaper's file name **without** the extension (`sunset.jpg` -> `sunset-campo.png` and `sunset-linea.png`).

All paths below are relative to your Wallpick folder, so start with:

```powershell
cd C:\Tools\wallpick
```

### Switch a wallpaper from Outline back to Contagion

**1. Delete its two mask files** (replace `sunset` with your wallpaper's name):

```powershell
Remove-Item ".\masks\sunset-campo.png", ".\masks\sunset-linea.png"
```

**2. Add the full file name to `masks\skipped.txt`**, one name per line, including the extension (for example `sunset.jpg`). Open it with:

```powershell
notepad .\masks\skipped.txt
```

Step 2 matters: without it, the next `update-masks.ps1` run would create the masks again.

### Rename a wallpaper

**1. Rename the image** in your wallpaper folder as usual.

**2. Rename its two masks** to match the new name (for example `old-campo.png` becomes `new-campo.png`, and `old-linea.png` becomes `new-linea.png`). If the old name is listed in `masks\skipped.txt`, change that line too.

Or skip step 2 and run `update-masks.ps1`: a renamed image counts as a new wallpaper and gets fresh masks. In that case delete the leftover masks of the old name.

### Delete a wallpaper

**1. Delete the image** from your wallpaper folder.

**2. Delete its masks** from `masks\` (and its line from `masks\skipped.txt` if it is listed there). They are small, but they are no longer used.

Its cached thumbnail is removed automatically the next time thumbnails are refreshed (see below).

### Pre-build thumbnails (optional)

Wallpick makes a small `480x270` preview for every wallpaper the first time the picker needs it. With many large (for example 4K) wallpapers, the first scroll can feel slower. Build them all in advance with:

```powershell
Start-Process .\wallpick.exe -ArgumentList "--warm-thumbs" -Wait
```

This also deletes cached thumbnails of wallpapers that no longer exist. `setup.ps1` and `update-masks.ps1` already run it for you.

### Rebuild the thumbnail cache from scratch

Only needed if previews look wrong or outdated.

**1. Delete the cached previews.** This keeps the two special files Wallpick uses for the currently applied wallpaper and the Lock Screen, so do not use a plain `Remove-Item thumbs\*.jpg`:

```powershell
Get-ChildItem ".\thumbs\*.jpg" -Exclude "applied_wallpaper_*", "lockscreen_target.*" | Remove-Item -Force
```

**2. Build them again:**

```powershell
Start-Process .\wallpick.exe -ArgumentList "--warm-thumbs" -Wait
```

---

## What each command downloads

Nothing is hidden here. These are all the commands Wallpick asks you to run, and exactly what each one touches.

### 1. `Get-FileHash` (verify the zip)

| Downloads | Writes | Internet |
| --- | --- | --- |
| Nothing | Nothing (prints a hash) | No |

### 2. `scripts\setup.ps1`

| Downloads | Writes | Internet |
| --- | --- | --- |
| **Nothing.** Everything it needs is already in the zip | `config.ini`, `masks\` and `thumbs\` folders next to the exe; optionally the startup shortcut `wallpick-hotkey.lnk` in `shell:startup`; then it stops any running `wallpick.exe`, builds the thumbnail cache and starts the hotkey daemon | No |

### 3. `scripts\update-masks.ps1` (optional, for the Outline effect)

This is the **only** command that downloads anything, and only when there are new wallpapers to mask.

| Component | Where it comes from | Where it lands | Size | Removed automatically? |
| --- | --- | --- | --- | --- |
| Portable `uv` (only if `uv` is not already on your PATH) | `github.com/astral-sh/uv` latest release | `%TEMP%\wallpick-maskgen\uvbin` | small | **Yes**, deleted on exit |
| Python packages: `rembg`, `onnxruntime`, `opencv-python-headless`, `pillow`, `numpy` | Python package index, through `uv` | `%TEMP%\wallpick-maskgen\cache` | ~500-750 MB | **Yes**, deleted on exit |
| Python 3.12 (only if `uv` does not find one on your system) | Downloaded by `uv` | `uv`'s own Python folder, by default `%APPDATA%\uv\python` | ~115-155 MB (together with `uv`) | **No**, it stays and is reused next time |
| `birefnet-general-lite` model weights | Downloaded by `rembg` on first use | `rembg`'s model folder, by default `%USERPROFILE%\.rembg\models` (`%USERPROFILE%\.u2net` on older `rembg` versions) | ~170-220 MB | **No**, it stays and is reused next time |
| Output masks `<name>-campo.png` and `<name>-linea.png`, plus `skipped.txt` | Generated locally | `masks\` next to the exe | ~1.7-2.9 MB | No, these are what you want to keep |

**Summary:** roughly 0.8-1.1 GB is downloaded on the first run. About 0.5-0.75 GB of that is temporary and removed when the script exits. The Python runtime and the model (about 0.3 GB) are kept so later runs are fast. Nothing is added to PATH and no global pip packages are installed.

<details>
<summary><b>Free the leftover ~0.3 GB (optional)</b></summary>

Delete the cached model (it is downloaded again next time you generate masks):

```powershell
Remove-Item "$env:USERPROFILE\.rembg" -Recurse -Force
```

If you used the older `rembg` location instead:

```powershell
Remove-Item "$env:USERPROFILE\.u2net" -Recurse -Force
```

Delete the Python runtime that `uv` downloaded. **Only do this if you do not use `uv` for anything else**, because this folder holds every Python that `uv` manages:

```powershell
Remove-Item "$env:APPDATA\uv\python" -Recurse -Force
```

</details>

### 4. `scripts\uninstall.ps1`

| Downloads | Writes | Internet |
| --- | --- | --- |
| Nothing | Stops `wallpick.exe` and deletes the startup shortcut `wallpick-hotkey.lnk` if it exists | No |

### 5. `cargo build --release` (source builds only)

| Downloads | Writes | Internet |
| --- | --- | --- |
| Rust crates listed in `Cargo.toml` / `Cargo.lock` (`image`, `windows`) | `target\` folder inside the repo | Yes |

> Every script is plain PowerShell in the [`scripts/`](scripts) folder. Read them before running if you like.

---

## Files Wallpick creates

All of these live next to `wallpick.exe`:

| Path | What it is |
| --- | --- |
| `config.ini` | Your settings (written by `setup.ps1`) |
| `thumbs\` | Cached card thumbnails (JPG). Rebuilt automatically, safe to delete |
| `masks\` | Outline subject masks plus `skipped.txt` |
| `wallpick.log` | Info and error log. Cleared automatically once it passes 256 KB |

---

## Command-line options

`wallpick.exe` runs without a console window, so these options are mostly used by the scripts. You can also call them yourself.

| Command | What it does |
| --- | --- |
| `wallpick.exe` | Open the picker once, standalone (no daemon) |
| `wallpick.exe --hotkey` | Run the background hotkey daemon (`Ctrl + Alt + W`). Only one instance runs at a time |
| `wallpick.exe --warm-thumbs` | Build or refresh the thumbnail cache, and remove thumbnails of deleted wallpapers |
| `wallpick.exe --apply <path>` | Apply one wallpaper with the transition effect |
| `wallpick.exe --lockscreen <path>` | Sync an image to the Windows Lock Screen |

Example:

```powershell
.\wallpick.exe --apply "C:\path\to\your\wallpapers\my-wallpaper.jpg"
```

---

## Build from source

Requires Windows 11 (x64), [Git](https://git-scm.com/download/win) and [Rust](https://rustup.rs/) (`x86_64-pc-windows-gnu` or MSVC toolchain).

**1. Clone the repo:**

```powershell
git clone https://github.com/iam-tarique/Wallpick.git
```

**2. Enter the folder:**

```powershell
cd Wallpick
```

**3. Build:**

```powershell
cargo build --release
```

**4. Copy the exe next to `shaders\` and `spread\`:**

```powershell
Copy-Item .\target\release\wallpick.exe .\wallpick.exe
```

**5. Run setup:**

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\setup.ps1
```

**6. Press `Ctrl + Alt + W`.**

Release builds are produced by GitHub Actions on every `v*` tag (`cargo build --release --locked`), which also packages the zip and `SHA256SUMS.txt`.

---

## Troubleshooting

| Problem | What to check |
| --- | --- |
| Setup says `wallpick.exe not found` | Extract the **full** release zip first, then run `setup.ps1` from inside that folder |
| `Ctrl + Alt + W` does nothing | Make sure `wallpick.exe` is running (Task Manager, or `Get-Process wallpick`). Run `setup.ps1` again to restart it. Another app may already own `Ctrl + Alt + W` |
| Log shows `missing spread maps` | The `spread\` folder is not next to `wallpick.exe`. Extract the full zip |
| Picker is empty | Check `wallpaper_dir` in `config.ini` points to an existing folder that contains images |
| Outline never plays | Run `update-masks.ps1`. Wallpapers with no clear subject are intentionally kept on Contagion |
| Lock Screen did not change | Make sure **Settings -> Personalization -> Lock screen -> Personalize your lock screen** is set to **Picture**, not Windows Spotlight. Then look for `lock screen sync failed` in `wallpick.log` |
| Anything else | Open `wallpick.log` next to the exe, it records errors |

---

## Uninstall

**1. Go to your Wallpick folder:**

```powershell
cd C:\Tools\wallpick
```

**2. Run the uninstall script:**

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\uninstall.ps1
```

It stops `wallpick.exe` and removes the startup shortcut. Then delete the Wallpick folder. If you generated masks, see [Free the leftover ~0.3 GB](#3-scriptsupdate-masksps1-optional-for-the-outline-effect) to remove the cached model and Python runtime.

---

## What is in the release zip

| Path | What it is |
| --- | --- |
| `wallpick.exe` | The app (~1.4 MB) |
| `shaders\` | HLSL shaders: `wallfx.hlsl` (Contagion and Outline) and `carousel.hlsl` (picker) |
| `spread\` | 12 pre-baked spread map pairs (`spread-N.png` and `spread-N-liso.png`) used by the transition when a wallpaper has no subject mask |
| `scripts\` | `setup.ps1`, `uninstall.ps1`, `update-masks.ps1`, `update-masks.py` |
| `config.ini.example` | Config template |
| `README.md`, `LICENSE` | Docs and MIT license |

---

## Credits and license

- Transition shaders ported from [`diegoMalagrida/pocket-dots`](https://github.com/diegoMalagrida/pocket-dots).
- Subject cutouts use [`rembg`](https://github.com/danielgatis/rembg) with the `birefnet-general-lite` model, run through [`uv`](https://github.com/astral-sh/uv).

Released under the **MIT License**. See [LICENSE](LICENSE).
