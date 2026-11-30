param(
    [string]$WallpaperDir = '',
    [switch]$AutoStart,
    [switch]$GenerateMasks,
    [switch]$NonInteractive
)

$ErrorActionPreference = 'Stop'
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$BaseDir = Split-Path -Parent $ScriptDir
$Exe = Join-Path $BaseDir 'wallpick.exe'
if (-not (Test-Path $Exe)) {
    throw "wallpick.exe not found in $BaseDir. Extract the full release ZIP before running setup.ps1."
}

New-Item -ItemType Directory -Path (Join-Path $BaseDir 'masks'), (Join-Path $BaseDir 'thumbs') -Force | Out-Null

$DefaultDir = Join-Path $env:USERPROFILE 'Pictures\Wallpapers'
if (-not $WallpaperDir) {
    if ($NonInteractive) {
        $WallpaperDir = $DefaultDir
    } else {
        $inputDir = Read-Host "Wallpaper folder path [Enter for $DefaultDir]"
        $WallpaperDir = if ([string]::IsNullOrWhiteSpace($inputDir)) { $DefaultDir } else { $inputDir.Trim().Trim('"') }
    }
}
if (-not (Test-Path $WallpaperDir)) {
    New-Item -ItemType Directory -Path $WallpaperDir -Force | Out-Null
    Write-Host "Created wallpaper folder: $WallpaperDir" -ForegroundColor Yellow
}

# Write BOM-free config.ini
$ini = @"
# wallpick configuration
wallpaper_dir = $WallpaperDir
card_width = 440
card_height = 248
card_gap = 26
duration_ms = 1800
outline_color = auto
"@
[System.IO.File]::WriteAllText((Join-Path $BaseDir 'config.ini'), $ini, $utf8NoBom)
Write-Host "[OK] Wrote config.ini -> $WallpaperDir" -ForegroundColor Green

# Optional Startup shortcut
$doStartup = $AutoStart.IsPresent
if (-not $NonInteractive -and -not $AutoStart.IsPresent) {
    $ans = Read-Host "Start wallpick hotkey daemon automatically on Windows login? (Y/n)"
    $doStartup = ($ans -eq '' -or $ans -match '^[Yy]')
}
if ($doStartup) {
    $startupDir = [Environment]::GetFolderPath('Startup')
    $lnkPath = Join-Path $startupDir 'wallpick-hotkey.lnk'
    $wsh = New-Object -ComObject WScript.Shell
    $sc = $wsh.CreateShortcut($lnkPath)
    $sc.TargetPath = $Exe
    $sc.Arguments = '--hotkey'
    $sc.WorkingDirectory = $BaseDir
    $sc.Description = 'wallpick global hotkey daemon (Ctrl+Alt+W)'
    $sc.Save()
    Write-Host "[OK] Created startup shortcut: $lnkPath" -ForegroundColor Green
}

# Stop any running wallpick instance, warm thumbnails, and start hotkey daemon
Get-Process wallpick -ErrorAction SilentlyContinue | Stop-Process -Force
Write-Host "Warming thumbnail cache..." -ForegroundColor Cyan
$warm = Start-Process -FilePath $Exe -ArgumentList '--warm-thumbs' -Wait -PassThru
Write-Host "[OK] Thumbnail warm finished (ExitCode=$($warm.ExitCode))" -ForegroundColor Green

$daemon = Start-Process -FilePath $Exe -ArgumentList '--hotkey' -WorkingDirectory $BaseDir -PassThru
Write-Host "`n[READY] wallpick is running (PID=$($daemon.Id)). Press Ctrl + Alt + W to open the picker!" -ForegroundColor Green

# Recommend Windows "Fill" fit mode if currently using another mode
try {
    $desk = Get-ItemProperty -Path 'HKCU:\Control Panel\Desktop' -ErrorAction Stop
    if ($desk.WallpaperStyle -ne '10' -or $desk.TileWallpaper -ne '0') {
        Write-Host "`n[TIP] Set Windows Background fit to `"Fill`" for optimal shader framing and transition performance:" -ForegroundColor Yellow
        Write-Host "      Settings -> Personalization -> Background -> Choose a fit for your desktop image -> Fill" -ForegroundColor DarkYellow
    }
} catch {}

# Optional Outline transition cutout generation (runs after daemon is live so skipping/cancelling is safe)
$doMasks = $GenerateMasks.IsPresent
if (-not $NonInteractive -and -not $GenerateMasks.IsPresent) {
    Write-Host ""
    $maskAns = Read-Host "Generate AI subject cutouts for the Outline transition now? (~1 GB temp download, ~0.3 GB kept) (y/N)"
    $doMasks = ($maskAns -match '^[Yy]')
}
$maskScript = Join-Path $ScriptDir 'update-masks.ps1'
if ($doMasks) {
    if (Test-Path $maskScript) {
        Write-Host "Running Outline cutout generator..." -ForegroundColor Cyan
        & $maskScript
    } else {
        Write-Host "[WARN] update-masks.ps1 not found in $ScriptDir" -ForegroundColor Yellow
    }
} else {
    Write-Host "`n[INFO] Outline cutouts skipped (wallpapers will use Contagion)." -ForegroundColor Cyan
    Write-Host "       To enable Outline later, run:" -ForegroundColor Gray
    Write-Host "         powershell -ExecutionPolicy Bypass -File .\scripts\update-masks.ps1" -ForegroundColor White
    Write-Host "       See README.md (Outline Masks) for flags like -Limit and disk usage details." -ForegroundColor Gray
}