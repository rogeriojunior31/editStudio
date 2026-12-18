//! Registers `editstudio mcp` with the MCP clients installed for this user
//! (Claude Desktop, VS Code, Cursor, Windsurf, Codex, Cline, Roo Code, Kilo
//! Code, Antigravity, Qwen Code, Kiro, Amazon Q, LM Studio, Amp), so they find
//! the server without hand-editing their config. Only the `editstudio` entry
//! is touched; everything else in the file is kept.

use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

const NAME: &str = "editstudio";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Format {
    /// A JSON object of servers under `key`; VS Code also wants `"type": "stdio"`.
    Json { key: &'static str, typed: bool },
    /// Codex: `[mcp_servers.editstudio]` in config.toml.
    Toml,
}

#[derive(Debug)]
struct Client {
    name: String,
    file: PathBuf,
    format: Format,
}

const MCP_SERVERS: Format = Format::Json { key: "mcpServers", typed: false };

/// The clients whose config folder exists, i.e. installed for this user.
fn clients() -> Vec<Client> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let home = env("USERPROFILE").or_else(|| env("HOME"));
    let mut all = Vec::new();
    let mut add = |name: &str, file: PathBuf, format: Format| all.push(Client { name: name.into(), file, format });
    if let Some(appdata) = env("APPDATA") {
        add("Claude Desktop", appdata.join("Claude").join("claude_desktop_config.json"), MCP_SERVERS);
        for (editor, dir) in [("VS Code", "Code"), ("VS Code Insiders", "Code - Insiders")] {
            add(editor, appdata.join(dir).join("User").join("mcp.json"), Format::Json { key: "servers", typed: true });
        }
        // Agents that are editor extensions keep their servers in the editor's storage.
        for (editor, dir) in [
            ("VS Code", "Code"),
            ("VS Code Insiders", "Code - Insiders"),
            ("Cursor", "Cursor"),
            ("Windsurf", "Windsurf"),
            ("VSCodium", "VSCodium"),
        ] {
            let storage = appdata.join(dir).join("User").join("globalStorage");
            for (agent, extension, file) in [
                ("Cline", "saoudrizwan.claude-dev", "cline_mcp_settings.json"),
                ("Roo Code", "rooveterinaryinc.roo-cline", "mcp_settings.json"),
                ("Kilo Code", "kilocode.kilo-code", "mcp_settings.json"),
            ] {
                add(&format!("{agent} ({editor})"), storage.join(extension).join("settings").join(file), MCP_SERVERS);
            }
        }
    }
    // Claude Desktop from the Microsoft Store keeps its config in its package folder.
    if let Some(packages) = env("LOCALAPPDATA").map(|l| l.join("Packages")) {
        for dir in std::fs::read_dir(packages).into_iter().flatten().flatten() {
            if dir.file_name().to_string_lossy().starts_with("Claude_") {
                let file = dir.path().join("LocalCache").join("Roaming").join("Claude").join("claude_desktop_config.json");
                add("Claude Desktop", file, MCP_SERVERS);
            }
        }
    }
    if let Some(home) = &home {
        add("Cursor", home.join(".cursor").join("mcp.json"), MCP_SERVERS);
        add("Windsurf", home.join(".codeium").join("windsurf").join("mcp_config.json"), MCP_SERVERS);
        // Antigravity's CLI and desktop app share one config; older versions kept it in ~/.gemini/antigravity.
        add("Antigravity", home.join(".gemini").join("config").join("mcp_config.json"), MCP_SERVERS);
        add("Antigravity", home.join(".gemini").join("antigravity").join("mcp_config.json"), MCP_SERVERS);
        add("Qwen Code", home.join(".qwen").join("settings.json"), MCP_SERVERS);
        add("Kiro", home.join(".kiro").join("settings").join("mcp.json"), MCP_SERVERS);
        add("Amazon Q", home.join(".aws").join("amazonq").join("mcp.json"), MCP_SERVERS);
        add("LM Studio", home.join(".lmstudio").join("mcp.json"), MCP_SERVERS);
        add("Amp", home.join(".config").join("amp").join("settings.json"), Format::Json { key: "amp.mcpServers", typed: false });
    }
    if let Some(codex) = env("CODEX_HOME").or_else(|| home.map(|h| h.join(".codex"))) {
        add("Codex", codex.join("config.toml"), Format::Toml);
    }
    all.retain(|c| c.file.parent().is_some_and(Path::is_dir));
    all
}

/// Adds (or with `remove`, takes out) the editstudio entry in every installed client.
pub(crate) fn register(exe: &Path, remove: bool) -> Vec<Value> {
    clients()
        .iter()
        .map(|c| {
            let state = update(c, exe, remove).unwrap_or_else(|e| format!("skipped: {e}"));
            json!({ "client": c.name, "file": c.file, "state": state })
        })
        .collect()
}

/// For doctor: what each installed client has, without changing anything.
pub(crate) fn status(exe: &Path) -> Vec<Value> {
    clients()
        .iter()
        .map(|c| {
            let state = match read(c) {
                Err(e) => format!("unreadable: {e}"),
                Ok(doc) => match doc.entry() {
                    None => "not registered".into(),
                    Some(e) if !e.is_ours() => "an editstudio entry that runs something else".into(),
                    Some(e) if e.runs(exe) || e.bare() => "registered".into(),
                    Some(_) => "registered: another editstudio install".into(),
                },
            };
            json!({ "client": c.name, "file": c.file, "state": state })
        })
        .collect()
}

fn update(client: &Client, exe: &Path, remove: bool) -> Result<String, String> {
    let mut doc = read(client)?;
    let state = match (doc.entry(), remove) {
        (None, true) => return Ok("absent".into()),
        (Some(e), _) if !e.is_ours() => return Ok("kept: an editstudio entry that runs something else".into()),
        (Some(e), true) if !e.runs(exe) => return Ok("kept: it runs another editstudio install".into()),
        (Some(_), true) => {
            doc.unset();
            "removed"
        }
        // `editstudio` found on PATH, as the README shows it: it already works.
        (Some(e), false) if e.runs(exe) || e.bare() => return Ok("current".into()),
        (Some(_), false) => {
            doc.set(&exe.to_string_lossy());
            "updated"
        }
        (None, false) => {
            doc.set(&exe.to_string_lossy());
            "added"
        }
    };
    write(&client.file, &doc.text())?;
    Ok(state.into())
}

/// The command and arguments an editstudio entry runs.
#[derive(Debug, PartialEq)]
struct Entry {
    command: String,
    args: Vec<String>,
}

impl Entry {
    /// An editstudio MCP server, whichever install it runs.
    fn is_ours(&self) -> bool {
        let program = Path::new(&self.command).file_name().map(|f| f.to_string_lossy().to_lowercase());
        matches!(program.as_deref(), Some("editstudio" | "editstudio.exe")) && self.args == ["mcp"]
    }

    fn bare(&self) -> bool {
        !self.command.contains(['\\', '/'])
    }

    fn runs(&self, exe: &Path) -> bool {
        let norm = |s: &str| s.replace('/', "\\").to_lowercase();
        norm(&self.command) == norm(&exe.to_string_lossy())
    }
}

enum Doc {
    Json { root: Map<String, Value>, key: &'static str, typed: bool, crlf: bool },
    Toml { doc: toml_edit::DocumentMut, crlf: bool },
}

fn read(client: &Client) -> Result<Doc, String> {
    let text = match std::fs::read_to_string(&client.file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let crlf = text.contains("\r\n");
    match client.format {
        Format::Json { key, typed } => {
            let root = if text.trim().is_empty() {
                Map::new()
            } else {
                match serde_json::from_str(text) {
                    Ok(Value::Object(root)) => root,
                    Ok(_) => return Err("not a JSON object; add the server by hand".into()),
                    Err(_) => return Err("not plain JSON (comments?); add the server by hand".into()),
                }
            };
            if root.get(key).is_some_and(|s| !s.is_object()) {
                return Err(format!("\"{key}\" is not an object; add the server by hand"));
            }
            Ok(Doc::Json { root, key, typed, crlf })
        }
        Format::Toml => {
            let doc = text.parse::<toml_edit::DocumentMut>().map_err(|_| "not valid TOML; add the server by hand".to_string())?;
            if doc.get("mcp_servers").is_some_and(|s| !s.is_table_like()) {
                return Err("mcp_servers is not a table; add the server by hand".into());
            }
            Ok(Doc::Toml { doc, crlf })
        }
    }
}

impl Doc {
    fn entry(&self) -> Option<Entry> {
        match self {
            Doc::Json { root, key, .. } => {
                let e = root.get(*key)?.get(NAME)?;
                let args =
                    e.get("args").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect());
                Some(Entry {
                    command: e.get("command").and_then(Value::as_str).unwrap_or_default().to_owned(),
                    args: args.unwrap_or_default(),
                })
            }
            Doc::Toml { doc, .. } => {
                let e = doc.get("mcp_servers")?.get(NAME)?;
                let args =
                    e.get("args").and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect());
                Some(Entry {
                    command: e.get("command").and_then(|c| c.as_str()).unwrap_or_default().to_owned(),
                    args: args.unwrap_or_default(),
                })
            }
        }
    }

    /// Points the entry at `exe`, keeping any other fields of an existing one (env...).
    fn set(&mut self, exe: &str) {
        match self {
            Doc::Json { root, key, typed, .. } => {
                let servers = root.entry(*key).or_insert_with(|| json!({}));
                let entry = servers.as_object_mut().expect("checked on read").entry(NAME).or_insert_with(|| json!({}));
                if !entry.is_object() {
                    *entry = json!({});
                }
                let entry = entry.as_object_mut().expect("just made an object");
                if *typed {
                    entry.entry("type").or_insert_with(|| json!("stdio"));
                }
                entry.insert("command".into(), json!(exe));
                entry.insert("args".into(), json!(["mcp"]));
            }
            Doc::Toml { doc, .. } => {
                let servers = doc.entry("mcp_servers").or_insert_with(|| {
                    let mut t = toml_edit::Table::new();
                    t.set_implicit(true);
                    toml_edit::Item::Table(t)
                });
                let servers = servers.as_table_like_mut().expect("checked on read");
                if servers.get(NAME).is_none_or(|e| !e.is_table_like()) {
                    servers.insert(NAME, toml_edit::Item::Table(toml_edit::Table::new()));
                }
                let entry = servers.get_mut(NAME).and_then(|e| e.as_table_like_mut()).expect("just inserted");
                entry.insert("command", toml_edit::value(exe));
                entry.insert("args", toml_edit::value(toml_edit::Array::from_iter(["mcp"])));
            }
        }
    }

    fn unset(&mut self) {
        match self {
            Doc::Json { root, key, .. } => {
                if let Some(servers) = root.get_mut(*key).and_then(Value::as_object_mut) {
                    servers.shift_remove(NAME);
                }
            }
            Doc::Toml { doc, .. } => {
                if let Some(servers) = doc.get_mut("mcp_servers").and_then(|s| s.as_table_like_mut()) {
                    servers.remove(NAME);
                }
            }
        }
    }

    fn text(&self) -> String {
        let (text, crlf) = match self {
            Doc::Json { root, crlf, .. } => (serde_json::to_string_pretty(root).expect("JSON values serialize") + "\n", *crlf),
            Doc::Toml { doc, crlf } => (doc.to_string(), *crlf),
        };
        if crlf {
            text.replace("\r\n", "\n").replace('\n', "\r\n")
        } else {
            text
        }
    }
}

/// Write beside the file and rename over it, so a client never reads half a config.
pub(crate) fn write(file: &Path, text: &str) -> Result<(), String> {
    let temp = file.with_extension("editstudio-tmp");
    std::fs::write(&temp, text).and_then(|()| std::fs::rename(&temp, file)).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        e.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(name: &str, format: Format, text: Option<&str>) -> Client {
        let dir = std::env::temp_dir().join(format!("editstudio-mcp-clients-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(if format == Format::Toml { "config.toml" } else { "mcp.json" });
        if let Some(text) = text {
            std::fs::write(&file, text).unwrap();
        }
        Client { name: "test".into(), file, format }
    }

    fn text(c: &Client) -> String {
        std::fs::read_to_string(&c.file).unwrap()
    }

    const EXE: &str = r"C:\Users\me\AppData\Local\Programs\editStudio\editstudio.exe";

    #[test]
    fn a_json_client_gets_the_entry_and_keeps_its_other_servers() {
        let c =
            client("json", MCP_SERVERS, Some("{\r\n  \"theme\": 1,\r\n  \"mcpServers\": { \"other\": { \"command\": \"x\" } }\r\n}\r\n"));
        let exe = Path::new(EXE);
        assert_eq!(update(&c, exe, false).unwrap(), "added");
        let v: Value = serde_json::from_str(&text(&c)).unwrap();
        assert_eq!(v["mcpServers"]["editstudio"], json!({ "command": EXE, "args": ["mcp"] }));
        assert_eq!(v["mcpServers"]["other"]["command"], "x");
        assert_eq!(v["theme"], 1);
        assert!(text(&c).contains("\r\n") && !text(&c).replace("\r\n", "").contains('\n'), "line endings are kept");
        assert_eq!(update(&c, exe, false).unwrap(), "current");
        // Another install's entry moves to this one; on remove, only this one's goes.
        assert_eq!(update(&c, Path::new(r"C:\other\editstudio.exe"), false).unwrap(), "updated");
        assert_eq!(update(&c, exe, true).unwrap(), "kept: it runs another editstudio install");
        assert_eq!(update(&c, Path::new(r"c:/OTHER/editstudio.exe"), true).unwrap(), "removed");
        let v: Value = serde_json::from_str(&text(&c)).unwrap();
        assert!(v["mcpServers"].get("editstudio").is_none() && v["mcpServers"].get("other").is_some());
        assert_eq!(update(&c, exe, true).unwrap(), "absent");
    }

    #[test]
    fn entries_the_person_wrote_are_respected() {
        let exe = Path::new(EXE);
        // As the README shows it: found on PATH, left as is.
        let c = client("bare", MCP_SERVERS, Some(r#"{"mcpServers":{"editstudio":{"command":"editstudio","args":["mcp"]}}}"#));
        assert_eq!(update(&c, exe, false).unwrap(), "current");
        assert_eq!(update(&c, exe, true).unwrap(), "kept: it runs another editstudio install");
        // A different server under our name is not ours to change.
        let c = client("foreign", MCP_SERVERS, Some(r#"{"mcpServers":{"editstudio":{"command":"node","args":["x.js"]}}}"#));
        assert_eq!(update(&c, exe, false).unwrap(), "kept: an editstudio entry that runs something else");
        // JSON with comments is left for the person.
        let c = client("jsonc", MCP_SERVERS, Some("// mine\n{}"));
        assert!(update(&c, exe, false).unwrap_err().contains("by hand"));
        assert_eq!(text(&c), "// mine\n{}");
    }

    #[test]
    fn amp_keeps_its_servers_under_a_dotted_setting() {
        let amp = Format::Json { key: "amp.mcpServers", typed: false };
        let c = client("amp", amp, Some(r#"{"amp.notifications.enabled": false}"#));
        assert_eq!(update(&c, Path::new(EXE), false).unwrap(), "added");
        let v: Value = serde_json::from_str(&text(&c)).unwrap();
        assert_eq!(v["amp.mcpServers"]["editstudio"], json!({ "command": EXE, "args": ["mcp"] }));
        assert_eq!(v["amp.notifications.enabled"], false);
        assert!(v.get("amp").is_none(), "one setting named with dots, not nested objects");
    }

    #[test]
    fn vs_code_gets_a_typed_entry_in_a_new_file() {
        let c = client("vscode", Format::Json { key: "servers", typed: true }, None);
        assert_eq!(update(&c, Path::new(EXE), false).unwrap(), "added");
        let v: Value = serde_json::from_str(&text(&c)).unwrap();
        assert_eq!(v, json!({ "servers": { "editstudio": { "type": "stdio", "command": EXE, "args": ["mcp"] } } }));
    }

    #[test]
    fn codex_toml_keeps_comments_and_other_servers() {
        let original = "# my settings\nmodel = \"x\"\n\n[mcp_servers.other]\ncommand = 'C:\\x.exe' # keep me\n";
        let c = client("toml", Format::Toml, Some(original));
        let exe = Path::new(EXE);
        assert_eq!(update(&c, exe, false).unwrap(), "added");
        let written = text(&c);
        assert!(written.starts_with(original), "{written}");
        let doc: toml_edit::DocumentMut = written.parse().unwrap();
        assert_eq!(doc["mcp_servers"]["editstudio"]["command"].as_str(), Some(EXE));
        assert_eq!(update(&c, exe, false).unwrap(), "current");
        assert_eq!(update(&c, exe, true).unwrap(), "removed");
        assert_eq!(text(&c).trim_end(), original.trim_end());
    }
}
