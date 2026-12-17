//! The response contract: one JSON object per command, stable error codes,
//! and exit codes (see docs/AGENT-CLI.md).

use editstudio_core::feedback::ExportError;
use editstudio_core::project::ProjectError;
use editstudio_core::session::SessionError;
use editstudio_core::LayoutError;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub type Outcome = Result<Value, Failure>;

/// A failure with a stable code, a message, an exit code and optional details
/// merged into the `error` object.
#[derive(Debug)]
pub struct Failure {
    pub code: &'static str,
    pub message: String,
    pub exit: u8,
    pub details: Map<String, Value>,
}

impl Failure {
    pub fn new(code: &'static str, exit: u8, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), exit, details: Map::new() }
    }

    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.details.insert(key.into(), value.into());
        self
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid_arguments", 2, message)
    }

    pub fn io(message: impl Into<String>) -> Self {
        Self::new("io_error", 5, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new("not_found", 2, message)
    }
}

impl From<ProjectError> for Failure {
    fn from(e: ProjectError) -> Self {
        match e {
            ProjectError::Io(ref io) if io.kind() == std::io::ErrorKind::NotFound => {
                Failure::new("project_not_found", 5, format!("{e} (create one with `editstudio new`)"))
            }
            ProjectError::Io(ref io) if io.kind() == std::io::ErrorKind::TimedOut => {
                Failure::new("project_locked", 5, e.to_string())
            }
            ProjectError::Io(_) => Failure::io(e.to_string()),
            ProjectError::Conflict { .. } => Failure::new("conflict", 5, e.to_string()),
            _ => Failure::new("invalid_project", 5, e.to_string()),
        }
    }
}

impl From<LayoutError> for Failure {
    fn from(e: LayoutError) -> Self {
        Failure::invalid(e.to_string())
    }
}

pub fn not_exportable(e: ExportError) -> Failure {
    let issues: Vec<Value> = e
        .0
        .iter()
        .map(|i| json!({ "reason": i.reason, "pageId": i.page_id, "noteId": i.note_id }))
        .collect();
    Failure::new("not_exportable", 9, e.to_string()).with("issues", issues)
}

impl From<SessionError> for Failure {
    fn from(e: SessionError) -> Self {
        let message = e.to_string();
        match e {
            SessionError::Busy(s) => Failure::new("busy", 4, format!("{message}: run `editstudio wait` to keep waiting on it, or `editstudio cancel` to discard it"))
                .with("session", s.id),
            SessionError::NotOpen(_) => Failure::new("no_open_session", 4, message),
            SessionError::OutputExists(_) => Failure::new("output_exists", 5, message),
            SessionError::NotExportable(e) => not_exportable(e),
            SessionError::Project(e) => e.into(),
            SessionError::Io(_) => Failure::io(message),
        }
    }
}

/// Absolute form of a path for responses (agents may run from other folders).
pub fn absolute(path: &Path) -> Result<PathBuf, Failure> {
    std::path::absolute(path).map_err(|e| Failure::io(format!("{}: {e}", path.display())))
}

/// Refuses to overwrite: every output of a command is new.
pub fn must_not_exist(path: &Path) -> Result<(), Failure> {
    if path.exists() {
        return Err(Failure::new("output_exists", 5, format!("{} already exists: use a new path", path.display())));
    }
    Ok(())
}

/// The full response line: `ok` and `command` first, then the body.
pub fn render(command: &str, result: Outcome) -> (Value, u8) {
    match result {
        Ok(body) => {
            let mut object = Map::new();
            object.insert("ok".into(), true.into());
            object.insert("command".into(), command.into());
            if let Value::Object(fields) = body {
                object.extend(fields);
            }
            (Value::Object(object), 0)
        }
        Err(f) => {
            let mut error = Map::new();
            error.insert("code".into(), f.code.into());
            error.insert("message".into(), f.message.into());
            error.extend(f.details);
            (json!({ "ok": false, "command": command, "error": error }), f.exit)
        }
    }
}
