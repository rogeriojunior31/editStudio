# Builds editStudio and packs it for a release (Windows x64), into dist\:
#   editStudio-<version>-windows-x64-setup.exe  the installer (no admin rights:
#       installs for the current user, puts `editstudio` on PATH, installs the
#       agent skill, adds a Start menu entry and an uninstaller)
#   editStudio-<version>-windows-x64.zip        the same files, portable
# each with a .sha256. Needs Rust (cargo) and Node.js (npm).
# Run from anywhere: scripts\package.ps1
param([string]$Out)
$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot
if (-not $Out) { $Out = "$repo\dist" }
$version = (Select-String -Path "$repo\Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$name = "editStudio-$version-windows-x64"
# The crates' versions of each other ([workspace.dependencies]) must match.
$stale = Select-String -Path "$repo\Cargo.toml" -Pattern '^editstudio-[a-z]+ = \{.*version = "([^"]+)"' |
    Where-Object { $_.Matches[0].Groups[1].Value -ne $version }
if ($stale) { throw "Cargo.toml: bump [workspace.dependencies] to $version too:`n$($stale.Line -join "`n")" }
New-Item -ItemType Directory -Force $Out | Out-Null

function Write-Sha256($file) {
    $sha = [Security.Cryptography.SHA256]::Create()
    $stream = [IO.File]::OpenRead($file)
    try { $hash = -join ($sha.ComputeHash($stream) | ForEach-Object { $_.ToString("x2") }) } finally { $stream.Dispose() }
    "$hash  $(Split-Path -Leaf $file)" | Set-Content -Encoding ascii "$file.sha256"
    Write-Host "$(Split-Path -Leaf $file)  SHA-256 $hash"
}

Write-Host "Building the editstudio command..."
cargo build --release --locked -p editstudio --manifest-path "$repo\Cargo.toml"
if ($LASTEXITCODE) { throw "cargo build failed" }
# The installer ships the command beside the app (Tauri "external binary").
$bin = "$repo\app\src-tauri\binaries"
New-Item -ItemType Directory -Force $bin | Out-Null
Copy-Item "$repo\target\release\editstudio.exe" "$bin\editstudio-x86_64-pc-windows-msvc.exe" -Force

Write-Host "Building the review app and its installer..."
Push-Location "$repo\app"
try {
    npm ci --no-audit --no-fund --silent
    if ($LASTEXITCODE) { throw "npm ci failed" }
    npm run --silent tauri -- build --config src-tauri/tauri.bundle.json
    if ($LASTEXITCODE) { throw "app build failed" }
} finally { Pop-Location }

$setup = Get-ChildItem "$repo\target\release\bundle\nsis\*_${version}_x64-setup.exe" | Select-Object -First 1
if (-not $setup) { throw "the installer was not built" }
Copy-Item $setup.FullName "$Out\$name-setup.exe" -Force
Write-Sha256 "$Out\$name-setup.exe"
# The one-line installer (irm .../releases/latest/download/install.ps1 | iex).
Copy-Item "$repo\scripts\get.ps1" "$Out\install.ps1" -Force

$stage = Join-Path $Out $name
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item "$repo\target\release\editstudio.exe", "$repo\target\release\editstudio-app.exe" $stage
Copy-Item "$repo\scripts\install-release.ps1" "$stage\install.ps1"
Copy-Item "$repo\README.md", "$repo\README.pt-BR.md", "$repo\LICENSE", "$repo\NOTICE" $stage
$zip = "$Out\$name.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path "$stage\*" -DestinationPath $zip
Remove-Item -Recurse -Force $stage
Write-Sha256 $zip

# The Scoop manifest (bucket\editstudio.json) points at this version's zip.
$manifest = "$repo\bucket\editstudio.json"
$hash = (Get-Content "$zip.sha256").Split(" ")[0]
$json = Get-Content -Raw $manifest
$json = $json -replace '(?m)^    "version": "[^"]*"', "    `"version`": `"$version`""
# Only literal versions (digits): autoupdate's v$version placeholders stay.
$json = $json -replace 'download/v\d[^/]*/editStudio-\d[^-]*-windows-x64\.zip', "download/v$version/$name.zip"
$json = $json -replace '"hash": "[0-9a-f]{64}"', "`"hash`": `"$hash`""
[IO.File]::WriteAllText($manifest, $json)
Write-Host "bucket\editstudio.json now points at $name.zip (commit it with the release)"
