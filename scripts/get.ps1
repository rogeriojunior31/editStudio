# One-line install of editStudio for the current user (no admin rights):
#   irm https://github.com/rogeriojunior31/editStudio/releases/latest/download/install.ps1 | iex
# Downloads the latest release's installer, checks its SHA-256, runs it
# silently (app, `editstudio` on PATH, agent skill, Start menu entry,
# uninstaller in Settings > Apps) and checks the result with `editstudio doctor`.
# Options, as environment variables set before running it:
#   $env:EDITSTUDIO_VERSION = "0.1.0"   a given version instead of the latest
#   $env:EDITSTUDIO_DIR = "D:\Tools\editStudio"   another install folder
& {
    $ErrorActionPreference = "Stop"
    $ProgressPreference = "SilentlyContinue"   # Invoke-WebRequest is far faster without the progress bar
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    if (-not [Environment]::Is64BitOperatingSystem) { throw "editStudio needs 64-bit Windows." }
    $repo = "rogeriojunior31/editStudio"
    $api = if ($env:EDITSTUDIO_API) { $env:EDITSTUDIO_API }
           elseif ($env:EDITSTUDIO_VERSION) { "https://api.github.com/repos/$repo/releases/tags/v$($env:EDITSTUDIO_VERSION.TrimStart('v'))" }
           else { "https://api.github.com/repos/$repo/releases/latest" }
    $release = Invoke-RestMethod -Uri $api -Headers @{ "User-Agent" = "editstudio-installer" }
    $setup = $release.assets | Where-Object { $_.name -like "*-windows-x64-setup.exe" } | Select-Object -First 1
    $sum = $release.assets | Where-Object { $_.name -eq "$($setup.name).sha256" } | Select-Object -First 1
    if (-not $setup -or -not $sum) { throw "Release $($release.tag_name) has no Windows installer." }

    $temp = Join-Path ([IO.Path]::GetTempPath()) "editstudio-$([Guid]::NewGuid().ToString('N'))"
    New-Item -ItemType Directory $temp | Out-Null
    try {
        $exe = Join-Path $temp $setup.name
        Write-Host "Downloading editStudio $($release.tag_name)..."
        Invoke-WebRequest -Uri $setup.browser_download_url -OutFile $exe -UseBasicParsing
        Invoke-WebRequest -Uri $sum.browser_download_url -OutFile "$exe.sha256" -UseBasicParsing
        $expected = ([IO.File]::ReadAllText("$exe.sha256").Trim() -split "\s+")[0].ToLower()
        $sha = [Security.Cryptography.SHA256]::Create()
        $stream = [IO.File]::OpenRead($exe)
        try { $actual = -join ($sha.ComputeHash($stream) | ForEach-Object { $_.ToString("x2") }) } finally { $stream.Dispose() }
        if ($actual -ne $expected) { throw "The download does not match its SHA-256 ($actual, expected $expected). Nothing was installed." }

        Write-Host "Installing..."
        $arguments = @("/S")
        if ($env:EDITSTUDIO_DIR) { $arguments += "/D=$env:EDITSTUDIO_DIR" }   # NSIS: must be last, unquoted
        $run = Start-Process -FilePath $exe -ArgumentList $arguments -Wait -PassThru
        if ($run.ExitCode -ne 0) { throw "The installer failed (exit code $($run.ExitCode))." }
    } finally {
        Remove-Item -Recurse -Force $temp -ErrorAction SilentlyContinue
    }

    # Where it went, from its uninstall entry; then this terminal sees it too.
    $entry = Get-ChildItem HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall |
        ForEach-Object { Get-ItemProperty $_.PSPath } |
        Where-Object { $_.DisplayName -eq "editStudio" } | Select-Object -First 1
    $dir = if ($env:EDITSTUDIO_DIR) { $env:EDITSTUDIO_DIR } else { Split-Path -Parent ($entry.UninstallString.Trim('"')) }
    if (($env:Path -split ";") -notcontains $dir) { $env:Path = "$env:Path;$dir" }

    $doctor = & "$dir\editstudio.exe" doctor | ConvertFrom-Json
    if ($doctor.problems.Count) {
        Write-Warning "editStudio is installed in $dir, but doctor found problems:"
        $doctor.problems | ForEach-Object { Write-Warning "  $_" }
    } else {
        Write-Host "editStudio $($release.tag_name) is installed in $dir. Try: editstudio doctor --pretty"
        Write-Host "Uninstall it from Settings > Apps."
    }
}
