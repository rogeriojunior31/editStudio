//! `editstudio setup`: makes an installed editStudio ready for agents (the
//! installer runs it): the `editstudio` command on the user's PATH and the
//! agent skill where Claude Code finds it. `--remove` undoes both.

use crate::out::{Failure, Outcome};
use serde_json::json;
use std::path::{Path, PathBuf};

/// The skill shipped with this build: a copy of skills/editstudio/SKILL.md
/// inside the crate, so it is in the published package too.
const SKILL: &str = include_str!("../skill/SKILL.md");

pub fn setup(remove: bool, path: bool, skill: bool) -> Outcome {
    let exe = std::env::current_exe().map_err(|e| Failure::io(e.to_string()))?;
    let dir = exe.parent().ok_or_else(|| Failure::io("no folder for this executable"))?.to_path_buf();
    let path_state = if path { on_path(&dir, !remove)? } else { "skipped" };
    let skill_dir = skill_dir();
    let skill_state = match (&skill_dir, skill) {
        (_, false) => "skipped",
        (None, true) => "no home folder",
        (Some(d), true) if remove => remove_skill(d)?,
        (Some(d), true) => install_skill(d)?,
    };
    Ok(json!({
        "removed": remove,
        "path": { "dir": dir, "state": path_state },
        "skill": { "dir": skill_dir, "state": skill_state },
        "note": if path_state == "added" { Some("Open a new terminal (or restart your agent) to use `editstudio`.") } else { None },
    }))
}

fn skill_dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".claude").join("skills").join("editstudio"))
}

fn install_skill(dir: &Path) -> Result<&'static str, Failure> {
    let file = dir.join("SKILL.md");
    if std::fs::read_to_string(&file).is_ok_and(|s| s == SKILL) {
        return Ok("current");
    }
    std::fs::create_dir_all(dir).map_err(|e| Failure::io(format!("{}: {e}", dir.display())))?;
    std::fs::write(&file, SKILL).map_err(|e| Failure::io(format!("{}: {e}", file.display())))?;
    Ok("installed")
}

fn remove_skill(dir: &Path) -> Result<&'static str, Failure> {
    let file = dir.join("SKILL.md");
    if !file.exists() {
        return Ok("absent");
    }
    std::fs::remove_file(&file).map_err(|e| Failure::io(format!("{}: {e}", file.display())))?;
    // The folder goes too, unless the person put something else in it.
    let _ = std::fs::remove_dir(dir);
    Ok("removed")
}

/// Same folder, however it is written in PATH.
fn same_dir(entry: &str, dir: &Path) -> bool {
    let norm = |s: &str| s.trim().trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase();
    norm(entry) == norm(&dir.to_string_lossy())
}

/// Adds `dir` to (or removes it from) the user's PATH.
#[cfg(windows)]
fn on_path(dir: &Path, add: bool) -> Result<&'static str, Failure> {
    let (kind, current) = user_path::read().map_err(|e| Failure::io(format!("reading the user PATH: {e}")))?;
    let entries: Vec<&str> = current.split(';').filter(|e| !e.trim().is_empty()).collect();
    let present = entries.iter().any(|e| same_dir(e, dir));
    let next: Vec<String> = match (add, present) {
        (true, true) => return Ok("already"),
        (false, false) => return Ok("absent"),
        (true, false) => entries.iter().map(|e| e.to_string()).chain([dir.to_string_lossy().into_owned()]).collect(),
        (false, true) => entries.iter().filter(|e| !same_dir(e, dir)).map(|e| e.to_string()).collect(),
    };
    user_path::write(kind, &next.join(";")).map_err(|e| Failure::io(format!("writing the user PATH: {e}")))?;
    Ok(if add { "added" } else { "removed" })
}

#[cfg(not(windows))]
fn on_path(_dir: &Path, _add: bool) -> Result<&'static str, Failure> {
    Ok("not on Windows: add the folder to PATH yourself")
}

/// HKCU\Environment\Path, keeping its registry type (usually REG_EXPAND_SZ,
/// so entries like %USERPROFILE%\bin keep working).
#[cfg(windows)]
mod user_path {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, LPARAM, WPARAM};
    use windows::Win32::System::Registry::*;
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};

    fn key() -> windows::core::Result<HKEY> {
        let mut key = HKEY::default();
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, w!("Environment"), None, KEY_READ | KEY_WRITE, &mut key).ok()? };
        Ok(key)
    }

    pub fn read() -> windows::core::Result<(REG_VALUE_TYPE, String)> {
        let key = key()?;
        let (mut kind, mut len) = (REG_VALUE_TYPE::default(), 0u32);
        let found = unsafe { RegQueryValueExW(key, w!("Path"), None, Some(&mut kind), None, Some(&mut len)) };
        if found == ERROR_FILE_NOT_FOUND {
            unsafe { let _ = RegCloseKey(key); }
            return Ok((REG_EXPAND_SZ, String::new()));
        }
        found.ok()?;
        let mut buf = vec![0u16; (len as usize).div_ceil(2)];
        let read = unsafe { RegQueryValueExW(key, w!("Path"), None, Some(&mut kind), Some(buf.as_mut_ptr().cast()), Some(&mut len)) };
        unsafe { let _ = RegCloseKey(key); }
        read.ok()?;
        let text = String::from_utf16_lossy(&buf);
        Ok((kind, text.trim_end_matches('\0').to_owned()))
    }

    pub fn write(kind: REG_VALUE_TYPE, value: &str) -> windows::core::Result<()> {
        let key = key()?;
        let wide: Vec<u16> = value.encode_utf16().chain([0]).collect();
        let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2) };
        let kind = if kind == REG_SZ || kind == REG_EXPAND_SZ { kind } else { REG_EXPAND_SZ };
        let set = unsafe { RegSetValueExW(key, w!("Path"), None, kind, Some(bytes)) };
        unsafe { let _ = RegCloseKey(key); }
        set.ok()?;
        // Tell Explorer, so new terminals see the change without signing out.
        let area = HSTRING::from("Environment");
        unsafe {
            SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(PCWSTR(area.as_ptr()).0 as isize), SMTO_ABORTIFHUNG, 3000, None);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_skill_is_the_repository_skill() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/editstudio/SKILL.md");
        if let Ok(skill) = std::fs::read_to_string(repo) {
            assert!(skill == SKILL, "copy skills/editstudio/SKILL.md to crates/editstudio-cli/skill/SKILL.md");
        }
    }

    #[test]
    fn path_entries_match_however_they_are_written() {
        let dir = Path::new(r"C:\Users\me\AppData\Local\editStudio");
        assert!(same_dir(r"c:\users\me\appdata\local\editstudio\", dir));
        assert!(same_dir("C:/Users/me/AppData/Local/editStudio", dir));
        assert!(!same_dir(r"C:\Users\me\AppData\Local\editStudio2", dir));
    }
}
