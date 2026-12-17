//! Large pages (sprite sheets, full-page screenshots, 4K captures): the model
//! sees the whole page at 1024 px, too coarse for small things on it. A page
//! keeps that overview for big objects and encodes, on demand, a full
//! resolution tile around the pointer for the small ones.

use crate::{Encoded, Error, Objects, Segmenter};
use editstudio_core::geometry::{Point, Rect};
use image::RgbaImage;
use std::collections::HashMap;
use std::sync::Arc;

/// Pages whose longest side is above this get detail tiles.
const DETAIL_ABOVE: u32 = 1600;
/// Detail tile side and grid step, in page pixels (tiles overlap by half).
const TILE: i32 = 1024;
const STEP: i32 = 512;
/// Tiles kept per page; a long session over a huge page starts over past this.
const MAX_TILES: usize = 48;
const SAME_IOU: f64 = 0.9;

/// A page prepared for smart select.
pub struct PageIndex {
    image: Arc<RgbaImage>,
    overview: Encoded,
    tiles: HashMap<(i32, i32), Encoded>,
}

impl PageIndex {
    /// Encodes the overview (a few hundred ms).
    pub fn new(segmenter: &mut Segmenter, image: Arc<RgbaImage>) -> Result<Self, Error> {
        let overview = segmenter.encode(&image)?;
        Ok(PageIndex { image, overview, tiles: HashMap::new() })
    }

    fn needs_detail(&self) -> bool {
        self.image.width().max(self.image.height()) > DETAIL_ABOVE
    }

    fn tile(&mut self, segmenter: &mut Segmenter, tile: Rect) -> Result<&Encoded, Error> {
        if !self.tiles.contains_key(&(tile.x, tile.y)) {
            if self.tiles.len() >= MAX_TILES {
                self.tiles.clear();
            }
            let crop = image::imageops::crop_imm(&*self.image, tile.x as u32, tile.y as u32, tile.w as u32, tile.h as u32).to_image();
            let encoded = segmenter.encode(&crop)?;
            self.tiles.insert((tile.x, tile.y), encoded);
        }
        Ok(&self.tiles[&(tile.x, tile.y)])
    }

    /// The object a loose box was drawn around, at full resolution when the box
    /// fits in a detail tile.
    pub fn object_in(&mut self, segmenter: &mut Segmenter, rect: Rect) -> Result<Option<Rect>, Error> {
        if !self.needs_detail() || rect.w > TILE * 3 / 4 || rect.h > TILE * 3 / 4 {
            return segmenter.object_in(&self.overview, rect);
        }
        let tile = self.tile_for(Point::new(rect.x + rect.w / 2, rect.y + rect.h / 2));
        let encoded = self.tile(segmenter, tile)?;
        let local = Rect::new(rect.x - tile.x, rect.y - tile.y, rect.w, rect.h);
        let found = segmenter.object_in(encoded, local)?;
        Ok(found.map(|r| Rect::new(r.x + tile.x, r.y + tile.y, r.w, r.h)))
    }

    /// The tile around `at`: the one whose centre is nearest, inside the page.
    fn tile_for(&self, at: Point) -> Rect {
        let (w, h) = (self.image.width() as i32, self.image.height() as i32);
        let origin = |p: i32, size: i32| {
            let snapped = ((p - TILE / 2) as f64 / STEP as f64).round() as i32 * STEP;
            snapped.clamp(0, (size - TILE).max(0))
        };
        Rect::new(origin(at.x, w), origin(at.y, h), TILE.min(w), TILE.min(h))
    }

    /// Objects under `at`, smallest first, with the model's best guess.
    pub fn objects_at(&mut self, segmenter: &mut Segmenter, at: Point) -> Result<Objects, Error> {
        let overview = segmenter.objects_at(&self.overview, at)?;
        if !self.needs_detail() {
            return Ok(overview);
        }
        let tile = self.tile_for(at);
        let encoded = self.tile(segmenter, tile)?;
        let local = segmenter.objects_at(encoded, Point::new(at.x - tile.x, at.y - tile.y))?;

        // Objects cut by the tile's edge (where the page goes on) are not whole: leave them to the overview.
        let (w, h) = (self.image.width() as i32, self.image.height() as i32);
        let cut = |r: &Rect| {
            (r.x <= 1 && tile.x > 0)
                || (r.y <= 1 && tile.y > 0)
                || (r.right() >= tile.w - 1 && tile.right() < w)
                || (r.bottom() >= tile.h - 1 && tile.bottom() < h)
        };
        let local_best = local.rects.get(local.best).copied();
        let mut rects: Vec<Rect> = local
            .rects
            .into_iter()
            .filter(|r| !cut(r))
            .map(|r| Rect::new(r.x + tile.x, r.y + tile.y, r.w, r.h))
            .collect();
        if rects.is_empty() {
            return Ok(overview);
        }
        let largest = rects.iter().map(Rect::area).max().unwrap_or(0);
        for r in overview.rects {
            if r.area() > largest && !rects.iter().any(|o| o.iou(&r) > SAME_IOU) {
                rects.push(r);
            }
        }
        rects.sort_by_key(Rect::area);
        let best = local_best
            .filter(|b| !cut(b))
            .map(|b| Rect::new(b.x + tile.x, b.y + tile.y, b.w, b.h))
            .and_then(|b| rects.iter().position(|r| *r == b))
            .unwrap_or(0);
        Ok(Objects { rects, best })
    }
}
