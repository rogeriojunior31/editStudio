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
    let feedback: Value = serde_json::from_str(&std::fs::read_to_string(json["feedback"].as_str().unwrap()).unwrap()).unwrap();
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
    assert_eq!((code, json["error"]["code"].as_str()), (5, Some("output_exists")));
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
    let has_banner = json["regions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["rect"] == serde_json::json!({ "x": 20, "y": 20, "w": 120, "h": 40 }) && r["method"] == "color-region");
    assert!(has_banner, "{json}");
}

#[test]
fn argument_errors_are_json_too() {
    let (code, out) = run(&[&"note", &"add", &"p", &"--at", &"1", &"--comment", &"x"]);
    assert_eq!((code, out["ok"].as_bool(), out["command"].as_str()), (2, Some(false), Some("note add")));
    assert_eq!(out["error"]["code"], "invalid_arguments");
    assert!(out["error"]["message"].as_str().unwrap().contains("--at"));
    let (code, out) = run(&[&"no-such-command"]);
    assert_eq!((code, out["error"]["code"].as_str()), (2, Some("invalid_arguments")));
    // --help stays text for people.
    let help = cli().arg("--help").output().unwrap();
    assert!(help.status.success() && String::from_utf8_lossy(&help.stdout).contains("A review round"));
    // --pretty indents the same object.
    let out = cli().args(["status", "missing-project", "--pretty"]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.lines().count() > 1);
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!((out.status.code(), value["error"]["code"].as_str()), (Some(5), Some("project_not_found")));
}

#[test]
fn annotate_and_move_from_the_command_line() {
    let dir = Dir::new("annotate");
    let (home, about) = (dir.path("home.png"), dir.path("about.png"));
    screenshot(&home, 30);
    screenshot(&about, 90);
    let p = dir.path("p");
    let (code, out) = run(&[&"new", &p, &"--page", &home, &"--page", &format!("info={}#About", about.display())]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out["pages"][1]["title"], "About");

    // Several pages: the page must be named.
    let (code, out) = run(&[&"note", &"add", &p, &"--at", &"5,5", &"--comment", &"x"]);
    assert_eq!((code, out["error"]["pages"].as_array().map(Vec::len)), (2, Some(2)));
    let note = |args: &[&dyn AsRef<std::ffi::OsStr>]| {
        let mut all: Vec<&dyn AsRef<std::ffi::OsStr>> = vec![&"note", &"add", &p, &"--page", &"home"];
        all.extend_from_slice(args);
        run(&all)
    };
    assert_eq!(note(&[&"--at", &"10,150", &"--comment", &"Spacing"]).1["note"]["n"], 1);
    let (code, out) = note(&[&"--region-at", &"50,40", &"--comment", &"Bluer"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out["note"]["rect"], serde_json::json!({ "x": 20, "y": 20, "w": 120, "h": 40 }));
    assert_eq!(note(&[&"--whole-page", &"--comment", &"Too dense"]).1["note"]["kind"], "page");
    assert_eq!(note(&[&"--at", &"999,5", &"--comment", &"x"]).0, 2);
    assert_eq!(note(&[&"--at", &"5,5", &"--comment", &"  "]).0, 2);
    let (code, out) = run(&[&"note", &"add", &p, &"--review", &"--comment", &"Everywhere"]);
    assert_eq!((code, out["note"]["id"].as_str()), (0, Some("review-1")));

    // Move the detected block 100px right and 50% larger; the region note follows it.
    let (code, out) =
        run(&[&"move", &p, &"--page", &"home", &"--region-at", &"50,40", &"--by", &"-10,60", &"--scale", &"1.5", &"--comment", &"Lower"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out["note"]["kind"], "move");
    assert_eq!(out["note"]["from"], serde_json::json!({ "x": 20, "y": 20, "w": 120, "h": 40 }));
    assert_eq!(out["note"]["rect"], serde_json::json!({ "x": 10, "y": 80, "w": 180, "h": 60 }));
    let move_id = out["note"]["id"].as_str().unwrap().to_owned();
    let (_, list) = run(&[&"note", &"list", &p, &"--page", &"home"]);
    let notes = list["pages"][0]["notes"].as_array().unwrap().clone();
    assert_eq!(notes[1]["rect"], serde_json::json!({ "x": 10, "y": 80, "w": 180, "h": 60 }));

    // A box half over the moved block needs an answer.
    let (code, out) = note(&[&"--rect", &"150,70,80,40", &"--comment", &"Edge"]);
    assert_eq!((code, out["error"]["code"].as_str()), (2, Some("parent_unconfirmed")));
    let (code, out) = note(&[&"--rect", &"150,70,80,40", &"--comment", &"Edge", &"--child"]);
    assert_eq!((code, out["note"]["parent"]["state"].as_str()), (0, Some("child")));

    // Edit by id prefix, then export: the move carries its nested child.
    let (code, _) = run(&[&"note", &"edit", &p, &&move_id[..6], &"--comment", &"Lower and larger"]);
    assert_eq!(code, 0);
    let (code, out) = run(&[&"export", &p, &"--output", &dir.path("round")]);
    assert_eq!(code, 0, "{out}");
    let feedback: Value = serde_json::from_str(&std::fs::read_to_string(dir.path("round").join("feedback.json")).unwrap()).unwrap();
    assert_eq!(feedback["notes"], serde_json::json!(["Everywhere"]));
    let items = feedback["pages"][0]["items"].as_array().unwrap();
    let mv = items.iter().find(|i| i["kind"] == "move").unwrap();
    assert_eq!((mv["comment"].as_str(), &mv["scale"]), (Some("Lower and larger"), &serde_json::json!({ "x": 1.5, "y": 1.5 })));
    assert_eq!(mv["items"][0]["comment"], "Edge");
    assert!(dir.path("round").join("pages/home/result.png").exists());

    // Removing the move puts the block back, and the region note with it.
    let (code, out) = run(&[&"note", &"remove", &p, &move_id]);
    assert_eq!((code, out["blockReturned"].as_bool()), (0, Some(true)));
    let (_, list) = run(&[&"note", &"list", &p, &"--page", &"home"]);
    let notes = list["pages"][0]["notes"].as_array().unwrap();
    assert_eq!(notes[1]["rect"], serde_json::json!({ "x": 20, "y": 20, "w": 120, "h": 40 }));
    assert!(notes.iter().all(|n| n["kind"] != "move"));
    assert_eq!(run(&[&"note", &"remove", &p, &"review-1"]).0, 0);
    assert_eq!(run(&[&"note", &"remove", &p, &"review-1"]).0, 2);

    // Pages: insert after, and the last page stays.
    let (code, out) = run(&[&"add", &p, &home, &"--id", &"extra", &"--after", &"home"]);
    assert_eq!((code, out["position"].as_u64()), (0, Some(2)));
    assert_eq!(run(&[&"remove", &p, &"extra"]).0, 0);
    assert_eq!(run(&[&"remove", &p, &"info"]).0, 0);
    assert_eq!(run(&[&"remove", &p, &"home"]).0, 2);
}

#[test]
fn a_note_can_be_put_somewhere_else_and_keeps_its_words() {
    let dir = Dir::new("place");
    let home = dir.path("home.png");
    screenshot(&home, 30);
    let p = dir.path("p");
    assert_eq!(run(&[&"new", &p, &"--page", &home]).0, 0);
    let add = |args: &[&dyn AsRef<std::ffi::OsStr>]| {
        let mut all: Vec<&dyn AsRef<std::ffi::OsStr>> = vec![&"note", &"add", &p];
        all.extend_from_slice(args);
        let (code, out) = run(&all);
        assert_eq!(code, 0, "{out}");
        out["note"]["id"].as_str().unwrap().to_owned()
    };
    let place = |id: &str, args: &[&dyn AsRef<std::ffi::OsStr>]| {
        let mut all: Vec<&dyn AsRef<std::ffi::OsStr>> = vec![&"note", &"place", &p, &id];
        all.extend_from_slice(args);
        run(&all)
    };

    let point = add(&[&"--at", &"10,150", &"--comment", &"Spacing"]);
    let (code, out) = place(&point, &[&"--at", &"12,150"]);
    assert_eq!(
        (code, &out["note"]["at"], out["note"]["comment"].as_str()),
        (0, &serde_json::json!({ "x": 12, "y": 150 }), Some("Spacing"))
    );

    // A detected region moved by hand is no longer that region.
    let region = add(&[&"--region-at", &"50,40", &"--comment", &"Bluer"]);
    let (code, out) = place(&region, &[&"--rect", &"22,24,120,40"]);
    assert_eq!(
        (code, &out["note"]["rect"], out["note"].get("label")),
        (0, &serde_json::json!({ "x": 22, "y": 24, "w": 120, "h": 40 }), None)
    );

    // A note keeps its kind, and stays on the page.
    assert_eq!(place(&point, &[&"--rect", &"1,1,10,10"]).0, 2);
    assert_eq!(place(&point, &[&"--at", &"999,5"]).0, 2);

    // Moves are changed with `move`; a box pushed half over a moved block asks whose it is.
    let (code, out) = run(&[&"move", &p, &"--from", &"20,100,120,40", &"--by", &"100,0"]);
    assert_eq!(code, 0, "{out}");
    let mv = out["note"]["id"].as_str().unwrap().to_owned();
    assert_eq!(place(&mv, &[&"--rect", &"1,1,10,10"]).0, 2);
    let (code, out) = place(&region, &[&"--rect", &"100,90,80,40"]);
    assert_eq!((code, out["error"]["code"].as_str()), (2, Some("parent_unconfirmed")));
    let (code, out) = place(&region, &[&"--rect", &"100,90,80,40", &"--child"]);
    assert_eq!((code, out["note"]["parent"]["state"].as_str()), (0, Some("child")));
}

#[test]
fn an_abandoned_session_is_taken_over() {
    let dir = Dir::new("abandoned");
    let shot = dir.path("home.png");
    screenshot(&shot, 30);
    let p = dir.path("p");
    assert_eq!(run(&[&"new", &p, &"--page", &shot]).0, 0);
    let mut waiter = spawn(&[&"review", &p, &"--output", &dir.path("r1"), &"--no-launch"]);
    wait_until_open(&p);
    // The waiter beats: the session is visibly waited on.
    let deadline = Instant::now() + Duration::from_secs(10);
    while !p.join("waiter.json").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let (_, status) = run(&[&"status", &p]);
    assert_eq!(status["session"]["waited"], true);
    assert_eq!(run(&[&"review", &p, &"--output", &dir.path("r2"), &"--no-launch", &"--timeout", &"1"]).1["error"]["code"], "busy");
    // The agent's process is killed and its heartbeat goes stale.
    waiter.kill().unwrap();
    waiter.wait().unwrap();
    let path = p.join("waiter.json");
    let mut beat: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    beat["heartbeatAt"] = "2020-01-01T00:00:00.000Z".into();
    std::fs::write(&path, beat.to_string()).unwrap();
    let (_, status) = run(&[&"status", &p]);
    assert_eq!(status["session"]["waited"], false);
    // A new round replaces the abandoned session instead of reporting busy.
    let old = read_session(&p).unwrap().unwrap().id;
    let (code, out) = run(&[&"review", &p, &"--output", &dir.path("r3"), &"--no-launch", &"--timeout", &"1"]);
    assert_eq!((code, out["error"]["code"].as_str()), (7, Some("timeout")));
    assert_ne!(read_session(&p).unwrap().unwrap().id, old);
}

#[test]
fn pixel_ratio_reaches_the_feedback() {
    let dir = Dir::new("ratio");
    let shot = dir.path("home.png");
    screenshot(&shot, 30);
    let p = dir.path("p");
    assert_eq!(run(&[&"new", &p, &"--page", &shot, &"--pixel-ratio", &"2"]).1["pages"][0]["pixelRatio"], 2.0);
    assert_eq!(run(&[&"add", &p, &shot, &"--id", &"home", &"--replace"]).1["page"]["pixelRatio"], 2.0);
    assert_eq!(run(&[&"add", &p, &shot, &"--id", &"x", &"--pixel-ratio", &"99"]).0, 2);
    assert_eq!(run(&[&"note", &"add", &p, &"--page", &"home", &"--at", &"5,5", &"--comment", &"Here"]).0, 0);
    assert_eq!(run(&[&"export", &p, &"--output", &dir.path("out")]).0, 0);
    let feedback: Value = serde_json::from_str(&std::fs::read_to_string(dir.path("out/feedback.json")).unwrap()).unwrap();
    assert_eq!(feedback["pages"][0]["pixelRatio"], 2.0);
}

/// Runs a copy of the command from `bin`, with nothing on PATH.
fn doctor_from(bin: &std::path::Path) -> Value {
    let exe = bin.join(if cfg!(windows) { "editstudio.exe" } else { "editstudio" });
    std::fs::copy(env!("CARGO_BIN_EXE_editstudio"), &exe).unwrap();
    let out = Command::new(&exe).arg("doctor").env_remove("EDITSTUDIO_UI").env("PATH", "").output().unwrap();
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn review_finds_the_app_installed_beside_the_command() {
    let dir = Dir::new("install");
    let bin = dir.path("bin");
    std::fs::create_dir_all(&bin).unwrap();

    let json = doctor_from(&bin);
    assert_eq!(json["ui"]["path"], Value::Null);
    assert!(json["problems"][0].as_str().unwrap().contains("not installed"));

    let app = bin.join(if cfg!(windows) { "editstudio-app.exe" } else { "editstudio-app" });
    std::fs::write(&app, b"app").unwrap();
    let json = doctor_from(&bin);
    assert_eq!(json["ui"]["source"], "installed");
    assert_eq!(json["ui"]["path"].as_str().map(std::path::PathBuf::from), Some(app));
}

#[test]
fn arrows_and_strokes_follow_moved_blocks_into_the_feedback() {
    let dir = Dir::new("lines");
    let home = dir.path("home.png");
    screenshot(&home, 30);
    let p = dir.path("p");
    assert_eq!(run(&[&"new", &p, &"--page", &home]).0, 0);
    let note = |args: &[&dyn AsRef<std::ffi::OsStr>]| {
        let mut all: Vec<&dyn AsRef<std::ffi::OsStr>> = vec![&"note", &"add", &p];
        all.extend_from_slice(args);
        run(&all)
    };

    // The arrow starts on the detected block (20,20 120x40) and points at empty space.
    let (code, out) = note(&[&"--arrow", &"50,40,200,150", &"--comment", &"Goes here"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out["note"]["kind"], "arrow");
    assert_eq!(out["note"]["rect"], serde_json::json!({ "x": 50, "y": 40, "w": 151, "h": 111 }));
    let (code, out) = note(&[&"--stroke", &"10,10;150,10;150,70;10,70;10,10", &"--comment", &"Too heavy"]);
    assert_eq!((code, out["note"]["points"].as_array().map(Vec::len)), (0, Some(5)), "{out}");
    // Lines stay on the page; a point is not a line.
    assert_eq!(note(&[&"--arrow", &"5,5,5,5", &"--comment", &"x"]).0, 2);
    assert_eq!(note(&[&"--arrow", &"5,5,9999,5", &"--comment", &"x"]).0, 2);
    assert_eq!(note(&[&"--stroke", &"5,5", &"--comment", &"x"]).0, 2);

    // Moving the block carries the arrow's start with it; its end stays.
    let (code, out) = run(&[&"move", &p, &"--region-at", &"50,40", &"--by", &"10,60"]);
    assert_eq!(code, 0, "{out}");
    let (_, list) = run(&[&"note", &"list", &p]);
    let arrow = &list["pages"][0]["notes"][0];
    assert_eq!((&arrow["from"], &arrow["to"]), (&serde_json::json!({ "x": 60, "y": 100 }), &serde_json::json!({ "x": 200, "y": 150 })));

    let (code, out) = run(&[&"export", &p, &"--output", &dir.path("round")]);
    assert_eq!(code, 0, "{out}");
    let feedback: Value = serde_json::from_str(&std::fs::read_to_string(dir.path("round").join("feedback.json")).unwrap()).unwrap();
    let items = feedback["pages"][0]["items"].as_array().unwrap();
    let arrow = items.iter().find(|i| i["kind"] == "arrow").unwrap();
    assert_eq!(arrow["from"], serde_json::json!({ "x": 60, "y": 100 }));
    let stroke = items.iter().find(|i| i["kind"] == "stroke").unwrap();
    assert_eq!(stroke["points"][1], serde_json::json!([150, 10]));
    for item in [arrow, stroke] {
        assert!(dir.path("round").join(item["crop"].as_str().unwrap()).exists(), "{item}");
    }
}

#[test]
fn a_replaced_page_keeps_the_screenshot_the_person_reviewed() {
    let dir = Dir::new("previous");
    let (one, two, three) = (dir.path("one.png"), dir.path("two.png"), dir.path("three.png"));
    screenshot(&one, 30);
    screenshot(&two, 60);
    screenshot(&three, 90);
    let p = dir.path("p");
    assert_eq!(run(&[&"new", &p, &"--page", &format!("home={}", one.display())]).0, 0);
    assert_eq!(run(&[&"note", &"add", &p, &"--at", &"10,10", &"--comment", &"Darker"]).0, 0);
    let previous = |file: &str| std::fs::read(p.join("pages").join(file)).unwrap();
    let project = || -> Value { serde_json::from_str(&std::fs::read_to_string(p.join("project.json")).unwrap()).unwrap() };

    // The agent sends round 2: round 1's screenshot and notes become the previous one.
    assert_eq!(run(&[&"add", &p, &two, &"--id", &"home", &"--replace"]).0, 0);
    let first = previous("home.previous.png");
    assert_eq!(project()["pages"][0]["previous"]["notes"][0]["comment"], "Darker");
    assert_eq!(project()["pages"][0]["notes"], serde_json::json!([]));

    // A recapture before anyone looked at round 2 keeps round 1 as the comparison.
    assert_eq!(run(&[&"add", &p, &three, &"--id", &"home", &"--replace"]).0, 0);
    assert_eq!(previous("home.previous.png"), first);

    // Once round 2 is reviewed, the next replace compares against it.
    let mut child = spawn(&[&"review", &p, &"--output", &dir.path("round-2"), &"--no-launch", &"--timeout", &"30"]);
    wait_until_open(&p);
    assert_eq!(run(&[&"submit", &p]).0, 0);
    let _ = child.wait();
    assert_eq!(run(&[&"add", &p, &one, &"--id", &"home", &"--replace"]).0, 0);
    assert_ne!(previous("home.previous.png"), first);

    // Removing the page removes its previous screenshot too.
    assert_eq!(run(&[&"add", &p, &two, &"--id", &"other"]).0, 0);
    assert_eq!(run(&[&"remove", &p, &"home"]).0, 0);
    assert!(!p.join("pages/home.previous.png").exists());
}

#[test]
fn sprite_sheets_and_gifs_become_animated_pages() {
    let dir = Dir::new("sheets");
    // A 3x2 sheet of 20x20 frames on black: row 1 has 3 sprites, row 2 has 1.
    let mut sheet = image::RgbaImage::from_pixel(60, 40, image::Rgba([0, 0, 0, 255]));
    for (x, y) in [(5, 5), (25, 6), (45, 5), (8, 28)] {
        for d in 0..4 {
            sheet.put_pixel(x + d, y + d, image::Rgba([220, 90, 60, 255]));
        }
    }
    let png = dir.path("bird.png");
    sheet.save(&png).unwrap();
    let p = dir.path("p");
    let (code, out) = run(&[&"new", &p, &"--page", &png, &"--grid", &"20x20", &"--fps", &"12", &"--clips", &"idle,peck"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out["pages"][0]["animation"], serde_json::json!([{ "name": "idle", "frames": 3 }, { "name": "peck", "frames": 1 }]));
    assert_eq!(run(&[&"add", &p, &png, &"--id", &"big", &"--grid", &"99x99"]).0, 2);

    // A note on the second frame of "idle" says so in the feedback.
    assert_eq!(run(&[&"note", &"add", &p, &"--rect", &"24,4,8,8", &"--comment", &"Wing"]).0, 0);
    let (code, out) = run(&[&"export", &p, &"--output", &dir.path("round")]);
    assert_eq!(code, 0, "{out}");
    let feedback: Value = serde_json::from_str(&std::fs::read_to_string(dir.path("round").join("feedback.json")).unwrap()).unwrap();
    let page = &feedback["pages"][0];
    assert_eq!(page["items"][0]["frame"], serde_json::json!({ "clip": "idle", "number": 2 }));
    assert_eq!(page["animation"]["clips"][0]["delaysMs"], serde_json::json!([83, 83, 83]));

    // A GIF is an animation by itself, laid out as a sheet.
    let gif = dir.path("walk.gif");
    {
        use image::codecs::gif::GifEncoder;
        let mut encoder = GifEncoder::new(std::fs::File::create(&gif).unwrap());
        for shade in [40u8, 140] {
            let frame = image::RgbaImage::from_pixel(10, 8, image::Rgba([shade, shade, shade, 255]));
            encoder.encode_frame(image::Frame::from_parts(frame, 0, 0, image::Delay::from_numer_denom_ms(120, 1))).unwrap();
        }
    }
    let (code, out) = run(&[&"add", &p, &gif]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(
        (&out["page"]["size"], &out["page"]["animation"][0]["name"]),
        (&serde_json::json!({ "w": 20, "h": 8 }), &serde_json::json!("walk"))
    );
}

#[test]
fn a_web_page_by_url_is_taken_whole() {
    let dir = Dir::new("web");
    let html = dir.path("tall.html");
    std::fs::write(
        &html,
        "<!doctype html><title>Tall</title><body style='margin:0'>\
         <div style='height:100vh;background:#5b5bd6'></div><div style='height:1500px'></div></body>",
    )
    .unwrap();
    let url = format!("file:///{}", html.display().to_string().replace('\\', "/"));
    let png = dir.path("tall.png");
    let (code, out) = run(&[&"capture", &"--url", &url, &"--viewport", &"800x600", &"--wait", &"0", &"--output", &png]);
    if out["error"]["code"] == "browser_not_found" {
        eprintln!("no browser here: skipped");
        return;
    }
    assert_eq!(code, 0, "{out}");
    // The whole page, with its 100vh hero one screen tall.
    assert_eq!(out["size"], serde_json::json!({ "w": 800, "h": 2100 }));
    assert_eq!(out["context"]["title"], "Tall");
    let image = image::open(&png).unwrap().to_rgba8();
    assert_eq!(image.get_pixel(10, 590).0[..3], [0x5b, 0x5b, 0xd6]);
    assert_ne!(image.get_pixel(10, 610).0[..3], [0x5b, 0x5b, 0xd6]);

    // Steps run before the page is taken, with real mouse input (mousedown, not el.click()).
    let menu = dir.path("menu.html");
    std::fs::write(&menu, "<title>closed</title><div id='b' style='height:50px' onmousedown=\"document.title='opened'\"></div>").unwrap();
    let menu_url = format!("file:///{}", menu.display().to_string().replace('\\', "/"));
    let (code, out) =
        run(&[&"capture", &"--url", &menu_url, &"--viewport-only", &"--wait", &"0", &"--do", &"click:#b", &"--output", &dir.path("m.png")]);
    assert_eq!(code, 0, "{out}");
    assert_eq!((&out["context"]["title"], &out["context"]["steps"]), (&serde_json::json!("opened"), &serde_json::json!(["click:#b"])));
    let (_, out) = run(&[&"capture", &"--url", &menu_url, &"--wait", &"0", &"--do", &"click:#none", &"--output", &dir.path("n.png")]);
    assert_eq!(out["error"]["code"], "page_failed", "{out}");

    // Responsive: one page per device, each with its own size and scale.
    let (code, out) = run(&[
        &"new",
        &dir.path("resp"),
        &"--page",
        &format!("home={menu_url}"),
        &"--devices",
        &"mobile,desktop",
        &"--viewport-only",
        &"--wait",
        &"0",
    ]);
    assert_eq!(code, 0, "{out}");
    let pages: Vec<(&str, &Value)> = out["pages"].as_array().unwrap().iter().map(|p| (p["id"].as_str().unwrap(), &p["size"])).collect();
    assert_eq!(
        pages,
        [("home-mobile", &serde_json::json!({ "w": 780, "h": 1688 })), ("home-desktop", &serde_json::json!({ "w": 1440, "h": 900 }))]
    );

    let (code, out) = run(&[&"capture", &"--url", &"ftp://x", &"--output", &dir.path("x.png")]);
    assert_eq!((code, out["error"]["code"].as_str()), (2, Some("invalid_arguments")));

    // A URL is a page by itself: new and add load it, named after it, with its title and context.
    let project = dir.path("site");
    let (code, out) = run(&[&"new", &project, &"--page", &url, &"--viewport-only", &"--theme", &"light", &"--wait", &"0"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!((&out["pages"][0]["id"], &out["pages"][0]["title"]), (&serde_json::json!("tall"), &serde_json::json!("Tall")));
    assert_eq!(out["captures"][0]["capture"]["theme"], "light");
    let (code, out) = run(&[&"add", &project, &url, &"--viewport-only", &"--scale", &"2", &"--wait", &"0"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!((&out["page"]["id"], &out["page"]["pixelRatio"]), (&serde_json::json!("tall-2"), &serde_json::json!(2.0)));
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(project.join("project.json")).unwrap()).unwrap();
    assert_eq!(
        saved["pages"][1]["context"],
        serde_json::json!({ "url": url, "title": "Tall", "viewport": { "w": 1280, "h": 800 }, "fullPage": false })
    );

    // Next round: every URL page loaded again the way it was taken, the old one kept to compare.
    let (code, out) = run(&[&"recapture", &project, &"--wait", &"0"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out["recaptured"].as_array().unwrap().len(), 2);
    assert_eq!(
        (&out["recaptured"][1]["page"]["pixelRatio"], &out["recaptured"][1]["replaced"]),
        (&serde_json::json!(2.0), &serde_json::json!(true))
    );
    assert_eq!(out["recaptured"][0]["capture"]["theme"], "light");
    assert!(project.join("pages").join("tall.previous.png").exists());
    let (code, out) = run(&[&"recapture", &project, &"--page", &"nope"]);
    assert_eq!((code, out["error"]["code"].as_str()), (2, Some("not_found")), "{out}");

    // The site is gone: nothing loads, nothing changes.
    std::fs::remove_file(&html).unwrap();
    let (code, out) = run(&[&"recapture", &project, &"--wait", &"0"]);
    assert_eq!(out["error"]["code"], "page_failed", "{out}");
    assert_ne!(code, 0);
}

#[test]
fn review_notes_a_round_delivered_do_not_come_back_in_the_next() {
    let dir = Dir::new("review-notes");
    let p = setup(&dir);
    let review_notes = || run(&[&"note", &"list", &p]).1["reviewNotes"].as_array().unwrap().len();
    assert_eq!(run(&[&"note", &"add", &p, &"--review", &"--comment", &"Use the brand blue"]).0, 0);
    let mut child = spawn(&[&"review", &p, &"--output", &dir.path("round-1"), &"--no-launch", &"--timeout", &"30"]);
    wait_until_open(&p);
    assert_eq!(run(&[&"submit", &p]).0, 0);
    let _ = child.wait();
    // Written after that round was sent: still to deliver.
    assert_eq!(run(&[&"note", &"add", &p, &"--review", &"--comment", &"And bigger titles"]).0, 0);
    assert_eq!(review_notes(), 2);

    let mut child = spawn(&[&"review", &p, &"--output", &dir.path("round-2"), &"--no-launch", &"--timeout", &"30"]);
    wait_until_open(&p);
    assert_eq!(review_notes(), 1);
    assert_eq!(run(&[&"submit", &p]).0, 0);
    let _ = child.wait();
    let feedback: Value = serde_json::from_str(&std::fs::read_to_string(dir.path("round-2").join("feedback.json")).unwrap()).unwrap();
    assert_eq!(feedback["notes"], serde_json::json!(["And bigger titles"]));
}

#[test]
fn a_page_the_person_removed_is_left_out_of_the_feedback_and_later_rounds() {
    use editstudio_core::{load_project, save_project};
    let dir = Dir::new("removed-page");
    let p = setup(&dir);
    // A note the person left unfinished on the page they then remove.
    assert_eq!(run(&[&"note", &"add", &p, &"--page", &"Settings-Page", &"--at", &"5,5", &"--comment", &"Old idea"]).0, 0);
    let mut review = load_project(&p).unwrap();
    review.page_mut("Settings-Page").unwrap().notes[0].comment.clear();
    assert!(editstudio_cli::rounds::set_removed(&mut review, "Settings-Page", true).is_ok());
    // The last page in the review stays: cancelling is how to send nothing.
    assert_eq!(editstudio_cli::rounds::set_removed(&mut review, "home", true).unwrap_err().code, "invalid_arguments");
    save_project(&review, &p).unwrap();

    assert_eq!(run(&[&"status", &p]).1["pages"][1]["removed"], true);
    let (code, out) = run(&[&"export", &p, &"--output", &dir.path("fb")]);
    assert_eq!(code, 0, "{out}");
    let feedback: Value = serde_json::from_str(&std::fs::read_to_string(dir.path("fb").join("feedback.json")).unwrap()).unwrap();
    assert_eq!(feedback["removedPages"], serde_json::json!([{ "id": "Settings-Page", "title": "Settings-Page" }]));
    assert_eq!(feedback["unchangedPages"], serde_json::json!([{ "id": "home", "title": "home" }]));
    assert!(!dir.path("fb").join("pages/Settings-Page").exists());

    // The agent sending the page again on purpose puts it back.
    let shot = dir.path("settings-2.png");
    screenshot(&shot, 120);
    let (code, out) = run(&[&"add", &p, &shot, &"--id", &"Settings-Page", &"--replace"]);
    assert_eq!((code, &out["restored"]), (0, &Value::Bool(true)), "{out}");
    assert!(run(&[&"status", &p]).1["pages"][1].get("removed").is_none());
}

#[test]
fn options_of_a_choice_ask_the_person_to_pick_one_and_the_feedback_says_which() {
    let dir = Dir::new("choice");
    let p = setup(&dir);
    for (id, shade) in [("header-a", 60), ("header-b", 160)] {
        let shot = dir.path(&format!("{id}.png"));
        screenshot(&shot, shade);
        let (code, out) = run(&[&"add", &p, &shot, &"--id", &id, &"--choice", &" Header layout "]);
        assert_eq!((code, &out["page"]["choice"]), (0, &Value::from("Header layout")), "{out}");
    }
    let (code, out) = run(&[&"add", &p, &dir.path("header-a.png"), &"--id", &"x", &"--choice", &" "]);
    assert_eq!((code, out["error"]["code"].as_str()), (2, Some("invalid_arguments")), "{out}");

    // Nothing picked and nothing said: the choice is still open.
    let (code, out) = run(&[&"export", &p, &"--output", &dir.path("open")]);
    assert_ne!(code, 0);
    assert!(out.to_string().contains("no_option_chosen"), "{out}");

    // Picking one unpicks the other; a page outside the choice cannot be picked.
    assert_eq!(run(&[&"choose", &p, &"header-a"]).0, 0);
    assert_eq!(run(&[&"choose", &p, &"header-b"]).0, 0);
    assert_eq!(run(&[&"choose", &p, &"home"]).1["error"]["code"], "invalid_arguments");
    let status = run(&[&"status", &p]).1;
    assert_eq!((&status["pages"][2]["chosen"], &status["pages"][3]["chosen"]), (&Value::Bool(false), &Value::Bool(true)));

    let (code, out) = run(&[&"export", &p, &"--output", &dir.path("fb")]);
    assert_eq!(code, 0, "{out}");
    let feedback: Value = serde_json::from_str(&std::fs::read_to_string(dir.path("fb").join("feedback.json")).unwrap()).unwrap();
    assert_eq!(
        feedback["choices"],
        serde_json::json!([{
            "choice": "Header layout",
            "chosen": { "id": "header-b", "title": "header-b" },
            "options": [{ "id": "header-a", "title": "header-a" }, { "id": "header-b", "title": "header-b" }],
        }])
    );
    // Options are answered in choices, not listed as pages to leave as they are.
    let unchanged: Vec<&str> = feedback["unchangedPages"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(unchanged, ["home", "Settings-Page"]);

    // A note on an option answers the choice too ("none of these, because...").
    assert_eq!(run(&[&"choose", &p, &"header-b", &"--unpick"]).0, 0);
    assert_eq!(run(&[&"note", &"add", &p, &"--page", &"header-a", &"--at", &"5,5", &"--comment", &"Neither: keep the old one"]).0, 0);
    let (code, out) = run(&[&"export", &p, &"--output", &dir.path("none")]);
    assert_eq!(code, 0, "{out}");
    let feedback: Value = serde_json::from_str(&std::fs::read_to_string(dir.path("none").join("feedback.json")).unwrap()).unwrap();
    assert_eq!(feedback["choices"][0]["chosen"], Value::Null);
    assert_eq!((&feedback["pages"][0]["choice"], &feedback["pages"][0]["chosen"]), (&Value::from("Header layout"), &Value::Bool(false)));
}

#[test]
fn an_option_can_span_pages_and_is_picked_as_a_whole() {
    let dir = Dir::new("option-pages");
    let p = setup(&dir);
    for (option, shade) in [("pill", 60), ("dark", 160)] {
        for page in ["home", "pricing"] {
            let shot = dir.path(&format!("{page}-{option}.png"));
            screenshot(&shot, shade);
            let id = format!("{page}-{option}");
            let (code, out) = run(&[&"add", &p, &shot, &"--id", &id, &"--choice", &"Header", &"--option", &option]);
            assert_eq!((code, &out["page"]["option"]), (0, &Value::from(option)), "{out}");
        }
    }
    // An option belongs to a choice.
    let (code, out) = run(&[&"add", &p, &dir.path("home-pill.png"), &"--id", &"x", &"--option", &"pill"]);
    assert_eq!((code, out["error"]["code"].as_str()), (2, Some("invalid_arguments")), "{out}");

    // Picking one page picks its whole option.
    assert_eq!(run(&[&"choose", &p, &"pricing-dark"]).0, 0);
    let status = run(&[&"status", &p]).1;
    let chosen: Vec<(&str, bool)> =
        status["pages"].as_array().unwrap()[2..].iter().map(|p| (p["id"].as_str().unwrap(), p["chosen"].as_bool().unwrap())).collect();
    assert_eq!(chosen, [("home-pill", false), ("pricing-pill", false), ("home-dark", true), ("pricing-dark", true)]);

    let (code, out) = run(&[&"export", &p, &"--output", &dir.path("fb")]);
    assert_eq!(code, 0, "{out}");
    let feedback: Value = serde_json::from_str(&std::fs::read_to_string(dir.path("fb").join("feedback.json")).unwrap()).unwrap();
    let dark = serde_json::json!({
        "id": "dark", "title": "dark",
        "pages": [{ "id": "home-dark", "title": "home-dark" }, { "id": "pricing-dark", "title": "pricing-dark" }],
    });
    assert_eq!(feedback["choices"][0]["chosen"], dark);
    assert_eq!(feedback["choices"][0]["options"].as_array().unwrap().len(), 2);
    assert_eq!(feedback["choices"][0]["options"][1], dark);
}
