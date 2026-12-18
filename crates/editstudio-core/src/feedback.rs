//! editStudio feedback format, version 1: what an agent reads after a review.
//! See `docs/FEEDBACK.md` for the format specification.
//!
//! A bundle is a folder:
//! ```text
//! feedback.json
//! pages/<page-id>/original.png   pages with feedback only
//! pages/<page-id>/result.png     only when the layout changed
//! ```

use crate::follow::{
    feedback_destination, feedback_rectangle, feedback_scale, movement_index, movement_markers, normalize_note_parents, same_movement_rect,
    unconfirmed_parents,
};
use crate::geometry::{Rect, RectF, Size};
use crate::layout::{layout_movements, render_layout, LayoutMovement, LayoutState};
use crate::note::{timestamp, Note, ParentState, Shape};
use crate::page::Page;
use crate::review::{valid_page_id, Review};
use crate::target::Target;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::fmt;
use std::io::Cursor;
use std::path::Path;

pub const FORMAT: &str = "editstudio-feedback";
pub const VERSION: u32 = 1;
pub use crate::review::{MAX_COMMENT_CHARS, MAX_PAGES};

/// A problem that blocks export, located precisely enough for a UI to point at it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportIssue {
    pub page_id: Option<String>,
    pub note_id: Option<String>,
    pub reason: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportError(pub Vec<ExportIssue>);

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reasons: Vec<&str> = self.0.iter().map(|i| i.reason).collect();
        write!(f, "feedback cannot be exported: {}", reasons.join(", "))
    }
}

impl std::error::Error for ExportError {}

/// Encoded feedback: the JSON plus every file it references (relative paths).
#[derive(Debug, Clone)]
pub struct FeedbackBundle {
    pub json: Value,
    pub files: BTreeMap<String, Vec<u8>>,
}

impl FeedbackBundle {
    /// Writes images first and `feedback.json` last, so a reader that sees the
    /// JSON also sees every file it references.
    pub fn write_to(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        for (name, bytes) in &self.files {
            let path = dir.join(name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(path, bytes)?;
        }
        let text = serde_json::to_string_pretty(&self.json).map_err(std::io::Error::other)?;
        crate::fsutil::write_atomic(&dir.join("feedback.json"), text.as_bytes())
    }
}

/// Everything that must be fixed before the review can be exported.
pub fn validate_review(review: &Review) -> Vec<ExportIssue> {
    let mut issues = Vec::new();
    let mut add = |page: Option<&str>, note: Option<&str>, reason| {
        issues.push(ExportIssue { page_id: page.map(str::to_owned), note_id: note.map(str::to_owned), reason })
    };
    if review.pages.is_empty() || review.pages.len() > MAX_PAGES {
        add(None, None, "page_count");
    } else if review.pages.iter().all(|p| p.removed) {
        add(None, None, "every_page_removed");
    }
    for note in &review.notes {
        if note.trim().is_empty() {
            add(None, None, "empty_review_note");
        } else if note.chars().count() > MAX_COMMENT_CHARS {
            add(None, None, "review_note_too_long");
        }
    }
    let mut ids = std::collections::HashSet::new();
    for page in &review.pages {
        let pid = Some(page.id.as_str());
        if !valid_page_id(&page.id) || !ids.insert(&page.id) {
            add(pid, None, "invalid_page_id");
        }
        if page.removed {
            // Its notes are not exported, so they cannot hold the review back.
            continue;
        }
        for note in &page.notes {
            let nid = Some(note.id.as_str());
            let blank = note.comment.trim().is_empty();
            // A move speaks for itself; every other note needs words.
            if blank && note.movement_source.is_none() {
                add(pid, nid, "empty_comment");
            }
            if note.comment.chars().count() > MAX_COMMENT_CHARS {
                add(pid, nid, "comment_too_long");
            }
        }
        for id in unconfirmed_parents(&page.notes, page.layout.as_ref()) {
            add(pid, Some(id.as_str()), "unconfirmed_parent");
        }
    }
    // A choice needs an answer: an option picked, or a note on one saying why none fits.
    for choice in choices(review) {
        let pages = || choice.options.iter().flat_map(|o| &o.pages);
        if choice.chosen.is_none() && !pages().any(|p| p.has_feedback()) {
            add(pages().next().map(|p| p.id.as_str()), None, "no_option_chosen");
        }
    }
    issues
}

/// A decision the person makes between options: the ones still in the review.
pub struct Choice<'a> {
    pub name: &'a str,
    pub options: Vec<ChoiceOption<'a>>,
    /// Index into `options` of the one picked.
    pub chosen: Option<usize>,
}

/// One option of a choice: a page, or several pages showing the same design.
pub struct ChoiceOption<'a> {
    /// The option's name (`Page::option`), or its only page's id.
    pub key: &'a str,
    /// Named with `Page::option` (it can span pages).
    pub named: bool,
    pub pages: Vec<&'a Page>,
}

impl ChoiceOption<'_> {
    /// `{id, title}`, and the pages of a named option.
    pub fn json(&self) -> Value {
        match self.named {
            true => json!({
                "id": self.key,
                "title": self.key,
                "pages": self.pages.iter().map(|p| json!({ "id": p.id, "title": p.title })).collect::<Vec<_>>(),
            }),
            false => json!({ "id": self.pages[0].id, "title": self.pages[0].title }),
        }
    }
}

/// The review's choices, in page order (a choice is where its first option is;
/// an option where its first page is).
pub fn choices(review: &Review) -> Vec<Choice<'_>> {
    let mut out: Vec<Choice> = Vec::new();
    for page in review.pages.iter().filter(|p| !p.removed) {
        let Some(name) = page.choice.as_deref() else { continue };
        let at = match out.iter().position(|c| c.name == name) {
            Some(at) => at,
            None => {
                out.push(Choice { name, options: Vec::new(), chosen: None });
                out.len() - 1
            }
        };
        let choice = &mut out[at];
        let key = page.option_key();
        let option = match choice.options.iter().position(|o| o.key == key) {
            Some(i) => i,
            None => {
                choice.options.push(ChoiceOption { key, named: page.option.is_some(), pages: Vec::new() });
                choice.options.len() - 1
            }
        };
        choice.options[option].pages.push(page);
        if page.chosen {
            choice.chosen = Some(option);
        }
    }
    out
}

fn rect_json(r: RectF) -> Value {
    json!({ "x": r.x, "y": r.y, "w": r.w, "h": r.h })
}

fn int_rect_json(r: Rect) -> Value {
    json!({ "x": r.x, "y": r.y, "w": r.w, "h": r.h })
}

/// Whole numbers print without a fraction (`10`, not `10.0`).
fn tidy(value: Value) -> Value {
    match value {
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 9e15 => Value::from(f as i64),
            _ => Value::Number(n),
        },
        Value::Array(a) => Value::Array(a.into_iter().map(tidy).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, tidy(v))).collect()),
        other => other,
    }
}

fn target_json(target: &Target) -> Option<Value> {
    (*target != Target::manual()).then(|| {
        let mut t = Map::new();
        t.insert("label".into(), json!(target.label));
        t.insert("method".into(), json!(target.method));
        t.insert("source".into(), json!(target.source));
        if let Some(c) = &target.control_type {
            t.insert("controlType".into(), json!(c));
        }
        if let Some(a) = &target.automation_id {
            t.insert("automationId".into(), json!(a));
        }
        Value::Object(t)
    })
}

fn common(item: &mut Map<String, Value>, note: &Note) {
    let comment = note.comment.trim();
    if !comment.is_empty() {
        item.insert("comment".into(), json!(comment));
    }
    if let Some(t) = target_json(&note.target) {
        item.insert("target".into(), t);
    }
    if let Some(text) = &note.recognized_text {
        item.insert("screenText".into(), text.clone());
    }
    // An image the person attached ("like this"): a page of its own they brought in.
    if let Some(page) = &note.embedded_image_id {
        item.insert("reference".into(), json!({ "page": page, "image": format!("pages/{page}/original.png") }));
    }
}

/// Takes out references to pages not in the feedback (taken out of the review, or gone).
fn drop_missing_references(items: &mut [Value], exported: &std::collections::HashSet<String>) {
    for item in items {
        let missing = item.get("reference").and_then(|r| r["page"].as_str()).is_some_and(|p| !exported.contains(p));
        if let (true, Some(o)) = (missing, item.as_object_mut()) {
            o.remove("reference");
        }
        if let Some(Value::Array(children)) = item.get_mut("items") {
            drop_missing_references(children, exported);
        }
    }
}

/// Pixel `from`/`to` of a movement, with jitter removed; `scale` only when not 1.
fn move_geometry(m: &LayoutMovement, size: Size) -> (RectF, RectF, Option<(f64, f64)>) {
    let from = feedback_rectangle(m.source, size);
    let to = feedback_destination(m.source, from, m.destination, size);
    let (sx, sy) = (feedback_scale(to.w / from.w), feedback_scale(to.h / from.h));
    (from, to, (sx != 1.0 || sy != 1.0).then_some((sx, sy)))
}

/// Maps a result-space rectangle back through a move, into original pixels.
fn through_move(r: Rect, from: RectF, to: RectF) -> RectF {
    let (fx, fy) = (from.w / to.w, from.h / to.h);
    let x1 = from.x + (r.x as f64 - to.x) * fx;
    let y1 = from.y + (r.y as f64 - to.y) * fy;
    let x2 = from.x + (r.right() as f64 - to.x) * fx;
    let y2 = from.y + (r.bottom() as f64 - to.y) * fy;
    let (x1, y1) = (x1.round(), y1.round());
    RectF::new(x1, y1, (x2.round() - x1).max(1.0), (y2.round() - y1).max(1.0))
}

fn group_label(layout: Option<&LayoutState>, m: &LayoutMovement) -> Option<String> {
    layout?.groups.iter().find(|g| g.id == m.group_id).map(|g| g.label.clone())
}

fn page_items(page: &Page) -> Vec<Value> {
    let size = page.size();
    // Same order and numbering as the editor shows.
    let mut notes = page.notes.clone();
    normalize_note_parents(&mut notes, page.layout.as_ref());
    let page = &Page { notes, ..page.clone() };
    let movements = page.layout.as_ref().map(layout_movements).unwrap_or_default();
    let markers = page.layout.as_ref().map(|l| movement_markers(l, &page.notes)).unwrap_or_default();
    // Notes that describe a move are rendered as that move.
    let move_of_note: BTreeMap<usize, &LayoutMovement> = page
        .notes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| movement_index(n, &movements).map(|m| (i, &movements[m])))
        .filter(|(_, m)| !same_movement_rect(m.source, m.destination))
        .collect();

    let mut items: Vec<Value> = Vec::new();
    // Index into `items` of each open move, keyed by movement source key.
    let mut open_moves: Vec<(RectF, usize, RectF, RectF)> = Vec::new();
    for (i, note) in page.notes.iter().enumerate() {
        let n = i + 1;
        let mut item = Map::new();
        item.insert("n".into(), json!(n));
        if let Some(m) = move_of_note.get(&i) {
            let (from, to, scale) = move_geometry(m, size);
            item.insert("kind".into(), json!("move"));
            item.insert("from".into(), rect_json(from));
            item.insert("to".into(), rect_json(to));
            if let Some((sx, sy)) = scale {
                item.insert("scale".into(), json!({ "x": sx, "y": sy }));
            }
            if let Some(label) = group_label(page.layout.as_ref(), m) {
                item.insert("label".into(), json!(label));
            }
            common(&mut item, note);
            open_moves.push((m.source, items.len(), from, to));
            items.push(Value::Object(item));
            continue;
        }
        match &note.shape {
            Shape::Global => {
                item.insert("kind".into(), json!("page"));
            }
            Shape::Point { at } => {
                item.insert("kind".into(), json!("point"));
                item.insert("at".into(), json!({ "x": at.x, "y": at.y }));
            }
            Shape::Rect { rect } => {
                item.insert("kind".into(), json!("region"));
                item.insert("rect".into(), int_rect_json(*rect));
            }
            Shape::Arrow { from, to } => {
                item.insert("kind".into(), json!("arrow"));
                item.insert("from".into(), json!({ "x": from.x, "y": from.y }));
                item.insert("to".into(), json!({ "x": to.x, "y": to.y }));
            }
            Shape::Stroke { points, pen } => {
                item.insert("kind".into(), json!("stroke"));
                item.insert("points".into(), json!(points.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>()));
                if let Some(pen) = pen {
                    item.insert("pen".into(), json!({ "color": pen.color, "size": pen.size.name() }));
                }
            }
        }
        if let (Shape::Arrow { .. } | Shape::Stroke { .. }, Some(bounds)) = (&note.shape, note.shape.bounds()) {
            item.insert("rect".into(), int_rect_json(bounds));
        }
        common(&mut item, note);
        // A confirmed child sits inside its move's item, with original coordinates.
        let parent = note
            .parent
            .filter(|p| p.state == ParentState::Child)
            .and_then(|p| open_moves.iter().find(|(source, ..)| same_movement_rect(*source, p.source)).copied());
        match (parent, &note.shape) {
            (Some((_, index, from, to)), Shape::Rect { rect }) => {
                item.insert("original".into(), rect_json(through_move(*rect, from, to)));
                let children = items[index].as_object_mut().expect("move items are objects").entry("items").or_insert_with(|| json!([]));
                children.as_array_mut().expect("items is an array").push(Value::Object(item));
            }
            _ => items.push(Value::Object(item)),
        }
    }
    // Moves nobody wrote about still count: they are the request.
    for marker in markers.iter().filter(|m| m.note_index.is_none()) {
        let Some(m) = movements.iter().find(|m| m.source == marker.source) else { continue };
        let (from, to, scale) = move_geometry(m, size);
        let mut item = Map::new();
        item.insert("n".into(), json!(marker.number));
        item.insert("kind".into(), json!("move"));
        item.insert("from".into(), rect_json(from));
        item.insert("to".into(), rect_json(to));
        if let Some((sx, sy)) = scale {
            item.insert("scale".into(), json!({ "x": sx, "y": sy }));
        }
        if let Some(label) = group_label(page.layout.as_ref(), m) {
            item.insert("label".into(), json!(label));
        }
        items.push(Value::Object(item));
    }
    items
}

/// Adds `screenText` to items that mark an area: what `read` finds there, on the
/// page as the item's coordinates see it (a move's `from` on the page before it).
fn read_texts(items: &mut [Value], seen: &image::RgbaImage, before: &image::RgbaImage, read: ReadText) {
    for item in items.iter_mut() {
        let Some(object) = item.as_object_mut() else { continue };
        let (image, rect) = match object.get("kind").and_then(Value::as_str) {
            Some("region" | "stroke") => (seen, object.get("rect")),
            Some("move") => (before, object.get("from")),
            _ => (seen, None),
        };
        let text = rect.and_then(|r| {
            let n = |k: &str| r[k].as_f64().unwrap_or(0.0).max(0.0);
            let (x, y) = (n("x").floor() as u32, n("y").floor() as u32);
            if x >= image.width() || y >= image.height() {
                return None;
            }
            let w = (n("w").ceil() as u32).min(image.width() - x);
            let h = (n("h").ceil() as u32).min(image.height() - y);
            read(&image::imageops::crop_imm(image, x, y, w, h).to_image())
        });
        if let Some(text) = text {
            object.insert("screenText".into(), json!(text));
        }
        if let Some(Value::Array(children)) = object.get_mut("items") {
            read_texts(children, seen, before, read);
        }
    }
}

fn animation_json(animation: &crate::animation::Animation) -> Value {
    json!({
        "clips": animation.clips.iter().map(|c| json!({
            "name": c.name,
            "frames": c.frames.iter().map(|f| int_rect_json(*f)).collect::<Vec<_>>(),
            "delaysMs": c.delays_ms,
        })).collect::<Vec<_>>()
    })
}

/// The area an exported item marks, for finding its frame.
fn item_area(item: &Value) -> Option<Rect> {
    let n = |v: &Value| v.as_f64().map(|f| f.round() as i32);
    let rect = |v: &Value| Some(Rect::new(n(&v["x"])?, n(&v["y"])?, n(&v["w"])?.max(1), n(&v["h"])?.max(1)));
    match item["kind"].as_str()? {
        "point" => Some(Rect::new(n(&item["at"]["x"])?, n(&item["at"]["y"])?, 1, 1)),
        "move" => rect(&item["from"]),
        _ => rect(&item["rect"]),
    }
}

/// Adds `frame {clip, number}` (1 = first, as the player shows) to items (nested too) that sit on a frame.
fn tag_frames(items: &mut [Value], animation: &crate::animation::Animation) {
    for item in items.iter_mut() {
        if let Some(at) = item_area(item).and_then(|a| animation.frame_of(a)) {
            item["frame"] = json!({ "clip": animation.clips[at.clip].name, "number": at.frame + 1 });
        }
        if let Some(nested) = item.get_mut("items").and_then(Value::as_array_mut) {
            tag_frames(nested, animation);
        }
    }
}

fn png(image: &image::RgbaImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    image.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png).expect("encoding a valid image to PNG in memory cannot fail");
    bytes
}

/// Reads the text in an image (see `editstudio-ocr`); None when there is none.
pub type ReadText<'a> = &'a dyn Fn(&image::RgbaImage) -> Option<String>;

/// Builds the feedback bundle for a review. Pages without feedback are listed
/// in `unchangedPages` only, without images; a screenshot the person brought
/// in (`context.addedBy: "reviewer"`) is always a page, with its image.
pub fn export_review(review: &Review) -> Result<FeedbackBundle, ExportError> {
    export_review_with(review, None)
}

/// [`export_review`], and with `read` each item that marks an area (region,
/// drawing, move) also carries the text found in it, as `screenText`.
pub fn export_review_with(review: &Review, read: Option<ReadText>) -> Result<FeedbackBundle, ExportError> {
    let issues = validate_review(review);
    if !issues.is_empty() {
        return Err(ExportError(issues));
    }
    let mut files = BTreeMap::new();
    let mut pages = Vec::new();
    let mut unchanged = Vec::new();
    let mut removed = Vec::new();
    for page in &review.pages {
        if page.removed {
            removed.push(json!({ "id": page.id, "title": page.title }));
            continue;
        }
        // A screenshot the person brought in is something to look at, notes or not.
        let brought = page.context.as_ref().is_some_and(|c| c["addedBy"] == "reviewer");
        if !page.has_feedback() && !brought {
            if page.choice.is_some() {
                // An option is answered in `choices`, not left "as it is".
                continue;
            }
            unchanged.push(json!({ "id": page.id, "title": page.title }));
            continue;
        }
        let base = format!("pages/{}", page.id);
        let original = format!("{base}/original.png");
        files.insert(original.clone(), png(&page.image));
        let mut images = Map::new();
        images.insert("original".into(), json!(original));
        let moved = page.layout.as_ref().is_some_and(|l| layout_movements(l).iter().any(|m| !same_movement_rect(m.source, m.destination)));
        // Item coordinates refer to the result when there is one.
        let mut seen = None;
        if let (true, Some(layout)) = (moved, &page.layout) {
            let result = format!("{base}/result.png");
            let rendered = render_layout(&page.image, layout);
            files.insert(result.clone(), png(&rendered));
            images.insert("result".into(), json!(result));
            seen = Some(rendered);
        }
        let seen = crate::markup::flatten(seen.as_ref().unwrap_or(&page.image));
        let mut items = page_items(page);
        let annotated = format!("{base}/annotated.png");
        files.insert(annotated.clone(), png(&crate::markup::annotate(&seen, &items)));
        images.insert("annotated".into(), json!(annotated));
        let mut crops = Vec::new();
        crate::markup::close_ups(&seen, &mut items, &format!("{base}/items"), &mut crops);
        for (path, image) in crops {
            files.insert(path, png(&image));
        }
        if let Some(read) = read {
            let before = crate::markup::flatten(&page.image);
            read_texts(&mut items, &seen, &before, read);
        }
        let mut entry = Map::new();
        entry.insert("id".into(), json!(page.id));
        entry.insert("title".into(), json!(page.title));
        entry.insert("size".into(), json!({ "w": page.image.width(), "h": page.image.height() }));
        if page.pixel_ratio != 1.0 {
            entry.insert("pixelRatio".into(), json!(page.pixel_ratio));
        }
        entry.insert("images".into(), Value::Object(images));
        if let Some(choice) = &page.choice {
            entry.insert("choice".into(), json!(choice));
            if let Some(option) = &page.option {
                entry.insert("option".into(), json!(option));
            }
            entry.insert("chosen".into(), json!(page.chosen));
        }
        if let Some(context) = &page.context {
            entry.insert("context".into(), context.clone());
        }
        if !page.hidden.is_empty() {
            entry.insert("hidden".into(), json!(page.hidden));
        }
        if let Some(animation) = &page.animation {
            tag_frames(&mut items, animation);
            entry.insert("animation".into(), animation_json(animation));
        }
        entry.insert("items".into(), Value::Array(items));
        pages.push(Value::Object(entry));
    }
    let notes: Vec<&str> = review.notes.iter().map(|n| n.trim()).collect();
    let exported: std::collections::HashSet<String> = pages.iter().filter_map(|p| p["id"].as_str().map(str::to_owned)).collect();
    for page in &mut pages {
        if let Some(Value::Array(items)) = page.get_mut("items") {
            drop_missing_references(items, &exported);
        }
    }
    let mut json = json!({
        "format": FORMAT,
        "version": VERSION,
        "exportedAt": timestamp(),
        "title": review.title,
        "notes": notes,
        "pages": pages,
        "unchangedPages": unchanged,
    });
    let choices: Vec<Value> = choices(review)
        .iter()
        .map(|c| {
            json!({
                "choice": c.name,
                "chosen": c.chosen.map(|i| c.options[i].json()),
                "options": c.options.iter().map(ChoiceOption::json).collect::<Vec<_>>(),
            })
        })
        .collect();
    if !choices.is_empty() {
        json["choices"] = json!(choices);
    }
    if !removed.is_empty() {
        // Taken out of the review by the person: leave them out of later rounds.
        json["removedPages"] = json!(removed);
    }
    Ok(FeedbackBundle { json: tidy(json), files })
}
