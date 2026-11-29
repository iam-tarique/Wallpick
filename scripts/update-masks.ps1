param(
    [int]$Limit = 0,
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$BaseDir = Split-Path -Parent $ScriptDir
$MasksDir = Join-Path $BaseDir 'masks'
$SkippedFile = Join-Path $MasksDir 'skipped.txt'

function Get-WallpaperDir {
    param([string]$Root)
    $defaultDir = Join-Path $env:USERPROFILE 'Pictures\Wallpapers'
    $ini = Join-Path $Root 'config.ini'
    if (-not (Test-Path $ini)) { return $defaultDir }
    foreach ($raw in (Get-Content $ini -ErrorAction SilentlyContinue)) {
        $line = $raw.Trim().TrimStart([char]0xFEFF)
        if (-not $line -or $line.StartsWith('#') -or $line.StartsWith(';') -or $line.StartsWith('[') -or ($line -notlike '*=*')) {
            continue
        }
        $parts = $line.Split('=', 2)
        if ($parts[0].Trim().ToLowerInvariant() -eq 'wallpaper_dir') {
            $val = [Environment]::ExpandEnvironmentVariables($parts[1].Trim().Trim('"'))
            if ($val -and ($val -notlike '*CHANGE_ME*') -and ($val -notlike '*YOUR_NAME*') -and (Test-Path $val -PathType Container)) {
                return $val
            }
        }
    }
    return $defaultDir
}

function Invoke-WarmThumbs {
    param([string]$Root)
    $exe = Join-Path $Root 'wallpick.exe'
    if (-not (Test-Path $exe)) { $exe = Join-Path $Root 'target\release\wallpick.exe' }
    if (Test-Path $exe) {
        Write-Host "Warming thumbnail cache..." -ForegroundColor Cyan
        $p = Start-Process -FilePath $exe -ArgumentList '--warm-thumbs' -Wait -PassThru
        if ($p.ExitCode -ne 0) { Write-Warning "--warm-thumbs exited with $($p.ExitCode)" }
    }
}

# Fast pre-flight scan: skip uv + Python downloads completely when no new wallpapers exist
$wallDir = Get-WallpaperDir -Root $BaseDir
$exts = @('.jpg', '.jpeg', '.png', '.webp', '.bmp', '.gif')
$allFiles = @(Get-ChildItem $wallDir -File -ErrorAction SilentlyContinue | Where-Object { $exts -contains $_.Extension.ToLowerInvariant() })

$skippedSet = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
if ((-not $Force) -and (Test-Path $SkippedFile)) {
    foreach ($ln in (Get-Content $SkippedFile -ErrorAction SilentlyContinue)) {
        $t = $ln.Trim().TrimStart([char]0xFEFF)
        if ($t) { [void]$skippedSet.Add($t) }
    }
}

$outlineDone = 0
$contagionDone = 0
$newCount = 0
foreach ($f in $allFiles) {
    $campo = Join-Path $MasksDir ($f.BaseName + '-campo.png')
    $linea = Join-Path $MasksDir ($f.BaseName + '-linea.png')
    if ((-not $Force) -and (Test-Path $campo) -and (Test-Path $linea)) {
        $outlineDone++
    } elseif ((-not $Force) -and $skippedSet.Contains($f.Name)) {
        $contagionDone++
    } else {
        $newCount++
    }
}

Write-Host ("Wallpaper dir: {0} | Total: {1} | Outline cached: {2} | Contagion cached: {3} | New: {4}" -f $wallDir, $allFiles.Count, $outlineDone, $contagionDone, $newCount) -ForegroundColor Cyan
if ((-not $Force) -and ($newCount -eq 0)) {
    Write-Host "No new wallpapers to process. Skipping AI mask generator." -ForegroundColor Green
    Invoke-WarmThumbs -Root $BaseDir
    exit 0
}

$TempRoot = Join-Path $env:TEMP 'wallpick-maskgen'
$UvBinDir = Join-Path $TempRoot 'uvbin'

try {
    New-Item -ItemType Directory -Path $TempRoot -Force | Out-Null

    $uv = (Get-Command uv -ErrorAction SilentlyContinue)
    if ($uv) {
        $uvExe = $uv.Source
    } else {
        $uvExe = Join-Path $UvBinDir 'uv.exe'
        if (-not (Test-Path $uvExe)) {
            Write-Host "Downloading temporary portable uv..." -ForegroundColor Cyan
            New-Item -ItemType Directory -Path $UvBinDir -Force | Out-Null
            $zip = Join-Path $TempRoot 'uv.zip'
            Invoke-WebRequest -Uri 'https://github.com/astral-sh/uv/releases/latest/download/uv-x86_64-pc-windows-msvc.zip' -OutFile $zip
            Expand-Archive -Path $zip -DestinationPath $UvBinDir -Force
            Remove-Item $zip -Force -ErrorAction SilentlyContinue
            $found = Get-ChildItem $UvBinDir -Filter 'uv.exe' -Recurse | Select-Object -First 1
            if (-not $found) { throw "uv.exe not found in downloaded archive" }
            $uvExe = $found.FullName
        }
    }

    $pyArgs = @(
        'run', '--python', '3.12',
        '--with', 'rembg',
        '--with', 'onnxruntime',
        '--with', 'opencv-python-headless',
        '--with', 'pillow',
        '--with', 'numpy',
        (Join-Path $ScriptDir 'update-masks.py'),
        '--base-dir', $BaseDir
    )
    if ($Limit -gt 0) { $pyArgs += @('--limit', "$Limit") }
    if ($Force) { $pyArgs += '--force' }

    $env:UV_CACHE_DIR = Join-Path $TempRoot 'cache'
    Write-Host "Running AI subject mask generator for $newCount new wallpaper(s)..." -ForegroundColor Cyan
    $prevEap = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    & $uvExe @pyArgs
    $rc = $LASTEXITCODE
    $ErrorActionPreference = $prevEap
    if ($rc -ne 0) { throw "update-masks.py exited with code $rc" }

    Invoke-WarmThumbs -Root $BaseDir
} finally {
    if (Test-Path $TempRoot) {
        Write-Host "Cleaning up temporary maskgen files..." -ForegroundColor DarkGray
        Remove-Item $TempRoot -Recurse -Force -ErrorAction SilentlyContinue
    }
}