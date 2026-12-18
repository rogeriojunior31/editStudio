//! `editstudio update`: finds out how this editStudio was installed and
//! updates it the same way: the installer, the portable zip, Scoop, Cargo
//! (crates.io), or a clone of the repository (its own command, never run).
//! The new files go in after every editStudio program in the folder has
//! exited, by a small script that waits for them.

use crate::out::{Failure, Outcome};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Duration;

const SITE: &str = "https://github.com/rogeriojunior31/editStudio";

/// How this copy was installed.
#[derive(Debug, PartialEq)]
pub enum Install {
    /// The setup .exe: its uninstaller sits beside the programs.
    Installer,
    /// `scoop install editstudio`.
    Scoop,
    /// `cargo install editstudio`.
    Cargo,
    /// `scripts\install.ps1` in a clone: the repository it was built from.
    Source(PathBuf),
    /// The zip's install.ps1, or the unzipped folder itself.
    Portable,
    /// Anything else (a development build).
    Unknown,
}

impl Install {
    pub fn name(&self) -> &'static str {
        match self {
            Install::Installer => "installer",
            Install::Scoop => "scoop",
            Install::Cargo => "cargo",
            Install::Source(_) => "source",
            Install::Portable => "portable",
            Install::Unknown => "unknown",
        }
    }
}

/// The folder of the running program, and how it got there.
pub fn this_install() -> Option<(PathBuf, Install)> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    let cargo = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(|h| PathBuf::from(h).join(".cargo")));
    let kind = detect(&dir, cargo.as_deref());
    Some((dir, kind))
}

pub(crate) fn detect(dir: &Path, cargo_home: Option<&Path>) -> Install {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let lower = dir.to_string_lossy().replace('/', "\\").to_lowercase();
    if lower.contains("\\scoop\\apps\\editstudio\\") {
        return Install::Scoop;
    }
    if dir.join("uninstall.exe").is_file() {
        return Install::Installer;
    }
    if let Some(home) = cargo_home.filter(|h| real(&h.join("bin")) == real(dir)) {
        // Cargo's record of what it installed, and from where.
        let record = std::fs::read_to_string(home.join(".crates2.json")).unwrap_or_default();
        let record: serde_json::Value = serde_json::from_str(&record).unwrap_or_default();
        let key = record["installs"].as_object().and_then(|i| i.keys().find(|k| k.starts_with("editstudio ")).cloned());
        return match key {
            Some(k) if k.contains("(path+file:///") => {
                let path = k.split("(path+file:///").nth(1).unwrap_or_default().trim_end_matches(')');
                let crate_dir = PathBuf::from(percent_decoded(path).replace('/', std::path::MAIN_SEPARATOR_STR));
                // crates/editstudio-cli -> the repository.
                Install::Source(crate_dir.parent().and_then(Path::parent).map_or(crate_dir.clone(), Path::to_path_buf))
            }
            Some(_) => Install::Cargo,
            None => Install::Unknown,
        };
    }
    // A build in a Cargo workspace (target\debug, target\release) is not an install.
    let built = dir.ancestors().skip(1).any(|a| a.join("Cargo.toml").is_file());
    if !built && dir.join("editstudio-app.exe").is_file() && dir.join("editstudio.exe").is_file() {
        return Install::Portable;
    }
    Install::Unknown
}

fn percent_decoded(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn site() -> String {
    // Overridable for testing against a copy of the releases (as scripts/get.ps1).
    std::env::var("EDITSTUDIO_SITE").map(|s| s.trim_end_matches('/').to_owned()).unwrap_or_else(|_| SITE.to_owned())
}

fn agent(redirects: u32, timeout: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .max_redirects(redirects)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(timeout)))
        .user_agent("editstudio")
        .build()
        .into()
}

/// The latest release's version: /releases/latest redirects to its tag (no
/// API, so no rate limit).
pub fn latest() -> Result<String, String> {
    let url = format!("{}/releases/latest", site());
    let response = agent(0, 8).get(&url).call().map_err(|e| format!("could not reach {url}: {e}"))?;
    let location = response.headers().get("location").and_then(|l| l.to_str().ok()).unwrap_or_default();
    location
        .rsplit_once("/tag/")
        .map(|(_, tag)| tag.trim_start_matches('v').to_owned())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "could not find the latest editStudio release".to_owned())
}

/// Whether `latest` is newer than `current` (x.y.z, numerically).
pub fn newer(latest: &str, current: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> { v.split(['-', '+']).next().unwrap_or(v).split('.').map(|p| p.parse().unwrap_or(0)).collect() };
    parts(latest) > parts(current)
}

/// What `doctor` and the app show: this version, the latest one, and how to update.
pub fn status() -> serde_json::Value {
    let current = env!("CARGO_PKG_VERSION");
    let (dir, kind) = this_install().unwrap_or((PathBuf::new(), Install::Unknown));
    let latest = if std::env::var_os("EDITSTUDIO_NO_UPDATE_CHECK").is_some() { Err("check turned off".into()) } else { latest() };
    let outdated = latest.as_ref().is_ok_and(|l| newer(l, current));
    json!({
        "version": current,
        "latest": latest.as_ref().ok(),
        "outdated": outdated,
        "install": { "kind": kind.name(), "dir": dir },
        // The envelope's `command` is the command that ran; this is the one that updates.
        "updateWith": how(&kind),
        "error": latest.err(),
    })
}

/// The command that updates this kind of install by hand.
fn how(kind: &Install) -> String {
    match kind {
        Install::Installer | Install::Portable => "editstudio update".into(),
        Install::Scoop => "scoop update editstudio".into(),
        Install::Cargo => "cargo install editstudio --locked".into(),
        Install::Source(repo) => format!("git -C \"{0}\" pull; & \"{0}\\scripts\\install.ps1\"", repo.display()),
        Install::Unknown => format!("download it from {}/releases/latest", site()),
    }
}

/// `editstudio update [--check]`.
pub fn update(check: bool) -> Outcome {
    let mut report = status();
    if let Some(e) = report["error"].as_str() {
        return Err(Failure::new("update_failed", 8, e.to_owned()));
    }
    if check || !report["outdated"].as_bool().unwrap_or(false) {
        report["state"] = json!(if report["outdated"].as_bool().unwrap_or(false) { "available" } else { "current" });
        return Ok(report);
    }
    let (dir, kind) = this_install().ok_or_else(|| Failure::io("no folder for this executable"))?;
    let latest = report["latest"].as_str().unwrap_or_default().to_owned();
    let started = start(&dir, &kind, &latest)?;
    report["state"] = json!(if started { "started" } else { "manual" });
    report["note"] = json!(if started {
        format!("editStudio {latest} installs as soon as every editStudio window and command from {} has closed; the log is in %TEMP%\\editstudio-update.log.", dir.display())
    } else {
        format!("This copy was built from source or installed by hand: run `{}`.", how(&kind))
    });
    Ok(report)
}

/// Downloads what this kind of install needs and starts the script that puts
/// it in place. False: nothing to start (update by hand).
pub fn start(dir: &Path, kind: &Install, version: &str) -> Result<bool, Failure> {
    let work = std::env::temp_dir().join(format!("editstudio-update-{version}"));
    std::fs::create_dir_all(&work).map_err(|e| Failure::io(e.to_string()))?;
    let q = |p: &Path| format!("'{}'", p.display().to_string().replace('\'', "''"));
    let step = match kind {
        Install::Installer => {
            let setup = download(&work, &format!("editStudio-{version}-windows-x64-setup.exe"), version)?;
            // NSIS: /D must come last, unquoted.
            format!("$run = Start-Process -FilePath {} -ArgumentList '/S', '/D={}' -Wait -PassThru; if ($run.ExitCode) {{ throw \"the installer failed ($($run.ExitCode))\" }}", q(&setup), dir.display())
        }
        Install::Portable => {
            let zip = download(&work, &format!("editStudio-{version}-windows-x64.zip"), version)?;
            let unzipped = work.join("files");
            format!(
                // tar (in Windows since 10 1803): Expand-Archive breaks on some Windows PowerShell 5.1 setups.
                "New-Item -ItemType Directory -Force {1} | Out-Null; & \"$env:SystemRoot\\System32\\tar.exe\" -xf {0} -C {1}; if ($LASTEXITCODE) {{ throw 'could not unzip the update' }}; & (Join-Path {1} 'install.ps1') -Dir {2}",
                q(&zip),
                q(&unzipped),
                q(dir)
            )
        }
        Install::Scoop => "scoop update editstudio".into(),
        Install::Cargo => "cargo install editstudio --locked; if ($LASTEXITCODE) { throw 'cargo install failed' }".into(),
        Install::Source(_) | Install::Unknown => return Ok(false),
    };
    let script = format!(
        r#"$ErrorActionPreference = 'Stop'
Start-Transcript -Path (Join-Path $env:TEMP 'editstudio-update.log') | Out-Null
try {{
    $dir = {dir}
    # Wait (up to an hour) for every editStudio program in the folder to exit.
    $until = (Get-Date).AddHours(1)
    while ((Get-Process editstudio, editstudio-app -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -and $_.Path.StartsWith($dir, 'OrdinalIgnoreCase') }}) -and (Get-Date) -lt $until) {{ Start-Sleep -Seconds 2 }}
    {step}
    Write-Host 'editStudio {version} is installed.'
}} catch {{ Write-Host "The update failed: $_" }} finally {{ Stop-Transcript | Out-Null }}
"#,
        dir = q(dir),
    );
    let file = work.join("update.ps1");
    std::fs::write(&file, script).map_err(|e| Failure::io(e.to_string()))?;
    let mut command = std::process::Command::new("powershell");
    command.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(&file);
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP: its own hidden console (PowerShell
        // quits at once without one, so no DETACHED_PROCESS), and out of the terminal's
        // job when allowed (CREATE_BREAKAWAY_FROM_JOB), so closing it does not stop the update.
        const FLAGS: u32 = 0x0800_0000 | 0x0000_0200;
        if command.creation_flags(FLAGS | 0x0100_0000).spawn().is_ok() {
            return Ok(true);
        }
        command.creation_flags(FLAGS);
    }
    command.spawn().map_err(|e| Failure::io(format!("could not start the update: {e}")))?;
    Ok(true)
}

/// Downloads a release file and checks it against its published SHA-256.
fn download(work: &Path, name: &str, version: &str) -> Result<PathBuf, Failure> {
    use sha2::{Digest, Sha256};
    let url = format!("{}/releases/download/v{version}/{name}", site());
    let get = |url: &str| -> Result<Vec<u8>, Failure> {
        let response =
            agent(5, 600).get(url).call().map_err(|e| Failure::new("update_failed", 8, format!("could not download {url}: {e}")))?;
        if !response.status().is_success() {
            return Err(Failure::new("update_failed", 8, format!("could not download {url}: HTTP {}", response.status())));
        }
        response
            .into_body()
            .with_config()
            .limit(512 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| Failure::new("update_failed", 8, format!("download of {url} interrupted: {e}")))
    };
    let expected = String::from_utf8_lossy(&get(&format!("{url}.sha256"))?).split_whitespace().next().unwrap_or_default().to_lowercase();
    let bytes = get(&url)?;
    let actual: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    if actual != expected {
        return Err(Failure::new(
            "update_failed",
            8,
            format!("{name} does not match its SHA-256 ({actual}, expected {expected}); nothing was installed"),
        ));
    }
    let file = work.join(name);
    std::fs::write(&file, bytes).map_err(|e| Failure::io(e.to_string()))?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(newer("0.10.0", "0.9.3"));
        assert!(newer("1.0.0", "0.99.99"));
        assert!(!newer("0.1.0", "0.1.0"));
        assert!(!newer("0.1.0", "0.2.0"));
        assert!(!newer("0.2.0-beta.1", "0.2.0"));
    }

    #[test]
    fn each_kind_of_install_is_recognized() {
        let root = std::env::temp_dir().join(format!("editstudio-install-kinds-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = |p: &str, files: &[&str]| {
            let d = root.join(p);
            std::fs::create_dir_all(&d).unwrap();
            for f in files {
                std::fs::write(d.join(f), "").unwrap();
            }
            d
        };
        let both = ["editstudio.exe", "editstudio-app.exe"];
        let installer = folder("Programs/editStudio", &["editstudio.exe", "editstudio-app.exe", "uninstall.exe"]);
        assert_eq!(detect(&installer, None), Install::Installer);
        let portable = folder("Tools/editStudio", &both);
        assert_eq!(detect(&portable, None), Install::Portable);
        let scoop = folder("scoop/apps/editstudio/current", &both);
        assert_eq!(detect(&scoop, None), Install::Scoop);
        let build = folder("repo/target/debug", &both);
        std::fs::write(root.join("repo/Cargo.toml"), "").unwrap();
        assert_eq!(detect(&build, None), Install::Unknown);

        let cargo = root.join("cargo");
        let bin = folder("cargo/bin", &both);
        let record = |key: &str| std::fs::write(cargo.join(".crates2.json"), json!({ "installs": { key: {} } }).to_string()).unwrap();
        record("editstudio 0.1.0 (registry+https://github.com/rust-lang/crates.io-index)");
        assert_eq!(detect(&bin, Some(&cargo)), Install::Cargo);
        record("editstudio 0.1.0 (path+file:///C:/Users/me/My%20Code/editStudio/crates/editstudio-cli)");
        assert_eq!(detect(&bin, Some(&cargo)), Install::Source(PathBuf::from("C:/Users/me/My Code/editStudio")));
        let _ = std::fs::remove_dir_all(&root);
    }
}
