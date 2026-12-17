# Builds editStudio and packs it for a release (Windows x64):
#   dist\editStudio-<version>-windows-x64.zip and its .sha256.
# The zip holds the `editstudio` command, the review app beside it, the agent
# skill and install.ps1, which installs them without Rust or Node.
# Needs Rust (cargo) and Node.js (npm). Run from anywhere: scripts\package.ps1
param([string]$Out)
$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot
if (-not $Out) { $Out = "$repo\dist" }
$version = (Select-String -Path "$repo\Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$name = "editStudio-$version-windows-x64"

Write-Host "Building the editstudio command..."
cargo build --release --locked -p editstudio-cli --manifest-path "$repo\Cargo.toml"
if ($LASTEXITCODE) { throw "cargo build failed" }
Write-Host "Building the review app..."
Push-Location "$repo\app"
try {
    npm ci --no-audit --no-fund --silent
    if ($LASTEXITCODE) { throw "npm ci failed" }
    npm run --silent tauri -- build --no-bundle
    if ($LASTEXITCODE) { throw "app build failed" }
} finally { Pop-Location }

$stage = Join-Path $Out $name
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force "$stage\skill" | Out-Null
Copy-Item "$repo\target\release\editstudio.exe", "$repo\target\release\editstudio-app.exe" $stage
Copy-Item "$repo\skills\editstudio" "$stage\skill" -Recurse
Copy-Item "$repo\scripts\install-release.ps1" "$stage\install.ps1"
Copy-Item "$repo\README.md", "$repo\README.pt-BR.md", "$repo\LICENSE", "$repo\NOTICE" $stage

$zip = Join-Path $Out "$name.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path "$stage\*" -DestinationPath $zip
$sha = [Security.Cryptography.SHA256]::Create()
$stream = [IO.File]::OpenRead($zip)
try { $hash = -join ($sha.ComputeHash($stream) | ForEach-Object { $_.ToString("x2") }) } finally { $stream.Dispose() }
"$hash  $name.zip" | Set-Content -Encoding ascii "$zip.sha256"
Remove-Item -Recurse -Force $stage
Write-Host "Packed $zip"
Write-Host "SHA-256 $hash"
