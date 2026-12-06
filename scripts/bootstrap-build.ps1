$ErrorActionPreference = "Stop"

Write-Host "==> Building LiteDroid Rust Workspace (Release)..."
cargo build --release --workspace

$portableDir = "dist-portable\LiteDroid-Portable"
if (Test-Path $portableDir) { Remove-Item -Recurse -Force $portableDir }
New-Item -ItemType Directory -Force -Path "$portableDir\config" | Out-Null
New-Item -ItemType Directory -Force -Path "$portableDir\assets\wallpapers" | Out-Null
New-Item -ItemType Directory -Force -Path "$portableDir\data" | Out-Null

Copy-Item "target\release\LiteDroidManager.exe" "$portableDir\"
Copy-Item "target\release\LiteDroidPlayer.exe" "$portableDir\"
Copy-Item "config\packages.json" "$portableDir\config\"
Copy-Item "assets\wallpapers\*.jpg" "$portableDir\assets\wallpapers\"
Set-Content -Path "$portableDir\portable.flag" -Value "portable=true"

New-Item -ItemType Directory -Force -Path "dist-installer" | Out-Null
Compress-Archive -Path "$portableDir\*" -DestinationPath "dist-installer\LiteDroid-Portable-win64.zip" -Force

if (Get-Command iscc -ErrorAction SilentlyContinue) {
    Write-Host "==> Building LiteDroid_Setup.exe via Inno Setup..."
    iscc installer\litedroid.iss
} elseif (Get-Command makensis -ErrorAction SilentlyContinue) {
    Write-Host "==> Building LiteDroid_Setup_NSIS.exe via NSIS..."
    makensis installer\litedroid.nsi
} else {
    Write-Warning "Neither Inno Setup (iscc) nor NSIS (makensis) was found in PATH. Portable ZIP built successfully."
}
