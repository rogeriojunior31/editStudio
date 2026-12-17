# Installs editStudio for the current user (Windows):
#   - the `editstudio` command agents run (into Cargo's bin folder),
#   - the review app beside it, where `editstudio review` finds it,
#   - the agent skill for Claude Code (~/.claude/skills/editstudio).
# Needs Rust (cargo) and Node.js (npm). Run from anywhere: scripts\install.ps1
$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot

Write-Host "Building the editstudio command..."
cargo install --quiet --locked --path "$repo\crates\editstudio-cli"
if ($LASTEXITCODE) { throw "cargo install failed" }

Write-Host "Building the review app..."
Push-Location "$repo\app"
try {
    npm ci --no-audit --no-fund --silent
    if ($LASTEXITCODE) { throw "npm ci failed" }
    npm run --silent tauri -- build --no-bundle
    if ($LASTEXITCODE) { throw "app build failed" }
} finally { Pop-Location }

$bin = if ($env:CARGO_HOME) { "$env:CARGO_HOME\bin" } else { "$env:USERPROFILE\.cargo\bin" }
$app = "$bin\editstudio-app.exe"
try {
    Copy-Item "$repo\target\release\editstudio-app.exe" $app -Force
} catch {
    throw "Could not replace $app. Close any open editStudio window and run this again."
}

$skill = "$env:USERPROFILE\.claude\skills\editstudio"
New-Item -ItemType Directory -Force $skill | Out-Null
Copy-Item "$repo\skills\editstudio\*" $skill -Recurse -Force

Write-Host "Installed. Checking the setup:"
& "$bin\editstudio.exe" doctor --pretty
