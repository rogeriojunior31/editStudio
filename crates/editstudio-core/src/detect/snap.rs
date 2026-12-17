//! "Smart box": a loose box drawn around something shrinks to that thing.
//!
//! Colors seen on the box's edge are taken as background; what differs from all
//! of them is content. Works on textured art (games, photos) where region
//! detection merges everything, and on UI alike.

use crate::geometry::Rect;
use image::RgbaImage;

/// How far (max channel difference) a color must be from every edge color to count as content.
const THRESHOLD: i32 = 40;
/// Background grid: colors bucketed by 3 bits less per channel (cells of 8).
const CELL: i32 = 8;
const CELLS: usize = 32;
const PADDING: i32 = 2;
const MIN_CONTENT: usize = 12;

/// The content inside `rect`, tightened, or `None` when nothing stands out from its edge.
pub fn snap_to_content(image: &RgbaImage, rect: Rect) -> Option<Rect> {
    let r = rect.intersect(&Rect::new(0, 0, image.width() as i32, image.height() as i32));
    if r.w < 6 || r.h < 6 {
        return None;
    }
    let px = |x: i32, y: i32| {
        let p = image.get_pixel(x as u32, y as u32).0;
        [p[0] as i32, p[1] as i32, p[2] as i32]
    };

    // Mark every color cell near an edge color as background.
    let mut background = vec![false; CELLS * CELLS * CELLS];
    let mut edge_cells = vec![false; CELLS * CELLS * CELLS];
    let cell = |c: [i32; 3]| ((c[0] / CELL) as usize * CELLS + (c[1] / CELL) as usize) * CELLS + (c[2] / CELL) as usize;
    let mut edge = |x: i32, y: i32| edge_cells[cell(px(x, y))] = true;
    for x in r.x..r.right() {
        edge(x, r.y);
        edge(x, r.bottom() - 1);
    }
    for y in r.y..r.bottom() {
        edge(r.x, y);
        edge(r.right() - 1, y);
    }
    let reach = (THRESHOLD + CELL - 1) / CELL;
    for (i, _) in edge_cells.iter().enumerate().filter(|(_, e)| **e) {
        let (cr, cg, cb) = ((i / (CELLS * CELLS)) as i32, ((i / CELLS) % CELLS) as i32, (i % CELLS) as i32);
        for a in (cr - reach).max(0)..=(cr + reach).min(CELLS as i32 - 1) {
            for b in (cg - reach).max(0)..=(cg + reach).min(CELLS as i32 - 1) {
                for c in (cb - reach).max(0)..=(cb + reach).min(CELLS as i32 - 1) {
                    background[(a as usize * CELLS + b as usize) * CELLS + c as usize] = true;
                }
            }
        }
    }

    let (w, h) = (r.w as usize, r.h as usize);
    let content: Vec<bool> = (0..w * h).map(|i| !background[cell(px(r.x + (i % w) as i32, r.y + (i / w) as i32))]).collect();
    // Ignore specks: a content pixel needs two content neighbours.
    let at = |x: usize, y: usize| content[y * w + x];
    let (mut left, mut top, mut right, mut bottom, mut count) = (usize::MAX, usize::MAX, 0, 0, 0);
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            if at(x, y) && (at(x - 1, y) as u8 + at(x + 1, y) as u8 + at(x, y - 1) as u8 + at(x, y + 1) as u8) >= 2 {
                left = left.min(x);
                right = right.max(x);
                top = top.min(y);
                bottom = bottom.max(y);
                count += 1;
            }
        }
    }
    if count < MIN_CONTENT {
        return None;
    }
    let found = Rect::new(
        r.x + left as i32 - PADDING,
        r.y + top as i32 - PADDING,
        (right - left) as i32 + 1 + 2 * PADDING,
        (bottom - top) as i32 + 1 + 2 * PADDING,
    );
    Some(found.intersect(&r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    /// A mossy, two-tone textured floor with a sprite on it.
    fn floor_with_sprite() -> RgbaImage {
        RgbaImage::from_fn(200, 120, |x, y| {
            if (80..104).contains(&x) && (40..70).contains(&y) {
                Rgba([200, 60, 50, 255])
            } else if (x / 3 + y / 2) % 2 == 0 {
                Rgba([90, 96, 88, 255])
            } else {
                Rgba([70, 110, 60, 255])
            }
        })
    }

    #[test]
    fn a_loose_box_shrinks_to_the_sprite_on_a_textured_floor() {
        let found = snap_to_content(&floor_with_sprite(), Rect::new(50, 20, 90, 80)).unwrap();
        assert_eq!(found, Rect::new(78, 38, 28, 34));
    }

    #[test]
    fn a_box_over_plain_floor_finds_nothing() {
        assert_eq!(snap_to_content(&floor_with_sprite(), Rect::new(120, 10, 60, 40)), None);
    }
}
