//! Layout editing ("explode"): the image is partitioned into pieces that never
//! duplicate pixels; selectable groups reference pieces; moving a group moves
//! its pieces and leaves a transparent hole behind. Every edit is recorded as a
//! movement (group source → destination) so feedback can describe it.

use crate::detect::{Candidate, MAX_AREA_FRACTION};
use crate::geometry::{RectF, Size};
use crate::note::unique_id;
use crate::MAX_PIXELS;
use image::{Rgba, RgbaImage};
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;

pub const MAX_LAYOUT_PIECES: usize = 8192;
pub const MAX_LAYOUT_GROUPS: usize = 512;
pub const MAX_LAYOUT_MOVEMENTS: usize = MAX_LAYOUT_PIECES + MAX_LAYOUT_GROUPS;
const MAX_LABEL_CHARS: usize = 1000;
const EPSILON: f64 = 1e-7;

pub const CANVAS_LABEL: &str = "Whole image";
pub const MANUAL_REGION_LABEL: &str = "Manual region";

/// Why a layout operation or import was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutError(pub String);

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LayoutError {}

pub type Result<T> = std::result::Result<T, LayoutError>;

fn require(condition: bool, message: &str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(LayoutError(message.to_owned()))
    }
}

/// A rectangle of original pixels (`source`) drawn at `destination`.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutPiece {
    pub id: String,
    pub source: RectF,
    pub destination: RectF,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupOrigin {
    Detected,
    Manual,
    /// The synthetic "whole image" group.
    Canvas,
}

impl GroupOrigin {
    pub fn as_str(&self) -> &'static str {
        match self {
            GroupOrigin::Detected => "detected",
            GroupOrigin::Manual => "manual",
            GroupOrigin::Canvas => "canvas",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "detected" => Some(GroupOrigin::Detected),
            "manual" => Some(GroupOrigin::Manual),
            "canvas" => Some(GroupOrigin::Canvas),
            _ => None,
        }
    }
}

/// A selectable region: a set of pieces.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutGroup {
    pub id: String,
    pub label: String,
    pub origin: GroupOrigin,
    /// Source-space bounds at creation, so removing a piece later cannot move it.
    /// `None` only for legacy manual groups.
    pub original_bounds: Option<RectF>,
    pub pieces: Vec<String>,
}

/// One user edit: a group's original bounds and where it now is.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutMovement {
    /// Empty only for a legacy pixel change with no matching selectable group.
    pub group_id: String,
    pub source: RectF,
    pub destination: RectF,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutState {
    pub canvas: Size,
    pub pieces: Vec<LayoutPiece>,
    pub groups: Vec<LayoutGroup>,
    /// `None` for legacy data; movements are then reconstructed from pixels.
    pub movements: Option<Vec<LayoutMovement>>,
}

/// A group under the pointer.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutChoice {
    pub id: String,
    pub label: String,
    pub bounds: RectF,
}

/// A source region and the successive destinations it was moved to.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutSequence {
    pub source: RectF,
    pub destinations: Vec<RectF>,
}

/// A minimal pixel change: `from` (original pixels) drawn at `to`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutChange {
    pub from: RectF,
    pub to: RectF,
}

fn positive(r: RectF) -> bool {
    r.w > EPSILON && r.h > EPSILON
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= EPSILON
}

fn same_rect(a: RectF, b: RectF) -> bool {
    close(a.left(), b.left()) && close(a.top(), b.top()) && close(a.right(), b.right()) && close(a.bottom(), b.bottom())
}

/// `std::clamp` semantics without panicking when `lo > hi`.
fn clampf(v: f64, lo: f64, hi: f64) -> f64 {
    if v < lo {
        lo
    } else if hi < v {
        hi
    } else {
        v
    }
}

fn truncate(label: &str) -> String {
    label.chars().take(MAX_LABEL_CHARS).collect()
}

fn canvas_rect(size: Size) -> RectF {
    RectF::new(0.0, 0.0, size.w as f64, size.h as f64)
}

fn is_oversized(bounds: RectF, size: Size) -> bool {
    bounds.w * bounds.h > size.w as f64 * size.h as f64 * MAX_AREA_FRACTION
}

/// The part of a piece's source that is drawn at `destination` (a sub-rectangle
/// of the piece's destination).
fn source_part(piece: &LayoutPiece, destination: RectF) -> RectF {
    let (s, d) = (piece.source, piece.destination);
    RectF::new(
        s.x + (destination.x - d.x) * s.w / d.w,
        s.y + (destination.y - d.y) * s.h / d.h,
        destination.w * s.w / d.w,
        destination.h * s.h / d.h,
    )
}

/// Maps `r` from frame `before` into frame `after`, keeping relative position and size.
pub fn transformed_rectangle(r: RectF, before: RectF, after: RectF) -> RectF {
    RectF::new(
        after.x + (r.x - before.x) * after.w / before.w,
        after.y + (r.y - before.y) * after.h / before.h,
        r.w * after.w / before.w,
        r.h * after.h / before.h,
    )
}

/// Splits visible pieces along `region` once and returns the ids of the pieces
/// now inside it. Groups share piece references; pixels are never duplicated.
fn cut(state: &mut LayoutState, region: RectF) -> Result<Vec<String>> {
    const TOO_COMPLEX: &str = "Layout is too complex; reduce manual cuts";
    let mut next = Vec::with_capacity(state.pieces.len());
    let mut replacements: HashMap<String, Vec<String>> = HashMap::new();
    let mut selected = Vec::new();
    for piece in &state.pieces {
        let d = piece.destination;
        let inter = d.intersect(&region);
        if !positive(inter) {
            next.push(piece.clone());
            continue;
        }
        if inter.fuzzy_eq(&d) {
            next.push(piece.clone());
            selected.push(piece.id.clone());
            continue;
        }
        let parts = [
            RectF::new(d.left(), d.top(), d.w, inter.top() - d.top()),
            RectF::new(d.left(), inter.bottom(), d.w, d.bottom() - inter.bottom()),
            RectF::new(d.left(), inter.top(), inter.left() - d.left(), inter.h),
            RectF::new(inter.right(), inter.top(), d.right() - inter.right(), inter.h),
            inter,
        ];
        let mut ids = Vec::new();
        for part in parts {
            if !positive(part) {
                continue;
            }
            let id = unique_id();
            next.push(LayoutPiece { id: id.clone(), source: source_part(piece, part), destination: part });
            ids.push(id.clone());
            if part.fuzzy_eq(&inter) {
                selected.push(id);
            }
        }
        replacements.insert(piece.id.clone(), ids);
        require(next.len() <= MAX_LAYOUT_PIECES, TOO_COMPLEX)?;
    }
    require(next.len() <= MAX_LAYOUT_PIECES, TOO_COMPLEX)?;
    if replacements.is_empty() {
        return Ok(selected);
    }
    for group in &mut state.groups {
        if group.pieces.iter().any(|id| replacements.contains_key(id)) {
            group.pieces = group
                .pieces
                .iter()
                .flat_map(|id| replacements.get(id).cloned().unwrap_or_else(|| vec![id.clone()]))
                .collect();
        }
    }
    state.pieces = next;
    Ok(selected)
}

#[derive(Debug, Clone, Copy)]
struct ChangeRegion {
    from: RectF,
    to: RectF,
    layer: usize,
    active: bool,
}

impl ChangeRegion {
    fn new(from: RectF, to: RectF, layer: usize) -> Self {
        Self { from, to, layer, active: true }
    }
}

fn same_transform(a: &ChangeRegion, b: &ChangeRegion) -> bool {
    let (sx, sy) = (a.to.w / a.from.w, a.to.h / a.from.h);
    let mapped = RectF::new(
        a.to.x + (b.from.x - a.from.x) * sx,
        a.to.y + (b.from.y - a.from.y) * sy,
        b.from.w * sx,
        b.from.h * sy,
    );
    same_rect(mapped, b.to)
}

fn adjacent(a: RectF, b: RectF, horizontal: bool) -> bool {
    if horizontal {
        close(a.top(), b.top()) && close(a.h, b.h) && close(a.right(), b.left())
    } else {
        close(a.left(), b.left()) && close(a.w, b.w) && close(a.bottom(), b.top())
    }
}

fn merge_keeps_drawing_order(regions: &[ChangeRegion], a: usize, b: usize) -> bool {
    let (earlier, later) = if regions[a].layer < regions[b].layer { (a, b) } else { (b, a) };
    let (earlier, later) = (&regions[earlier], &regions[later]);
    !regions.iter().enumerate().any(|(i, other)| {
        i != a
            && i != b
            && other.active
            && other.layer > earlier.layer
            && other.layer < later.layer
            && positive(earlier.to.intersect(&other.to))
    })
}

/// Minimal set of changed rectangles: adjacent pieces with the same transform
/// merge (absorbing detector-only subdivisions), never across a hole and never
/// moving an earlier layer over a different intersecting change.
fn combined_changes(state: &LayoutState) -> Vec<ChangeRegion> {
    let mut regions: Vec<ChangeRegion> = state
        .pieces
        .iter()
        .enumerate()
        .filter(|(_, p)| !same_rect(p.source, p.destination))
        .map(|(i, p)| ChangeRegion::new(p.source, p.destination, i))
        .collect();
    loop {
        let mut merged = false;
        for horizontal in [true, false] {
            let mut order: Vec<usize> = (0..regions.len()).filter(|&i| regions[i].active).collect();
            order.sort_by(|&a, &b| {
                let (ra, rb) = (regions[a].from, regions[b].from);
                let key = |r: RectF| if horizontal { [r.y, r.h, r.x] } else { [r.x, r.w, r.y] };
                key(ra).partial_cmp(&key(rb)).unwrap_or(std::cmp::Ordering::Equal)
            });
            let mut previous: Option<usize> = None;
            for current in order {
                match previous {
                    Some(prev)
                        if adjacent(regions[prev].from, regions[current].from, horizontal)
                            && same_transform(&regions[prev], &regions[current])
                            && merge_keeps_drawing_order(&regions, prev, current) =>
                    {
                        let b = regions[current];
                        let a = &mut regions[prev];
                        a.from = a.from.union(&b.from);
                        a.to = a.to.union(&b.to);
                        a.layer = a.layer.max(b.layer);
                        regions[current].active = false;
                        merged = true;
                    }
                    _ => previous = Some(current),
                }
            }
        }
        if !merged {
            break;
        }
    }
    regions.retain(|r| r.active);
    regions.sort_by_key(|r| r.layer);
    regions
}

fn fits(r: RectF, size: Size) -> bool {
    positive(r)
        && r.x.is_finite()
        && r.y.is_finite()
        && r.w.is_finite()
        && r.h.is_finite()
        && r.left() >= -EPSILON
        && r.top() >= -EPSILON
        && r.right() <= size.w as f64 + EPSILON
        && r.bottom() <= size.h as f64 + EPSILON
}

fn append_canvas_group(state: &mut LayoutState) {
    let all = state.pieces.iter().map(|p| p.id.clone()).collect();
    state.groups.push(LayoutGroup {
        id: unique_id(),
        label: CANVAS_LABEL.into(),
        origin: GroupOrigin::Canvas,
        original_bounds: Some(canvas_rect(state.canvas)),
        pieces: all,
    });
}

/// Partitions an image of `size` along the given detected regions. Table regions
/// go first, then smaller before larger; the whole-image group comes last.
pub fn create_layout(size: Size, input: &[Candidate]) -> Result<LayoutState> {
    require(
        size.w > 0 && size.h > 0 && size.w as i64 * size.h as i64 <= MAX_PIXELS,
        "Invalid image size",
    )?;
    let full = canvas_rect(size);
    let mut state = LayoutState {
        canvas: size,
        pieces: vec![LayoutPiece { id: unique_id(), source: full, destination: full }],
        groups: Vec::new(),
        movements: Some(Vec::new()),
    };
    let mut candidates: Vec<&Candidate> = input.iter().collect();
    candidates.sort_by_key(|c| (!c.target.method.starts_with("table-"), c.bounds.area()));
    let mut seen: Vec<RectF> = Vec::new();
    for candidate in candidates {
        let bounds = RectF::from(candidate.bounds).intersect(&full);
        if !positive(bounds)
            || is_oversized(bounds, size)
            || seen.iter().any(|s| s.fuzzy_eq(&bounds))
            || state.groups.len() >= MAX_LAYOUT_GROUPS - 1
        {
            continue;
        }
        let mut next = state.clone();
        // Keep existing regions when the partition limit is reached.
        let Ok(ids) = cut(&mut next, bounds) else { continue };
        if ids.is_empty() {
            continue;
        }
        next.groups.push(LayoutGroup {
            id: unique_id(),
            label: truncate(&candidate.target.label),
            origin: GroupOrigin::Detected,
            original_bounds: Some(bounds),
            pieces: ids,
        });
        state = next;
        seen.push(bounds);
    }
    append_canvas_group(&mut state);
    Ok(state)
}

fn add_layout_region_unchecked(
    state: &mut LayoutState,
    bounds: RectF,
    label: &str,
    reference_limit: Option<usize>,
) -> Result<Option<String>> {
    let bounds = bounds.intersect(&canvas_rect(state.canvas));
    if !positive(bounds) {
        return Ok(None);
    }
    let mut next = state.clone();
    let mut members = cut(&mut next, bounds)?;
    if members.is_empty() {
        return Ok(None);
    }
    // A cut inside a moved component can hit both it and the hidden background.
    // Pixels with one transform do not overlap, so their summed area tells when
    // that foreground fully covers the cut: then the cut takes only the foreground.
    if members.len() > 1 {
        let selected: HashSet<&String> = members.iter().collect();
        let mut foreground = Vec::new();
        let mut layer: Option<ChangeRegion> = None;
        let mut covered = 0.0;
        for piece in &next.pieces {
            if !selected.contains(&piece.id) || same_rect(piece.source, piece.destination) {
                continue;
            }
            let part = ChangeRegion::new(piece.source, piece.destination, 0);
            if layer.is_some_and(|l| !same_transform(&l, &part)) {
                layer = None;
                break;
            }
            layer = Some(part);
            foreground.push(piece.id.clone());
            covered += piece.destination.area();
        }
        let area = bounds.area();
        if layer.is_some() && (covered - area).abs() <= area * EPSILON {
            members = foreground;
        }
    }
    if let Some(limit) = reference_limit {
        let mut references = members.len();
        for group in &next.groups {
            references += group.pieces.len();
            require(references <= limit, "Too many layout region references")?;
        }
    }
    // Original pixel-space bounds from the members' sources, so the group's
    // original bounds stay stable if pieces later leave it.
    let member_set: HashSet<&String> = members.iter().collect();
    let source_bounds = next
        .pieces
        .iter()
        .filter(|p| member_set.contains(&p.id))
        .fold(RectF::default(), |acc, p| if acc.is_empty() { p.source } else { acc.union(&p.source) });
    let id = unique_id();
    next.groups.push(LayoutGroup {
        id: id.clone(),
        label: truncate(label),
        origin: GroupOrigin::Manual,
        original_bounds: Some(source_bounds),
        pieces: members,
    });
    *state = next;
    Ok(Some(id))
}

/// Adds a hand-made region at `bounds` (current, on-canvas coordinates).
/// Returns its group id, or `None` when nothing visible is inside.
pub fn add_layout_region(state: &mut LayoutState, bounds: RectF, label: &str) -> Result<Option<String>> {
    require(state.groups.len() < MAX_LAYOUT_GROUPS, "At most 512 selectable regions are supported")?;
    add_layout_region_unchecked(state, bounds, label, None)
}

/// Where "reset" would put the group: its own transform undone. `None` when the
/// group has no transform of its own.
pub fn layout_reset_bounds(state: &LayoutState, group: &LayoutGroup) -> Option<RectF> {
    if group.origin == GroupOrigin::Canvas {
        return None;
    }
    layout_movements(state)
        .iter()
        .find(|m| m.group_id == group.id && !same_rect(m.source, m.destination))
        // A detached child may have shortened the parent's bounds: reverse the
        // original transform without stretching the remaining pixels.
        .map(|m| transformed_rectangle(layout_bounds(state, &group.id), m.destination, m.source))
}

/// Removes a group (not the canvas). A moved group's pixels return to their
/// nearest moved parent, or to their source; other movements are kept.
pub fn dismiss_layout_group(state: &mut LayoutState, id: &str) -> bool {
    let Some(group) = state.groups.iter().find(|g| g.id == id).cloned() else {
        return false;
    };
    if group.origin == GroupOrigin::Canvas {
        return false;
    }
    let mut movements = layout_movements(state);
    if let Some(cut) = movements.iter().find(|m| m.group_id == id).cloned() {
        // Rejoin only the nearest active parent, keeping independently moved descendants.
        let mut moved: HashSet<String> = HashSet::new();
        let mut parent: Option<&LayoutMovement> = None;
        for other in &movements {
            if other.group_id.is_empty() || same_rect(other.source, other.destination) {
                continue;
            }
            moved.insert(other.group_id.clone());
            if !other.source.contains_rect(&cut.source) || same_rect(other.source, cut.source) {
                continue;
            }
            if parent.is_none_or(|p| other.source.area() < p.source.area()) {
                parent = Some(other);
            }
        }
        // Crossed groups can share pixels: never reset another active move.
        let mut restore: HashSet<String> = group.pieces.iter().cloned().collect();
        let mut layer: HashSet<String> = HashSet::new();
        for other in &state.groups {
            if other.id == id || !moved.contains(&other.id) {
                continue;
            }
            for piece in &other.pieces {
                restore.remove(piece);
            }
            if parent.is_some_and(|p| p.group_id == other.id) {
                layer = other.pieces.iter().cloned().collect();
            }
        }
        let mut returned = Vec::new();
        for piece in &mut state.pieces {
            if !restore.contains(&piece.id) {
                continue;
            }
            piece.destination = match parent {
                Some(p) => transformed_rectangle(piece.source, p.source, p.destination),
                None => piece.source,
            };
            returned.push(piece.id.clone());
        }
        for other in &mut state.groups {
            let Some(original) = other.original_bounds else { continue };
            if other.origin == GroupOrigin::Canvas
                || !original.contains_rect(&cut.source)
                || same_rect(original, cut.source)
            {
                continue;
            }
            let is_parent = parent.is_some_and(|p| p.group_id == other.id);
            if !is_parent
                && (moved.contains(&other.id) || (parent.is_some() && !other.pieces.iter().all(|p| layer.contains(p))))
            {
                continue;
            }
            let existing: HashSet<String> = other.pieces.iter().cloned().collect();
            for piece in &returned {
                if !existing.contains(piece) {
                    other.pieces.push(piece.clone());
                }
            }
        }
    }
    let before = movements.len();
    movements.retain(|m| m.group_id != id);
    if movements.len() != before {
        state.movements = Some(movements);
    }
    state.groups.retain(|g| g.id != id);
    if state.groups.is_empty() {
        append_canvas_group(state);
    }
    true
}

/// Current on-canvas bounds of a group (null rectangle if unknown).
pub fn layout_bounds(state: &LayoutState, group_id: &str) -> RectF {
    let Some(group) = state.groups.iter().find(|g| g.id == group_id) else {
        return RectF::default();
    };
    let selected: HashSet<&String> = group.pieces.iter().collect();
    state
        .pieces
        .iter()
        .filter(|p| selected.contains(&p.id))
        .fold(RectF::default(), |acc, p| if acc.is_empty() { p.destination } else { acc.union(&p.destination) })
}

/// Bounds of every group, in `state.groups` order. Skipped canvas groups are null.
pub fn layout_group_bounds(state: &LayoutState, include_canvas: bool) -> Vec<RectF> {
    let pieces: HashMap<&String, RectF> = state.pieces.iter().map(|p| (&p.id, p.destination)).collect();
    state
        .groups
        .iter()
        .map(|g| {
            if !include_canvas && g.origin == GroupOrigin::Canvas {
                return RectF::default();
            }
            g.pieces
                .iter()
                .fold(RectF::default(), |acc, id| acc.union(&pieces.get(id).copied().unwrap_or_default()))
        })
        .collect()
}

/// Every group containing the point, smallest first. Groups with different
/// membership are kept even if their bounds coincide.
pub fn layout_choices(state: &LayoutState, x: f64, y: f64, include_canvas: bool) -> Vec<LayoutChoice> {
    let bounds = layout_group_bounds(state, include_canvas);
    let mut result: Vec<LayoutChoice> = state
        .groups
        .iter()
        .zip(bounds)
        .filter(|(_, b)| b.contains_point(x, y))
        .map(|(g, b)| LayoutChoice { id: g.id.clone(), label: g.label.clone(), bounds: b })
        .collect();
    result.sort_by(|a, b| a.bounds.area().partial_cmp(&b.bounds.area()).unwrap_or(std::cmp::Ordering::Equal));
    result
}

/// Keeps a rectangle on the canvas without enlarging it or changing its aspect
/// ratio (a parent transform can legitimately make a child sub-pixel).
pub fn constrain_layout_rect(r: RectF, canvas: Size) -> RectF {
    let minimum = EPSILON.next_up();
    let w = clampf(r.w, minimum, canvas.w as f64);
    let h = clampf(r.h, minimum, canvas.h as f64);
    RectF::new(clampf(r.x, 0.0, canvas.w as f64 - w), clampf(r.y, 0.0, canvas.h as f64 - h), w, h)
}

/// Resizes by dragging handle 0–7 (clockwise from top-left). Corners keep the
/// aspect ratio around the opposite corner; edges change one dimension.
pub fn resize_layout_rect(r: RectF, dx: f64, dy: f64, handle: usize, canvas: Size) -> Result<RectF> {
    require(handle < 8, "Unknown resize handle")?;
    let r = constrain_layout_rect(r, canvas);
    if handle.is_multiple_of(2) {
        let left = handle == 0 || handle == 6;
        let top = handle == 0 || handle == 2;
        let fixed = (if left { r.right() } else { r.left() }, if top { r.bottom() } else { r.top() });
        let proposed_w = r.w + if left { -dx } else { dx };
        let proposed_h = r.h + if top { -dy } else { dy };
        let factor = (proposed_w * r.w + proposed_h * r.h) / (r.w * r.w + r.h * r.h);
        let limit = (if left { fixed.0 } else { canvas.w as f64 - fixed.0 } / r.w)
            .min(if top { fixed.1 } else { canvas.h as f64 - fixed.1 } / r.h);
        let factor = clampf(factor, limit.min(1.0f64.min((1.0 / r.w).max(1.0 / r.h))), limit);
        let (w, h) = (r.w * factor, r.h * factor);
        return Ok(RectF::new(if left { fixed.0 - w } else { fixed.0 }, if top { fixed.1 - h } else { fixed.1 }, w, h));
    }
    let (mut x, mut y, mut right, mut bottom) = (r.left(), r.top(), r.right(), r.bottom());
    // Existing sub-pixel extents are the lower bound: a fixed 1px minimum would
    // jump on mouse-down and invert clamp bounds next to the canvas edge.
    let (min_w, min_h) = (r.w.min(1.0), r.h.min(1.0));
    match handle {
        1 => y = clampf(y + dy, 0.0, bottom - min_h),
        3 => right = clampf(right + dx, x + min_w, canvas.w as f64),
        5 => bottom = clampf(bottom + dy, y + min_h, canvas.h as f64),
        _ => x = clampf(x + dx, 0.0, right - min_w),
    }
    Ok(RectF::from_corners(x, y, right, bottom))
}

/// Scales around the center (wheel), keeping the aspect ratio and the canvas.
pub fn scale_layout_rect(r: RectF, factor: f64, canvas: Size) -> RectF {
    let r = constrain_layout_rect(r, canvas);
    let limit = (canvas.w as f64 / r.w).min(canvas.h as f64 / r.h);
    let factor = clampf(factor, limit.min(1.0f64.min((1.0 / r.w).max(1.0 / r.h))), limit);
    let (w, h) = (r.w * factor, r.h * factor);
    let (cx, cy) = r.center();
    constrain_layout_rect(RectF::new(cx - w / 2.0, cy - h / 2.0, w, h), canvas)
}

fn original_group_bounds(state: &LayoutState, group: &LayoutGroup) -> RectF {
    if let Some(b) = group.original_bounds.filter(|b| !b.is_null()) {
        return b;
    }
    let members: HashSet<&String> = group.pieces.iter().collect();
    state
        .pieces
        .iter()
        .filter(|p| members.contains(&p.id))
        .fold(RectF::default(), |acc, p| if acc.is_empty() { p.source } else { acc.union(&p.source) })
}

/// The edit history. Legacy layouts without one get it reconstructed from pixels.
pub fn layout_movements(state: &LayoutState) -> Vec<LayoutMovement> {
    if let Some(m) = &state.movements {
        return m.clone();
    }
    // Old files keep pixels but not which nested group was selected.
    combined_changes(state)
        .into_iter()
        .map(|region| {
            let group_id = state
                .groups
                .iter()
                .find(|g| {
                    same_rect(original_group_bounds(state, g), region.from)
                        && same_rect(layout_bounds(state, &g.id), region.to)
                })
                .map(|g| g.id.clone())
                .unwrap_or_default();
            LayoutMovement { group_id, source: region.from, destination: region.to }
        })
        .collect()
}

/// Moves/resizes a group to `destination`. Its pieces are drawn on top; a moved
/// group leaves any strictly larger parent group, so later parent transforms no
/// longer drag it along.
pub fn transform_layout_group(state: &mut LayoutState, id: &str, destination: RectF) {
    let old = layout_bounds(state, id);
    if old.is_empty() {
        return;
    }
    let destination = constrain_layout_rect(destination, state.canvas);
    if same_rect(destination, old) {
        return;
    }
    let Some(group) = state.groups.iter().find(|g| g.id == id) else { return };
    let source = original_group_bounds(state, group);
    let selected: HashSet<String> = group.pieces.iter().cloned().collect();
    if state.movements.is_none() {
        state.movements = Some(layout_movements(state));
    }
    let canvas = state.canvas;
    let groups = &state.groups;
    let pieces = &state.pieces;
    let movements = state.movements.as_mut().expect("set above");
    let mut tracked = false;
    for movement in movements.iter_mut() {
        let included = if !movement.group_id.is_empty() {
            groups
                .iter()
                .find(|g| g.id == movement.group_id)
                .is_some_and(|g| g.pieces.iter().all(|p| selected.contains(p)))
        } else {
            !pieces.iter().any(|p| positive(p.source.intersect(&movement.source)) && !selected.contains(&p.id))
        };
        if included {
            // The group's own frame is kept: child edits may have changed its
            // current union. Independent child trajectories follow the parent.
            movement.destination =
                constrain_layout_rect(transformed_rectangle(movement.destination, old, destination), canvas);
        }
        tracked |= movement.group_id == id;
    }
    if !tracked {
        movements.push(LayoutMovement { group_id: id.to_owned(), source, destination });
    }
    let (mut background, mut foreground): (Vec<_>, Vec<_>) =
        std::mem::take(&mut state.pieces).into_iter().partition(|p| !selected.contains(&p.id));
    for piece in &mut foreground {
        piece.destination = transformed_rectangle(piece.destination, old, destination);
    }
    background.extend(foreground);
    state.pieces = background;
    // A moved group's pieces leave any group that fully contains them and is
    // strictly larger (its parents). Groups merely sharing pieces keep them, so
    // nested children stay selectable.
    for group in &mut state.groups {
        if group.id == id || group.pieces.len() <= selected.len() {
            continue;
        }
        let set: HashSet<&String> = group.pieces.iter().collect();
        if selected.iter().all(|p| set.contains(p)) {
            group.pieces.retain(|p| !selected.contains(p));
        }
    }
}

/// Composites the layout over a transparent canvas. Unchanged pieces are drawn
/// first (background), then changed ones in piece order. Nearest-neighbour
/// sampling at pixel centers.
pub fn render_layout(original: &RgbaImage, state: &LayoutState) -> RgbaImage {
    let (cw, ch) = (state.canvas.w.max(0) as u32, state.canvas.h.max(0) as u32);
    let mut out = RgbaImage::from_pixel(cw, ch, Rgba([0, 0, 0, 0]));
    for changed in [false, true] {
        for piece in &state.pieces {
            if !same_rect(piece.source, piece.destination) == changed {
                draw_piece(&mut out, original, piece);
            }
        }
    }
    out
}

fn draw_piece(out: &mut RgbaImage, original: &RgbaImage, piece: &LayoutPiece) {
    let (s, d) = (piece.source, piece.destination);
    if !positive(d) || !positive(s) {
        return;
    }
    let (ow, oh) = (original.width() as i64, original.height() as i64);
    let x0 = (d.left() - 0.5).ceil().max(0.0) as i64;
    let y0 = (d.top() - 0.5).ceil().max(0.0) as i64;
    let x1 = ((d.right() - 0.5).ceil() as i64).min(out.width() as i64);
    let y1 = ((d.bottom() - 0.5).ceil() as i64).min(out.height() as i64);
    // Source pixels the piece may sample from (its own rectangle, on the image).
    let sx_lo = (s.left().floor() as i64).max(0);
    let sy_lo = (s.top().floor() as i64).max(0);
    let sx_hi = ((s.right().ceil() as i64) - 1).min(ow - 1);
    let sy_hi = ((s.bottom().ceil() as i64) - 1).min(oh - 1);
    if sx_hi < sx_lo || sy_hi < sy_lo {
        return;
    }
    for y in y0..y1 {
        let sy = (s.y + (y as f64 + 0.5 - d.y) * s.h / d.h).floor() as i64;
        let sy = sy.clamp(sy_lo, sy_hi);
        for x in x0..x1 {
            let sx = (s.x + (x as f64 + 0.5 - d.x) * s.w / d.w).floor() as i64;
            let sx = sx.clamp(sx_lo, sx_hi);
            let src = *original.get_pixel(sx as u32, sy as u32);
            let dst = out.get_pixel_mut(x as u32, y as u32);
            *dst = source_over(src, *dst);
        }
    }
}

/// Straight-alpha source-over compositing.
fn source_over(src: Rgba<u8>, dst: Rgba<u8>) -> Rgba<u8> {
    let sa = src[3] as u32;
    if sa == 255 || dst[3] == 0 {
        return src;
    }
    if sa == 0 {
        return dst;
    }
    let da = dst[3] as u32 * (255 - sa) / 255;
    let a = sa + da;
    let mix = |s: u8, d: u8| ((s as u32 * sa + d as u32 * da + a / 2) / a) as u8;
    Rgba([mix(src[0], dst[0]), mix(src[1], dst[1]), mix(src[2], dst[2]), a as u8])
}

/// Checks every structural invariant: pieces cover the original exactly once,
/// ids are unique, groups reference existing pieces, movements are consistent.
pub fn validate_layout(state: &LayoutState, original: Size) -> Result<()> {
    require(
        state.canvas == original
            && !state.pieces.is_empty()
            && state.pieces.len() <= MAX_LAYOUT_PIECES
            && !state.groups.is_empty()
            && state.groups.len() <= MAX_LAYOUT_GROUPS,
        "Invalid layout size or counts",
    )?;
    let mut ids: HashSet<&String> = HashSet::new();
    let mut total = 0.0;
    let mut sources = Vec::with_capacity(state.pieces.len());
    for piece in &state.pieces {
        require(
            !piece.id.is_empty()
                && !ids.contains(&piece.id)
                && fits(piece.source, original)
                && fits(piece.destination, state.canvas),
            "Invalid layout piece coordinates or id",
        )?;
        ids.insert(&piece.id);
        total += piece.source.area();
        sources.push(piece.source);
    }
    sources.sort_by(|a, b| a.left().partial_cmp(&b.left()).unwrap_or(std::cmp::Ordering::Equal));
    for i in 0..sources.len() {
        let mut j = i + 1;
        while j < sources.len() && sources[j].left() < sources[i].right() - EPSILON {
            let overlap = sources[i].intersect(&sources[j]);
            require(overlap.w <= EPSILON || overlap.h <= EPSILON, "Layout pieces reuse original pixels")?;
            j += 1;
        }
    }
    let expected = original.w as f64 * original.h as f64;
    require((total - expected).abs() < 0.001f64.max(total * 1e-8), "Layout pieces do not cover the original")?;
    let mut group_ids: HashSet<&String> = HashSet::new();
    for group in &state.groups {
        require(
            !group.id.is_empty()
                && !group_ids.contains(&group.id)
                && group.label.chars().count() <= MAX_LABEL_CHARS
                && !group.pieces.is_empty()
                && group.pieces.len() <= MAX_LAYOUT_PIECES,
            "Invalid layout region",
        )?;
        group_ids.insert(&group.id);
        let bounds_ok = match (group.origin, group.original_bounds) {
            (GroupOrigin::Manual, None) => true,
            (_, Some(b)) => fits(b, original),
            (_, None) => false,
        };
        require(bounds_ok, "Invalid layout region original bounds")?;
        let mut members = HashSet::new();
        for id in &group.pieces {
            require(ids.contains(id) && members.insert(id), "Invalid layout region reference")?;
        }
    }
    if let Some(movements) = &state.movements {
        require(movements.len() <= MAX_LAYOUT_MOVEMENTS, "Too many layout movements")?;
        let mut tracked: HashSet<&String> = HashSet::new();
        for m in movements {
            require(
                fits(m.source, original) && fits(m.destination, state.canvas),
                "Invalid layout movement coordinates",
            )?;
            if m.group_id.is_empty() {
                continue;
            }
            require(
                group_ids.contains(&m.group_id) && tracked.insert(&m.group_id),
                "Layout movement references a missing or repeated region",
            )?;
            if let Some(g) = state.groups.iter().find(|g| g.id == m.group_id) {
                require(
                    same_rect(m.source, original_group_bounds(state, g)),
                    "Invalid layout movement source",
                )?;
            }
        }
    }
    Ok(())
}

/// The minimal pixel changes, in drawing order.
pub fn export_layout_changes(state: &LayoutState) -> Result<Vec<LayoutChange>> {
    validate_layout(state, state.canvas)?;
    Ok(combined_changes(state).into_iter().map(|r| LayoutChange { from: r.from, to: r.to }).collect())
}

/// Rebuilds a layout from minimal pixel changes. All regions are cut while
/// destinations are still original coordinates, then moved, so swaps and
/// overlapping destinations never cut an already moved component.
pub fn import_layout_changes(changes: &[LayoutChange], original: Size) -> Result<LayoutState> {
    require(changes.len() <= MAX_LAYOUT_PIECES, "Too many changes")?;
    let mut regions = Vec::with_capacity(changes.len());
    for (i, c) in changes.iter().enumerate() {
        require(positive(c.from) && positive(c.to), "Layout region size must be positive")?;
        require(fits(c.from, original) && fits(c.to, original), "Change coordinates exceed the original")?;
        require(!same_rect(c.from, c.to), "The change list cannot contain unchanged regions")?;
        regions.push(ChangeRegion::new(c.from, c.to, i));
    }
    let mut sources: Vec<RectF> = regions.iter().map(|r| r.from).collect();
    sources.sort_by(|a, b| a.left().partial_cmp(&b.left()).unwrap_or(std::cmp::Ordering::Equal));
    for i in 0..sources.len() {
        let mut j = i + 1;
        while j < sources.len() && sources[j].left() < sources[i].right() - EPSILON {
            require(!positive(sources[i].intersect(&sources[j])), "Changes reuse the same original region")?;
            j += 1;
        }
    }
    let mut state = create_layout(original, &[])?;
    state.movements = None;
    let mut moved: Vec<String> = Vec::new();
    for region in &regions {
        let selected: HashSet<String> = cut(&mut state, region.from)?.into_iter().collect();
        let id = unique_id();
        state.pieces.retain(|p| !selected.contains(&p.id));
        state.pieces.push(LayoutPiece { id: id.clone(), source: region.from, destination: region.from });
        for group in &mut state.groups {
            group.pieces.retain(|p| !selected.contains(p));
            if group.origin == GroupOrigin::Canvas {
                group.pieces.push(id.clone());
            }
        }
        if state.groups.len() < MAX_LAYOUT_GROUPS {
            state.groups.push(LayoutGroup {
                id: unique_id(),
                label: format!("Change {}", moved.len() + 1),
                origin: GroupOrigin::Detected,
                original_bounds: Some(region.from),
                pieces: vec![id.clone()],
            });
        }
        moved.push(id);
    }
    let moved_set: HashSet<&String> = moved.iter().collect();
    let (mut moved_pieces, mut background): (Vec<_>, Vec<_>) =
        std::mem::take(&mut state.pieces).into_iter().partition(|p| moved_set.contains(&p.id));
    for (i, region) in regions.iter().enumerate() {
        if let Some(pos) = moved_pieces.iter().position(|p| p.id == moved[i]) {
            let mut piece = moved_pieces.swap_remove(pos);
            piece.destination = region.to;
            background.push(piece);
        }
    }
    state.pieces = background;
    validate_layout(&state, original)?;
    Ok(state)
}

/// Rebuilds a layout from per-region move sequences (feedback import).
pub fn import_layout_sequences(sequences: &[LayoutSequence], original: Size) -> Result<LayoutState> {
    require(sequences.len() <= MAX_LAYOUT_MOVEMENTS, "Too many changes")?;
    let mut state = create_layout(original, &[])?;
    let mut group_ids: Vec<String> = Vec::new();
    let mut movement_count = 0usize;
    let mut seen_sources: BTreeSet<[u64; 4]> = BTreeSet::new();
    let max_references = MAX_LAYOUT_PIECES * 8;
    // Build every membership before transforming anything, nested ones included.
    for sequence in sequences {
        let s = sequence.source;
        require(fits(s, original), "Change coordinates exceed the original")?;
        require(!sequence.destinations.is_empty(), "Incomplete change")?;
        require(
            seen_sources.insert([s.x.to_bits(), s.y.to_bits(), s.w.to_bits(), s.h.to_bits()]),
            "Changes reuse the same original region",
        )?;
        movement_count += sequence.destinations.len();
        require(movement_count <= MAX_LAYOUT_MOVEMENTS, "Too many layout movements")?;
        for d in &sequence.destinations {
            require(fits(*d, original), "Change coordinates exceed the original")?;
        }
        let label = format!("Change {}", group_ids.len() + 1);
        let id = add_layout_region_unchecked(&mut state, s, &label, Some(max_references))?
            .ok_or_else(|| LayoutError("Change coordinates exceed the original".into()))?;
        group_ids.push(id);
    }
    for (sequence, id) in sequences.iter().zip(&group_ids) {
        for d in &sequence.destinations {
            transform_layout_group(&mut state, id, *d);
        }
    }
    if state.groups.len() > MAX_LAYOUT_GROUPS {
        state.groups.truncate(MAX_LAYOUT_GROUPS);
        let kept: HashSet<String> = state.groups.iter().map(|g| g.id.clone()).collect();
        if let Some(movements) = &mut state.movements {
            for m in movements {
                if !kept.contains(&m.group_id) {
                    m.group_id.clear();
                }
            }
        }
    }
    validate_layout(&state, original)?;
    Ok(state)
}

// ---- JSON ---------------------------------------------------------------

/// `{x1, y1, x2, y2}` corner form used in all layout JSON.
pub fn rect_to_json(r: RectF) -> Value {
    json!({ "x1": r.left(), "y1": r.top(), "x2": r.right(), "y2": r.bottom() })
}

fn keys(object: &Map<String, Value>, expected: &[&str]) -> Result<()> {
    require(object.len() == expected.len(), "Layout fields are missing or unknown")?;
    for key in expected {
        require(object.contains_key(*key), "Incomplete layout fields")?;
    }
    Ok(())
}

fn object(value: &Value) -> Result<&Map<String, Value>> {
    value.as_object().ok_or_else(|| LayoutError("Invalid layout object".into()))
}

/// Parses `{x1, y1, x2, y2}` strictly: exact keys, finite numbers, positive size.
pub fn rect_from_json(value: &Value) -> Result<RectF> {
    let o = value.as_object().ok_or_else(|| LayoutError("Invalid layout coordinates".into()))?;
    keys(o, &["x1", "y1", "x2", "y2"])?;
    let mut n = [0.0; 4];
    for (i, k) in ["x1", "y1", "x2", "y2"].iter().enumerate() {
        let v = o[*k].as_f64().filter(|v| v.is_finite() && v.abs() <= 1_000_000.0);
        n[i] = v.ok_or_else(|| LayoutError("Layout coordinates must be finite numbers".into()))?;
    }
    let r = RectF::from_corners(n[0], n[1], n[2], n[3]);
    require(positive(r), "Layout region size must be positive")?;
    Ok(r)
}

/// Serializes minimal changes as `[{from, to}]`.
pub fn changes_to_json(changes: &[LayoutChange]) -> Value {
    Value::Array(changes.iter().map(|c| json!({ "from": rect_to_json(c.from), "to": rect_to_json(c.to) })).collect())
}

/// Parses `[{from, to}]` strictly.
pub fn changes_from_json(value: &Value) -> Result<Vec<LayoutChange>> {
    let array = value.as_array().ok_or_else(|| LayoutError("Invalid change list".into()))?;
    require(array.len() <= MAX_LAYOUT_PIECES, "Too many changes")?;
    array
        .iter()
        .map(|v| {
            let o = object(v)?;
            keys(o, &["from", "to"])?;
            Ok(LayoutChange { from: rect_from_json(&o["from"])?, to: rect_from_json(&o["to"])? })
        })
        .collect()
}

/// Full, lossless layout JSON (project storage).
pub fn export_layout(state: &LayoutState) -> Result<Value> {
    validate_layout(state, state.canvas)?;
    let pieces: Vec<Value> = state
        .pieces
        .iter()
        .map(|p| json!({ "id": p.id, "source": rect_to_json(p.source), "destination": rect_to_json(p.destination) }))
        .collect();
    let groups: Vec<Value> = state
        .groups
        .iter()
        .map(|g| {
            json!({
                "id": g.id,
                "label": g.label,
                "origin": g.origin.as_str(),
                "originalRectangle": g.original_bounds.filter(|b| !b.is_null()).map(rect_to_json),
                "pieceIds": g.pieces,
            })
        })
        .collect();
    let mut result = json!({
        "coordinateSpace": "image-pixels",
        "background": "transparent",
        "width": state.canvas.w,
        "height": state.canvas.h,
        "pieces": pieces,
        "groups": groups,
    });
    if let Some(movements) = &state.movements {
        result["movements"] = Value::Array(
            movements
                .iter()
                .map(|m| {
                    json!({ "groupId": m.group_id, "source": rect_to_json(m.source), "destination": rect_to_json(m.destination) })
                })
                .collect(),
        );
    }
    Ok(result)
}

/// Parses and validates full layout JSON for an image of size `original`.
pub fn import_layout(value: &Value, original: Size) -> Result<LayoutState> {
    let json = object(value)?;
    let mut fields = vec!["coordinateSpace", "background", "width", "height", "pieces", "groups"];
    if json.contains_key("movements") {
        fields.push("movements");
    }
    keys(json, &fields)?;
    let (Some(pieces), Some(groups)) = (json["pieces"].as_array(), json["groups"].as_array()) else {
        return Err(LayoutError("Invalid layout coordinate convention".into()));
    };
    require(
        json["coordinateSpace"] == "image-pixels"
            && json["background"] == "transparent"
            && json["width"].as_f64() == Some(original.w as f64)
            && json["height"].as_f64() == Some(original.h as f64),
        "Invalid layout coordinate convention",
    )?;
    require(
        pieces.len() <= MAX_LAYOUT_PIECES && groups.len() <= MAX_LAYOUT_GROUPS,
        "Layout counts exceed the limits",
    )?;
    let mut state = LayoutState { canvas: original, pieces: Vec::new(), groups: Vec::new(), movements: None };
    for value in pieces {
        let o = object(value)?;
        keys(o, &["id", "source", "destination"])?;
        let id = o["id"].as_str().ok_or_else(|| LayoutError("Invalid layout id".into()))?;
        state.pieces.push(LayoutPiece {
            id: id.to_owned(),
            source: rect_from_json(&o["source"])?,
            destination: rect_from_json(&o["destination"])?,
        });
    }
    for value in groups {
        let o = object(value)?;
        keys(o, &["id", "label", "origin", "originalRectangle", "pieceIds"])?;
        let (Some(id), Some(label), Some(origin), Some(ids)) =
            (o["id"].as_str(), o["label"].as_str(), o["origin"].as_str(), o["pieceIds"].as_array())
        else {
            return Err(LayoutError("Invalid layout region fields".into()));
        };
        require(ids.len() <= MAX_LAYOUT_PIECES, "Invalid layout region fields")?;
        let origin = GroupOrigin::parse(origin).ok_or_else(|| LayoutError("Invalid layout region".into()))?;
        let original_bounds =
            if o["originalRectangle"].is_null() { None } else { Some(rect_from_json(&o["originalRectangle"])?) };
        let pieces = ids
            .iter()
            .map(|v| v.as_str().map(str::to_owned).ok_or_else(|| LayoutError("Invalid layout reference".into())))
            .collect::<Result<Vec<_>>>()?;
        state.groups.push(LayoutGroup { id: id.to_owned(), label: label.to_owned(), origin, original_bounds, pieces });
    }
    if json.contains_key("movements") {
        let movements = json["movements"]
            .as_array()
            .filter(|a| a.len() <= MAX_LAYOUT_MOVEMENTS)
            .ok_or_else(|| LayoutError("Invalid layout movement count or format".into()))?;
        let mut parsed = Vec::with_capacity(movements.len());
        for value in movements {
            let o = object(value)?;
            keys(o, &["groupId", "source", "destination"])?;
            let group_id = o["groupId"].as_str().ok_or_else(|| LayoutError("Invalid layout movement region".into()))?;
            parsed.push(LayoutMovement {
                group_id: group_id.to_owned(),
                source: rect_from_json(&o["source"])?,
                destination: rect_from_json(&o["destination"])?,
            });
        }
        state.movements = Some(parsed);
    }
    validate_layout(&state, original)?;
    Ok(state)
}
