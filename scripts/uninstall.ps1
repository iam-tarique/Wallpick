$ErrorActionPreference = 'Continue'
Get-Process wallpick -ErrorAction SilentlyContinue | Stop-Process -Force
$lnk = Join-Path ([Environment]::GetFolderPath('Startup')) 'wallpick-hotkey.lnk'
if (Test-Path $lnk) {
    Remove-Item $lnk -Force
    Write-Host "[OK] Removed startup shortcut: $lnk" -ForegroundColor Green
} else {
    Write-Host "[INFO] No startup shortcut found." -ForegroundColor DarkGray
}
Write-Host "[DONE] wallpick stopped and auto-start removed. You can now delete this folder safely." -ForegroundColor Green