# Build Xade in release mode and pack Xade-windows-x86_64.zip into -Dest (default: .\dist).
# The archive holds xade.exe; scripts/install.ps1 unpacks it. With -Install, nothing is kept in
# .\dist: the build is installed like the release one (%LOCALAPPDATA%\Programs\Xade, a Start Menu
# shortcut, the user PATH), the Windows twin of bundle-linux.sh --install.
# Needs cargo with the MSVC toolchain (Visual Studio Build Tools, "Desktop development with C++").
param(
  [string]$Dest = '',
  [switch]$Install
)
$ErrorActionPreference = 'Stop'

$Root = Split-Path -Parent $PSScriptRoot
if ($Install) {
  $DestDir = Join-Path ([IO.Path]::GetTempPath()) ("xade-" + [Guid]::NewGuid().ToString('N'))
} elseif ($Dest) {
  $DestDir = $Dest
} else {
  $DestDir = Join-Path $Root 'dist'
}
$Archive = Join-Path $DestDir 'Xade-windows-x86_64.zip'

Write-Host 'Building xade (release)...'
cargo build --release -p xade --manifest-path (Join-Path $Root 'Cargo.toml')
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

New-Item -ItemType Directory -Force -Path $DestDir | Out-Null
if (Test-Path $Archive) { Remove-Item -Force $Archive }
Write-Host "Assembling $Archive..."
Compress-Archive -Path (Join-Path $Root 'target\release\xade.exe') -DestinationPath $Archive
Write-Host "Wrote $Archive"

if ($Install) {
  $prevUrl = $env:XADE_ASSET_URL
  try {
    $env:XADE_ASSET_URL = ([Uri]$Archive).AbsoluteUri
    & (Join-Path $PSScriptRoot 'install.ps1')
  } finally {
    if ($null -eq $prevUrl) {
      Remove-Item Env:XADE_ASSET_URL -ErrorAction SilentlyContinue
    } else {
      $env:XADE_ASSET_URL = $prevUrl
    }
    Remove-Item -Recurse -Force $DestDir -ErrorAction SilentlyContinue
  }
}
