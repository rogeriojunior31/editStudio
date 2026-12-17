//! Animated pages: sprite sheets and GIFs.
//!
//! An animated page is still one image (the sheet, or a GIF's frames laid out
//! in a grid), so notes, moves and selection work on it unchanged. The
//! animation only says where each frame is and how long it shows; the review
//! app plays it, and feedback tells which frame each note is on.

use crate::geometry::{Point, Rect};
use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};

/// Most frames an animation keeps (all clips together).
pub const MAX_FRAMES: usize = 4096;
/// Most clips an animation keeps.
pub const MAX_CLIPS: usize = 256;

/// One animation on the page: frames in play order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub name: String,
    pub frames: Vec<Rect>,
    /// How long each frame shows, in milliseconds (one per frame).
    pub delays_ms: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Animation {
    pub clips: Vec<Clip>,
}

/// Where a note sits in an animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRef {
    pub clip: usize,
    pub frame: usize,
}

impl Animation {
    /// Checks frames lie on the page and every frame has a delay.
    pub fn validate(&self, page: Rect) -> Result<(), String> {
        if self.clips.is_empty() || self.clips.len() > MAX_CLIPS {
            return Err(format!("an animation has 1 to {MAX_CLIPS} clips"));
        }
        let total: usize = self.clips.iter().map(|c| c.frames.len()).sum();
        if total > MAX_FRAMES {
            return Err(format!("at most {MAX_FRAMES} frames"));
        }
        for clip in &self.clips {
            if clip.frames.is_empty() || clip.frames.len() != clip.delays_ms.len() {
                return Err(format!("clip {:?} needs frames, each with a delay", clip.name));
            }
            if clip.name.chars().count() > 120 {
                return Err("clip names are at most 120 characters".into());
            }
            if clip.frames.iter().any(|f| f.is_empty() || f.intersect(&page) != *f) {
                return Err(format!("clip {:?} has a frame outside the page", clip.name));
            }
            if clip.delays_ms.iter().any(|d| !(10..=60_000).contains(d)) {
                return Err(format!("clip {:?}: frame delays are 10 to 60000 ms", clip.name));
            }
        }
        Ok(())
    }

    /// The frame an area is on: the one holding all of it, else the one under its centre.
    pub fn frame_of(&self, area: Rect) -> Option<FrameRef> {
        let centre = Point::new(area.x + area.w / 2, area.y + area.h / 2);
        let mut under_centre = None;
        for (c, clip) in self.clips.iter().enumerate() {
            for (f, frame) in clip.frames.iter().enumerate() {
                if frame.intersect(&area) == area {
                    return Some(FrameRef { clip: c, frame: f });
                }
                if under_centre.is_none() && frame.contains(centre) {
                    under_centre = Some(FrameRef { clip: c, frame: f });
                }
            }
        }
        under_centre
    }
}

fn delay(fps: u32) -> u32 {
    (1000 / fps.clamp(1, 60)).max(10)
}

/// Whether a cell holds no sprite of its own: nothing but the sheet's
/// background, or only a thin strip along one edge that continues into the
/// next cell (a wing tip or a foot that spills over from the neighbour).
fn blank(image: &RgbaImage, cell: Rect, background: Rgba<u8>) -> bool {
    let (w, h) = (image.width() as i32, image.height() as i32);
    let ink = |x: i32, y: i32| {
        if x < 0 || y < 0 || x >= w || y >= h {
            return false;
        }
        let a = image.get_pixel(x as u32, y as u32);
        a[3] >= 8 && (0..4).any(|i| (a[i] as i32 - background[i] as i32).abs() > 6)
    };
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for y in cell.y..cell.bottom() {
        for x in cell.x..cell.right() {
            if ink(x, y) {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
        }
    }
    if x1 < x0 {
        return true;
    }
    // Thin: at most 15% of the cell across. Spilled: the neighbour has ink
    // right across that edge, next to the strip.
    let thin = |extent: i32, size: i32| extent * 100 <= size * 15;
    let spills_x = |x: i32| (y0..=y1).any(|y| ink(x, y));
    let spills_y = |y: i32| (x0..=x1).any(|x| ink(x, y));
    let (across_x, across_y) = (x1 - x0 + 1, y1 - y0 + 1);
    (x0 == cell.x && thin(across_x, cell.w) && spills_x(cell.x - 1))
        || (x1 == cell.right() - 1 && thin(across_x, cell.w) && spills_x(cell.right()))
        || (y0 == cell.y && thin(across_y, cell.h) && spills_y(cell.y - 1))
        || (y1 == cell.bottom() - 1 && thin(across_y, cell.h) && spills_y(cell.bottom()))
}

/// A sprite sheet cut into `cell`-sized frames: each row is a clip, and blank
/// cells (the sheet's background) are left out. Clips are named after `names`
/// in order, else "row 1", "row 2"... `None` when no cell has anything in it.
pub fn from_grid(image: &RgbaImage, cell: (u32, u32), fps: u32, names: &[String]) -> Option<Animation> {
    let (cw, ch) = (cell.0.max(1) as i32, cell.1.max(1) as i32);
    let (w, h) = (image.width() as i32, image.height() as i32);
    let background = *image.get_pixel(0, 0);
    let mut clips = Vec::new();
    for row in 0..h / ch {
        let frames: Vec<Rect> = (0..w / cw)
            .map(|col| Rect::new(col * cw, row * ch, cw, ch))
            .filter(|r| !blank(image, *r, background))
            .collect();
        if frames.is_empty() {
            continue;
        }
        let name = names.get(clips.len()).cloned().unwrap_or_else(|| format!("row {}", row + 1));
        clips.push(Clip { name, delays_ms: vec![delay(fps); frames.len()], frames });
    }
    (!clips.is_empty()).then_some(Animation { clips })
}

/// A GIF's frames laid out left to right, top to bottom, in a sheet about as
/// wide as it is tall; one clip with the GIF's own timing.
pub fn from_gif(bytes: &[u8], name: &str) -> Result<(RgbaImage, Animation), String> {
    use image::AnimationDecoder;
    let decoder = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut frames = Vec::new();
    for frame in decoder.into_frames() {
        let frame = frame.map_err(|e| e.to_string())?;
        let (num, den) = frame.delay().numer_denom_ms();
        let ms = num.checked_div(den).unwrap_or(100);
        // Browsers show 0-10 ms frames at 100 ms; so do we.
        frames.push((frame.into_buffer(), if ms <= 10 { 100 } else { ms.min(60_000) }));
        if frames.len() > MAX_FRAMES {
            return Err(format!("more than {MAX_FRAMES} frames"));
        }
    }
    let Some((first, _)) = frames.first() else { return Err("the GIF has no frames".into()) };
    let (fw, fh) = first.dimensions();
    let columns = (frames.len() as f64).sqrt().ceil() as u32;
    let rows = (frames.len() as u32).div_ceil(columns);
    if fw as i64 * columns as i64 * fh as i64 * rows as i64 > crate::MAX_PIXELS {
        return Err("the GIF's frames do not fit in 32 million pixels".into());
    }
    let mut sheet = RgbaImage::new(fw * columns, fh * rows);
    let mut rects = Vec::with_capacity(frames.len());
    let mut delays = Vec::with_capacity(frames.len());
    for (i, (frame, ms)) in frames.iter().enumerate() {
        let (x, y) = ((i as u32 % columns) * fw, (i as u32 / columns) * fh);
        image::imageops::replace(&mut sheet, frame, x as i64, y as i64);
        rects.push(Rect::new(x as i32, y as i32, fw as i32, fh as i32));
        delays.push(*ms);
    }
    Ok((sheet, Animation { clips: vec![Clip { name: name.to_owned(), frames: rects, delays_ms: delays }] }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grid_skips_empty_cells_and_names_rows() {
        // 4x2 cells of 10x10 on black; row 1 has 3 sprites, row 2 has 1.
        let mut sheet = RgbaImage::from_pixel(40, 20, Rgba([0, 0, 0, 255]));
        for (x, y) in [(2, 2), (12, 3), (24, 2), (5, 14)] {
            sheet.put_pixel(x, y, Rgba([200, 50, 50, 255]));
        }
        let a = from_grid(&sheet, (10, 10), 10, &["idle".into()]).unwrap();
        assert_eq!(a.clips.len(), 2);
        assert_eq!((a.clips[0].name.as_str(), a.clips[0].frames.len()), ("idle", 3));
        assert_eq!((a.clips[1].name.as_str(), a.clips[1].frames[0]), ("row 2", Rect::new(0, 10, 10, 10)));
        assert_eq!(a.clips[0].delays_ms, vec![100; 3]);
        assert!(a.validate(Rect::new(0, 0, 40, 20)).is_ok());
        assert_eq!(a.frame_of(Rect::new(12, 2, 3, 3)), Some(FrameRef { clip: 0, frame: 1 }));
        // Across two frames: the one under its centre.
        assert_eq!(a.frame_of(Rect::new(8, 2, 6, 3)), Some(FrameRef { clip: 0, frame: 1 }));
        assert_eq!(a.frame_of(Rect::new(35, 15, 2, 2)), None);
    }

    #[test]
    fn a_wing_spilling_into_the_next_cell_is_not_a_frame() {
        // Two 40x40 cells; the first sprite's wing crosses 3 px into the second.
        let mut sheet = RgbaImage::from_pixel(80, 40, Rgba([0, 0, 0, 255]));
        for x in 10..43 {
            sheet.put_pixel(x, 20, Rgba([200, 200, 200, 255]));
        }
        assert_eq!(from_grid(&sheet, (40, 40), 8, &[]).unwrap().clips[0].frames.len(), 1);
        // A thin sprite of its own at the edge, with nothing across it, stays.
        let mut lone = RgbaImage::from_pixel(80, 40, Rgba([0, 0, 0, 255]));
        lone.put_pixel(40, 5, Rgba([200, 200, 200, 255]));
        lone.put_pixel(5, 5, Rgba([200, 200, 200, 255]));
        assert_eq!(from_grid(&lone, (40, 40), 8, &[]).unwrap().clips[0].frames.len(), 2);
    }

    #[test]
    fn a_gif_becomes_a_sheet_with_its_timing() {
        use image::codecs::gif::{GifEncoder, Repeat};
        use image::{Delay, Frame};
        let mut bytes = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut bytes);
            encoder.set_repeat(Repeat::Infinite).unwrap();
            for shade in [40u8, 120, 200] {
                let img = RgbaImage::from_pixel(8, 6, Rgba([shade, shade, shade, 255]));
                encoder.encode_frame(Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(80, 1))).unwrap();
            }
        }
        let (sheet, a) = from_gif(&bytes, "walk").unwrap();
        assert_eq!(sheet.dimensions(), (16, 12));
        assert_eq!(a.clips[0].frames, vec![Rect::new(0, 0, 8, 6), Rect::new(8, 0, 8, 6), Rect::new(0, 6, 8, 6)]);
        assert_eq!(a.clips[0].delays_ms, vec![80; 3]);
        assert!(sheet.get_pixel(9, 1)[0] > 100);
    }
}
