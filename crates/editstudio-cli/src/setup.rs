//! `editstudio setup`: makes an installed editStudio ready for agents (the
//! installer runs it): the `editstudio` command on the user's PATH, the agent
//! skill where Claude Code finds it and in the shared Agent Skills folder
//! (Codex, Antigravity CLI and desktop app), and the MCP server
//! in the other installed clients (see mcp_clients). `--remove` undoes all three.

use crate::out::{Failure, Outcome};
use serde_json::json;
use std::path::{Path, PathBuf};

/// The skill shipped with this build: a copy of skills/editstudio inside the
/// crate, so it is in the published package too. SKILL.md first.
pub(crate) const SKILL_FILES: &[(&str, &str)] = &[
    ("SKILL.md", include_str!("../skill/SKILL.md")),
    ("references/capture.md", include_str!("../skill/references/capture.md")),
    ("references/feedback.md", include_str!("../skill/references/feedback.md")),
    ("references/fixing.md", include_str!("../skill/references/fixing.md")),
    ("references/options.md", include_str!("../skill/references/options.md")),
    ("references/troubleshooting.md", include_str!("../skill/references/troubleshooting.md")),
    ("agents/openai.yaml", include_str!("../skill/agents/openai.yaml")),
];

/// `codex`: show skill descriptions to Codex (`Some(true)`), leave them as they
/// are (`Some(false)`), or ask when run in a terminal (`None`).
pub fn setup(remove: bool, path: bool, skill: bool, mcp: bool, codex: Option<bool>) -> Outcome {
    let exe = std::env::current_exe().map_err(|e| Failure::io(e.to_string()))?;
    let dir = exe.parent().ok_or_else(|| Failure::io("no folder for this executable"))?.to_path_buf();
    let path_state = if path { on_path(&dir, !remove)? } else { "skipped" };
    let mut skills = Vec::new();
    for (agent, skill_dir) in skill_dirs() {
        let state = match skill {
            false => "skipped",
            true if remove => remove_skill(&skill_dir, &dir)?,
            true => install_skill(&skill_dir)?,
        };
        skills.push(json!({ "agent": agent, "dir": skill_dir, "state": state }));
    }
    let codex = if skill && !remove { codex_descriptions(codex) } else { "skipped" };
    let clients = if mcp { crate::mcp_clients::register(&exe, remove) } else { Vec::new() };
    let changed: Vec<&str> =
        clients.iter().filter(|c| matches!(c["state"].as_str(), Some("added" | "updated"))).filter_map(|c| c["client"].as_str()).collect();
    let changed: Vec<&str> = changed.iter().enumerate().filter(|(i, c)| !changed[..*i].contains(c)).map(|(_, c)| *c).collect();
    let mut notes = Vec::new();
    if path_state == "added" {
        notes.push("Open a new terminal (or restart your agent) to use `editstudio`.".to_owned());
    }
    if codex == "hidden" {
        notes.push(CODEX_HIDDEN.to_owned());
    }
    if codex == "enabled" {
        notes.push("Restart Codex to see the skill descriptions.".to_owned());
    }
    if !changed.is_empty() {
        notes.push(format!("Restart {} to load the editstudio MCP server.", changed.join(", ")));
    }
    Ok(json!({
        "removed": remove,
        "path": { "dir": dir, "state": path_state },
        // Claude Code's, as before; `skills` has every agent's.
        "skill": skills.first().map_or(json!({ "dir": null, "state": "no home folder" }), |s| json!({ "dir": s["dir"], "state": s["state"] })),
        "skills": skills,
        // Whether Codex shows agents the skills' descriptions (see CODEX_HIDDEN).
        "codexSkillDescriptions": codex,
        "mcp": if mcp { json!(clients) } else { json!("skipped") },
        "note": (!notes.is_empty()).then(|| notes.join(" ")),
    }))
}

/// Where agents find the skill: Claude Code's folder always (first), and the
/// user folder of the Agent Skills standard, ~/.agents/skills, which Codex and
/// Antigravity (CLI and desktop app) read, when one of them is installed. One
/// copy there: a second one would show twice.
pub(crate) fn skill_dirs() -> Vec<(&'static str, PathBuf)> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let Some(home) = env("USERPROFILE").or_else(|| env("HOME")) else {
        return Vec::new();
    };
    let mut dirs = vec![("Claude Code", home.join(".claude").join("skills").join("editstudio"))];
    let codex = env("CODEX_HOME").unwrap_or_else(|| home.join(".codex")).is_dir();
    let antigravity = ["config", "antigravity-cli", "antigravity"].iter().any(|d| home.join(".gemini").join(d).is_dir());
    if codex || antigravity || home.join(".agents").join("skills").is_dir() {
        dirs.push(("Codex and Antigravity", home.join(".agents").join("skills").join("editstudio")));
    }
    dirs
}

/// Codex 0.176+ lists skills to the model by name only, so it rarely picks
/// one on its own; `omit_skill_descriptions = false` under [features] brings
/// the descriptions back (for every skill, not only this one).
pub(crate) const CODEX_HIDDEN: &str = "Codex lists skills by name only, so it may not use editStudio on its own: run `editstudio setup --codex-skill-descriptions` (sets omit_skill_descriptions = false under [features] in ~/.codex/config.toml), or mention $editstudio in your prompt.";

fn codex_config() -> Option<PathBuf> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let dir = env("CODEX_HOME").or_else(|| env("USERPROFILE").or_else(|| env("HOME")).map(|h| h.join(".codex")))?;
    dir.is_dir().then(|| dir.join("config.toml"))
}

/// `absent` (no Codex), `shown`, `hidden`, `enabled` (shown now) or `skipped: ...`.
pub(crate) fn codex_state() -> String {
    let Some(file) = codex_config() else { return "absent".into() };
    match read_codex(&file) {
        Ok((doc, _)) if shows_descriptions(&doc) => "shown".into(),
        Ok(_) => "hidden".into(),
        Err(e) => e,
    }
}

fn read_codex(file: &Path) -> Result<(toml_edit::DocumentMut, bool), String> {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("skipped: {e}")),
    };
    let doc = text.parse::<toml_edit::DocumentMut>().map_err(|_| "skipped: config.toml is not valid TOML".to_string())?;
    if doc.get("features").is_some_and(|f| !f.is_table_like()) {
        return Err("skipped: features is not a table".into());
    }
    Ok((doc, text.contains("\r\n")))
}

fn shows_descriptions(doc: &toml_edit::DocumentMut) -> bool {
    doc.get("features").and_then(|f| f.get("omit_skill_descriptions")).and_then(|v| v.as_bool()) == Some(false)
}

fn codex_descriptions(choice: Option<bool>) -> &'static str {
    let Some(file) = codex_config() else { return "absent" };
    codex_descriptions_in(&file, choice)
}

fn codex_descriptions_in(file: &Path, choice: Option<bool>) -> &'static str {
    use std::io::{BufRead, IsTerminal, Write};
    let Ok((mut doc, crlf)) = read_codex(file) else { return "skipped: config.toml could not be edited safely" };
    if shows_descriptions(&doc) {
        return "shown";
    }
    let yes = choice.unwrap_or_else(|| {
        if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
            return false;
        }
        eprint!(
            "Codex lists skills to its model by name only, so it may not use editStudio on its own.\n\
             Show it the skills' descriptions (omit_skill_descriptions = false in {})? [Y/n] ",
            file.display()
        );
        let _ = std::io::stderr().flush();
        let mut answer = String::new();
        let _ = std::io::stdin().lock().read_line(&mut answer);
        !answer.trim().to_lowercase().starts_with('n')
    });
    if !yes {
        return "hidden";
    }
    if doc.get("features").is_none() {
        doc.insert("features", toml_edit::Item::Table(toml_edit::Table::new()));
    }
    doc["features"]["omit_skill_descriptions"] = toml_edit::value(false);
    let mut text = doc.to_string();
    if crlf {
        text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    match crate::mcp_clients::write(file, &text) {
        Ok(()) => "enabled",
        Err(_) => "skipped: config.toml could not be written",
    }
}

/// Beside the skill: a fingerprint of the text setup wrote, so a later setup
/// can tell its own (unchanged) files from ones the person edited.
const MARK: &str = ".editstudio-installed";

/// FNV-1a: stable across builds, unlike std's hasher.
fn fingerprint(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3));
    format!("{hash:016x}")
}

/// The skill's files as one text: SKILL.md, then each other file present. A
/// SKILL.md alone is its own text, so marks from single-file installs still match.
fn joined(files: impl Iterator<Item = (&'static str, String)>) -> String {
    files.fold(String::new(), |mut all, (name, text)| {
        if name != "SKILL.md" {
            all.push_str(&format!("\0{name}\0"));
        }
        all.push_str(&text);
        all
    })
}

fn shipped() -> String {
    joined(SKILL_FILES.iter().map(|(name, text)| (*name, (*text).to_owned())))
}

/// What is installed in `dir`, or None without a SKILL.md.
fn installed(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join("SKILL.md")).ok()?;
    Some(joined(SKILL_FILES.iter().filter_map(|(name, _)| Some((*name, std::fs::read_to_string(dir.join(name)).ok()?)))))
}

/// Unchanged since setup wrote it (or identical to this build's), so it is ours to replace or remove.
fn untouched(dir: &Path, text: &str) -> bool {
    text == shipped() || std::fs::read_to_string(dir.join(MARK)).is_ok_and(|m| m.trim() == fingerprint(text))
}

/// The skill was written by hand when it differs and no mark says setup wrote it.
pub(crate) fn skill_state(dir: &Path) -> &'static str {
    match installed(dir) {
        None => "absent",
        Some(text) if text == shipped() => "current",
        Some(text) if untouched(dir, &text) || !dir.join(MARK).exists() => "outdated",
        Some(_) => "edited",
    }
}

fn install_skill(dir: &Path) -> Result<&'static str, Failure> {
    let state = skill_state(dir);
    let io = |e: std::io::Error| Failure::io(format!("{}: {e}", dir.display()));
    match state {
        "current" => {}
        "edited" => return Ok("kept: it was edited"),
        _ => {
            for (name, text) in SKILL_FILES {
                let file = dir.join(name);
                std::fs::create_dir_all(file.parent().unwrap_or(dir)).map_err(io)?;
                std::fs::write(file, text).map_err(io)?;
            }
        }
    }
    std::fs::write(dir.join(MARK), fingerprint(&shipped())).map_err(io)?;
    Ok(match state {
        "current" => "current",
        "outdated" => "updated",
        _ => "installed",
    })
}

/// Removes the skill, unless another editStudio install still uses it (Cargo,
/// Scoop and the installer can sit side by side) or the person edited it.
fn remove_skill(dir: &Path, own: &Path) -> Result<&'static str, Failure> {
    let Some(text) = installed(dir) else {
        return Ok("absent");
    };
    if other_install(own) {
        return Ok("kept: another editstudio install uses it");
    }
    if !untouched(dir, &text) {
        return Ok("kept: it was edited");
    }
    for (name, _) in SKILL_FILES.iter().rev() {
        let file = dir.join(name);
        if file.exists() {
            std::fs::remove_file(&file).map_err(|e| Failure::io(format!("{}: {e}", file.display())))?;
        }
    }
    let _ = std::fs::remove_file(dir.join(MARK));
    // The folders go too, unless the person put something else in them.
    let _ = std::fs::remove_dir(dir.join("references"));
    let _ = std::fs::remove_dir(dir.join("agents"));
    let _ = std::fs::remove_dir(dir);
    Ok("removed")
}

/// Another `editstudio` on PATH, outside this install's folder. A Scoop shim
/// (editstudio.shim beside it) counts as the install it points to.
fn other_install(own: &Path) -> bool {
    let exe = if cfg!(windows) { "editstudio.exe" } else { "editstudio" };
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let own = real(own);
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|d| {
            if !d.join(exe).is_file() {
                return false;
            }
            let target = shim_target(&d.join("editstudio.shim")).and_then(|t| t.parent().map(Path::to_path_buf));
            real(target.as_deref().unwrap_or(&d)) != own
        })
    })
}

/// The program a Scoop shim runs: its `path = "..."` line.
fn shim_target(shim: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(shim).ok()?;
    let line = text.lines().find_map(|l| l.trim().strip_prefix("path"))?;
    Some(PathBuf::from(line.trim_start().strip_prefix('=')?.trim().trim_matches('"')))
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
            unsafe {
                let _ = RegCloseKey(key);
            }
            return Ok((REG_EXPAND_SZ, String::new()));
        }
        found.ok()?;
        let mut buf = vec![0u16; (len as usize).div_ceil(2)];
        let read = unsafe { RegQueryValueExW(key, w!("Path"), None, Some(&mut kind), Some(buf.as_mut_ptr().cast()), Some(&mut len)) };
        unsafe {
            let _ = RegCloseKey(key);
        }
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
        unsafe {
            let _ = RegCloseKey(key);
        }
        set.ok()?;
        // Tell Explorer, so new terminals see the change without signing out.
        let area = HSTRING::from("Environment");
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(PCWSTR(area.as_ptr()).0 as isize),
                SMTO_ABORTIFHUNG,
                3000,
                None,
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_shows_codex_the_skill_descriptions_keeping_the_rest_of_its_config() {
        let dir = std::env::temp_dir().join(format!("editstudio-codex-features-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.toml");
        std::fs::write(&file, "model = \"x\" # mine\r\n\r\n[features]\r\nhooks = true\r\n").unwrap();
        assert_eq!(codex_descriptions_in(&file, Some(false)), "hidden");
        assert_eq!(codex_descriptions_in(&file, Some(true)), "enabled");
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(text, "model = \"x\" # mine\r\n\r\n[features]\r\nhooks = true\r\nomit_skill_descriptions = false\r\n");
        assert_eq!(codex_descriptions_in(&file, Some(true)), "shown");
        // No config yet: one is made.
        std::fs::remove_file(&file).unwrap();
        assert_eq!(codex_descriptions_in(&file, Some(true)), "enabled");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "[features]\nomit_skill_descriptions = false\n");
        std::fs::write(&file, "features = 1\n").unwrap();
        assert!(codex_descriptions_in(&file, Some(true)).starts_with("skipped"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_embedded_skill_is_the_repository_skill() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/editstudio");
        if !repo.is_dir() {
            return;
        }
        for (name, text) in SKILL_FILES {
            let file = std::fs::read_to_string(repo.join(name)).unwrap_or_default();
            assert!(&file == text, "copy skills/editstudio/{name} to crates/editstudio-cli/skill/{name}");
        }
        // Every file of the repository's skill is shipped.
        let mut found = Vec::new();
        for dir in [repo.clone(), repo.join("references"), repo.join("agents")] {
            for entry in std::fs::read_dir(dir).unwrap().flatten().filter(|e| e.path().is_file()) {
                found.push(entry.path().strip_prefix(&repo).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
        for name in found {
            assert!(SKILL_FILES.iter().any(|(n, _)| *n == name), "add {name} to SKILL_FILES");
        }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("editstudio-setup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn the_skill_is_installed_updated_and_removed_but_edits_are_kept() {
        let dir = temp("skill");
        let own = Path::new(r"Z:\nowhere");
        assert_eq!(install_skill(&dir).unwrap(), "installed");
        assert!(dir.join("references/fixing.md").is_file());
        assert_eq!(install_skill(&dir).unwrap(), "current");
        // An older version that setup wrote is replaced.
        std::fs::write(dir.join("SKILL.md"), "old skill").unwrap();
        std::fs::write(dir.join(MARK), fingerprint(&installed(&dir).unwrap())).unwrap();
        assert_eq!(skill_state(&dir), "outdated");
        assert_eq!(install_skill(&dir).unwrap(), "updated");
        // One the person edited is left alone, by setup and by --remove.
        std::fs::write(dir.join("references/fixing.md"), "my own notes").unwrap();
        assert_eq!(skill_state(&dir), "edited");
        assert_eq!(install_skill(&dir).unwrap(), "kept: it was edited");
        if !other_install(own) {
            assert_eq!(remove_skill(&dir, own).unwrap(), "kept: it was edited");
            std::fs::write(dir.join("references/fixing.md"), SKILL_FILES[3].1).unwrap();
            assert_eq!(remove_skill(&dir, own).unwrap(), "removed");
            assert!(!dir.exists());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_single_file_install_from_an_older_version_is_updated() {
        let dir = temp("single");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), "the old one-file skill").unwrap();
        std::fs::write(dir.join(MARK), fingerprint("the old one-file skill")).unwrap();
        assert_eq!(skill_state(&dir), "outdated");
        assert_eq!(install_skill(&dir).unwrap(), "updated");
        assert_eq!(skill_state(&dir), "current");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_scoop_shim_names_the_program_it_runs() {
        let dir = temp("shim");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("editstudio.shim"), "path = \"C:\\scoop\\apps\\editstudio\\current\\editstudio.exe\"\r\n").unwrap();
        assert_eq!(shim_target(&dir.join("editstudio.shim")), Some(PathBuf::from(r"C:\scoop\apps\editstudio\current\editstudio.exe")));
        assert_eq!(shim_target(&dir.join("missing.shim")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn path_entries_match_however_they_are_written() {
        let dir = Path::new(r"C:\Users\me\AppData\Local\editStudio");
        assert!(same_dir(r"c:\users\me\appdata\local\editstudio\", dir));
        assert!(same_dir("C:/Users/me/AppData/Local/editStudio", dir));
        assert!(!same_dir(r"C:\Users\me\AppData\Local\editStudio2", dir));
    }
}
