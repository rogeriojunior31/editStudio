//! Review sessions: the hand-off between an agent and whatever UI the person
//! reviews in. The contract is a file, `session.json`, in the project folder:
//!
//! 1. the agent starts a session (status `open`, with an output folder);
//! 2. the UI opens the project, the person reviews and clicks "finish";
//! 3. the UI saves the project and calls [`submit_session`]: the feedback bundle
//!    is written to the output folder, then the status becomes `submitted`;
//!    or [`cancel_session`] (status `cancelled`).
//!
//! The agent waits for the status to leave `open`. See `docs/UI-PROTOCOL.md`.

use crate::feedback::{export_review, ExportError};
use crate::note::{timestamp, unique_id};
use crate::project::{load_project, save_project, ProjectError};
use crate::review::Review;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};

pub const SESSION_FILE: &str = "session.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionStatus {
    /// Waiting for the person.
    Open,
    /// Feedback is complete in `output`.
    Submitted,
    /// The person cancelled; there is no feedback.
    Cancelled,
    /// The agent stopped waiting; a late submit is refused.
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub status: SessionStatus,
    /// Absolute folder the feedback bundle is written to.
    pub output: PathBuf,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug)]
pub enum SessionError {
    /// Another session is still open on this project.
    Busy(Session),
    /// No session, or it is no longer open.
    NotOpen(Option<Session>),
    /// The output folder already exists: a previous round must not be mistaken for this one.
    OutputExists(PathBuf),
    /// The review is not ready to export (empty comments, unanswered ownership...).
    NotExportable(ExportError),
    Project(ProjectError),
    Io(std::io::Error),
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SessionError::Busy(s) => write!(f, "session {} is still open on this project", s.id),
            SessionError::NotOpen(Some(s)) => write!(f, "session {} is {:?}, not open", s.id, s.status),
            SessionError::NotOpen(None) => write!(f, "no review session on this project"),
            SessionError::OutputExists(p) => write!(f, "output {} already exists", p.display()),
            SessionError::NotExportable(e) => e.fmt(f),
            SessionError::Project(e) => e.fmt(f),
            SessionError::Io(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for SessionError {}

impl From<std::io::Error> for SessionError {
    fn from(e: std::io::Error) -> Self {
        SessionError::Io(e)
    }
}

impl From<ProjectError> for SessionError {
    fn from(e: ProjectError) -> Self {
        SessionError::Project(e)
    }
}

/// The current session of a project, if any.
pub fn read_session(project: &Path) -> Result<Option<Session>, SessionError> {
    let path = project.join(SESSION_FILE);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| SessionError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn write_session(project: &Path, session: &Session) -> Result<(), SessionError> {
    let tmp = project.join(format!("{SESSION_FILE}.tmp"));
    std::fs::write(&tmp, serde_json::to_vec_pretty(session).map_err(std::io::Error::other)?)?;
    std::fs::rename(tmp, project.join(SESSION_FILE))?;
    Ok(())
}

fn set_status(project: &Path, mut session: Session, status: SessionStatus) -> Result<Session, SessionError> {
    session.status = status;
    session.updated_at = timestamp();
    write_session(project, &session)?;
    Ok(session)
}

fn open_session(project: &Path) -> Result<Session, SessionError> {
    match read_session(project)? {
        Some(s) if s.status == SessionStatus::Open => Ok(s),
        other => Err(SessionError::NotOpen(other)),
    }
}

/// Starts a session that will write its feedback to `output` (must not exist).
pub fn start_session(project: &Path, output: &Path) -> Result<Session, SessionError> {
    load_project(project)?;
    if let Some(s) = read_session(project)?.filter(|s| s.status == SessionStatus::Open) {
        return Err(SessionError::Busy(s));
    }
    if output.exists() {
        return Err(SessionError::OutputExists(output.to_path_buf()));
    }
    let output = std::path::absolute(output)?;
    let now = timestamp();
    let session = Session { id: unique_id(), status: SessionStatus::Open, output, created_at: now.clone(), updated_at: now };
    write_session(project, &session)?;
    Ok(session)
}

/// Saves `review` into the project, exports it to the session's output and marks
/// the session submitted. Nothing is marked when export is refused.
pub fn submit_review(project: &Path, review: &Review) -> Result<Session, SessionError> {
    let session = open_session(project)?;
    if session.output.exists() {
        return Err(SessionError::OutputExists(session.output));
    }
    let bundle = export_review(review).map_err(SessionError::NotExportable)?;
    save_project(review, project)?;
    bundle.write_to(&session.output)?;
    set_status(project, session, SessionStatus::Submitted)
}

/// Like [`submit_review`] for the project as saved on disk.
pub fn submit_session(project: &Path) -> Result<Session, SessionError> {
    let review = load_project(project)?;
    submit_review(project, &review)
}

pub fn cancel_session(project: &Path) -> Result<Session, SessionError> {
    let session = open_session(project)?;
    set_status(project, session, SessionStatus::Cancelled)
}

/// Called by the waiting side when it gives up, so a late submit is refused
/// instead of producing feedback nobody reads.
pub fn expire_session(project: &Path) -> Result<Session, SessionError> {
    let session = open_session(project)?;
    set_status(project, session, SessionStatus::Expired)
}
