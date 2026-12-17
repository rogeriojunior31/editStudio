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

use crate::feedback::{export_review_with, ExportError, ReadText};
use crate::fsutil::{write_atomic, ProjectLock};
use crate::note::{timestamp, unique_id};
use crate::project::{load_project, save_locked, ProjectError};
use crate::review::Review;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};

pub const SESSION_FILE: &str = "session.json";
/// Written only by the process waiting on the session, every few seconds.
pub const WAITER_FILE: &str = "waiter.json";
/// A waiter silent for longer than this is gone (killed, crashed, timed out).
pub const WAITER_STALE_SECS: i64 = 15;
/// Written every couple of seconds by a review window showing the project, and
/// removed when it closes: a new round reuses that window instead of opening another.
pub const VIEWER_FILE: &str = "viewer.json";
/// A viewer silent for longer than this is gone (crashed or killed).
pub const VIEWER_STALE_SECS: i64 = 8;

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
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map(Some).map_err(|e| SessionError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e)))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn write_session(project: &Path, session: &Session) -> Result<(), SessionError> {
    write_atomic(&project.join(SESSION_FILE), &serde_json::to_vec_pretty(session).map_err(std::io::Error::other)?)?;
    Ok(())
}

fn set_status(project: &Path, mut session: Session, status: SessionStatus) -> Result<Session, SessionError> {
    session.status = status;
    session.updated_at = timestamp();
    write_session(project, &session)?;
    Ok(session)
}

/// The process waiting on a session: proof that an agent is still listening.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Waiter {
    pub session: String,
    pub pid: u32,
    pub heartbeat_at: String,
}

impl Waiter {
    /// Whether it beat recently enough to still be waiting.
    pub fn alive(&self) -> bool {
        chrono::DateTime::parse_from_rfc3339(&self.heartbeat_at)
            .is_ok_and(|t| (chrono::Utc::now() - t.with_timezone(&chrono::Utc)).num_seconds() <= WAITER_STALE_SECS)
    }
}

pub fn read_waiter(project: &Path) -> Option<Waiter> {
    serde_json::from_slice(&std::fs::read(project.join(WAITER_FILE)).ok()?).ok()
}

/// Called by the waiting process every couple of seconds.
pub fn heartbeat(project: &Path, session_id: &str) -> Result<(), SessionError> {
    let waiter = Waiter { session: session_id.to_owned(), pid: std::process::id(), heartbeat_at: timestamp() };
    write_atomic(&project.join(WAITER_FILE), &serde_json::to_vec_pretty(&waiter).map_err(std::io::Error::other)?)?;
    Ok(())
}

/// The review window showing a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Viewer {
    pub pid: u32,
    pub heartbeat_at: String,
}

/// Called by the review window every couple of seconds while it shows `project`.
pub fn viewer_beat(project: &Path) -> Result<(), SessionError> {
    let viewer = Viewer { pid: std::process::id(), heartbeat_at: timestamp() };
    write_atomic(&project.join(VIEWER_FILE), &serde_json::to_vec_pretty(&viewer).map_err(std::io::Error::other)?)?;
    Ok(())
}

/// Called by the review window when it stops showing `project`.
pub fn viewer_left(project: &Path) {
    let file = project.join(VIEWER_FILE);
    let ours =
        std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Viewer>(&b).ok()).is_some_and(|v| v.pid == std::process::id());
    if ours {
        let _ = std::fs::remove_file(file);
    }
}

/// Whether a review window is showing `project` now.
pub fn viewer_present(project: &Path) -> bool {
    std::fs::read(project.join(VIEWER_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<Viewer>(&b).ok())
        .and_then(|v| chrono::DateTime::parse_from_rfc3339(&v.heartbeat_at).ok())
        .is_some_and(|t| (chrono::Utc::now() - t.with_timezone(&chrono::Utc)).num_seconds() <= VIEWER_STALE_SECS)
}

/// Whether someone is still waiting on `session`. A session younger than the
/// stale limit counts as waited on (its waiter may not have beaten yet).
pub fn waited_on(project: &Path, session: &Session) -> bool {
    match read_waiter(project).filter(|w| w.session == session.id) {
        Some(w) => w.alive(),
        None => chrono::DateTime::parse_from_rfc3339(&session.created_at)
            .is_ok_and(|t| (chrono::Utc::now() - t.with_timezone(&chrono::Utc)).num_seconds() <= WAITER_STALE_SECS),
    }
}

fn open_session(project: &Path) -> Result<Session, SessionError> {
    match read_session(project)? {
        Some(s) if s.status == SessionStatus::Open => Ok(s),
        other => Err(SessionError::NotOpen(other)),
    }
}

/// Starts a session that will write its feedback to `output` (must not exist).
///
/// An open session nobody waits on any more (see [`waited_on`]) is expired and
/// replaced; one still waited on is [`SessionError::Busy`].
pub fn start_session(project: &Path, output: &Path) -> Result<Session, SessionError> {
    load_project(project)?;
    let _lock = ProjectLock::acquire(project)?;
    let previous = read_session(project)?;
    if let Some(s) = previous.clone().filter(|s| s.status == SessionStatus::Open) {
        if waited_on(project, &s) {
            return Err(SessionError::Busy(s));
        }
        set_status(project, s, SessionStatus::Expired)?;
    }
    if output.exists() {
        return Err(SessionError::OutputExists(output.to_path_buf()));
    }
    if let Some(sent) = previous.filter(|s| s.status == SessionStatus::Submitted) {
        retire_delivered_notes(project, &sent.output)?;
    }
    let output = std::path::absolute(output)?;
    let now = timestamp();
    let session = Session { id: unique_id(), status: SessionStatus::Open, output, created_at: now.clone(), updated_at: now };
    write_session(project, &session)?;
    Ok(session)
}

/// The review-wide notes the last round delivered (its feedback.json `notes`)
/// belong to that round: the next starts without them, as a replaced page starts
/// without its notes. Notes written after that round was sent stay. Call with
/// the project lock held.
fn retire_delivered_notes(project: &Path, sent: &Path) -> Result<(), SessionError> {
    let Ok(text) = std::fs::read_to_string(sent.join("feedback.json")) else {
        return Ok(());
    };
    let feedback: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let mut delivered: Vec<&str> = feedback["notes"].as_array().into_iter().flatten().filter_map(|n| n.as_str()).collect();
    if delivered.is_empty() {
        return Ok(());
    }
    let mut review = load_project(project)?;
    let before = review.notes.len();
    review.notes.retain(|note| match delivered.iter().position(|d| *d == note.trim()) {
        Some(i) => {
            delivered.remove(i);
            false
        }
        None => true,
    });
    if review.notes.len() != before {
        save_locked(&review, project)?;
    }
    Ok(())
}

/// Saves `review` into the project, exports it to the session's output and marks
/// the session submitted. Nothing is marked when export is refused.
///
/// Returns the session and the project's new revision.
pub fn submit_review(project: &Path, review: &Review) -> Result<(Session, u64), SessionError> {
    submit_review_with(project, review, None)
}

/// [`submit_review`], with the text in each marked area read by `read`
/// (see [`crate::feedback::export_review_with`]).
pub fn submit_review_with(project: &Path, review: &Review, read: Option<ReadText>) -> Result<(Session, u64), SessionError> {
    let bundle = export_review_with(review, read).map_err(SessionError::NotExportable)?;
    let _lock = ProjectLock::acquire(project)?;
    let session = open_session(project)?;
    if session.output.exists() {
        return Err(SessionError::OutputExists(session.output));
    }
    let revision = save_locked(review, project)?;
    bundle.write_to(&session.output)?;
    Ok((set_status(project, session, SessionStatus::Submitted)?, revision))
}

/// Like [`submit_review`] for the project as saved on disk.
pub fn submit_session(project: &Path, read: Option<ReadText>) -> Result<Session, SessionError> {
    let review = load_project(project)?;
    submit_review_with(project, &review, read).map(|(session, _)| session)
}

pub fn cancel_session(project: &Path) -> Result<Session, SessionError> {
    let _lock = ProjectLock::acquire(project)?;
    let session = open_session(project)?;
    set_status(project, session, SessionStatus::Cancelled)
}

/// Called by the waiting side when it gives up, so a late submit is refused
/// instead of producing feedback nobody reads.
pub fn expire_session(project: &Path) -> Result<Session, SessionError> {
    let _lock = ProjectLock::acquire(project)?;
    let session = open_session(project)?;
    set_status(project, session, SessionStatus::Expired)
}

#[cfg(test)]
mod viewer_tests {
    use super::*;

    #[test]
    fn a_window_is_present_while_it_beats_and_gone_once_it_leaves() {
        let dir = std::env::temp_dir().join(format!("editstudio-viewer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!viewer_present(&dir));
        viewer_beat(&dir).unwrap();
        assert!(viewer_present(&dir));
        viewer_left(&dir);
        assert!(!viewer_present(&dir));
        // Silent for too long: gone, even if it never said so (crashed).
        let old = Viewer { pid: 1, heartbeat_at: "2020-01-01T00:00:00.000Z".into() };
        std::fs::write(dir.join(VIEWER_FILE), serde_json::to_vec(&old).unwrap()).unwrap();
        assert!(!viewer_present(&dir));
        // Another window's file is not ours to remove.
        viewer_left(&dir);
        assert!(dir.join(VIEWER_FILE).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
