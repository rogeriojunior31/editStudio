//! Annotating from the command line: `note add|list|edit|remove` and `move`.
//! The same operations a review UI performs, for scripts, tests and agents.

use crate::out::{Failure, Outcome};
use crate::rounds::page_index;
use editstudio_core::follow::{aligned_rect, classify_parent, normalize_note_parents};
use editstudio_core::layout::layout_choices;
use editstudio_core::project::load_project;
use editstudio_core::review::MAX_COMMENT_CHARS;
use editstudio_core::{Note, Page, ParentLink, ParentState, Point, Rect, RectF, Review, Shape, Target};
use serde_json::{json, Value};
use std::path::Path;

/// What a new note points at.
pub enum Spot {
    Point(Point),
    Rect(Rect),
    /// A region the review window picked for the person: hovered and clicked
    /// (`how` is `object`, smart select's answer) or a loose box snapped to
    /// what it surrounds (`snapped`). A region the engine detected keeps its
    /// own label and method.
    Picked(Rect, Picked),
    /// The detected region under this point; `level` 1 is the smallest, each
    /// step outwards is the next enclosing region (as the mouse wheel does).
    RegionAt(Point, usize),
    WholePage,
    /// From the first point to the second.
    Arrow(Point, Point),
    /// A freehand line through these points, drawn with this pen (None: the default).
    Stroke(Vec<Point>, Option<editstudio_core::Pen>),
}

/// How the review window found a picked region.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Picked {
    Object,
    Snapped,
}

/// Answer to "does this box belong to the moved block it overlaps?".
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ownership {
    Ask,
    Child,
    Standalone,
}

fn comment(text: &str, required: bool) -> Result<String, Failure> {
    let trimmed = text.trim();
    if required && trimmed.is_empty() {
        return Err(Failure::invalid("--comment must not be empty"));
    }
    if trimmed.chars().count() > MAX_COMMENT_CHARS {
        return Err(Failure::invalid(format!("comments are limited to {MAX_COMMENT_CHARS} characters")));
    }
    Ok(trimmed.to_owned())
}

fn canvas(page: &Page) -> Rect {
    Rect::new(0, 0, page.image.width() as i32, page.image.height() as i32)
}

pub fn rect_json(r: Rect) -> Value {
    json!({ "x": r.x, "y": r.y, "w": r.w, "h": r.h })
}

/// The detected region under `at`, `level` steps out (1 = smallest).
fn region_at(page: &Page, at: Point, level: usize) -> Result<(Rect, Target), Failure> {
    let options: Vec<(Rect, Target)> = match &page.layout {
        // With layout edits, regions are the layout's selectable groups where they are now.
        Some(layout) => layout_choices(layout, at.x as f64 + 0.5, at.y as f64 + 0.5, false)
            .into_iter()
            .map(|c| (aligned_rect(c.bounds), Target { source: "layout".into(), ..Target::vision("layout-group", c.label) }))
            .collect(),
        None => {
            // Smallest region first, each next one encloses the point too.
            let mut levels: Vec<&editstudio_core::Candidate> = Vec::new();
            for c in page.candidates.iter().filter(|c| c.bounds.contains(at)) {
                if !levels.iter().any(|o| o.bounds == c.bounds) {
                    levels.push(c);
                }
            }
            levels.sort_by_key(|c| c.bounds.area());
            levels.into_iter().map(|c| (c.bounds, c.target.clone())).collect()
        }
    };
    if options.is_empty() {
        return Err(Failure::not_found(format!("no detected region at {},{}: use --rect", at.x, at.y)));
    }
    let levels: Vec<Value> = options.iter().map(|(r, t)| json!({ "rect": rect_json(*r), "label": t.label })).collect();
    options
        .get(level.saturating_sub(1))
        .cloned()
        .ok_or_else(|| Failure::invalid(format!("only {} regions at that point", options.len())).with("levels", levels))
}

/// The shape a note takes at `spot` on the page, and what it points at.
fn place(page: &Page, spot: Spot) -> Result<(Shape, Target), Failure> {
    let area = canvas(page);
    Ok(match spot {
        Spot::Point(at) => {
            if !area.contains(at) {
                return Err(Failure::invalid(format!("{},{} is outside the {}x{} page", at.x, at.y, area.w, area.h)));
            }
            (Shape::Point { at }, Target::manual())
        }
        Spot::Rect(rect) => {
            let clipped = rect.intersect(&area);
            if clipped.is_empty() {
                return Err(Failure::invalid(format!("the rectangle is outside the {}x{} page", area.w, area.h)));
            }
            (Shape::Rect { rect: clipped }, Target::manual())
        }
        Spot::RegionAt(at, level) => {
            let (rect, target) = region_at(page, at, level)?;
            (Shape::Rect { rect }, target)
        }
        Spot::Picked(rect, how) => {
            let clipped = rect.intersect(&area);
            if clipped.is_empty() {
                return Err(Failure::invalid(format!("the rectangle is outside the {}x{} page", area.w, area.h)));
            }
            (Shape::Rect { rect: clipped }, picked_target(page, clipped, how))
        }
        Spot::WholePage => (Shape::Global, Target::manual()),
        Spot::Arrow(from, to) => {
            if !area.contains(from) || !area.contains(to) {
                return Err(Failure::invalid(format!("the arrow leaves the {}x{} page", area.w, area.h)));
            }
            if from == to {
                return Err(Failure::invalid("the arrow starts and ends on the same pixel"));
            }
            (Shape::Arrow { from, to }, Target::manual())
        }
        Spot::Stroke(points, pen) => {
            let points = simplify_stroke(&points, area);
            if points.len() < 2 {
                return Err(Failure::invalid("a stroke needs at least two points on the page"));
            }
            (Shape::Stroke { points, pen }, Target::manual())
        }
    })
}

/// Settles whether a box belongs to the moved block it overlaps.
fn own(note: &mut Note, layout: Option<&editstudio_core::layout::LayoutState>, ownership: Ownership) -> Result<(), Failure> {
    note.parent = None;
    let Shape::Rect { rect } = note.shape else { return Ok(()) };
    match (classify_parent(rect, layout), ownership) {
        (Some(link), Ownership::Child) => note.parent = Some(ParentLink { state: ParentState::Child, ..link }),
        (Some(link), Ownership::Ask) if link.state == ParentState::Child => note.parent = Some(link),
        (Some(_), Ownership::Ask) => {
            return Err(Failure::new(
                "parent_unconfirmed",
                2,
                "the box partly overlaps a moved block: pass --child if it belongs to that block, or --standalone",
            ))
        }
        (Some(_), Ownership::Standalone) => {}
        (None, Ownership::Child) => return Err(Failure::invalid("--child: the box overlaps no moved block")),
        (None, _) => {}
    }
    Ok(())
}

/// What a region picked in the window is: the detected region (or moved
/// block) with exactly those bounds when there is one, else smart select's
/// object or a snapped box.
fn picked_target(page: &Page, rect: Rect, how: Picked) -> Target {
    // Where the blocks are now first (a moved block is found where it went), then
    // what the detector found, which the layout leaves out when too big or overlapping.
    let grouped = page.layout.as_ref().and_then(|layout| {
        layout
            .groups
            .iter()
            .filter(|g| g.origin != editstudio_core::layout::GroupOrigin::Canvas)
            .find(|g| aligned_rect(editstudio_core::layout::layout_bounds(layout, &g.id)) == rect)
            .map(|g| Target { source: "layout".into(), ..Target::vision("layout-group", g.label.clone()) })
    });
    let known = grouped.or_else(|| page.candidates.iter().find(|c| c.bounds == rect).map(|c| c.target.clone()));
    known.unwrap_or_else(|| match how {
        Picked::Object => Target::vision("smart-select", "Object"),
        Picked::Snapped => Target::vision("snap", "Snapped box"),
    })
}

/// A freehand line kept on the page, without repeated points, and thinned to
/// at most `MAX_STROKE_POINTS` (a mouse sends many more than a line needs).
fn simplify_stroke(points: &[Point], area: Rect) -> Vec<Point> {
    let clamp = |p: &Point| Point::new(p.x.clamp(area.x, area.right() - 1), p.y.clamp(area.y, area.bottom() - 1));
    let mut kept: Vec<Point> = Vec::with_capacity(points.len());
    for p in points.iter().map(clamp) {
        if kept.last() != Some(&p) {
            kept.push(p);
        }
    }
    let max = editstudio_core::MAX_STROKE_POINTS;
    if kept.len() > max {
        let step = kept.len() as f64 / (max - 1) as f64;
        let last = *kept.last().expect("non-empty");
        kept = (0..max - 1).map(|i| kept[(i as f64 * step) as usize]).chain(std::iter::once(last)).collect();
    }
    kept
}

/// JSON for one note as listed: `n` is its on-screen number.
pub fn note_json(page: &Page, index: usize) -> Value {
    let note = &page.notes[index];
    let mut v = json!({ "n": index + 1, "id": note.id });
    let o = v.as_object_mut().unwrap();
    let kind = match (note.movement_source.is_some(), &note.shape) {
        (true, _) => "move",
        (_, Shape::Point { .. }) => "point",
        (_, Shape::Rect { .. }) => "region",
        (_, Shape::Global) => "page",
        (_, Shape::Arrow { .. }) => "arrow",
        (_, Shape::Stroke { .. }) => "stroke",
    };
    o.insert("kind".into(), kind.into());
    match &note.shape {
        Shape::Point { at } => {
            o.insert("at".into(), json!({ "x": at.x, "y": at.y }));
        }
        Shape::Rect { rect } => {
            o.insert("rect".into(), rect_json(*rect));
        }
        Shape::Global => {}
        Shape::Arrow { from, to } => {
            o.insert("from".into(), json!({ "x": from.x, "y": from.y }));
            o.insert("to".into(), json!({ "x": to.x, "y": to.y }));
        }
        Shape::Stroke { points, pen } => {
            o.insert("points".into(), json!(points.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>()));
            if let Some(pen) = pen {
                o.insert("pen".into(), json!({ "color": pen.color, "size": pen.size.name() }));
            }
        }
    }
    if let (Shape::Arrow { .. } | Shape::Stroke { .. }, Some(bounds)) = (&note.shape, note.shape.bounds()) {
        o.insert("rect".into(), rect_json(bounds));
    }
    if let Some(source) = note.movement_source {
        o.insert("from".into(), rect_json(aligned_rect(source)));
    }
    if !note.comment.is_empty() {
        o.insert("comment".into(), note.comment.clone().into());
    }
    if note.target != Target::manual() {
        o.insert("label".into(), note.target.label.clone().into());
    }
    if let Some(reference) = &note.embedded_image_id {
        o.insert("reference".into(), reference.clone().into());
    }
    if let Some(link) = note.parent {
        let parent = page.notes.iter().position(|n| n.movement_source.is_some_and(|s| s == link.source)).map(|i| i + 1);
        let state = if link.state == ParentState::Child { "child" } else { "unconfirmed" };
        o.insert("parent".into(), json!({ "state": state, "n": parent }));
    }
    v
}

/// Regions a person can pick on the page as it looks now: the detected
/// regions, or, once blocks were moved, the layout's blocks where they are.
pub fn selectable_regions(page: &Page) -> Vec<Value> {
    match &page.layout {
        Some(layout) => layout
            .groups
            .iter()
            .filter(|g| g.origin != editstudio_core::layout::GroupOrigin::Canvas)
            .map(|g| {
                let r = aligned_rect(editstudio_core::layout::layout_bounds(layout, &g.id));
                json!({ "rect": rect_json(r), "label": g.label })
            })
            .collect(),
        None => page.candidates.iter().map(|c| json!({ "rect": rect_json(c.bounds), "label": c.target.label })).collect(),
    }
}

/// Everything a review UI shows for one page.
pub fn page_view(page: &Page) -> Value {
    json!({
        "id": page.id,
        "title": page.title,
        "size": { "w": page.image.width(), "h": page.image.height() },
        "pixelRatio": page.pixel_ratio,
        "notes": (0..page.notes.len()).map(|i| note_json(page, i)).collect::<Vec<_>>(),
        "regions": selectable_regions(page),
        "hasFeedback": page.has_feedback(),
        "removed": page.removed,
        "choice": page.choice,
        "option": page.option,
        "chosen": page.chosen,
        "animation": page.animation,
        // The web page it was taken from, when it was.
        "url": page.context.as_ref().and_then(|c| c["url"].as_str()).filter(|u| crate::web::is_url(u)),
        // The person brought this screenshot into the review (pasted, dropped, picked).
        "addedByReviewer": page.context.as_ref().is_some_and(|c| c["addedBy"] == "reviewer"),
        "previous": page.previous.as_ref().map(|prev| {
            // Its notes are listed against its own image, as they were made.
            let before = Page { image: prev.image.clone(), notes: prev.notes.clone(), layout: None, previous: None, ..page.clone() };
            json!({
                "size": { "w": prev.image.width(), "h": prev.image.height() },
                "notes": (0..before.notes.len()).map(|i| note_json(&before, i)).collect::<Vec<_>>(),
                "createdAt": prev.created_at,
            })
        }),
    })
}

/// Finds a note by id or unique id prefix (4+ characters), on one page or all.
fn find_note(review: &Review, page: Option<&str>, id: &str) -> Result<(usize, usize), Failure> {
    let pages: Vec<usize> = match page {
        Some(p) => vec![page_index(review, Some(p))?],
        None => (0..review.pages.len()).collect(),
    };
    let mut found = Vec::new();
    for p in pages {
        for (i, n) in review.pages[p].notes.iter().enumerate() {
            if n.id == id {
                return Ok((p, i));
            }
            if id.len() >= 4 && n.id.starts_with(id) {
                found.push((p, i));
            }
        }
    }
    match found.as_slice() {
        [one] => Ok(*one),
        [] => Err(Failure::not_found(format!("no note {id:?}: see `editstudio note list`"))),
        _ => Err(Failure::invalid(format!("{id:?} matches {} notes: use more characters", found.len()))),
    }
}

/// `review-N` addresses the N-th review-level note.
fn review_note_index(review: &Review, id: &str) -> Option<Result<usize, Failure>> {
    let n = id.strip_prefix("review-")?;
    Some(
        n.parse::<usize>()
            .ok()
            .filter(|n| (1..=review.notes.len()).contains(n))
            .map(|n| n - 1)
            .ok_or_else(|| Failure::not_found(format!("no review note {id:?}"))),
    )
}

pub fn add(review: &mut Review, page: Option<&str>, spot: Option<Spot>, text: &str, ownership: Ownership) -> Outcome {
    let Some(spot) = spot else {
        // Review-level note, about all pages.
        let text = comment(text, true)?;
        review.notes.push(text.clone());
        return Ok(json!({ "note": { "id": format!("review-{}", review.notes.len()), "kind": "review", "comment": text } }));
    };
    let index = page_index(review, page)?;
    let page = &mut review.pages[index];
    let text = comment(text, true)?;
    let (shape, target) = place(page, spot)?;
    let mut note = Note { target, ..Note::new(shape, text) };
    own(&mut note, page.layout.as_ref(), ownership)?;
    let id = note.id.clone();
    page.notes.push(note);
    normalize_note_parents(&mut page.notes, page.layout.as_ref());
    let position = page.notes.iter().position(|n| n.id == id).expect("just added");
    let listed = note_json(page, position);
    let page_id = page.id.clone();
    Ok(json!({ "page": page_id, "note": listed }))
}

pub fn list(project: &Path, page: Option<&str>) -> Outcome {
    let review = load_project(project)?;
    let indices: Vec<usize> = match page {
        Some(p) => vec![page_index(&review, Some(p))?],
        None => (0..review.pages.len()).collect(),
    };
    let pages: Vec<Value> = indices
        .iter()
        .map(|&p| {
            let page = &review.pages[p];
            let notes: Vec<Value> = (0..page.notes.len()).map(|i| note_json(page, i)).collect();
            json!({ "id": page.id, "title": page.title, "notes": notes })
        })
        .collect();
    let review_notes: Vec<Value> =
        review.notes.iter().enumerate().map(|(i, text)| json!({ "id": format!("review-{}", i + 1), "comment": text })).collect();
    Ok(json!({ "reviewNotes": review_notes, "pages": pages }))
}

pub fn edit(review: &mut Review, page: Option<&str>, id: &str, text: &str) -> Outcome {
    if let Some(index) = review_note_index(review, id) {
        let index = index?;
        review.notes[index] = comment(text, true)?;
        return Ok(json!({ "note": { "id": id, "kind": "review", "comment": review.notes[index] } }));
    }
    let (p, i) = find_note(review, page, id)?;
    let note = &mut review.pages[p].notes[i];
    // A move may have no words; every other note needs some.
    note.comment = comment(text, note.movement_source.is_none())?;
    note.updated_at = editstudio_core::note::timestamp();
    let listed = note_json(&review.pages[p], i);
    let page_id = review.pages[p].id.clone();
    Ok(json!({ "page": page_id, "note": listed }))
}

/// Points a note at an image the person attached, a page of the review
/// ("like this"), or with `None` lets go of it. The page stays.
pub fn set_reference(review: &mut Review, page: Option<&str>, id: &str, reference: Option<&str>) -> Outcome {
    if let Some(r) = reference {
        if !review.pages.iter().any(|p| p.id == r) {
            return Err(Failure::not_found(format!("no page {r:?} to point at")));
        }
    }
    let (p, i) = find_note(review, page, id)?;
    if review.pages[p].id.as_str() == reference.unwrap_or_default() {
        return Err(Failure::invalid("a note cannot point at its own page"));
    }
    let note = &mut review.pages[p].notes[i];
    note.embedded_image_id = reference.map(str::to_owned);
    note.updated_at = editstudio_core::note::timestamp();
    let listed = note_json(&review.pages[p], i);
    Ok(json!({ "page": review.pages[p].id, "note": listed }))
}

/// Puts a note somewhere else on its page, or reshapes it: a point moves, a
/// box moves or resizes, an arrow's ends move, a line moves. Its words stay;
/// it keeps its kind. Moves are changed with `move_block`.
pub fn place_note(review: &mut Review, page: Option<&str>, id: &str, spot: Spot, ownership: Ownership) -> Outcome {
    let (p, i) = find_note(review, page, id)?;
    let page = &mut review.pages[p];
    let note = &page.notes[i];
    if note.movement_source.is_some() {
        return Err(Failure::invalid("a move is changed with `move`"));
    }
    let same_kind = matches!(
        (&note.shape, &spot),
        (Shape::Point { .. }, Spot::Point(_))
            | (Shape::Rect { .. }, Spot::Rect(_) | Spot::Picked(..) | Spot::RegionAt(..))
            | (Shape::Arrow { .. }, Spot::Arrow(..))
            | (Shape::Stroke { .. }, Spot::Stroke(..))
    );
    if !same_kind {
        return Err(Failure::invalid("a note keeps its kind: a point stays a point, a box a box, an arrow an arrow, a line a line"));
    }
    let (mut shape, target) = place(page, spot)?;
    // A line moved without a pen keeps the one it was drawn with.
    if let (Shape::Stroke { pen: new @ None, .. }, Shape::Stroke { pen: old, .. }) = (&mut shape, &note.shape) {
        new.clone_from(old);
    }
    let mut placed = Note { shape, target, ..note.clone() };
    own(&mut placed, page.layout.as_ref(), ownership)?;
    placed.updated_at = editstudio_core::note::timestamp();
    let id = placed.id.clone();
    page.notes[i] = placed;
    // Grouping children under their move can reorder the list: find it again.
    normalize_note_parents(&mut page.notes, page.layout.as_ref());
    let position = page.notes.iter().position(|n| n.id == id).expect("just placed");
    let listed = note_json(page, position);
    let page_id = page.id.clone();
    Ok(json!({ "page": page_id, "note": listed }))
}

pub fn remove(review: &mut Review, page: Option<&str>, id: &str) -> Outcome {
    if let Some(index) = review_note_index(review, id) {
        let removed = review.notes.remove(index?);
        return Ok(json!({ "removed": id, "comment": removed }));
    }
    let (p, i) = find_note(review, page, id)?;
    let note_id = review.pages[p].notes[i].id.clone();
    let was_move = review.pages[p].notes[i].movement_source.is_some();
    review.pages[p].remove_note(&note_id)?;
    let page_id = review.pages[p].id.clone();
    let remaining = review.pages[p].notes.len();
    Ok(json!({ "page": page_id, "removed": note_id, "blockReturned": was_move, "notes": remaining }))
}

pub enum Source {
    Rect(Rect),
    RegionAt(Point, usize),
}

pub enum Destination {
    Rect(Rect),
    By(Point, Option<f64>),
}

pub fn move_block(review: &mut Review, page: Option<&str>, from: Source, to: Destination, text: &str) -> Outcome {
    let index = page_index(review, page)?;
    let page = &mut review.pages[index];
    let text = comment(text, false)?;
    let (from, label) = match from {
        Source::Rect(r) => (r, "Manual region".to_owned()),
        Source::RegionAt(at, level) => {
            let (r, t) = region_at(page, at, level)?;
            (r, t.label)
        }
    };
    let area = canvas(page);
    if from.intersect(&area) != from || from.is_empty() {
        return Err(Failure::invalid(format!("--from must lie inside the {}x{} page", area.w, area.h)));
    }
    let to = match to {
        Destination::Rect(r) => RectF::from(r),
        Destination::By(d, scale) => {
            let s = scale.unwrap_or(1.0);
            if !(s.is_finite() && s > 0.0) {
                return Err(Failure::invalid("--scale must be a positive number"));
            }
            RectF::new((from.x + d.x) as f64, (from.y + d.y) as f64, from.w as f64 * s, from.h as f64 * s)
        }
    };
    if !(to.w > 0.0 && to.h > 0.0) {
        return Err(Failure::invalid("the destination must have a positive size"));
    }
    let note_id = page.move_region(RectF::from(from), to, &label, &text)?;
    let position = page.notes.iter().position(|n| n.id == note_id).expect("movement note exists");
    let listed = note_json(page, position);
    let page_id = page.id.clone();
    Ok(json!({ "page": page_id, "note": listed }))
}
