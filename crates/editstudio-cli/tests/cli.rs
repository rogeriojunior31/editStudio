//! End-to-end: run the real binary, play the UI's part through the engine.

use editstudio_core::project::load_project;
use editstudio_core::session::{read_session, submit_review, SessionStatus};
use editstudio_core::{Note, Point, Rect};
use image::{Rgba, RgbaImage};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("editstudio-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn screenshot(path: &Path, shade: u8) {
    let mut img = RgbaImage::from_pixel(240, 160, Rgba([250, 250, 250, 255]));
    for y in 20..60 {
        for x in 20..140 {
            img.put_pixel(x, y, Rgba([shade, 80, 200, 255]));
        }
    }
    img.save(path).unwrap();
}

fn cli() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_editstudio"));
    c.env_remove("EDITSTUDIO_UI");
    c
}

/// Runs the CLI; returns (exit code, the single JSON line).
fn run(args: &[&dyn AsRef<std::ffi::OsStr>]) -> (i32, Value) {
    let out = cli().args(args.iter().map(|a| a.as_ref())).output().unwrap();
    parse(out.status.code().unwrap(), &out.stdout)
}

fn parse(code: i32, stdout: &[u8]) -> (i32, Value) {
    let text = String::from_utf8_lossy(stdout);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1, "exactly one JSON line, got {text:?}");
    (code, serde_json::from_str(lines[0]).unwrap())
}

fn spawn(args: &[&dyn AsRef<std::ffi::OsStr>]) -> Child {
    cli().args(args.iter().map(|a| a.as_ref())).stdout(Stdio::piped()).spawn().unwrap()
}

fn finish(child: Child) -> (i32, Value) {
    let out = child.wait_with_output().unwrap();
    parse(out.status.code().unwrap(), &out.stdout)
}

fn wait_until_open(project: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if read_session(project).unwrap().is_some_and(|s| s.status == SessionStatus::Open) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("session never opened");
}

fn setup(dir: &Dir) -> PathBuf {
    screenshot(&dir.path("home.png"), 40);
    screenshot(&dir.path("Settings Page.png"), 90);
    let project = dir.path("review");
    let home = format!("home={}", dir.path("home.png").display());
    let (code, json) = run(&[&"new", &project, &"--title", &"Round 1", &"--page", &home, &"--page", &dir.path("Settings Page.png")]);
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["ok"], true);
    assert_eq!(json["command"], "new");
    let ids: Vec<&str> = json["pages"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["home", "Settings-Page"]);
    project
}

#[test]
fn full_review_round_trip() {
    let dir = Dir::new("round");
    let project = setup(&dir);
    let output = dir.path("feedback-1");
    let child = spawn(&[&"review", &project, &"--output", &output, &"--no-launch", &"--timeout", &"30"]);
    wait_until_open(&project);

    // A second review while one is open is refused.
    let (code, json) = run(&[&"review", &project, &"--output", &dir.path("other"), &"--no-launch"]);
    assert_eq!((code, json["error"]["code"].as_str()), (4, Some("busy")));

    // The UI: the person annotates, then finishes.
    let mut review = load_project(&project).unwrap();
    review.notes.push("Use the brand blue".into());
    let home = review.page_mut("home").unwrap();
    home.notes.push(Note::rect(Rect::new(20, 20, 120, 40), "Make the banner taller"));
    home.notes.push(Note::point(Point::new(200, 100), "Remove this"));
    submit_review(&project, &review).unwrap();

    let (code, json) = finish(child);
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["status"], "submitted");
    assert_eq!(json["pagesWithFeedback"], 1);
    assert_eq!(json["items"], 2);
    assert_eq!(json["reviewNotes"], 1);
    let feedback: Value =
        serde_json::from_str(&std::fs::read_to_string(json["feedback"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(feedback["format"], "editstudio-feedback");
    assert_eq!(feedback["pages"][0]["items"][0]["comment"], "Make the banner taller");
    assert_eq!(feedback["unchangedPages"][0]["id"], "Settings-Page");
    assert!(output.join("pages/home/original.png").is_file());

    // `wait` after the fact returns the same result instead of waiting.
    let (code, again) = run(&[&"wait", &project]);
    assert_eq!(code, 0);
    assert_eq!(again["feedback"], json["feedback"]);

    // Next round: replace the fixed screenshot; its old notes go away.
    screenshot(&dir.path("home-v2.png"), 160);
    let (code, json) = run(&[&"add", &project, &dir.path("home-v2.png"), &"--id", &"home", &"--replace"]);
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["page"]["notes"], 0);
    let (_, status) = run(&[&"status", &project]);
    assert_eq!(status["pages"][0]["hasFeedback"], false);
    assert_eq!(status["session"]["status"], "submitted");
}

#[test]
fn cancel_timeout_and_late_submit() {
    let dir = Dir::new("cancel");
    let project = setup(&dir);
    let child = spawn(&[&"review", &project, &"--output", &dir.path("f1"), &"--no-launch"]);
    wait_until_open(&project);
    let (code, _) = run(&[&"cancel", &project]);
    assert_eq!(code, 0);
    let (code, json) = finish(child);
    assert_eq!((code, json["error"]["code"].as_str()), (6, Some("cancelled")));
    assert!(!dir.path("f1").exists());

    let (code, json) = run(&[&"review", &project, &"--output", &dir.path("f2"), &"--no-launch", &"--timeout", &"1"]);
    assert_eq!((code, json["error"]["code"].as_str()), (7, Some("timeout")));
    // Nobody is waiting any more: a late submit must not produce feedback.
    let (code, json) = run(&[&"submit", &project]);
    assert_eq!((code, json["error"]["code"].as_str()), (4, Some("no_open_session")));
    assert!(!dir.path("f2").exists());
}

#[test]
fn ui_launch_and_export_errors() {
    let dir = Dir::new("errors");
    let project = setup(&dir);
    let (code, json) = run(&[&"review", &project, &"--output", &dir.path("f")]);
    assert_eq!((code, json["error"]["code"].as_str()), (3, Some("ui_unavailable")));
    let (code, json) = run(&[&"review", &project, &"--output", &dir.path("f"), &"--ui", &dir.path("missing-ui.exe")]);
    assert_eq!((code, json["error"]["code"].as_str()), (3, Some("ui_unavailable")));
    assert_eq!(read_session(&project).unwrap().unwrap().status, SessionStatus::Expired);

    // A blank note blocks export, with a precise location.
    let mut review = load_project(&project).unwrap();
    let note = Note::point(Point::new(1, 1), "  ");
    let note_id = note.id.clone();
    review.page_mut("home").unwrap().notes.push(note);
    editstudio_core::save_project(&review, &project).unwrap();
    let (code, json) = run(&[&"export", &project, &"--output", &dir.path("out")]);
    assert_eq!((code, json["error"]["code"].as_str()), (9, Some("not_exportable")));
    assert_eq!(json["error"]["issues"][0]["noteId"], note_id.as_str());
    assert_eq!(json["error"]["issues"][0]["reason"], "empty_comment");

    // Existing outputs are never overwritten.
    std::fs::create_dir_all(dir.path("exists")).unwrap();
    let (code, json) = run(&[&"export", &project, &"--output", &dir.path("exists")]);
    assert_eq!((code, json["error"]["code"].as_str()), (5, Some("io_error")));
    let (code, _) = run(&[&"new", &project, &"--page", &dir.path("home.png")]);
    assert_eq!(code, 5);
    let (code, json) = run(&[&"add", &project, &dir.path("home.png"), &"--id", &"../x"]);
    assert_eq!((code, json["error"]["code"].as_str()), (2, Some("invalid_arguments")));
}

#[test]
fn detect_reports_regions() {
    let dir = Dir::new("detect");
    screenshot(&dir.path("shot.png"), 40);
    let (code, json) = run(&[&"detect", &dir.path("shot.png")]);
    assert_eq!(code, 0);
    assert_eq!(json["size"], serde_json::json!({ "w": 240, "h": 160 }));
    let has_banner = json["regions"].as_array().unwrap().iter().any(|r| {
        r["rect"] == serde_json::json!({ "x": 20, "y": 20, "w": 120, "h": 40 }) && r["method"] == "color-region"
    });
    assert!(has_banner, "{json}");
}
