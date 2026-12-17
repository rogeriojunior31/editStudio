# Installs editStudio from this portable folder, for the current user (the
# setup .exe does the same with a Start menu entry and an uninstaller):
#   - editstudio.exe and the review app into %LOCALAPPDATA%\Programs\editStudio,
#   - `editstudio setup`: that folder on your user PATH, the Claude Code skill.
# Run it from the unzipped folder: powershell -ExecutionPolicy Bypass -File install.ps1
param(
    [string]$Dir = "$env:LOCALAPPDATA\Programs\editStudio",
    [switch]$NoPath,
    [switch]$NoSkill
)
$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force $Dir | Out-Null
try {
    Copy-Item "$PSScriptRoot\editstudio.exe", "$PSScriptRoot\editstudio-app.exe" $Dir -Force
} catch {
    throw "Could not replace the files in $Dir. Close any open editStudio window and run this again."
}
Write-Host "Installed to $Dir"
$options = @()
if ($NoPath) { $options += "--no-path" }
if ($NoSkill) { $options += "--no-skill" }
& "$Dir\editstudio.exe" setup @options --pretty
& "$Dir\editstudio.exe" doctor --pretty
