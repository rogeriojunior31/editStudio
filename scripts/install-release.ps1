# Installs editStudio from this release folder, for the current user:
#   - editstudio.exe and the review app into %LOCALAPPDATA%\Programs\editStudio,
#     added to your user PATH so agents can run `editstudio`,
#   - the agent skill for Claude Code (~/.claude/skills/editstudio).
# Run it from the unzipped folder: powershell -ExecutionPolicy Bypass -File install.ps1
param(
    [string]$Dir = "$env:LOCALAPPDATA\Programs\editStudio",
    [switch]$NoPath,
    [switch]$NoSkill
)
$ErrorActionPreference = "Stop"
$here = $PSScriptRoot

New-Item -ItemType Directory -Force $Dir | Out-Null
try {
    Copy-Item "$here\editstudio.exe", "$here\editstudio-app.exe" $Dir -Force
} catch {
    throw "Could not replace the files in $Dir. Close any open editStudio window and run this again."
}
Write-Host "Installed to $Dir"

if (-not $NoPath) {
    $path = [Environment]::GetEnvironmentVariable("Path", "User")
    $parts = @($path -split ";" | Where-Object { $_ })
    if ($parts -notcontains $Dir) {
        [Environment]::SetEnvironmentVariable("Path", (($parts + $Dir) -join ";"), "User")
        Write-Host "Added $Dir to your PATH (new terminals will see it)."
    }
    $env:Path = "$env:Path;$Dir"
}

if (-not $NoSkill) {
    $skill = "$env:USERPROFILE\.claude\skills\editstudio"
    New-Item -ItemType Directory -Force $skill | Out-Null
    Copy-Item "$here\skill\editstudio\*" $skill -Recurse -Force
    Write-Host "Installed the Claude Code skill to $skill"
}

Write-Host "Checking the setup:"
& "$Dir\editstudio.exe" doctor --pretty
