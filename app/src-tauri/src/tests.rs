//! The review window's operations against real project folders, as the
//! frontend calls them (minus the webview).

use super::*;
use editstudio_core::project::{update_project, ProjectError};
use editstudio_core::session::start_session;
use editstudio_core::Page;
use image::{Rgba, RgbaImage};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("editstudio-app-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A page with a blue block on top and a red block below.
fn project(dir: &Dir) -> PathBuf {
    let image = RgbaImage::from_fn(300, 200, |x, y| match (x, y) {
        (20..140, 20..60) => Rgba([40, 80, 200, 255]),
        (20..140, 100..140) => Rgba([200, 50, 40, 255]),
        _ => Rgba([250, 250, 250, 255]),
    });
    let mut page = Page::new(image, "Home");
    page.id = "home".into();
    let review = Review { title: "Test".into(), pages: vec![page], ..Default::default() };
    let path = dir.0.join("project");
    save_project(&review, &path).unwrap();
    path
}

fn app() -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder().manage(AppState::default()).build(tauri::test::mock_context(tauri::test::noop_assets())).unwrap()
}

fn point(x: i32, y: i32) -> NewNote {
    NewNote::Point { at: XY { x, y } }
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Box4 {
    Box4 { x, y, w, h }
}

fn on_disk(path: &Path) -> Review {
    load_project(path).unwrap()
}

fn note_count(path: &Path) -> usize {
    on_disk(path).pages[0].notes.len()
}

#[test]
fn notes_moves_undo_and_redo_are_saved_at_once() {
    let dir = Dir::new("edits");
    let path = project(&dir);
    let app = app();
    open_project(app.state(), path.clone()).unwrap();

    add_note(app.state(), Some("home".into()), point(200, 180), "Too faint".into(), None).unwrap();
    assert_eq!(note_count(&path), 1);

    let moved = move_block(app.state(), "home".into(), rect(20, 20, 120, 40), rect(150, 20, 120, 40), None).unwrap();
    assert_eq!(moved["result"]["note"]["kind"], "move");
    assert!(on_disk(&path).pages[0].layout.is_some());
    assert_eq!(note_count(&path), 2);

    undo(app.state()).unwrap();
    assert_eq!(note_count(&path), 1);
    undo(app.state()).unwrap();
    assert_eq!(note_count(&path), 0);
    let back = redo(app.state()).unwrap();
    assert_eq!(note_count(&path), 1);
    assert_eq!(back["project"]["canRedo"], true);
}

#[test]
fn a_box_half_over_a_moved_block_asks_whose_it_is() {
    let dir = Dir::new("owner");
    let path = project(&dir);
    let app = app();
    open_project(app.state(), path.clone()).unwrap();
    move_block(app.state(), "home".into(), rect(20, 20, 120, 40), rect(150, 20, 120, 40), None).unwrap();

    let half_over = || NewNote::Rect { rect: rect(120, 30, 60, 20), picked: None };
    let asked = add_note(app.state(), Some("home".into()), half_over(), "Align this".into(), None).unwrap_err();
    assert_eq!(asked["code"], "parent_unconfirmed");
    assert_eq!(note_count(&path), 1, "nothing is saved until the person answers");

    let answered = add_note(app.state(), Some("home".into()), half_over(), "Align this".into(), Some("child".into())).unwrap();
    assert_eq!(answered["result"]["note"]["parent"]["state"], "child");
    assert_eq!(note_count(&path), 2);
}

#[test]
fn a_region_the_window_picked_tells_the_agent_how_it_was_found() {
    let dir = Dir::new("picked");
    let path = project(&dir);
    let app = app();
    let detected = editstudio_core::Candidate::new(
        editstudio_core::Rect::new(20, 20, 120, 40),
        editstudio_core::Target::vision("color-region", "Color region"),
    );
    update_project(&path, |r| {
        r.pages[0].candidates = vec![detected.clone()];
        Ok::<_, ProjectError>(())
    })
    .unwrap();
    open_project(app.state(), path.clone()).unwrap();
    let b = detected.bounds;
    let add = |r: Box4, picked: Option<&str>| {
        let note = NewNote::Rect { rect: r, picked: picked.map(str::to_owned) };
        add_note(app.state(), Some("home".into()), note, "This".into(), Some("standalone".into())).unwrap()["result"]["note"]["label"]
            .clone()
    };

    assert_eq!(add(rect(b.x, b.y, b.w, b.h), Some("object")), detected.target.label.as_str(), "a detected region keeps its label");
    assert_eq!(add(rect(200, 150, 30, 20), Some("object")), "Object");
    assert_eq!(add(rect(200, 150, 30, 20), Some("snapped")), "Snapped box");
    assert_eq!(add(rect(200, 150, 30, 20), None), Value::Null, "a box drawn by hand has no target");
    let targets: Vec<String> = on_disk(&path).pages[0].notes.iter().map(|n| n.target.method.clone()).collect();
    assert_eq!(targets[1..], ["smart-select", "snap", "user-selection"]);
}

#[test]
fn an_image_the_person_brings_becomes_a_page_the_agent_knows_is_theirs() {
    let dir = Dir::new("bring");
    let path = project(&dir);
    let app = app();
    open_project(app.state(), path.clone()).unwrap();
    let image = dir.0.join("Reference shot.png");
    RgbaImage::from_pixel(64, 48, Rgba([10, 120, 60, 255])).save(&image).unwrap();

    let added = add_page_file(app.state(), image.clone(), Some("home".into()), None, None).unwrap();
    assert_eq!(added["result"]["position"], 2);
    let page = &on_disk(&path).pages[1];
    assert_eq!((page.title.as_str(), page.image.width()), ("Reference shot", 64));
    assert_eq!(page.context.as_ref().unwrap()["addedBy"], "reviewer");

    let again = add_page_file(app.state(), image, None, None, None).unwrap();
    assert_ne!(again["result"]["page"]["id"], added["result"]["page"]["id"], "each gets its own id");
    let missing = add_page_file(app.state(), dir.0.join("nope.png"), None, None, None).unwrap_err();
    assert_eq!(missing["code"], "not_found");

    // Adding a page takes no undo step: undo right after takes back the note before it.
    add_note(app.state(), Some("home".into()), point(10, 10), "Before the page".into(), None).unwrap();
    add_page_file(app.state(), dir.0.join("Reference shot.png"), None, None, None).unwrap();
    undo(app.state()).unwrap();
    assert_eq!(note_count(&path), 0);
    assert_eq!(on_disk(&path).pages.len(), 4, "the pages stay");
}

#[test]
fn edits_made_while_the_agent_saved_keep_the_agents_work() {
    let dir = Dir::new("agent");
    let path = project(&dir);
    let app = app();
    open_project(app.state(), path.clone()).unwrap();
    add_note(app.state(), Some("home".into()), point(10, 10), "Mine, first".into(), None).unwrap();

    // The agent adds a note behind the window's back.
    let agent = |text: &'static str| {
        update_project(&path, |r| notes::add(r, Some("home"), Some(Spot::Point(Point::new(250, 150))), text, Ownership::Ask)).unwrap();
    };
    agent("From the agent");

    let rebased = add_note(app.state(), Some("home".into()), point(30, 30), "Mine, second".into(), None).unwrap();
    assert_eq!(rebased["reloaded"], true);
    assert_eq!(rebased["project"]["canUndo"], false, "undo history from before the agent's change is dropped");
    assert_eq!(note_count(&path), 3);

    // Undo after another agent change must not replay an old snapshot over it.
    add_note(app.state(), Some("home".into()), point(50, 50), "Mine, third".into(), None).unwrap();
    agent("Agent again");
    let undone = undo(app.state()).unwrap();
    assert_eq!(undone["reloaded"], true);
    let comments: Vec<String> = on_disk(&path).pages[0].notes.iter().map(|n| n.comment.clone()).collect();
    assert_eq!(comments, ["Mine, first", "From the agent", "Mine, second", "Mine, third", "Agent again"]);
}

#[test]
fn finish_hands_the_feedback_to_the_waiting_agent() {
    let dir = Dir::new("finish");
    let path = project(&dir);
    let app = app();
    open_project(app.state(), path.clone()).unwrap();

    assert_eq!(finish(app.state()).unwrap_err()["code"], "no_open_session");

    let output = dir.0.join("round-1");
    start_session(&path, &output).unwrap();
    add_note(app.state(), Some("home".into()), point(200, 180), "Too faint".into(), None).unwrap();
    let done = finish(app.state()).unwrap();
    assert_eq!(done["project"]["session"]["status"], "submitted");
    assert!(output.join("feedback.json").is_file());
    assert!(output.join("pages/home/annotated.png").is_file());

    assert_eq!(finish(app.state()).unwrap_err()["code"], "no_open_session");
}

#[test]
fn the_person_orders_and_renames_pages_and_undo_takes_it_back() {
    let dir = Dir::new("order");
    let path = project(&dir);
    for (id, title) in [("pricing", "Pricing"), ("about", "About")] {
        update_project(&path, |r| {
            let mut page = Page::new(RgbaImage::from_pixel(40, 30, Rgba([200, 200, 200, 255])), title);
            page.id = id.into();
            r.pages.push(page);
            Ok::<_, ProjectError>(())
        })
        .unwrap();
    }
    let app = app();
    open_project(app.state(), path.clone()).unwrap();
    let order = || on_disk(&path).pages.iter().map(|p| p.id.clone()).collect::<Vec<_>>();

    move_page(app.state(), "about".into(), Some("home".into())).unwrap();
    assert_eq!(order(), ["about", "home", "pricing"]);
    move_page(app.state(), "about".into(), None).unwrap();
    assert_eq!(order(), ["home", "pricing", "about"]);
    let missing = move_page(app.state(), "about".into(), Some("nope".into())).unwrap_err();
    assert_eq!(missing["code"], "not_found");

    rename_page(app.state(), "home".into(), "  Landing \n page ".into()).unwrap();
    assert_eq!(on_disk(&path).pages[0].title, "Landing page");
    assert_eq!(on_disk(&path).pages[0].id, "home", "the agent's id stays");
    assert_eq!(rename_page(app.state(), "home".into(), "   ".into()).unwrap_err()["code"], "invalid_arguments");

    undo(app.state()).unwrap();
    assert_eq!(on_disk(&path).pages[0].title, "Home");
    undo(app.state()).unwrap();
    assert_eq!(order(), ["about", "home", "pricing"]);
    redo(app.state()).unwrap();
    assert_eq!(order(), ["home", "pricing", "about"]);
}

#[test]
fn hiding_private_data_pixelates_the_screenshot_and_undo_brings_it_back() {
    let dir = Dir::new("hide");
    let path = project(&dir);
    let app = app();
    open_project(app.state(), path.clone()).unwrap();
    let before = on_disk(&path).pages[0].image.clone();
    let look_before = open_project(app.state(), path.clone()).unwrap()["pages"][0]["look"].clone();

    let hidden = hide_area(app.state(), "home".into(), rect(0, 0, 160, 80)).unwrap();
    assert_eq!(hidden["result"]["hidden"], json!({ "x": 0, "y": 0, "w": 160, "h": 80 }));
    assert_ne!(hidden["project"]["pages"][0]["look"], look_before, "the window loads the new pixels");
    let saved = on_disk(&path).pages.remove(0);
    assert_eq!(saved.hidden, [Rect::new(0, 0, 160, 80)]);
    assert!(saved.image != before, "pixelated on disk, where the agent reads it");

    undo(app.state()).unwrap();
    let undone = on_disk(&path).pages.remove(0);
    assert!(undone.hidden.is_empty());
    assert!(undone.image == before, "the screenshot as it was");
    redo(app.state()).unwrap();
    assert!(on_disk(&path).pages[0].image == saved.image, "hidden again");

    let off = hide_area(app.state(), "home".into(), rect(500, 500, 10, 10)).unwrap_err();
    assert_eq!(off["code"], "invalid_arguments");
}

#[test]
fn an_image_attached_to_a_note_shows_the_agent_what_it_means() {
    let dir = Dir::new("attach");
    let path = project(&dir);
    let app = app();
    open_project(app.state(), path.clone()).unwrap();
    let added =
        add_note(app.state(), Some("home".into()), NewNote::Rect { rect: rect(20, 20, 60, 30), picked: None }, "This icon".into(), None)
            .unwrap();
    let note = added["result"]["note"]["id"].as_str().unwrap().to_owned();
    let icon = dir.0.join("icon.png");
    RgbaImage::from_pixel(32, 32, Rgba([200, 30, 30, 255])).save(&icon).unwrap();

    let attached = add_page_file(app.state(), icon, None, Some("home".into()), Some(note.clone())).unwrap();
    let reference = attached["result"]["page"]["id"].as_str().unwrap().to_owned();
    assert_eq!(attached["result"]["note"]["reference"], reference.as_str());
    let saved = on_disk(&path);
    assert_eq!(saved.pages[1].id, reference, "right after the note's page");
    assert_eq!(saved.pages[1].title, "Reference for note 1");
    assert_eq!(saved.pages[0].notes[0].embedded_image_id.as_deref(), Some(reference.as_str()));

    detach_image(app.state(), "home".into(), note.clone()).unwrap();
    assert_eq!(on_disk(&path).pages[0].notes[0].embedded_image_id, None);
    undo(app.state()).unwrap();
    assert_eq!(on_disk(&path).pages[0].notes[0].embedded_image_id.as_deref(), Some(reference.as_str()), "undo puts the link back");

    let missing = add_page_file(app.state(), dir.0.join("icon.png"), None, Some("home".into()), Some("nope".into())).unwrap_err();
    assert_eq!(missing["code"], "not_found");
}
