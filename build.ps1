# Builds dist\VPN-Connect-Setup.exe. Needs Rust (MSVC) and the Windows SDK from Visual Studio Build Tools.
# -Step Programs and -Step Setup do the two halves apart, so that the programs can be signed in between.
param([switch]$Offline, [ValidateSet('All', 'Programs', 'Setup')][string]$Step = 'All')
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$extra = @(); if ($Offline) { $extra += '--offline' }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PSScriptRoot 'target' }

# The official openconnect and wintun files must be exactly the ones listed
foreach ($line in Get-Content payload\openconnect.sha256) {
    $hash, $name = $line -split '\s+\*?', 2
    if ((Get-FileHash "payload\openconnect\$name" -Algorithm SHA256).Hash -ne $hash) { throw "Checksum mismatch: $name" }
}

# Keeps this PC's folder names, and so the user name, out of the programs.
# crt-static: the programs also start on a PC without the Visual C++ runtime
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$env:CARGO_ENCODED_RUSTFLAGS = @("--remap-path-prefix=$env:USERPROFILE=home", "--remap-path-prefix=$PSScriptRoot=src", "--remap-path-prefix=$cargo=cargo", '-Ctarget-feature=+crt-static') -join [char]0x1f

if ($Step -ne 'Setup') {
    cargo build --release --locked @extra --bin vpn-connect --bin vpn-connect-service
    if ($LASTEXITCODE) { throw 'Build failed' }
}
if ($Step -eq 'Programs') { return }

$stage = Join-Path $target 'stage'
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force "$stage\licenses" | Out-Null
Copy-Item "$target\release\vpn-connect.exe", "$target\release\vpn-connect-service.exe", README.md $stage
Copy-Item -Recurse payload\openconnect "$stage\openconnect"
Copy-Item payload\licenses\*, THIRD-PARTY.md, LICENSE "$stage\licenses"

$env:VPN_CONNECT_STAGE = $stage
cargo build --release --locked @extra --features bundle --bin setup
if ($LASTEXITCODE) { throw 'Setup build failed' }
foreach ($f in 'vpn-connect.exe', 'vpn-connect-service.exe', 'setup.exe') {
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes("$target\release\$f"))
    if ($text.IndexOf($env:USERPROFILE, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "$f contains the path of your user folder" }
}
New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item "$target\release\setup.exe" dist\VPN-Connect-Setup.exe
Get-FileHash dist\VPN-Connect-Setup.exe -Algorithm SHA256 | Format-List Hash, Path
