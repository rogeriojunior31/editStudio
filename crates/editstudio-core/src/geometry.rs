use serde::{Deserialize, Serialize};

/// Integer pixel rectangle (x, y, width, height). Empty when width or height <= 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }

    pub fn area(&self) -> i64 {
        if self.is_empty() {
            0
        } else {
            self.w as i64 * self.h as i64
        }
    }

    pub fn intersect(&self, other: &Rect) -> Rect {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let r = self.right().min(other.right());
        let b = self.bottom().min(other.bottom());
        if r <= x || b <= y {
            Rect::default()
        } else {
            Rect::new(x, y, r - x, b - y)
        }
    }

    pub fn union(&self, other: &Rect) -> Rect {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Rect::new(x, y, self.right().max(other.right()) - x, self.bottom().max(other.bottom()) - y)
    }

    /// Intersection over union.
    pub fn iou(&self, other: &Rect) -> f64 {
        let inter = self.intersect(other).area();
        inter as f64 / (self.area() + other.area() - inter).max(1) as f64
    }
}

/// Integer pixel point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub fn manhattan_to(&self, other: Point) -> i32 {
        (self.x - other.x).abs() + (self.y - other.y).abs()
    }
}

/// Canvas size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Size {
    pub w: i32,
    pub h: i32,
}

impl Size {
    pub const fn new(w: i32, h: i32) -> Self {
        Self { w, h }
    }
}

/// Floating-point rectangle, used where layout edits produce sub-pixel positions.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct RectF {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl RectF {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }
}

impl From<Rect> for RectF {
    fn from(r: Rect) -> Self {
        RectF::new(r.x as f64, r.y as f64, r.w as f64, r.h as f64)
    }
}

/// Resize handle around a rectangle, clockwise from the top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Handle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl Handle {
    pub const ALL: [Handle; 8] = [
        Handle::TopLeft,
        Handle::Top,
        Handle::TopRight,
        Handle::Right,
        Handle::BottomRight,
        Handle::Bottom,
        Handle::BottomLeft,
        Handle::Left,
    ];
}

impl Rect {
    /// Whether the pixel at `p` lies inside (right and bottom edges excluded).
    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.y >= self.y && p.x < self.right() && p.y < self.bottom()
    }

    /// Rectangle spanned by a drag from `a` to `b`, clamped to the canvas.
    pub fn from_drag(a: Point, b: Point, bounds: Size) -> Rect {
        let x1 = clamp(a.x.min(b.x), 0, bounds.w);
        let y1 = clamp(a.y.min(b.y), 0, bounds.h);
        let x2 = clamp(a.x.max(b.x), 0, bounds.w);
        let y2 = clamp(a.y.max(b.y), 0, bounds.h);
        Rect::new(x1, y1, x2 - x1, y2 - y1)
    }

    /// Positions of the 8 resize handles, in [`Handle::ALL`] order.
    pub fn handles(&self) -> [Point; 8] {
        let (x, y, xx, yy) = (self.x, self.y, self.right(), self.bottom());
        let (cx, cy) = ((x + xx) / 2, (y + yy) / 2);
        [
            Point::new(x, y),
            Point::new(cx, y),
            Point::new(xx, y),
            Point::new(xx, cy),
            Point::new(xx, yy),
            Point::new(cx, yy),
            Point::new(x, yy),
            Point::new(x, cy),
        ]
    }

    /// Moves the rectangle by `delta` (no handle) or drags one of its handles,
    /// staying inside the canvas and never collapsing below 1×1.
    pub fn moved(&self, delta: Point, bounds: Size, handle: Option<Handle>) -> Rect {
        let Some(h) = handle else {
            let dx = clamp(delta.x, -self.x, bounds.w - self.right());
            let dy = clamp(delta.y, -self.y, bounds.h - self.bottom());
            return Rect::new(self.x + dx, self.y + dy, self.w, self.h);
        };
        use Handle::*;
        let (mut x, mut y, mut xx, mut yy) = (self.x, self.y, self.right(), self.bottom());
        if matches!(h, TopLeft | BottomLeft | Left) {
            x = clamp(x + delta.x, 0, xx - 1);
        }
        if matches!(h, TopLeft | Top | TopRight) {
            y = clamp(y + delta.y, 0, yy - 1);
        }
        if matches!(h, TopRight | Right | BottomRight) {
            xx = clamp(xx + delta.x, x + 1, bounds.w);
        }
        if matches!(h, BottomRight | Bottom | BottomLeft) {
            yy = clamp(yy + delta.y, y + 1, bounds.h);
        }
        Rect::new(x, y, xx - x, yy - y)
    }
}

/// Like `Ord::clamp`, but never panics when `lo > hi` (prefers `lo`).
fn clamp(v: i32, lo: i32, hi: i32) -> i32 {
    v.min(hi).max(lo)
}
