//! How annotations relate to layout edits: notes follow the visible content
//! they were placed on, movement notes describe a moved component, and box
//! notes inside a moved component become its children.

use crate::geometry::{Point, Rect, RectF, Size};
use crate::layout::{layout_choices, layout_movements, LayoutMovement, LayoutPiece, LayoutState, MAX_LAYOUT_PIECES};
use crate::note::{Note, ParentLink, ParentState, Shape};
use std::collections::{HashMap, HashSet};

const TOLERANCE: f64 = 1e-7;

pub(crate) fn same_movement_rect(a: RectF, b: RectF) -> bool {
    (a.left() - b.left()).abs() < TOLERANCE
        && (a.top() - b.top()).abs() < TOLERANCE
        && (a.right() - b.right()).abs() < TOLERANCE
        && (a.bottom() - b.bottom()).abs() < TOLERANCE
}

/// Round half up, as pixel coordinates are non-negative in practice.
pub(crate) fn round(v: f64) -> i32 {
    (v + 0.5).floor() as i32
}

/// Smallest integer rectangle enclosing `r`.
pub fn aligned_rect(r: RectF) -> Rect {
    let (x1, y1) = (r.left().floor() as i32, r.top().floor() as i32);
    let (x2, y2) = (r.right().ceil() as i32, r.bottom().ceil() as i32);
    Rect::new(x1, y1, x2 - x1, y2 - y1)
}

fn canvas_rect(size: Size) -> Rect {
    Rect::new(0, 0, size.w, size.h)
}

/// `std::clamp` semantics without panicking when `lo > hi`.
fn clampi(v: i32, lo: i32, hi: i32) -> i32 {
    if v < lo {
        lo
    } else if hi < v {
        hi
    } else {
        v
    }
}

/// Integer identity of a movement source, shared by UI, storage and feedback.
pub fn note_source_key(source: RectF) -> (i32, i32, i32, i32) {
    (round(source.left()), round(source.top()), round(source.right()), round(source.bottom()))
}

/// Scale ratio rounded to 0.01 (never below 0.01), so resize jitter reads as 1.
pub(crate) fn feedback_scale(value: f64) -> f64 {
    ((value * 100.0 + 0.5 + 1e-9).floor() / 100.0).max(0.01)
}

/// Rounds a rectangle to whole pixels inside `bounds`, at least 1×1.
pub(crate) fn feedback_rectangle(rect: RectF, bounds: Size) -> RectF {
    if rect.is_empty() {
        return RectF::new(round(rect.x) as f64, round(rect.y) as f64, 0.0, 0.0);
    }
    let x1 = clampi(round(rect.left()), 0, bounds.w - 1);
    let y1 = clampi(round(rect.top()), 0, bounds.h - 1);
    let x2 = clampi(round(rect.right()), x1 + 1, bounds.w);
    let y2 = clampi(round(rect.bottom()), y1 + 1, bounds.h);
    RectF::new(x1 as f64, y1 as f64, (x2 - x1) as f64, (y2 - y1) as f64)
}

/// Pixel destination of a movement with resize jitter removed: when the scale
/// rounds to 1, the destination keeps exactly the source size.
pub(crate) fn feedback_destination(original: RectF, source: RectF, destination: RectF, bounds: Size) -> RectF {
    let mut r = feedback_rectangle(destination, bounds);
    if feedback_scale(destination.w / original.w) == 1.0 || feedback_scale(r.w / source.w) == 1.0 {
        r.w = source.w;
    }
    if feedback_scale(destination.h / original.h) == 1.0 || feedback_scale(r.h / source.h) == 1.0 {
        r.h = source.h;
    }
    r.x = r.x.min(bounds.w as f64 - r.w);
    r.y = r.y.min(bounds.h as f64 - r.h);
    r
}

#[derive(Debug, Clone, Copy)]
struct Affine {
    sx: f64,
    sy: f64,
    tx: f64,
    ty: f64,
}

impl Affine {
    fn map(&self, x: f64, y: f64) -> (f64, f64) {
        (x * self.sx + self.tx, y * self.sy + self.ty)
    }

    fn map_rect(&self, r: RectF) -> RectF {
        let (x1, y1) = self.map(r.left(), r.top());
        let (x2, y2) = self.map(r.right(), r.bottom());
        RectF::from_corners(x1, y1, x2, y2)
    }

    fn matches(&self, o: &Affine) -> bool {
        (self.sx - o.sx).abs() < 1e-8
            && (self.sy - o.sy).abs() < 1e-8
            && (self.tx - o.tx).abs() < 1e-8
            && (self.ty - o.ty).abs() < 1e-8
    }
}

fn source_point(piece: &LayoutPiece, x: f64, y: f64) -> (f64, f64) {
    let (s, d) = (piece.source, piece.destination);
    (s.x + (x - d.x) * s.w / d.w, s.y + (y - d.y) * s.h / d.h)
}

/// Canvas transform taking content drawn by `before` to where `after` draws it.
fn note_transform(before: &LayoutPiece, after: &LayoutPiece) -> Affine {
    let (bs, bd, as_, ad) = (before.source, before.destination, after.source, after.destination);
    let sx = ad.w / as_.w * bs.w / bd.w;
    let sy = ad.h / as_.h * bs.h / bd.h;
    Affine {
        sx,
        sy,
        tx: ad.x + (bs.x - as_.x) * ad.w / as_.w - bd.x * sx,
        ty: ad.y + (bs.y - as_.y) * ad.h / as_.h - bd.y * sy,
    }
}

/// Parts of `rect` not covered by `covered` (up to four rectangles).
fn uncovered_rectangles(rect: RectF, covered: RectF) -> Vec<RectF> {
    let covered = rect.intersect(&covered);
    if covered.is_empty() {
        return vec![rect];
    }
    // Machine-precision slivers at shared edges are not separate content.
    let mut result = Vec::new();
    if covered.top() - rect.top() > TOLERANCE {
        result.push(RectF::new(rect.left(), rect.top(), rect.w, covered.top() - rect.top()));
    }
    if rect.bottom() - covered.bottom() > TOLERANCE {
        result.push(RectF::new(rect.left(), covered.bottom(), rect.w, rect.bottom() - covered.bottom()));
    }
    if covered.left() - rect.left() > TOLERANCE {
        result.push(RectF::new(rect.left(), covered.top(), covered.left() - rect.left(), covered.h));
    }
    if rect.right() - covered.right() > TOLERANCE {
        result.push(RectF::new(covered.right(), covered.top(), rect.right() - covered.right(), covered.h));
    }
    result
}

/// Pieces from topmost to bottom, matching `render_layout`'s draw order.
fn visible_piece_order(state: &LayoutState) -> Vec<&LayoutPiece> {
    let mut order = Vec::with_capacity(state.pieces.len());
    for changed in [true, false] {
        for piece in state.pieces.iter().rev() {
            if !same_movement_rect(piece.source, piece.destination) == changed {
                order.push(piece);
            }
        }
    }
    order
}

/// For each piece of `before`, the pieces of `after` holding the same original pixels.
fn corresponding_pieces<'a>(before: &LayoutState, after: &'a LayoutState) -> HashMap<String, Vec<&'a LayoutPiece>> {
    let by_id: HashMap<&String, &LayoutPiece> = after.pieces.iter().map(|p| (&p.id, p)).collect();
    before
        .pieces
        .iter()
        .map(|piece| {
            let parts = match by_id.get(&piece.id) {
                Some(m) if m.source == piece.source => vec![*m],
                _ => after.pieces.iter().filter(|o| !piece.source.intersect(&o.source).is_empty()).collect(),
            };
            (piece.id.clone(), parts)
        })
        .collect()
}

type Correspondence<'a> = HashMap<String, Vec<&'a LayoutPiece>>;

/// The single transform shared by every visible pixel of `rectangle`, if any.
/// Visible topmost pixels own the annotation.
fn rectangle_note_transform(rectangle: RectF, ordered: &[&LayoutPiece], corr: &Correspondence) -> Option<Affine> {
    let mut remaining = vec![rectangle];
    let mut transform: Option<Affine> = None;
    for it in ordered {
        if remaining.is_empty() {
            break;
        }
        let mut next = Vec::new();
        for region in &remaining {
            let inter = region.intersect(&it.destination);
            if inter.w <= TOLERANCE || inter.h <= TOLERANCE {
                next.push(*region);
                continue;
            }
            let (sx1, sy1) = source_point(it, inter.left(), inter.top());
            let (sx2, sy2) = source_point(it, inter.right(), inter.bottom());
            let source = RectF::from_corners(sx1, sy1, sx2, sy2);
            let mut mapped_area = 0.0;
            for piece in corr.get(&it.id).map(Vec::as_slice).unwrap_or_default() {
                let part = source.intersect(&piece.source);
                if part.is_empty() {
                    continue;
                }
                let current = note_transform(it, piece);
                if transform.is_some_and(|t| !t.matches(&current)) {
                    return None;
                }
                transform = Some(current);
                mapped_area += part.area();
            }
            if (mapped_area - source.area()).abs() > source.area().max(1.0) * 1e-8 {
                return None;
            }
            next.extend(uncovered_rectangles(*region, inter));
            if next.len() > MAX_LAYOUT_PIECES {
                return None;
            }
        }
        remaining = next;
    }
    if remaining.is_empty() {
        transform
    } else {
        None
    }
}

/// A box drawn by selecting a fractional component is that component's integer
/// enclosure. Only that exact enclosure follows the component; the true bounds
/// are re-enclosed after mapping to avoid drift.
fn quantized_component_rectangle(
    rectangle: Rect,
    before: &LayoutState,
    ordered: &[&LayoutPiece],
    corr: &Correspondence,
) -> Option<Rect> {
    let mut result: Option<Rect> = None;
    let mut shared: Option<Affine> = None;
    let (cx, cy) = RectF::from(rectangle).center();
    for choice in layout_choices(before, cx, cy, true) {
        if aligned_rect(choice.bounds) != rectangle {
            continue;
        }
        let transform = rectangle_note_transform(choice.bounds, ordered, corr)?;
        let enclosed = aligned_rect(transform.map_rect(choice.bounds)).intersect(&canvas_rect(before.canvas));
        if enclosed.is_empty() || result.is_some_and(|r| r != enclosed || !shared.unwrap().matches(&transform)) {
            return None;
        }
        result = Some(enclosed);
        shared = Some(transform);
    }
    result
}

/// Index of the movement a movement note describes: an exact source match, or
/// the smallest movement whose source contains the note's source.
pub fn movement_index(note: &Note, movements: &[LayoutMovement]) -> Option<usize> {
    let ms = note.movement_source?;
    if note.shape == Shape::Global {
        return None;
    }
    let mut best = None;
    let mut smallest = f64::MAX;
    for (i, m) in movements.iter().enumerate() {
        if same_movement_rect(m.source, ms) {
            return Some(i);
        }
        if m.source.area() < smallest && same_movement_rect(m.source.intersect(&ms), ms) {
            best = Some(i);
            smallest = m.source.area();
        }
    }
    best
}

/// Where the component a movement note describes is drawn now.
pub fn movement_annotation_destination(note: &Note, layout: &LayoutState) -> Option<RectF> {
    let ms = note.movement_source?;
    if note.shape == Shape::Global {
        return None;
    }
    // The selected parent keeps its own frame even when a child moves outside it.
    if let Some(m) = layout_movements(layout).iter().find(|m| same_movement_rect(m.source, ms)) {
        return Some(m.destination);
    }
    let mut transform: Option<Affine> = None;
    let mut covered = 0.0;
    for piece in &layout.pieces {
        let inter = piece.source.intersect(&ms);
        if inter.w <= TOLERANCE || inter.h <= TOLERANCE {
            continue;
        }
        let (sx, sy) = (piece.destination.w / piece.source.w, piece.destination.h / piece.source.h);
        let current = Affine {
            sx,
            sy,
            tx: piece.destination.x - piece.source.x * sx,
            ty: piece.destination.y - piece.source.y * sy,
        };
        if transform.is_some_and(|t| !t.matches(&current)) {
            return None;
        }
        transform = Some(current);
        covered += inter.area();
    }
    let area = ms.area();
    let t = transform?;
    if (covered - area).abs() > area.max(1.0) * 1e-8 {
        return None;
    }
    Some(t.map_rect(ms))
}

/// Moves notes along with the content they sit on, from layout `before` to `after`.
/// A note stays put when its content does not move as one piece.
pub fn remap_notes(notes: &[Note], before: &LayoutState, after: &LayoutState) -> Vec<Note> {
    if before.canvas != after.canvas || before.canvas.w <= 0 || before.canvas.h <= 0 {
        return notes.to_vec();
    }
    let mut result = notes.to_vec();
    let ordered = visible_piece_order(before);
    let corr = corresponding_pieces(before, after);
    let (width, height) = (after.canvas.w, after.canvas.h);
    for note in &mut result {
        if note.shape == Shape::Global || note.embedded_image_id.is_some() {
            continue;
        }
        if note.movement_source.is_some() {
            if let Some(destination) = movement_annotation_destination(note, after) {
                let rect = aligned_rect(destination).intersect(&canvas_rect(after.canvas));
                note.shape = Shape::Rect { rect };
                continue;
            }
        }
        // Ids can change during a manual cut: match the original pixels.
        let follow = |at: Point| -> Option<Point> {
            let (px, py) = (at.x as f64, at.y as f64);
            let it = ordered.iter().find(|p| p.destination.contains_point(px, py))?;
            let (sx, sy) = source_point(it, px, py);
            let parts = corr.get(&it.id).map(Vec::as_slice).unwrap_or_default();
            let piece = parts.iter().find(|p| p.source.contains_point(sx, sy))?;
            let (dx, dy) = note_transform(it, piece).map(px, py);
            Some(Point::new(clampi(round(dx), 0, width - 1), clampi(round(dy), 0, height - 1)))
        };
        match note.shape.clone() {
            Shape::Point { at } => {
                if let Some(at) = follow(at) {
                    note.shape = Shape::Point { at };
                }
            }
            // Each end follows the content it sits on.
            Shape::Arrow { from, to } => {
                let (from, to) = (follow(from).unwrap_or(from), follow(to).unwrap_or(to));
                if from != to {
                    note.shape = Shape::Arrow { from, to };
                }
            }
            Shape::Stroke { points } => {
                note.shape = Shape::Stroke { points: points.iter().map(|p| follow(*p).unwrap_or(*p)).collect() };
            }
            Shape::Rect { rect } => {
                if let Some(t) = rectangle_note_transform(RectF::from(rect), &ordered, &corr) {
                    let (ax, ay) = t.map(rect.x as f64, rect.y as f64);
                    let (bx, by) = t.map(rect.right() as f64, rect.bottom() as f64);
                    let x1 = clampi(round(ax), 0, width - 1);
                    let y1 = clampi(round(ay), 0, height - 1);
                    let x2 = clampi(round(bx), x1 + 1, width);
                    let y2 = clampi(round(by), y1 + 1, height);
                    note.shape = Shape::Rect { rect: Rect::new(x1, y1, x2 - x1, y2 - y1) };
                } else if let Some(enclosed) = quantized_component_rectangle(rect, before, &ordered, &corr) {
                    note.shape = Shape::Rect { rect: enclosed };
                }
            }
            Shape::Global => {}
        }
    }
    result
}

/// A movement shown on the canvas, numbered like the note that describes it
/// (or after all notes when none does).
#[derive(Debug, Clone, PartialEq)]
pub struct MovementMarker {
    pub source: RectF,
    pub destination: RectF,
    /// 1-based display number.
    pub number: usize,
    pub note_index: Option<usize>,
}

pub fn movement_markers(layout: &LayoutState, notes: &[Note]) -> Vec<MovementMarker> {
    let movements = layout_movements(layout);
    let mut first_notes: Vec<Option<usize>> = vec![None; movements.len()];
    for (i, note) in notes.iter().enumerate() {
        if let Some(m) = movement_index(note, &movements) {
            first_notes[m].get_or_insert(i);
        }
    }
    let mut next_orphan = notes.len() + 1;
    movements
        .iter()
        .zip(first_notes)
        .filter(|(m, _)| !same_movement_rect(m.source, m.destination))
        .map(|(m, note_index)| {
            let number = note_index.map(|i| i + 1).unwrap_or_else(|| {
                next_orphan += 1;
                next_orphan - 1
            });
            MovementMarker { source: m.source, destination: m.destination, number, note_index }
        })
        .collect()
}

/// Active (non-identity) movements by pixel key; keys shared by two movements
/// are ambiguous and cannot own notes.
fn active_parent_movements(layout: Option<&LayoutState>) -> HashMap<(i32, i32, i32, i32), LayoutMovement> {
    let mut active = HashMap::new();
    let mut ambiguous = HashSet::new();
    let Some(layout) = layout else { return active };
    for m in layout_movements(layout) {
        if same_movement_rect(m.source, m.destination) {
            continue;
        }
        let key = note_source_key(m.source);
        if let std::collections::hash_map::Entry::Vacant(e) = active.entry(key) {
            e.insert(m);
        } else {
            ambiguous.insert(key);
        }
    }
    for key in ambiguous {
        active.remove(&key);
    }
    active
}

fn matches_parent_source(reference: RectF, movement: RectF) -> bool {
    if same_movement_rect(reference, movement) {
        return true;
    }
    // Only integer (legacy) references may resolve through pixel rounding.
    [reference.left(), reference.top(), reference.right(), reference.bottom()].iter().all(|v| *v == v.round())
        && note_source_key(reference) == note_source_key(movement)
}

/// Which moved component a new box note belongs to: fully inside one → its
/// child; overlapping one → unknown until the user answers; else standalone.
pub fn classify_parent(rect: Rect, layout: Option<&LayoutState>) -> Option<ParentLink> {
    let layout = layout?;
    if rect.is_empty() {
        return None;
    }
    let target = feedback_rectangle(RectF::from(rect), layout.canvas);
    let active = active_parent_movements(Some(layout));
    let (mut contained, mut contained_area) = (None, 0.0);
    let (mut overlapped, mut overlapped_area) = (None, 0.0);
    for m in layout_movements(layout) {
        let Some(owner) = active.get(&note_source_key(m.source)) else { continue };
        if !same_movement_rect(owner.source, m.source) || same_movement_rect(m.source, m.destination) {
            continue;
        }
        let source = feedback_rectangle(m.source, layout.canvas);
        let destination = feedback_destination(m.source, source, m.destination, layout.canvas);
        if destination.is_empty() {
            continue;
        }
        if destination.contains_rect(&target) {
            let area = destination.area();
            if contained.is_none() || area < contained_area {
                contained = Some(m.source);
                contained_area = area;
            }
        } else {
            let overlap = destination.intersect(&target);
            if !overlap.is_empty() && overlap.area() > overlapped_area {
                overlapped = Some(m.source);
                overlapped_area = overlap.area();
            }
        }
    }
    contained
        .map(|source| ParentLink { source, state: ParentState::Child })
        .or(overlapped.map(|source| ParentLink { source, state: ParentState::Unknown }))
}

/// Puts confirmed child notes directly below the movement note they belong to.
pub fn group_child_notes(notes: &mut Vec<Note>) {
    let mut parents: HashMap<(i32, i32, i32, i32), usize> = HashMap::new();
    for (i, note) in notes.iter().enumerate() {
        if let (Some(ms), Shape::Rect { .. }) = (note.movement_source, &note.shape) {
            parents.entry(note_source_key(ms)).or_insert(i);
        }
    }
    let mut children: Vec<Vec<Note>> = vec![Vec::new(); notes.len()];
    let mut grouped = HashSet::new();
    for (i, note) in notes.iter().enumerate() {
        let Some(link) = note.parent else { continue };
        if link.state != ParentState::Child || note.movement_source.is_some() {
            continue;
        }
        match parents.get(&note_source_key(link.source)) {
            Some(&p) if p != i => {
                children[p].push(note.clone());
                grouped.insert(i);
            }
            _ => {}
        }
    }
    let mut ordered = Vec::with_capacity(notes.len());
    for (i, note) in std::mem::take(notes).into_iter().enumerate() {
        if grouped.contains(&i) {
            continue;
        }
        ordered.push(note);
        ordered.append(&mut children[i]);
    }
    *notes = ordered;
}

/// Releases parent links that no longer resolve to a unique active movement
/// and snaps the rest to the movement's exact source.
pub fn normalize_parent_links(notes: &mut [Note], layout: Option<&LayoutState>) {
    let active = active_parent_movements(layout);
    for note in notes.iter_mut() {
        let Some(link) = note.parent else { continue };
        let movement = active.get(&note_source_key(link.source));
        let valid = matches!(note.shape, Shape::Rect { .. })
            && note.movement_source.is_none()
            && movement.is_some_and(|m| matches_parent_source(link.source, m.source));
        note.parent = if valid { Some(ParentLink { source: movement.unwrap().source, ..link }) } else { None };
    }
}

/// Resolve ownership, then group confirmed children under their parents.
pub fn normalize_note_parents(notes: &mut Vec<Note>, layout: Option<&LayoutState>) {
    normalize_parent_links(notes, layout);
    group_child_notes(notes);
}

/// Ids of notes whose ownership is still unknown (must be answered before export).
pub fn unconfirmed_parents(notes: &[Note], layout: Option<&LayoutState>) -> Vec<String> {
    let mut normalized = notes.to_vec();
    normalize_parent_links(&mut normalized, layout);
    normalized
        .iter()
        .filter(|n| n.parent.is_some_and(|p| p.state == ParentState::Unknown))
        .map(|n| n.id.clone())
        .collect()
}
