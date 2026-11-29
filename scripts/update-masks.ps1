param(
    [int]$Limit = 0,
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$BaseDir = Split-Path -Parent $ScriptDir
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
    Write-Host "Running AI subject mask generator (temp workspace: $TempRoot)..." -ForegroundColor Cyan
    & $uvExe @pyArgs
    if ($LASTEXITCODE -ne 0) { throw "update-masks.py exited with code $LASTEXITCODE" }

    # Warm thumbnails after mask generation
    $exe = Join-Path $BaseDir 'wallpick.exe'
    if (-not (Test-Path $exe)) { $exe = Join-Path $BaseDir 'target\release\wallpick.exe' }
    if (Test-Path $exe) {
        Write-Host "Warming thumbnail cache..." -ForegroundColor Cyan
        $p = Start-Process -FilePath $exe -ArgumentList '--warm-thumbs' -Wait -PassThru
        if ($p.ExitCode -ne 0) { Write-Warning "--warm-thumbs exited with $($p.ExitCode)" }
    }
} finally {
    if (Test-Path $TempRoot) {
        Write-Host "Cleaning up temporary maskgen files..." -ForegroundColor DarkGray
        Remove-Item $TempRoot -Recurse -Force -ErrorAction SilentlyContinue
    }
}