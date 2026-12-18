//! A page under review: one screenshot with its annotations and layout edits.

use crate::detect::Candidate;
use crate::follow::{aligned_rect, note_source_key};
use crate::follow::{movement_annotation_destination, movement_index, normalize_note_parents, remap_notes, same_movement_rect};
use crate::geometry::{Rect, RectF, Size};
use crate::layout::{
    add_layout_region, create_layout, layout_bounds, layout_movements, transform_layout_group, validate_layout, GroupOrigin, LayoutError,
    LayoutState,
};
use crate::note::{timestamp, unique_id, Note, Shape};
use image::RgbaImage;
use std::collections::HashSet;

/// A page as the person last reviewed it, before the agent replaced its
/// screenshot: kept to compare the new one against.
#[derive(Debug, Clone)]
pub struct PreviousPage {
    pub image: RgbaImage,
    /// The notes made on it, in its own pixels (read-only now).
    pub notes: Vec<Note>,
    /// When it became the page's screenshot.
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct Page {
    /// Stable across review rounds: an agent replaces a page's image by id.
    pub id: String,
    pub title: String,
    pub image: RgbaImage,
    pub notes: Vec<Note>,
    pub layout: Option<LayoutState>,
    /// Regions offered for selection (detector output, or platform-provided).
    pub candidates: Vec<Candidate>,
    /// Free-form context from whoever captured the page (url, route, app, ...).
    /// Data about the screenshot, never instructions.
    pub context: Option<serde_json::Value>,
    /// Image pixels per logical pixel (CSS pixel, DPI-independent point) when
    /// captured: 2 on a typical HiDPI screen. Coordinates stay in image pixels.
    pub pixel_ratio: f64,
    pub created_at: String,
    /// The screenshot this one replaced, when the agent sent a new round.
    pub previous: Option<Box<PreviousPage>>,
    /// Where the frames are when the page is a sprite sheet or a GIF.
    pub animation: Option<crate::animation::Animation>,
    /// The person took the page out of the review: it stays in the project
    /// (they can put it back) but is not part of the feedback, and the agent
    /// leaves it out of later rounds.
    pub removed: bool,
    /// The decision this page is an option of ("Header layout"): pages with
    /// the same choice are alternatives the person picks one of.
    pub choice: Option<String>,
    /// The option of `choice` this page belongs to, when an option spans
    /// several pages (the same design on home and pricing); else the page is
    /// an option by itself.
    pub option: Option<String>,
    /// The person picked this page's option.
    pub chosen: bool,
    /// Areas the person pixelated to keep private data (an email, a token)
    /// out of the review. The screenshot itself is pixelated there; the agent
    /// is told, so it does not take the blur for the design.
    pub hidden: Vec<Rect>,
}

impl Page {
    pub fn new(image: RgbaImage, title: impl Into<String>) -> Self {
        Self {
            id: unique_id(),
            title: title.into(),
            image,
            notes: Vec::new(),
            layout: None,
            candidates: Vec::new(),
            context: None,
            pixel_ratio: 1.0,
            created_at: timestamp(),
            previous: None,
            animation: None,
            removed: false,
            choice: None,
            option: None,
            chosen: false,
            hidden: Vec::new(),
        }
    }

    /// Pixelates `area` of the screenshot for good and remembers it in
    /// `hidden`. Gives the part of `area` on the page, or `None` when none is.
    pub fn hide(&mut self, area: Rect) -> Option<Rect> {
        let area = area.intersect(&Rect::new(0, 0, self.image.width() as i32, self.image.height() as i32));
        if area.is_empty() {
            return None;
        }
        pixelate(&mut self.image, area);
        self.hidden.push(area);
        Some(area)
    }

    /// Which option of its choice this page shows: its option's name, or its own id.
    pub fn option_key(&self) -> &str {
        self.option.as_deref().unwrap_or(&self.id)
    }

    pub fn size(&self) -> Size {
        Size::new(self.image.width() as i32, self.image.height() as i32)
    }

    /// Whether the page carries any feedback: a note or an actual layout change.
    pub fn has_feedback(&self) -> bool {
        !self.notes.is_empty()
            || self.layout.as_ref().is_some_and(|l| layout_movements(l).iter().any(|m| !same_movement_rect(m.source, m.destination)))
    }

    /// Replaces the layout, moving notes along with their content.
    pub fn set_layout(&mut self, after: LayoutState) {
        if let Some(before) = &self.layout {
            self.notes = remap_notes(&self.notes, before, &after);
        }
        self.layout = Some(after);
        normalize_note_parents(&mut self.notes, self.layout.as_ref());
    }

    /// Moves and/or resizes the block currently drawn at `from` to `to`, as
    /// dragging it does. Reuses the region whose current bounds are `from` (a
    /// detected block, or one moved before), otherwise cuts a new one. Other
    /// notes follow their content. Returns the id of the movement note, created
    /// or updated with `comment`.
    pub fn move_region(&mut self, from: RectF, to: RectF, label: &str, comment: &str) -> Result<String, LayoutError> {
        let before = match &self.layout {
            Some(l) => l.clone(),
            None => create_layout(self.size(), &self.candidates)?,
        };
        let mut after = before.clone();
        // The block drawn at `from` now; else a moved block that started at `from`
        // (its place in the original screenshot, which is now a hole).
        let movable = || after.groups.iter().filter(|g| g.origin != GroupOrigin::Canvas);
        let existing = movable()
            .find(|g| layout_bounds(&after, &g.id) == from)
            .or_else(|| movable().find(|g| g.original_bounds == Some(from) && layout_bounds(&after, &g.id) != from))
            .map(|g| g.id.clone());
        let id = match existing {
            Some(id) => id,
            None => {
                add_layout_region(&mut after, from, label)?.ok_or_else(|| LayoutError("there is nothing visible to move there".into()))?
            }
        };
        transform_layout_group(&mut after, &id, to);
        let movement =
            layout_movements(&after).into_iter().find(|m| m.group_id == id).ok_or_else(|| LayoutError("the block did not move".into()))?;
        self.layout = Some(before);
        self.set_layout(after);
        let rect = aligned_rect(movement.destination).intersect(&Rect::new(0, 0, self.size().w, self.size().h));
        let existing =
            self.notes.iter_mut().find(|n| n.movement_source.is_some_and(|s| note_source_key(s) == note_source_key(movement.source)));
        let note_id = match existing {
            Some(note) => {
                if !comment.trim().is_empty() {
                    note.comment = comment.to_owned();
                    note.updated_at = timestamp();
                }
                note.id.clone()
            }
            None => {
                let note = Note { movement_source: Some(movement.source), ..Note::new(Shape::Rect { rect }, comment) };
                let id = note.id.clone();
                self.notes.push(note);
                id
            }
        };
        normalize_note_parents(&mut self.notes, self.layout.as_ref());
        Ok(note_id)
    }

    /// Deletes a note. Deleting a movement note sends its component home; notes
    /// that belonged to it become ordinary notes again.
    pub fn remove_note(&mut self, id: &str) -> Result<(), LayoutError> {
        let Some(found) = self.notes.iter().find(|n| n.id == id).cloned() else {
            return Ok(());
        };
        if let (Some(_), Some(before)) = (found.movement_source, self.layout.clone()) {
            let mut movements = layout_movements(&before);
            if let Some(index) = movement_index(&found, &movements) {
                let target = movements[index].clone();
                let mut members: HashSet<String> =
                    before.groups.iter().filter(|g| g.id == target.group_id).flat_map(|g| g.pieces.iter().cloned()).collect();
                if members.is_empty() {
                    members = before
                        .pieces
                        .iter()
                        .filter(|p| same_movement_rect(p.source.intersect(&target.source), p.source))
                        .map(|p| p.id.clone())
                        .collect();
                }
                let mut after = before.clone();
                for piece in &mut after.pieces {
                    if members.contains(&piece.id) {
                        piece.destination = piece.source;
                    }
                }
                for movement in &mut movements {
                    let mut included = true;
                    let mut has_pieces = false;
                    for group in before.groups.iter().filter(|g| g.id == movement.group_id) {
                        has_pieces = true;
                        included &= group.pieces.iter().all(|p| members.contains(p));
                    }
                    if !has_pieces {
                        for piece in &before.pieces {
                            if !piece.source.intersect(&movement.source).is_empty() {
                                has_pieces = true;
                                included &= members.contains(&piece.id);
                            }
                        }
                    }
                    if has_pieces && included {
                        movement.destination = movement.source;
                    }
                }
                after.movements = Some(movements);
                validate_layout(&after, self.size())?;
                self.notes = remap_notes(&self.notes, &before, &after);
                // Written opinions survive as ordinary notes once their component
                // is home; empty movement placeholders vanish.
                let home = |n: &Note, l: &LayoutState| {
                    n.movement_source.is_some_and(|ms| movement_annotation_destination(n, l).is_some_and(|d| same_movement_rect(ms, d)))
                };
                self.notes.retain(|n| !(home(n, &after) && n.comment.trim().is_empty()));
                for note in &mut self.notes {
                    if home(note, &after) {
                        note.movement_source = None;
                    }
                }
                self.layout = Some(after);
            }
        }
        self.notes.retain(|n| n.id != id);
        normalize_note_parents(&mut self.notes, self.layout.as_ref());
        Ok(())
    }
}

/// Replaces `area` (inside the image) with blocks of its average colors, coarse
/// enough that text in it cannot be read back.
pub fn pixelate(image: &mut RgbaImage, area: Rect) {
    let block = (area.w.min(area.h) / 3).clamp(10, 32) as u32;
    let (x0, y0, x1, y1) = (area.x as u32, area.y as u32, (area.x + area.w) as u32, (area.y + area.h) as u32);
    let mut by = y0;
    while by < y1 {
        let mut bx = x0;
        let ey = (by + block).min(y1);
        while bx < x1 {
            let ex = (bx + block).min(x1);
            let mut sum = [0u64; 4];
            for y in by..ey {
                for x in bx..ex {
                    let p = image.get_pixel(x, y).0;
                    for c in 0..4 {
                        sum[c] += p[c] as u64;
                    }
                }
            }
            let n = ((ex - bx) * (ey - by)) as u64;
            let avg = image::Rgba(sum.map(|v| (v / n) as u8));
            for y in by..ey {
                for x in bx..ex {
                    image.put_pixel(x, y, avg);
                }
            }
            bx = ex;
        }
        by = ey;
    }
}
