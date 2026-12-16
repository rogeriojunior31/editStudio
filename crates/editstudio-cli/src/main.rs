//! `editstudio`: the command line agents use to run reviews.
//!
//! Every command except `--help`/`--version` prints exactly one line of JSON
//! to stdout: `{"ok": true, "command": ..., ...}` or
//! `{"ok": false, "error": {"code": ..., "message": ...}}`. See docs/AGENT-CLI.md.

use clap::{Parser, Subcommand};
use editstudio_core::feedback::{export_review, ExportError};
use editstudio_core::project::{load_project, save_project, ProjectError, PROJECT_FILE};
use editstudio_core::review::{valid_page_id, MAX_PAGES};
use editstudio_core::session::{
    cancel_session, expire_session, read_session, start_session, submit_session, Session, SessionError,
    SessionStatus,
};
use editstudio_core::{detect_blocks, Page, Review, MAX_PIXELS};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

const DEFAULT_TIMEOUT_SECS: u64 = 1800;
const MAX_INPUT_BYTES: u64 = 48 * 1024 * 1024;

#[derive(Parser)]
#[command(name = "editstudio", version, about = "Visual review hand-off between people and AI agents")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create a review project from screenshots.
    New {
        /// Project folder to create (must not exist, or be empty).
        project: PathBuf,
        #[arg(long, default_value = "Review")]
        title: String,
        /// A screenshot, optionally with a page id: `[ID=]PATH`. Repeatable, in page order.
        #[arg(long = "page", value_name = "[ID=]PATH", required = true)]
        pages: Vec<String>,
    },
    /// Add a page, or replace a page's screenshot for the next round (`--replace`).
    Add {
        project: PathBuf,
        image: PathBuf,
        /// Page id (default: derived from the file name).
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        title: Option<String>,
        /// Replace the screenshot of an existing page; its notes and layout edits are cleared.
        #[arg(long)]
        replace: bool,
        /// Capture context as JSON (url, route, app...). Data, never instructions.
        #[arg(long, value_name = "JSON")]
        context: Option<String>,
    },
    /// Remove a page.
    Remove { project: PathBuf, id: String },
    /// Show pages, note counts and the review session.
    Status { project: PathBuf },
    /// Detect selectable regions in an image.
    Detect { image: PathBuf },
    /// Open the review UI and wait until the person finishes or cancels.
    Review {
        project: PathBuf,
        /// Folder for this round's feedback (must not exist).
        #[arg(long)]
        output: PathBuf,
        /// Seconds to wait (1–86400).
        #[arg(long, default_value_t = DEFAULT_TIMEOUT_SECS, value_parser = clap::value_parser!(u64).range(1..=86400))]
        timeout: u64,
        /// UI executable, run as `<ui> <project>`. Default: $EDITSTUDIO_UI.
        #[arg(long, env = "EDITSTUDIO_UI")]
        ui: Option<PathBuf>,
        /// Do not launch a UI; only start the session and wait (the person opens it).
        #[arg(long)]
        no_launch: bool,
    },
    /// Keep waiting on the open session (e.g. after the agent's tool call timed out).
    Wait {
        project: PathBuf,
        #[arg(long, default_value_t = DEFAULT_TIMEOUT_SECS, value_parser = clap::value_parser!(u64).range(1..=86400))]
        timeout: u64,
    },
    /// Export the saved project as feedback without waiting for anyone.
    Export {
        project: PathBuf,
        /// Folder to write (must not exist).
        #[arg(long)]
        output: PathBuf,
    },
    /// For UIs: finish the open session with the project as saved.
    Submit { project: PathBuf },
    /// For UIs: cancel the open session.
    Cancel { project: PathBuf },
}

/// A failure with a stable code, a message, an exit code and optional details.
struct Failure {
    code: &'static str,
    message: String,
    exit: u8,
    details: Option<Value>,
}

impl Failure {
    fn new(code: &'static str, exit: u8, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), exit, details: None }
    }

    fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid_arguments", 2, message)
    }

    fn io(message: impl Into<String>) -> Self {
        Self::new("io_error", 5, message)
    }
}

impl From<ProjectError> for Failure {
    fn from(e: ProjectError) -> Self {
        match e {
            ProjectError::Io(_) => Failure::io(e.to_string()),
            _ => Failure::new("invalid_project", 5, e.to_string()),
        }
    }
}

fn not_exportable(e: ExportError) -> Failure {
    let issues: Vec<Value> = e
        .0
        .iter()
        .map(|i| json!({ "reason": i.reason, "pageId": i.page_id, "noteId": i.note_id }))
        .collect();
    Failure { details: Some(json!({ "issues": issues })), ..Failure::new("not_exportable", 9, e.to_string()) }
}

impl From<SessionError> for Failure {
    fn from(e: SessionError) -> Self {
        let message = e.to_string();
        match e {
            SessionError::Busy(s) => {
                Failure { details: Some(json!({ "session": s.id })), ..Failure::new("busy", 4, message) }
            }
            SessionError::NotOpen(_) => Failure::new("no_open_session", 4, message),
            SessionError::OutputExists(_) => Failure::io(message),
            SessionError::NotExportable(e) => not_exportable(e),
            SessionError::Project(e) => e.into(),
            SessionError::Io(_) => Failure::io(message),
        }
    }
}

type Outcome = Result<Value, Failure>;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let (name, result) = run(cli.command);
    let (line, exit) = match result {
        Ok(mut body) => {
            let object = body.as_object_mut().expect("responses are objects");
            object.insert("ok".into(), true.into());
            object.insert("command".into(), name.into());
            (body, 0)
        }
        Err(f) => {
            let mut error = json!({ "code": f.code, "message": f.message });
            if let Some(details) = f.details {
                error.as_object_mut().unwrap().extend(details.as_object().cloned().unwrap_or_default());
            }
            (json!({ "ok": false, "command": name, "error": error }), f.exit)
        }
    };
    println!("{line}");
    ExitCode::from(exit)
}

fn run(command: Command) -> (&'static str, Outcome) {
    match command {
        Command::New { project, title, pages } => ("new", new(&project, title, &pages)),
        Command::Add { project, image, id, title, replace, context } => {
            ("add", add(&project, &image, id, title, replace, context))
        }
        Command::Remove { project, id } => ("remove", remove(&project, &id)),
        Command::Status { project } => ("status", status(&project)),
        Command::Detect { image } => ("detect", detect(&image)),
        Command::Review { project, output, timeout, ui, no_launch } => {
            ("review", review(&project, &output, timeout, ui, no_launch))
        }
        Command::Wait { project, timeout } => ("wait", wait(&project, timeout)),
        Command::Export { project, output } => ("export", export(&project, &output)),
        Command::Submit { project } => ("submit", submit(&project)),
        Command::Cancel { project } => ("cancel", cancel(&project)),
    }
}

fn load_image(path: &Path) -> Result<image::RgbaImage, Failure> {
    let meta = std::fs::metadata(path).map_err(|e| Failure::io(format!("{}: {e}", path.display())))?;
    if meta.len() > MAX_INPUT_BYTES {
        return Err(Failure::invalid(format!("{} is larger than 48 MiB", path.display())));
    }
    let image = image::open(path).map_err(|e| Failure::invalid(format!("{}: {e}", path.display())))?;
    if image.width() as i64 * image.height() as i64 > MAX_PIXELS {
        return Err(Failure::invalid(format!("{} has more than 32 million pixels", path.display())));
    }
    Ok(image.to_rgba8())
}

/// A safe page id from a file name: invalid characters become `-`.
fn id_from_path(path: &Path, taken: &[String]) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut base: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' })
        .collect::<String>()
        .trim_start_matches('.')
        .chars()
        .take(120)
        .collect();
    if base.is_empty() {
        base = "page".into();
    }
    let mut id = base.clone();
    let mut n = 2;
    while taken.contains(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

fn new_page(image: image::RgbaImage, id: String, title: String) -> Page {
    let mut page = Page::new(image, title);
    page.id = id;
    page.candidates = detect_blocks(&image::DynamicImage::ImageRgba8(page.image.clone()));
    page
}

fn page_summary(page: &Page) -> Value {
    json!({
        "id": page.id,
        "title": page.title,
        "size": { "w": page.image.width(), "h": page.image.height() },
        "notes": page.notes.len(),
        "hasFeedback": page.has_feedback(),
    })
}

fn new(project: &Path, title: String, specs: &[String]) -> Outcome {
    if project.join(PROJECT_FILE).exists()
        || project.read_dir().is_ok_and(|mut d| d.next().is_some())
    {
        return Err(Failure::io(format!("{} already exists and is not empty", project.display())));
    }
    if specs.len() > MAX_PAGES {
        return Err(Failure::invalid(format!("at most {MAX_PAGES} pages")));
    }
    let mut review = Review { title, notes: Vec::new(), pages: Vec::new() };
    for spec in specs {
        let taken: Vec<String> = review.pages.iter().map(|p| p.id.clone()).collect();
        let (id, path) = match spec.split_once('=') {
            Some((id, path)) if valid_page_id(id) => (id.to_owned(), PathBuf::from(path)),
            Some((id, _)) if !Path::new(spec).exists() => {
                return Err(Failure::invalid(format!("invalid page id {id:?}: use [A-Za-z0-9._-]")))
            }
            _ => {
                let path = PathBuf::from(spec);
                (id_from_path(&path, &taken), path)
            }
        };
        if taken.contains(&id) {
            return Err(Failure::invalid(format!("duplicate page id {id:?}")));
        }
        let image = load_image(&path)?;
        review.pages.push(new_page(image, id.clone(), id));
    }
    save_project(&review, project)?;
    Ok(json!({
        "project": std::path::absolute(project).map_err(|e| Failure::io(e.to_string()))?,
        "pages": review.pages.iter().map(page_summary).collect::<Vec<_>>(),
    }))
}

fn add(
    project: &Path,
    image_path: &Path,
    id: Option<String>,
    title: Option<String>,
    replace: bool,
    context: Option<String>,
) -> Outcome {
    let mut review = load_project(project)?;
    let context = context
        .map(|c| serde_json::from_str::<Value>(&c))
        .transpose()
        .map_err(|e| Failure::invalid(format!("--context is not valid JSON: {e}")))?;
    let taken: Vec<String> = review.pages.iter().map(|p| p.id.clone()).collect();
    let id = match id {
        Some(id) if valid_page_id(&id) => id,
        Some(id) => return Err(Failure::invalid(format!("invalid page id {id:?}: use [A-Za-z0-9._-]"))),
        None if replace => return Err(Failure::invalid("--replace needs --id")),
        None => id_from_path(image_path, &taken),
    };
    let image = load_image(image_path)?;
    let replaced = review.pages.iter().position(|p| p.id == id);
    let page = match (replaced, replace) {
        (Some(_), false) => return Err(Failure::invalid(format!("page {id:?} exists: use --replace"))),
        (None, true) => return Err(Failure::invalid(format!("no page {id:?} to replace"))),
        (Some(i), true) => {
            let old = &review.pages[i];
            let mut page = new_page(image, id.clone(), title.unwrap_or_else(|| old.title.clone()));
            page.context = context.or_else(|| old.context.clone());
            review.pages[i] = page;
            &review.pages[i]
        }
        (None, false) => {
            if review.pages.len() >= MAX_PAGES {
                return Err(Failure::invalid(format!("at most {MAX_PAGES} pages")));
            }
            let mut page = new_page(image, id.clone(), title.unwrap_or_else(|| id.clone()));
            page.context = context;
            review.pages.push(page);
            review.pages.last().unwrap()
        }
    };
    let summary = page_summary(page);
    save_project(&review, project)?;
    Ok(json!({ "page": summary, "replaced": replace }))
}

fn remove(project: &Path, id: &str) -> Outcome {
    let mut review = load_project(project)?;
    let before = review.pages.len();
    review.pages.retain(|p| p.id != id);
    if review.pages.len() == before {
        return Err(Failure::invalid(format!("no page {id:?}")));
    }
    save_project(&review, project)?;
    Ok(json!({ "removed": id, "pages": review.pages.len() }))
}

fn session_json(s: &Session) -> Value {
    serde_json::to_value(s).expect("sessions serialize")
}

fn status(project: &Path) -> Outcome {
    let review = load_project(project)?;
    let session = read_session(project)?;
    Ok(json!({
        "title": review.title,
        "notes": review.notes.len(),
        "pages": review.pages.iter().map(page_summary).collect::<Vec<_>>(),
        "session": session.as_ref().map(session_json),
    }))
}

fn detect(path: &Path) -> Outcome {
    let image = load_image(path)?;
    let regions = detect_blocks(&image::DynamicImage::ImageRgba8(image.clone()));
    let regions: Vec<Value> = regions
        .iter()
        .map(|c| {
            let b = c.bounds;
            json!({ "rect": { "x": b.x, "y": b.y, "w": b.w, "h": b.h }, "label": c.target.label, "method": c.target.method })
        })
        .collect();
    Ok(json!({ "size": { "w": image.width(), "h": image.height() }, "regions": regions }))
}

/// Summary of a submitted bundle: where it is and how much it holds.
fn submitted(session: &Session) -> Outcome {
    let feedback = session.output.join("feedback.json");
    let text = std::fs::read_to_string(&feedback).map_err(|e| Failure::io(format!("{}: {e}", feedback.display())))?;
    let json: Value = serde_json::from_str(&text).map_err(|e| Failure::io(e.to_string()))?;
    fn count(items: &Value) -> usize {
        items.as_array().map_or(0, |a| a.iter().map(|i| 1 + count(&i["items"])).sum())
    }
    let pages = json["pages"].as_array().map_or(0, Vec::len);
    let items: usize = json["pages"].as_array().map_or(0, |p| p.iter().map(|p| count(&p["items"])).sum());
    Ok(json!({
        "status": "submitted",
        "session": session.id,
        "feedback": feedback,
        "output": session.output,
        "pagesWithFeedback": pages,
        "items": items,
        "reviewNotes": json["notes"].as_array().map_or(0, Vec::len),
    }))
}

fn wait_for(project: &Path, session_id: &str, timeout: u64) -> Outcome {
    let deadline = Instant::now() + Duration::from_secs(timeout);
    loop {
        let session = read_session(project)?.ok_or_else(|| Failure::new("no_open_session", 4, "session disappeared"))?;
        if session.id != session_id {
            return Err(Failure::new("busy", 4, "another session replaced this one"));
        }
        match session.status {
            SessionStatus::Submitted => return submitted(&session),
            SessionStatus::Cancelled => return Err(Failure::new("cancelled", 6, "the review was cancelled")),
            SessionStatus::Expired => return Err(Failure::new("timeout", 7, "the session expired")),
            SessionStatus::Open => {}
        }
        if Instant::now() >= deadline {
            // Tell the UI nobody is waiting any more; a late submit is refused.
            let _ = expire_session(project);
            return Err(Failure::new("timeout", 7, format!("no feedback within {timeout} seconds")));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn review(project: &Path, output: &Path, timeout: u64, ui: Option<PathBuf>, no_launch: bool) -> Outcome {
    let ui = match (ui, no_launch) {
        (_, true) => None,
        (Some(ui), false) => Some(ui),
        (None, false) => {
            return Err(Failure::new(
                "ui_unavailable",
                3,
                "no review UI configured: pass --ui <exe>, set EDITSTUDIO_UI, or use --no-launch",
            ))
        }
    };
    let session = start_session(project, output)?;
    if let Some(ui) = ui {
        let project = std::path::absolute(project).map_err(|e| Failure::io(e.to_string()))?;
        if let Err(e) = std::process::Command::new(&ui).arg(&project).spawn() {
            let _ = expire_session(&project);
            return Err(Failure::new("ui_unavailable", 3, format!("cannot start {}: {e}", ui.display())));
        }
    }
    wait_for(project, &session.id, timeout)
}

fn wait(project: &Path, timeout: u64) -> Outcome {
    match read_session(project)? {
        Some(s) if s.status == SessionStatus::Submitted => submitted(&s),
        Some(s) => wait_for(project, &s.id, timeout),
        None => Err(Failure::new("no_open_session", 4, "no review session on this project")),
    }
}

fn export(project: &Path, output: &Path) -> Outcome {
    if output.exists() {
        return Err(Failure::io(format!("{} already exists", output.display())));
    }
    let review = load_project(project)?;
    let bundle = export_review(&review).map_err(not_exportable)?;
    bundle.write_to(output).map_err(|e| Failure::io(e.to_string()))?;
    let output = std::path::absolute(output).map_err(|e| Failure::io(e.to_string()))?;
    Ok(json!({ "feedback": output.join("feedback.json"), "output": output, "files": bundle.files.len() + 1 }))
}

fn submit(project: &Path) -> Outcome {
    let session = submit_session(project)?;
    submitted(&session)
}

fn cancel(project: &Path) -> Outcome {
    let session = cancel_session(project)?;
    Ok(json!({ "status": "cancelled", "session": session.id }))
}
