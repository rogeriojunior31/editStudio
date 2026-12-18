//! The editStudio review window: the person's side of the agent hand-off.
//!
//! The project lives in memory between edits; every edit is saved at once with
//! the revision it was loaded at. When the agent changed the project meanwhile,
//! the project is reloaded and the edit applied again (docs/UI-PROTOCOL.md).

use editstudio_cli::notes::{self, Destination, Ownership, Picked, Source, Spot};
use editstudio_cli::out::{Failure, Outcome};
use editstudio_cli::rounds::{self, AddArgs, Loaded};
use editstudio_core::layout::LayoutState;
use editstudio_core::project::{load_project, save_project, ProjectError, PROJECT_FILE};
use editstudio_core::session::{
    cancel_session, read_session, submit_review_with, viewer_beat, viewer_left, waited_on, SessionError, SessionStatus,
};
use editstudio_core::{layout::render_layout, Note, Page, Point, Rect, Review};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

mod smart;
use tauri::http::Response;
use tauri::{Manager, State};

const UNDO_DEPTH: usize = 100;

/// What undo restores: every note and layout edit, which pages are in the
/// review, their order and titles, and which options are picked. Images only
/// as far as hidden areas go, from the screenshots kept in `Open::originals`.
#[derive(Clone)]
struct Snapshot {
    review_notes: Vec<String>,
    pages: Vec<PageSnapshot>,
}

/// What the person changes on a page: undo puts it back.
#[derive(Clone)]
struct PageSnapshot {
    id: String,
    title: String,
    hidden: Vec<Rect>,
    notes: Vec<Note>,
    layout: Option<LayoutState>,
    removed: bool,
    chosen: bool,
}

impl Snapshot {
    fn of(review: &Review) -> Self {
        Snapshot {
            review_notes: review.notes.clone(),
            pages: review
                .pages
                .iter()
                .map(|p| PageSnapshot {
                    id: p.id.clone(),
                    title: p.title.clone(),
                    hidden: p.hidden.clone(),
                    notes: p.notes.clone(),
                    layout: p.layout.clone(),
                    removed: p.removed,
                    chosen: p.chosen,
                })
                .collect(),
        }
    }

    fn restore(&self, review: &mut Review, originals: &Originals) {
        review.notes = self.review_notes.clone();
        for saved in &self.pages {
            if let Some(page) = review.page_mut(&saved.id) {
                page.title = saved.title.clone();
                // Hidden areas come back off the screenshot as it was before any was hidden.
                if page.hidden != saved.hidden {
                    if let Some((_, original)) = originals.get(&saved.id).filter(|(at, _)| *at == page.created_at) {
                        page.image = original.clone();
                        page.hidden.clear();
                        for area in &saved.hidden {
                            page.hide(*area);
                        }
                    }
                }
                page.notes = saved.notes.clone();
                page.layout = saved.layout.clone();
                page.removed = saved.removed;
                page.chosen = saved.chosen;
            }
        }
        // Back in the order they had; a page added since stays after the page it followed.
        let mut rank = 0.0;
        let mut keyed: Vec<(f64, Page)> = std::mem::take(&mut review.pages)
            .into_iter()
            .map(|page| {
                rank = match self.pages.iter().position(|s| s.id == page.id) {
                    Some(i) => i as f64,
                    None => rank + 0.001,
                };
                (rank, page)
            })
            .collect();
        keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
        review.pages = keyed.into_iter().map(|(_, p)| p).collect();
    }
}

/// A page's screenshot from before anything was hidden in it this session, by
/// page id, with the screenshot's `created_at` (a replaced page has another).
type Originals = HashMap<String, (String, image::RgbaImage)>;

#[derive(Default)]
struct Open {
    dir: PathBuf,
    review: Review,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    originals: Originals,
    /// Encoded page images by (page id, look) so unchanged pages are not re-encoded.
    images: HashMap<String, (u64, Vec<u8>)>,
}

#[derive(Default)]
struct AppState {
    open: Mutex<Option<Open>>,
    /// The project folder given on the command line (`<exe> <project>`).
    launch: Mutex<Option<PathBuf>>,
    smart: Arc<smart::Smart>,
}

type Reply = Result<Value, Value>;

fn fail(f: Failure) -> Value {
    let mut error = serde_json::Map::new();
    error.insert("code".into(), f.code.into());
    error.insert("message".into(), f.message.into());
    error.extend(f.details);
    Value::Object(error)
}

fn none_open() -> Value {
    json!({ "code": "no_project", "message": "No project is open." })
}

/// Fingerprint of how a page looks, for image and smart-select caching: its
/// screenshot (a page replaced under the same id gets a new one) and its
/// layout edits.
fn look(page: &Page) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (&page.created_at, page.image.dimensions(), &page.hidden).hash(&mut h);
    if let Some(l) = &page.layout {
        format!("{:?}", editstudio_core::layout::layout_movements(l)).hash(&mut h);
    }
    h.finish()
}

fn session_view(dir: &Path) -> Value {
    match read_session(dir).ok().flatten() {
        Some(s) => json!({
            "id": s.id,
            "status": s.status,
            "waited": s.status == SessionStatus::Open && waited_on(dir, &s),
            "output": s.output,
        }),
        None => Value::Null,
    }
}

fn view(open: &Open) -> Value {
    let r = &open.review;
    json!({
        "dir": open.dir,
        "title": r.title,
        "revision": r.revision,
        "reviewNotes": r.notes.iter().enumerate().map(|(i, c)| json!({ "id": format!("review-{}", i + 1), "comment": c })).collect::<Vec<_>>(),
        "pages": r.pages.iter().map(|p| {
            let mut v = notes::page_view(p);
            v["look"] = format!("{:x}", look(p)).into();
            v
        }).collect::<Vec<_>>(),
        "session": session_view(&open.dir),
        "canUndo": !open.undo.is_empty(),
        "canRedo": !open.redo.is_empty(),
    })
}

fn load(dir: &Path) -> Result<Open, Value> {
    let review = load_project(dir).map_err(|e| fail(e.into()))?;
    Ok(Open { dir: dir.to_path_buf(), review, ..Default::default() })
}

/// How a save went.
enum Saved {
    /// On top of what was loaded.
    Plain,
    /// The agent saved meanwhile: its project was reloaded and the edit applied on top.
    /// Undo history no longer matches and is dropped.
    Rebased(Value),
}

/// Saves; when the agent saved meanwhile, reloads and applies `again` on top.
fn save(open: &mut Open, again: Option<&dyn Fn(&mut Review) -> Outcome>) -> Result<Saved, Value> {
    match save_project(&open.review, &open.dir) {
        Ok(revision) => {
            open.review.revision = revision;
            Ok(Saved::Plain)
        }
        Err(ProjectError::Conflict { .. }) => {
            let mut fresh = load_project(&open.dir).map_err(|e| fail(e.into()))?;
            let out = match again {
                Some(again) => again(&mut fresh).map_err(fail)?,
                None => Value::Null,
            };
            if again.is_some() {
                fresh.revision = save_project(&fresh, &open.dir).map_err(|e| fail(e.into()))?;
            }
            open.review = fresh;
            open.undo.clear();
            open.redo.clear();
            open.images.clear();
            Ok(Saved::Rebased(out))
        }
        Err(e) => Err(fail(e.into())),
    }
}

/// Applies an edit, saves it, and records it for undo.
fn edit(state: &AppState, change: impl Fn(&mut Review) -> Outcome) -> Reply {
    let mut guard = state.open.lock().unwrap();
    let open = guard.as_mut().ok_or_else(none_open)?;
    let before = Snapshot::of(&open.review);
    let result = match change(&mut open.review) {
        Ok(v) => v,
        Err(f) => {
            before.restore(&mut open.review, &open.originals);
            return Err(fail(f));
        }
    };
    match save(open, Some(&change)) {
        Ok(Saved::Plain) => {
            open.undo.push(before);
            if open.undo.len() > UNDO_DEPTH {
                open.undo.remove(0);
            }
            open.redo.clear();
            Ok(json!({ "result": result, "project": view(open) }))
        }
        Ok(Saved::Rebased(result)) => Ok(json!({ "result": result, "project": view(open), "reloaded": true })),
        Err(e) => {
            before.restore(&mut open.review, &open.originals);
            Err(e)
        }
    }
}

#[tauri::command]
fn launch_path(state: State<AppState>) -> Option<PathBuf> {
    state.launch.lock().unwrap().clone()
}

#[tauri::command]
fn open_project(state: State<AppState>, path: PathBuf) -> Reply {
    let path =
        if path.file_name().is_some_and(|n| n == PROJECT_FILE) { path.parent().map(Path::to_path_buf).unwrap_or(path) } else { path };
    let open = load(&path)?;
    let v = view(&open);
    state.smart.start();
    let _ = viewer_beat(&open.dir);
    if let Some(previous) = state.open.lock().unwrap().replace(open) {
        viewer_left(&previous.dir);
    }
    Ok(v)
}

/// Picks up changes made by the agent and the session state.
#[tauri::command]
fn poll(state: State<AppState>) -> Reply {
    let mut guard = state.open.lock().unwrap();
    let open = guard.as_mut().ok_or_else(none_open)?;
    let on_disk = std::fs::read(open.dir.join(PROJECT_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["revision"].as_u64());
    let reloaded = on_disk.is_some_and(|r| r != open.review.revision);
    if reloaded {
        // The agent changed the project: undo history no longer matches it.
        let fresh = load(&open.dir)?;
        open.review = fresh.review;
        open.images.clear();
        open.undo.clear();
        open.redo.clear();
    }
    Ok(json!({ "reloaded": reloaded, "project": view(open), "smart": state.smart.status() }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct XY {
    x: i32,
    y: i32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Box4 {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Box4 {
    fn rect(&self) -> Rect {
        Rect::new(self.x, self.y, self.w, self.h)
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum NewNote {
    Point {
        at: XY,
    },
    Rect {
        rect: Box4,
        /// Set when the window picked the region for the person: `object` or `snapped`.
        #[serde(default)]
        picked: Option<String>,
    },
    Region {
        at: XY,
        level: usize,
    },
    Arrow {
        from: XY,
        to: XY,
    },
    Stroke {
        points: Vec<XY>,
        #[serde(default)]
        pen: Option<editstudio_core::Pen>,
    },
    Page,
    Review,
}

fn ownership(answer: Option<&str>) -> Ownership {
    match answer {
        Some("child") => Ownership::Child,
        Some("standalone") => Ownership::Standalone,
        _ => Ownership::Ask,
    }
}

impl NewNote {
    /// Where on the page; `None` for a note about the whole review.
    fn spot(&self) -> Option<Spot> {
        Some(match self {
            NewNote::Point { at } => Spot::Point(Point::new(at.x, at.y)),
            NewNote::Rect { rect, picked } => match picked.as_deref() {
                Some("object") => Spot::Picked(rect.rect(), Picked::Object),
                Some("snapped") => Spot::Picked(rect.rect(), Picked::Snapped),
                _ => Spot::Rect(rect.rect()),
            },
            NewNote::Region { at, level } => Spot::RegionAt(Point::new(at.x, at.y), *level),
            NewNote::Arrow { from, to } => Spot::Arrow(Point::new(from.x, from.y), Point::new(to.x, to.y)),
            NewNote::Stroke { points, pen } => Spot::Stroke(
                points.iter().map(|p| Point::new(p.x, p.y)).collect(),
                // A color that is not #rrggbb draws with the default pen.
                pen.as_ref().and_then(|p| editstudio_core::Pen::new(&p.color, p.size)),
            ),
            NewNote::Page => Spot::WholePage,
            NewNote::Review => return None,
        })
    }
}

#[tauri::command]
fn add_note(state: State<AppState>, page: Option<String>, note: NewNote, comment: String, ownership: Option<String>) -> Reply {
    let ownership = self::ownership(ownership.as_deref());
    edit(&state, |r| {
        let spot = note.spot();
        let page = if spot.is_some() { page.as_deref() } else { None };
        notes::add(r, page, spot, &comment, ownership)
    })
}

/// Puts a note somewhere else on its page, or reshapes it, keeping its words.
#[tauri::command]
fn place_note(state: State<AppState>, page: String, id: String, note: NewNote, ownership: Option<String>) -> Reply {
    let ownership = self::ownership(ownership.as_deref());
    edit(&state, |r| match note.spot() {
        Some(spot) => notes::place_note(r, Some(&page), &id, spot, ownership),
        None => Err(editstudio_cli::out::Failure::invalid("a review note has no place on a page")),
    })
}

/// A screenshot the person brings into the review becomes a new page after
/// `after`. Its context says so (`addedBy: reviewer`) for the agent. Not
/// undone with undo (no image is, so it takes no undo step); the person
/// removes it like any page.
///
/// With `for_note` (page id, note id) the image is that note's reference
/// ("like this"): it goes right after the note's page and the note points at it.
fn add_image(state: &AppState, file: &Path, title: String, after: Option<String>, for_note: Option<(String, String)>) -> Reply {
    let loaded = Loaded::from_file(file).map_err(fail)?;
    let target = file.to_string_lossy().into_owned();
    let (title, after) = match &for_note {
        Some((page, note)) => {
            let guard = state.open.lock().unwrap();
            let open = guard.as_ref().ok_or_else(none_open)?;
            let n = open
                .review
                .page(page)
                .and_then(|p| p.notes.iter().position(|x| x.id == *note))
                .ok_or_else(|| fail(Failure::not_found(format!("no note {note:?} on page {page:?}"))))?;
            (format!("Reference for note {}", n + 1), Some(page.clone()))
        }
        None => (title, after),
    };
    let args = AddArgs {
        id: None,
        title: Some(title),
        replace: false,
        context: Some(json!({ "addedBy": "reviewer" }).to_string()),
        after,
        pixel_ratio: None,
        choice: None,
        option: None,
        last_review: None,
    };
    let mut guard = state.open.lock().unwrap();
    let open = guard.as_mut().ok_or_else(none_open)?;
    let dir = open.dir.clone();
    let change = |r: &mut Review| {
        let mut added = rounds::add(&dir, r, &target, loaded.clone(), args.clone())?;
        if let (Some((page, note)), Some(id)) = (&for_note, added["page"]["id"].as_str()) {
            added["note"] = notes::set_reference(r, Some(page), note, Some(id))?["note"].take();
        }
        Ok(added)
    };
    let result = change(&mut open.review).map_err(fail)?;
    match save(open, Some(&change)) {
        Ok(Saved::Plain) => Ok(json!({ "result": result, "project": view(open) })),
        Ok(Saved::Rebased(result)) => Ok(json!({ "result": result, "project": view(open), "reloaded": true })),
        Err(e) => {
            // Not saved: not in the review either.
            if let Some(id) = result["page"]["id"].as_str() {
                open.review.pages.retain(|p| p.id != id);
            }
            Err(e)
        }
    }
}

/// An image file dropped on the window or picked in the Pages panel. Off the
/// window's thread: reading a big image and finding its regions takes a moment.
#[tauri::command(async)]
fn add_page_file(state: State<AppState>, path: PathBuf, after: Option<String>, note_page: Option<String>, note: Option<String>) -> Reply {
    let title = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Image".into());
    add_image(&state, &path, title, after, note_page.zip(note))
}

/// The latest release, and how this copy was installed (asks GitHub).
#[tauri::command(async)]
fn update_status() -> Value {
    editstudio_cli::update::status()
}

/// Updates editStudio the way it was installed, as soon as this window and
/// every editStudio command have closed. False: built from source or by hand,
/// so `updateWith` is the way.
#[tauri::command(async)]
fn update_now(version: String) -> Result<bool, Value> {
    let (dir, kind) = editstudio_cli::update::this_install().ok_or_else(|| json!({ "message": "no folder for this program" }))?;
    editstudio_cli::update::start(&dir, &kind, &version).map_err(fail)
}

/// The note no longer points at an image (the image's page stays).
#[tauri::command]
fn detach_image(state: State<AppState>, page: String, id: String) -> Reply {
    edit(&state, |r| notes::set_reference(r, Some(&page), &id, None))
}

/// An image pasted into the window: its bytes, the page to add it after in the `after` header.
#[tauri::command(async)]
fn add_page_bytes(state: State<AppState>, request: tauri::ipc::Request<'_>) -> Reply {
    // Raw bytes, or, where the webview sends invoke bodies as JSON, the same
    // bytes as an array or as an object keyed by index (a serialized Uint8Array).
    let too_big = || fail(Failure::invalid("the image is larger than 48 MiB"));
    let bytes: Vec<u8> = match request.body() {
        tauri::ipc::InvokeBody::Json(Value::Array(items)) if items.len() as u64 > rounds::MAX_INPUT_BYTES => return Err(too_big()),
        tauri::ipc::InvokeBody::Json(Value::Object(map)) if map.len() as u64 > rounds::MAX_INPUT_BYTES => return Err(too_big()),
        tauri::ipc::InvokeBody::Raw(bytes) => bytes.clone(),
        tauri::ipc::InvokeBody::Json(Value::Array(items)) => items.iter().filter_map(|v| v.as_u64().map(|b| b as u8)).collect(),
        tauri::ipc::InvokeBody::Json(Value::Object(map)) => {
            let mut indexed: Vec<(usize, u8)> = map.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v.as_u64()? as u8))).collect();
            indexed.sort_unstable_by_key(|(i, _)| *i);
            indexed.into_iter().map(|(_, b)| b).collect()
        }
        _ => return Err(fail(Failure::invalid("expected the image's bytes"))),
    };
    let bytes = bytes.as_slice();
    if bytes.len() as u64 > rounds::MAX_INPUT_BYTES {
        return Err(too_big());
    }
    let format = image::guess_format(bytes).map_err(|_| fail(Failure::invalid("the clipboard holds no image editStudio can read")))?;
    let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let (after, for_note) = (header("after"), header("note-page").zip(header("note")));
    // Named for the page id it gives ("pasted", "pasted-2"...), in a folder of its own.
    let folder = std::env::temp_dir().join(format!("editstudio-paste-{}", editstudio_core::note::unique_id()));
    let file = folder.join(format!("pasted.{}", format.extensions_str().first().copied().unwrap_or("png")));
    let written = std::fs::create_dir_all(&folder).and_then(|_| std::fs::write(&file, bytes));
    let result = match written {
        Ok(()) => add_image(&state, &file, "Pasted image".into(), after, for_note),
        Err(e) => Err(fail(Failure::new("io_error", 5, format!("could not keep the pasted image: {e}")))),
    };
    let _ = std::fs::remove_dir_all(&folder);
    result
}

#[tauri::command]
fn edit_note(state: State<AppState>, page: Option<String>, id: String, comment: String) -> Reply {
    edit(&state, |r| notes::edit(r, page.as_deref(), &id, &comment))
}

#[tauri::command]
fn remove_note(state: State<AppState>, page: Option<String>, id: String) -> Reply {
    edit(&state, |r| notes::remove(r, page.as_deref(), &id))
}

/// Takes a page out of the review, or puts it back. The screenshot stays.
#[tauri::command]
fn set_page_removed(state: State<AppState>, page: String, removed: bool) -> Reply {
    edit(&state, |r| editstudio_cli::rounds::set_removed(r, &page, removed))
}

/// Pixelates an area of a page: private data the agent should not see.
#[tauri::command]
fn hide_area(state: State<AppState>, page: String, rect: Box4) -> Reply {
    {
        let mut guard = state.open.lock().unwrap();
        let open = guard.as_mut().ok_or_else(none_open)?;
        // Keep the screenshot as it is now, so undo can bring it back.
        if let Some(p) = open.review.pages.iter().find(|p| p.id == page) {
            let kept = open.originals.get(&page).is_some_and(|(at, _)| *at == p.created_at);
            if !kept {
                open.originals.insert(page.clone(), (p.created_at.clone(), p.image.clone()));
            }
        }
    }
    edit(&state, |r| editstudio_cli::rounds::hide(r, &page, rect.rect()))
}

#[tauri::command]
fn move_page(state: State<AppState>, page: String, before: Option<String>) -> Reply {
    edit(&state, |r| editstudio_cli::rounds::move_page(r, &page, before.as_deref()))
}

#[tauri::command]
fn rename_page(state: State<AppState>, page: String, title: String) -> Reply {
    edit(&state, |r| editstudio_cli::rounds::rename_page(r, &page, &title))
}

#[tauri::command]
fn choose_option(state: State<AppState>, page: String, chosen: bool) -> Reply {
    edit(&state, |r| editstudio_cli::rounds::set_chosen(r, &page, chosen))
}

#[tauri::command]
fn move_block(state: State<AppState>, page: String, from: Box4, to: Box4, comment: Option<String>) -> Reply {
    edit(&state, |r| {
        notes::move_block(r, Some(&page), Source::Rect(from.rect()), Destination::Rect(to.rect()), comment.as_deref().unwrap_or(""))
    })
}

/// The page as it looks now (moves applied) and its look fingerprint.
fn current_image(state: &AppState, page: &str) -> Option<(u64, Arc<image::RgbaImage>)> {
    let guard = state.open.lock().unwrap();
    let p = guard.as_ref()?.review.page(page)?;
    let image = match &p.layout {
        Some(l) if !editstudio_core::layout::layout_movements(l).is_empty() => render_layout(&p.image, l),
        _ => p.image.clone(),
    };
    Some((look(p), Arc::new(image)))
}

fn page_look(state: &AppState, page: &str) -> Option<u64> {
    let guard = state.open.lock().unwrap();
    guard.as_ref()?.review.page(page).map(look)
}

/// Prepares a page for smart select in the background (once per look).
#[tauri::command]
async fn prepare_page(app: tauri::AppHandle, page: String) -> Result<(), ()> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let Some(look) = page_look(&state, &page) else { return };
        state.smart.prepare(&page, look, || current_image(&state, &page).map(|(_, i)| i));
    })
    .await
    .map_err(|_| ())
}

/// Objects under a point, smallest first; `null` while smart select is not ready.
#[tauri::command]
async fn objects_at(app: tauri::AppHandle, page: String, x: i32, y: i32) -> Result<Value, ()> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let look = page_look(&state, &page)?;
        let found = state.smart.objects_at(&page, look, Point::new(x, y))?;
        Some(json!({ "rects": found.rects.into_iter().map(notes::rect_json).collect::<Vec<_>>(), "best": found.best }))
    })
    .await
    .map(|v| v.unwrap_or(Value::Null))
    .map_err(|_| ())
}

/// Shrinks a loosely drawn box to the content inside it, on the page as it looks now.
/// Shrinks a loosely drawn box to what it was drawn around, on the page as it
/// looks now: the model's answer when smart select is ready, else the box
/// trimmed to content that differs from its edges.
#[tauri::command]
async fn snap_rect(app: tauri::AppHandle, page: String, rect: Box4) -> Reply {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let rect = rect.rect();
        let (look, image) = current_image(&state, &page).ok_or_else(|| json!({ "code": "not_found", "message": "No such page." }))?;
        let found = state.smart.object_in(&page, look, rect).or_else(|| editstudio_core::detect::snap_to_content(&image, rect));
        Ok(found.map_or(Value::Null, notes::rect_json))
    })
    .await
    .map_err(|e| json!({ "code": "internal", "message": e.to_string() }))?
}

fn step(state: &AppState, back: bool) -> Reply {
    let mut guard = state.open.lock().unwrap();
    let open = guard.as_mut().ok_or_else(none_open)?;
    let (from, to) = if back { (&mut open.undo, &mut open.redo) } else { (&mut open.redo, &mut open.undo) };
    let Some(target) = from.pop() else { return Ok(json!({ "project": view(open) })) };
    let current = Snapshot::of(&open.review);
    to.push(current.clone());
    target.restore(&mut open.review, &open.originals);
    // Never replay an old snapshot over the agent's newer project.
    match save(open, None) {
        Ok(Saved::Plain) => Ok(json!({ "project": view(open) })),
        Ok(Saved::Rebased(_)) => Ok(json!({ "project": view(open), "reloaded": true })),
        Err(e) => {
            let (from, to) = if back { (&mut open.undo, &mut open.redo) } else { (&mut open.redo, &mut open.undo) };
            to.pop();
            from.push(target);
            current.restore(&mut open.review, &open.originals);
            Err(e)
        }
    }
}

#[tauri::command]
fn undo(state: State<AppState>) -> Reply {
    step(&state, true)
}

#[tauri::command]
fn redo(state: State<AppState>) -> Reply {
    step(&state, false)
}

fn session_failure(e: SessionError) -> Value {
    fail(e.into())
}

/// Finish and return to the agent.
#[tauri::command]
fn finish(state: State<AppState>) -> Reply {
    let mut guard = state.open.lock().unwrap();
    let open = guard.as_mut().ok_or_else(none_open)?;
    match editstudio_cli::rounds::with_text_reader(|read| submit_review_with(&open.dir, &open.review, read)) {
        Ok((session, revision)) => {
            open.review.revision = revision;
            Ok(json!({ "output": session.output, "project": view(open) }))
        }
        Err(SessionError::Project(ProjectError::Conflict { .. })) => {
            // The agent changed the project: show the person the latest state first.
            let fresh = load(&open.dir)?;
            open.review = fresh.review;
            Err(
                json!({ "code": "conflict", "message": "The project changed while you were finishing. Check it and finish again.", "project": view(open) }),
            )
        }
        Err(e) => Err(session_failure(e)),
    }
}

/// Opens a page's address in the person's own browser. Only web addresses:
/// a file URL could start a program.
#[tauri::command]
fn open_url(url: String) -> Reply {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) || url.chars().any(char::is_control) {
        return Err(json!({ "code": "invalid_arguments", "message": "Only http and https addresses open." }));
    }
    let opened = if cfg!(windows) {
        // The shell's URL handler: the default browser, never a program by name.
        std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", &url]).spawn()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(&url).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(&url).spawn()
    };
    opened.map_err(|e| json!({ "code": "io_error", "message": format!("Could not open the browser: {e}") }))?;
    Ok(json!({ "opened": url }))
}

#[tauri::command]
fn cancel(state: State<AppState>) -> Reply {
    let guard = state.open.lock().unwrap();
    let open = guard.as_ref().ok_or_else(none_open)?;
    cancel_session(&open.dir).map_err(session_failure)?;
    Ok(json!({ "project": view(open) }))
}

/// `page://localhost/<id>`: the page as it looks now, layout edits applied.
fn page_image(app: &tauri::AppHandle, id: &str) -> Option<Vec<u8>> {
    let state = app.state::<AppState>();
    let mut guard = state.open.lock().unwrap();
    let open = guard.as_mut()?;
    // `<id>/previous` is the screenshot this page replaced.
    let (page_id, previous) = match id.strip_suffix("/previous") {
        Some(page_id) => (page_id, true),
        None => (id, false),
    };
    let page = open.review.page(page_id)?;
    let key = if previous { 0 } else { look(page) };
    if let Some((k, bytes)) = open.images.get(id) {
        if *k == key {
            return Some(bytes.clone());
        }
    }
    let image = match &page.layout {
        _ if previous => page.previous.as_ref()?.image.clone(),
        Some(l) if !editstudio_core::layout::layout_movements(l).is_empty() => render_layout(&page.image, l),
        _ => page.image.clone(),
    };
    let mut bytes = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new_with_quality(
        &mut bytes,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Sub,
    );
    image::ImageEncoder::write_image(encoder, image.as_raw(), image.width(), image.height(), image::ExtendedColorType::Rgba8).ok()?;
    open.images.insert(id.to_owned(), (key, bytes.clone()));
    Some(bytes)
}

#[cfg(test)]
mod tests;

pub fn run() {
    let launch = std::env::args_os().nth(1).map(PathBuf::from).map(|p| std::path::absolute(&p).unwrap_or(p));
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState { launch: Mutex::new(launch), ..Default::default() })
        .register_uri_scheme_protocol("page", |ctx, request| {
            let id = request.uri().path().trim_start_matches('/').to_owned();
            match page_image(ctx.app_handle(), &id) {
                Some(bytes) => {
                    Response::builder().header("Content-Type", "image/png").header("Cache-Control", "no-store").body(bytes).unwrap()
                }
                None => Response::builder().status(404).body(Vec::new()).unwrap(),
            }
        })
        .invoke_handler(tauri::generate_handler![
            launch_path,
            open_project,
            poll,
            add_note,
            place_note,
            add_page_file,
            add_page_bytes,
            edit_note,
            remove_note,
            set_page_removed,
            move_page,
            rename_page,
            hide_area,
            detach_image,
            update_status,
            update_now,
            choose_option,
            move_block,
            snap_rect,
            prepare_page,
            objects_at,
            undo,
            redo,
            finish,
            cancel,
            open_url
        ])
        .setup(|app| {
            // Tell new rounds this window shows the project, so they reuse it.
            let handle = app.handle().clone();
            std::thread::spawn(move || loop {
                let dir = handle.state::<AppState>().open.lock().unwrap().as_ref().map(|o| o.dir.clone());
                if let Some(dir) = dir {
                    let _ = viewer_beat(&dir);
                }
                std::thread::sleep(std::time::Duration::from_secs(2));
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("editStudio failed to start")
        .run(|handle, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(open) = handle.state::<AppState>().open.lock().unwrap().as_ref() {
                    viewer_left(&open.dir);
                }
            }
        });
}
