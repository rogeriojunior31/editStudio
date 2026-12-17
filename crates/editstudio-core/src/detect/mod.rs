//! Region detection ("smart select"): proposes rectangles a user is likely to
//! want to point at in a screenshot, without needing any DOM or accessibility tree.

mod snap;
mod table;

use crate::geometry::Rect;
use crate::target::Target;
use image::{imageops::FilterType, DynamicImage, RgbImage};
use serde::{Deserialize, Serialize};

pub use snap::snap_to_content;
pub use table::detect_table_blocks;

/// A region the user can pick, with what it is and how it was found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub bounds: Rect,
    pub target: Target,
}

impl Candidate {
    pub fn new(bounds: Rect, target: Target) -> Self {
        Self { bounds, target }
    }

    pub(crate) fn vision(bounds: Rect, method: impl Into<String>, label: impl Into<String>) -> Self {
        Self::new(bounds, Target::vision(method, label))
    }
}

const ANALYSIS_EDGE: u32 = 1100;
pub(crate) const MAX_AREA_FRACTION: f64 = 0.60;
const MAX_CANDIDATES: usize = 220;
const MAX_TOTAL: usize = 480;
const DUPLICATE_IOU: f64 = 0.87;

/// Regions covering most of the image are useless as targets. Measured in image
/// pixels so zoom or window size never change what is detected.
pub fn is_oversized_detection(bounds: Rect, canvas_w: u32, canvas_h: u32) -> bool {
    bounds.w as f64 * bounds.h as f64 > canvas_w as f64 * canvas_h as f64 * MAX_AREA_FRACTION
}

/// Picks `count` items spread evenly over `items` (keeps both ends).
pub(crate) fn spread<T: Clone>(items: &[T], count: usize) -> Vec<T> {
    let count = count.min(items.len());
    (0..count)
        .map(|i| if count == 1 { items[0].clone() } else { items[i * (items.len() - 1) / (count - 1)].clone() })
        .collect()
}

/// Connected components over an integer label map (4-connectivity).
fn components(map: &[i32], w: usize, h: usize, ignore_zero: bool, mut found: impl FnMut(Rect, usize)) {
    let mut seen = vec![false; w * h];
    let mut queue = vec![0usize; w * h];
    for origin in 0..map.len() {
        if seen[origin] || (ignore_zero && map[origin] == 0) {
            continue;
        }
        let value = map[origin];
        let (mut head, mut tail) = (0usize, 1usize);
        let (mut left, mut right, mut top, mut bottom) = (origin % w, origin % w, origin / w, origin / w);
        queue[0] = origin;
        seen[origin] = true;
        while head < tail {
            let i = queue[head];
            head += 1;
            let (x, y) = (i % w, i / w);
            left = left.min(x);
            right = right.max(x);
            top = top.min(y);
            bottom = bottom.max(y);
            let mut visit = |j: usize| {
                if !seen[j] && map[j] == value {
                    seen[j] = true;
                    queue[tail] = j;
                    tail += 1;
                }
            };
            if x > 0 {
                visit(i - 1);
            }
            if x + 1 < w {
                visit(i + 1);
            }
            if y > 0 {
                visit(i - w);
            }
            if y + 1 < h {
                visit(i + w);
            }
        }
        found(
            Rect::new(left as i32, top as i32, (right - left + 1) as i32, (bottom - top + 1) as i32),
            tail,
        );
    }
}

/// Size that fits inside `edge`×`edge` keeping aspect ratio.
fn fit(w: u32, h: u32, edge: u32) -> (u32, u32) {
    let rw = edge as u64 * w as u64 / h as u64;
    if rw <= edge as u64 {
        ((rw as u32).max(1), edge)
    } else {
        (edge, ((edge as u64 * h as u64 / w as u64) as u32).max(1))
    }
}

/// Detects candidate regions: flat color blocks, edge-dense content blocks and
/// ruled tables. Results are de-duplicated and ordered small to large.
pub fn detect_blocks(original: &DynamicImage) -> Vec<Candidate> {
    let (ow, oh) = (original.width(), original.height());
    if ow < 16 || oh < 16 {
        return Vec::new();
    }
    let image: RgbImage = if ow <= ANALYSIS_EDGE && oh <= ANALYSIS_EDGE {
        original.to_rgb8()
    } else {
        let (sw, sh) = fit(ow, oh, ANALYSIS_EDGE);
        original.resize_exact(sw, sh, FilterType::Triangle).to_rgb8()
    };
    let (w, h) = (image.width() as usize, image.height() as usize);
    let px = |x: usize, y: usize| image.get_pixel(x as u32, y as u32).0;

    let mut proposals: Vec<Candidate> = Vec::new();
    let mut add = |r: Rect, method: &str, label: &str| {
        let x = (r.x as f64 * ow as f64 / w as f64).floor() as i32;
        let y = (r.y as f64 * oh as f64 / h as f64).floor() as i32;
        let xx = (r.right() as f64 * ow as f64 / w as f64).ceil() as i32;
        let yy = (r.bottom() as f64 * oh as f64 / h as f64).ceil() as i32;
        let b = Rect::new(x, y, xx - x, yy - y);
        if b.w < 12 || b.h < 10 || is_oversized_detection(b, ow, oh) {
            return;
        }
        proposals.push(Candidate::vision(b, method, label));
    };

    // 1. Flat color regions, colors quantized to 4 bits per channel.
    let mut colors = vec![0i32; w * h];
    for y in 0..h {
        for x in 0..w {
            let [r, g, b] = px(x, y);
            colors[y * w + x] = (((r >> 4) as i32) << 8) | (((g >> 4) as i32) << 4) | (b >> 4) as i32;
        }
    }
    components(&colors, w, h, false, |r, count| {
        if r.w < 24 || r.h < 18 || count < 220 {
            return;
        }
        let fill = count as f64 / r.area() as f64;
        let (rx, ry, rw, rh) = (r.x as usize, r.y as usize, r.w as usize, r.h as usize);
        let color = colors[ry * w + rx];
        let (mut matches, mut border) = (0usize, 0usize);
        for x in rx..rx + rw {
            matches += (colors[ry * w + x] == color) as usize;
            matches += (colors[(ry + rh - 1) * w + x] == color) as usize;
            border += 2;
        }
        for y in ry..ry + rh {
            matches += (colors[y * w + rx] == color) as usize;
            matches += (colors[y * w + rx + rw - 1] == color) as usize;
            border += 2;
        }
        if fill > 0.7 || (fill > 0.2 && matches as f64 / border as f64 > 0.86) {
            add(r, "color-region", "Color region");
        }
    });

    // 2. Edge map, dilated horizontally (text lines merge into blocks).
    let diff = |a: [u8; 3], b: [u8; 3]| (0..3).map(|c| (a[c] as i32 - b[c] as i32).abs()).max().unwrap();
    let mut edges = vec![0i32; w * h];
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let p = px(x, y);
            if diff(p, px(x + 1, y)) > 36 || diff(p, px(x, y + 1)) > 36 {
                edges[y * w + x] = 1;
            }
        }
    }
    let stride = w + 1;
    let mut summed = vec![0i32; stride * (h + 1)];
    for y in 0..h {
        let mut row = 0;
        for x in 0..w {
            row += edges[y * w + x];
            summed[(y + 1) * stride + x + 1] = summed[y * stride + x + 1] + row;
        }
    }
    let mut dilated = vec![0i32; w * h];
    for y in 0..h {
        for x in 0..w {
            let (l, r) = (x.saturating_sub(3), (x + 4).min(w));
            let (t, b) = (y.saturating_sub(1), (y + 2).min(h));
            let sum = summed[b * stride + r] - summed[t * stride + r] - summed[b * stride + l] + summed[t * stride + l];
            dilated[y * w + x] = (sum > 0) as i32;
        }
    }
    components(&dilated, w, h, true, |r, count| {
        if r.w >= 24 && r.h >= 14 && count >= 80 {
            add(Rect::new(r.x + 2, r.y, r.w - 4, r.h), "edge-region", "Content region");
        }
    });

    // 3. De-duplicate, smallest first.
    proposals.sort_by_key(|c| c.bounds.area());
    let mut output: Vec<Candidate> = Vec::new();
    for p in proposals {
        if !output.iter().any(|c| p.bounds.iou(&c.bounds) > DUPLICATE_IOU) {
            output.push(p);
        }
    }
    if output.len() > MAX_CANDIDATES {
        // Sample the full size range instead of dropping every large region.
        output = spread(&output, MAX_CANDIDATES);
    }

    // 4. Tables take priority; other candidates fill the remaining budget.
    let mut structured = detect_table_blocks(original);
    if structured.is_empty() {
        return output;
    }
    let other: Vec<Candidate> = output
        .into_iter()
        .filter(|c| !structured.iter().any(|t| c.bounds.iou(&t.bounds) > DUPLICATE_IOU))
        .collect();
    let budget = MAX_TOTAL.saturating_sub(structured.len());
    structured.extend(spread(&other, budget));
    structured
}
