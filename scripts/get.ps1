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
    # Overridable for testing against a copy of the releases.
    $site = if ($env:EDITSTUDIO_SITE) { $env:EDITSTUDIO_SITE.TrimEnd("/") } else { "https://github.com/rogeriojunior31/editStudio" }
    $version = $env:EDITSTUDIO_VERSION
    if (-not $version) {
        # /releases/latest redirects to /releases/tag/vX.Y.Z (no API, so no rate limit).
        $request = [Net.HttpWebRequest]::Create("$site/releases/latest")
        $request.AllowAutoRedirect = $false
        $request.UserAgent = "editstudio-installer"
        $response = $request.GetResponse()
        try { $location = $response.Headers["Location"] } finally { $response.Close() }
        if ($location -notmatch '/tag/v?([^/]+)$') { throw "Could not find the latest editStudio release (is there one yet?)." }
        $version = $Matches[1]
    }
    $version = $version.TrimStart("v")
    $tag = "v$version"
    $file = "editStudio-$version-windows-x64-setup.exe"
    $url = "$site/releases/download/$tag/$file"

    $temp = Join-Path ([IO.Path]::GetTempPath()) "editstudio-$([Guid]::NewGuid().ToString('N'))"
    New-Item -ItemType Directory $temp | Out-Null
    try {
        $exe = Join-Path $temp $file
        Write-Host "Downloading editStudio $tag..."
        try {
            Invoke-WebRequest -Uri $url -OutFile $exe -UseBasicParsing
            Invoke-WebRequest -Uri "$url.sha256" -OutFile "$exe.sha256" -UseBasicParsing
        } catch { throw "Could not download $url ($($_.Exception.Message))." }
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
        Write-Host "editStudio $tag is installed in $dir. Try: editstudio doctor --pretty"
        Write-Host "Uninstall it from Settings > Apps."
    }
}
