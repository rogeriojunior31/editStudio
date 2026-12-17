//! Smart select: the object under a point, on any kind of image (sites, apps,
//! pixel art, photos), with MobileSAM running locally.
//!
//! The model is fetched once on first use from a pinned revision and checked
//! against known hashes; it never leaves the machine afterwards. A page is
//! encoded once (a few hundred ms); each point is then answered in tens of ms.

mod detail;
mod model;

pub use detail::PageIndex;
pub use model::{ensure_model, model_dir, Progress, MODEL_BYTES};

use editstudio_core::geometry::{Point, Rect};
use image::RgbaImage;
use ndarray::{Array1, Array2, Array3, Array4, ArrayD};
use ort::{session::Session, value::Tensor};
use std::path::Path;

const INPUT_EDGE: f32 = 1024.0;
/// Masks covering more than this share of the page are the page itself.
const MAX_AREA_FRACTION: f64 = 0.6;
const MIN_SIDE: i32 = 4;
const SAME_IOU: f64 = 0.9;

#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<ort::Error> for Error {
    fn from(e: ort::Error) -> Self {
        Error(e.to_string())
    }
}

/// What is under a point.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Objects {
    /// Smallest first.
    pub rects: Vec<Rect>,
    /// Index in `rects` of the one the model rates most likely.
    pub best: usize,
}

/// A page prepared for smart select.
pub struct Encoded {
    embedding: ArrayD<f32>,
    width: u32,
    height: u32,
    /// Size the model saw the page at (longest side 1024); masks are decoded at this size.
    input: (u32, u32),
}

pub struct Segmenter {
    encoder: Session,
    decoder: Session,
}

impl Segmenter {
    /// Loads the model from `dir` (see [`ensure_model`]).
    pub fn load(dir: &Path) -> Result<Self, Error> {
        let (encoder, decoder) = model::paths(dir);
        Ok(Segmenter {
            encoder: Session::builder()?.commit_from_file(encoder)?,
            decoder: Session::builder()?.commit_from_file(decoder)?,
        })
    }

    fn scale(width: u32, height: u32) -> f32 {
        INPUT_EDGE / width.max(height) as f32
    }

    /// Prepares a page; done once per page look.
    pub fn encode(&mut self, image: &RgbaImage) -> Result<Encoded, Error> {
        let (w, h) = (image.width(), image.height());
        let scale = Self::scale(w, h);
        let (rw, rh) = (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1));
        let small = image::imageops::resize(image, rw, rh, image::imageops::FilterType::Triangle);
        let input = Array3::from_shape_fn((rh as usize, rw as usize, 3), |(y, x, c)| small.get_pixel(x as u32, y as u32).0[c] as f32);
        let out = self.encoder.run(ort::inputs!["input_image" => Tensor::from_array(input)?])?;
        let embedding = out["image_embeddings"].try_extract_array::<f32>()?.to_owned();
        Ok(Encoded { embedding, width: w, height: h, input: (rw, rh) })
    }

    /// Runs the decoder on prompt points given in page pixels; returns each
    /// mask's bounds in page pixels with the model's score for it. Masks are
    /// decoded at the size the model saw (≤1024 px), which keeps large pages fast.
    fn decode(&mut self, page: &Encoded, points: &[(f32, f32, f32)]) -> Result<Vec<(Rect, f32)>, Error> {
        let scale = Self::scale(page.width, page.height);
        let (iw, ih) = page.input;
        let coords: Vec<f32> = points.iter().flat_map(|&(x, y, _)| [x * scale, y * scale]).collect();
        let labels: Vec<f32> = points.iter().map(|&(_, _, l)| l).collect();
        let n = points.len();
        let out = self.decoder.run(ort::inputs![
            "image_embeddings" => Tensor::from_array(page.embedding.clone())?,
            "point_coords" => Tensor::from_array(Array3::from_shape_vec((1, n, 2), coords).expect("points"))?,
            "point_labels" => Tensor::from_array(Array2::from_shape_vec((1, n), labels).expect("labels"))?,
            "mask_input" => Tensor::from_array(Array4::<f32>::zeros((1, 1, 256, 256)))?,
            "has_mask_input" => Tensor::from_array(Array1::<f32>::zeros(1))?,
            "orig_im_size" => Tensor::from_array(Array1::from(vec![ih as f32, iw as f32]))?,
        ])?;
        let masks = out["masks"].try_extract_array::<f32>()?;
        let scores = out["iou_predictions"].try_extract_array::<f32>()?;
        let shape = masks.shape().to_vec();
        let mut found = Vec::new();
        for m in 0..shape[1] {
            let (mut l, mut t, mut r, mut b) = (usize::MAX, usize::MAX, 0usize, 0usize);
            for y in 0..shape[2] {
                for x in 0..shape[3] {
                    if masks[[0, m, y, x]] > 0.0 {
                        l = l.min(x);
                        r = r.max(x);
                        t = t.min(y);
                        b = b.max(y);
                    }
                }
            }
            if l == usize::MAX {
                continue;
            }
            // Back to page pixels, rounding outwards so nothing is cut.
            let x0 = ((l as f32 / scale).floor() as i32).max(0);
            let y0 = ((t as f32 / scale).floor() as i32).max(0);
            let x1 = (((r + 1) as f32 / scale).ceil() as i32).min(page.width as i32);
            let y1 = (((b + 1) as f32 / scale).ceil() as i32).min(page.height as i32);
            found.push((Rect::new(x0, y0, x1 - x0, y1 - y0), scores[[0, m]]));
        }
        Ok(found)
    }

    /// Objects under `at`, smallest first (the part pointed at, then what it
    /// belongs to), and which of them the model is most sure the person means.
    pub fn objects_at(&mut self, page: &Encoded, at: Point) -> Result<Objects, Error> {
        let (w, h) = (page.width, page.height);
        if at.x < 0 || at.y < 0 || at.x >= w as i32 || at.y >= h as i32 {
            return Ok(Objects::default());
        }
        // One positive point plus SAM's padding point (label -1).
        let masks = self.decode(page, &[(at.x as f32 + 0.5, at.y as f32 + 0.5, 1.0), (0.0, 0.0, -1.0)])?;
        let page_area = w as f64 * h as f64;
        let mut found: Vec<(Rect, f32)> = Vec::new();
        for (rect, score) in masks {
            let reasonable = rect.w >= MIN_SIDE && rect.h >= MIN_SIDE && (rect.area() as f64) < page_area * MAX_AREA_FRACTION;
            if !(reasonable && rect.contains(at)) {
                continue;
            }
            match found.iter_mut().find(|(f, _)| f.iou(&rect) > SAME_IOU) {
                Some(same) => same.1 = same.1.max(score),
                None => found.push((rect, score)),
            }
        }
        found.sort_by_key(|(r, _)| r.area());
        let best = (0..found.len()).max_by(|&a, &b| found[a].1.total_cmp(&found[b].1)).unwrap_or(0);
        Ok(Objects { rects: found.into_iter().map(|(r, _)| r).collect(), best })
    }

    /// The object a loosely drawn box was drawn around: the model's best mask
    /// for that box, kept inside it. `None` when it finds nothing.
    pub fn object_in(&mut self, page: &Encoded, rect: Rect) -> Result<Option<Rect>, Error> {
        let bounds = Rect::new(0, 0, page.width as i32, page.height as i32);
        let rect = rect.intersect(&bounds);
        if rect.w < 2 || rect.h < 2 {
            return Ok(None);
        }
        let masks = self.decode(page, &[(rect.x as f32, rect.y as f32, 2.0), (rect.right() as f32, rect.bottom() as f32, 3.0)])?;
        let best = masks.into_iter().max_by(|a, b| a.1.total_cmp(&b.1));
        Ok(best.map(|(r, _)| r.intersect(&rect)).filter(|r| r.w >= MIN_SIDE && r.h >= MIN_SIDE))
    }
}
