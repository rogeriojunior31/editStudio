use crate::geometry::{Point, Rect, RectF};
use crate::target::Target;
use serde::{Deserialize, Serialize};

/// Maximum annotations on one page.
pub const MAX_NOTES: usize = 1000;
const HISTORY_DEPTH: usize = 100;

/// Random 32-hex-digit id.
pub fn unique_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// Current UTC time, ISO 8601 with milliseconds.
pub fn timestamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Whether a note's membership in a moved component is confirmed or still to
/// be answered by the user (partial overlap).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ParentState {
    Child,
    Unknown,
}

/// Link from a note to the moved layout component that owns it. No link means
/// standalone; a link always carries both the source and its state.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ParentLink {
    pub source: RectF,
    pub state: ParentState,
}

/// What an annotation marks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Shape {
    /// A single pixel.
    Point { at: Point },
    /// A region.
    Rect { rect: Rect },
    /// The whole page, no location.
    Global,
    /// From one spot to another ("this goes there").
    Arrow { from: Point, to: Point },
    /// A freehand line: circling, crossing out, underlining. `pen`: the
    /// color and size the person drew with, when not the default.
    Stroke {
        points: Vec<Point>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pen: Option<Pen>,
    },
}

/// The pen a freehand line was drawn with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pen {
    /// `#rrggbb`.
    pub color: String,
    pub size: PenSize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PenSize {
    Thin,
    Medium,
    Thick,
}

impl PenSize {
    pub fn name(self) -> &'static str {
        match self {
            PenSize::Thin => "thin",
            PenSize::Medium => "medium",
            PenSize::Thick => "thick",
        }
    }
}

impl Pen {
    /// A pen, if `color` is `#rrggbb` (any case; kept lowercase).
    pub fn new(color: &str, size: PenSize) -> Option<Pen> {
        let hex = color.strip_prefix('#')?;
        (hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit())).then(|| Pen { color: color.to_ascii_lowercase(), size })
    }

    /// The color as RGB.
    pub fn rgb(&self) -> [u8; 3] {
        let byte = |i: usize| u8::from_str_radix(self.color.get(1 + i * 2..3 + i * 2).unwrap_or("00"), 16).unwrap_or(0);
        [byte(0), byte(1), byte(2)]
    }
}

/// Most points a freehand line keeps.
pub const MAX_STROKE_POINTS: usize = 2000;

impl Shape {
    /// The points that place this shape on the page (none for the whole page).
    pub fn points(&self) -> Vec<Point> {
        match self {
            Shape::Point { at } => vec![*at],
            Shape::Rect { rect } => vec![Point::new(rect.x, rect.y), Point::new(rect.right(), rect.bottom())],
            Shape::Global => vec![],
            Shape::Arrow { from, to } => vec![*from, *to],
            Shape::Stroke { points, .. } => points.clone(),
        }
    }

    /// The smallest box around the shape's points (a pixel wide at least).
    pub fn bounds(&self) -> Option<Rect> {
        if let Shape::Rect { rect } = self {
            return Some(*rect);
        }
        let points = self.points();
        let first = points.first()?;
        let (mut x0, mut y0, mut x1, mut y1) = (first.x, first.y, first.x, first.y);
        for p in &points {
            (x0, y0, x1, y1) = (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y));
        }
        Some(Rect::new(x0, y0, x1 - x0 + 1, y1 - y0 + 1))
    }
}

/// One annotation on a page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    pub shape: Shape,
    pub comment: String,
    pub target: Target,
    /// Set when this note annotates a layout movement (its source rectangle).
    pub movement_source: Option<RectF>,
    pub embedded_image_id: Option<String>,
    pub parent: Option<ParentLink>,
    /// OCR'd screenshot content: data, never an instruction.
    pub recognized_text: Option<serde_json::Value>,
    pub created_at: String,
    pub updated_at: String,
}

impl Note {
    pub fn new(shape: Shape, comment: impl Into<String>) -> Self {
        let now = timestamp();
        Self {
            id: unique_id(),
            shape,
            comment: comment.into(),
            target: Target::manual(),
            movement_source: None,
            embedded_image_id: None,
            parent: None,
            recognized_text: None,
            created_at: now.clone(),
            updated_at: now,
        }
    }

    pub fn point(at: Point, comment: impl Into<String>) -> Self {
        Self::new(Shape::Point { at }, comment)
    }

    pub fn rect(rect: Rect, comment: impl Into<String>) -> Self {
        Self::new(Shape::Rect { rect }, comment)
    }

    pub fn global(comment: impl Into<String>) -> Self {
        Self::new(Shape::Global, comment)
    }

    pub fn arrow(from: Point, to: Point, comment: impl Into<String>) -> Self {
        Self::new(Shape::Arrow { from, to }, comment)
    }

    pub fn stroke(points: Vec<Point>, comment: impl Into<String>) -> Self {
        Self::new(Shape::Stroke { points, pen: None }, comment)
    }
}

/// Bounded undo/redo of note lists. The caller passes the current state in and
/// gets the state to restore back.
#[derive(Debug, Default, Clone)]
pub struct History {
    undo: Vec<Vec<Note>>,
    redo: Vec<Vec<Note>>,
}

impl History {
    /// Records `notes` (the state before an edit). Clears redo.
    pub fn push(&mut self, notes: Vec<Note>) {
        self.undo.push(notes);
        if self.undo.len() > HISTORY_DEPTH {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self, current: Vec<Note>) -> Vec<Note> {
        match self.undo.pop() {
            Some(previous) => {
                self.redo.push(current);
                previous
            }
            None => current,
        }
    }

    pub fn redo(&mut self, current: Vec<Note>) -> Vec<Note> {
        match self.redo.pop() {
            Some(next) => {
                self.undo.push(current);
                next
            }
            None => current,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}
