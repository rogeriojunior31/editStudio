//! Pictures that help an agent read feedback: the page with every item drawn
//! and numbered as the person saw it, and a close-up per item.
//!
//! Drawn from the exported item JSON, so the pictures always match it.

use image::{Rgba, RgbaImage};
use serde_json::Value;

const REGION: Rgba<u8> = Rgba([229, 72, 77, 255]);
const MOVE: Rgba<u8> = Rgba([124, 58, 237, 255]);
const SOURCE: Rgba<u8> = Rgba([167, 139, 250, 255]);
const WHITE: Rgba<u8> = Rgba([255, 255, 255, 255]);
/// Behind transparent holes left by moved blocks.
/// Space a moved block left empty: a light checkerboard, as the review app shows it.
const HOLE: [Rgba<u8>; 2] = [Rgba([242, 242, 242, 255]), Rgba([218, 218, 218, 255])];
/// Checkerboard cell size in image pixels (the app's CSS uses the same).
const HOLE_CELL: u32 = 8;

/// 5×7 digits, one row per byte (low 5 bits, most significant bit left).
const DIGITS: [[u8; 7]; 10] = [
    [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
    [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
    [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
    [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
    [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
    [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
    [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
    [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
    [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
    [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
];

#[derive(Clone, Copy)]
struct Box {
    x: i64,
    y: i64,
    w: i64,
    h: i64,
}

/// Coordinates may be fractional (resized moves); pictures use whole pixels.
fn num(v: &Value) -> Option<i64> {
    v.as_f64().filter(|f| f.is_finite()).map(|f| f.round() as i64)
}

fn rect(v: &Value) -> Option<Box> {
    Some(Box { x: num(&v["x"])?, y: num(&v["y"])?, w: num(&v["w"])?, h: num(&v["h"])? })
}

fn point(v: &Value) -> Option<(i64, i64)> {
    Some((num(&v["x"])?, num(&v["y"])?))
}

/// A stroke's points, `[[x, y], ...]`.
fn points(v: &Value) -> Vec<(i64, i64)> {
    v.as_array().into_iter().flatten().filter_map(|p| Some((num(&p[0])?, num(&p[1])?))).collect()
}

/// Draws an arrow or a stroke item, shifted by `offset`.
fn draw_line_item(canvas: &mut Canvas, item: &Value, offset: (i64, i64)) {
    let shift = |(x, y): (i64, i64)| (x - offset.0, y - offset.1);
    match item["kind"].as_str() {
        Some("arrow") => {
            if let (Some(from), Some(to)) = (point(&item["from"]), point(&item["to"])) {
                canvas.arrow(shift(from), shift(to), REGION);
            }
        }
        Some("stroke") => {
            let line: Vec<_> = points(&item["points"]).into_iter().map(shift).collect();
            // The person's pen: its color, and its size around the usual width.
            let pen = &item["pen"];
            let color = pen["color"].as_str().and_then(|c| crate::Pen::new(c, crate::PenSize::Medium)).map_or(REGION, |p| {
                let [r, g, b] = p.rgb();
                Rgba([r, g, b, 255])
            });
            let usual = canvas.stroke;
            canvas.stroke = match pen["size"].as_str() {
                Some("thin") => (usual / 2).max(1),
                Some("thick") => usual * 2,
                _ => usual,
            };
            canvas.polyline(&line, color);
            canvas.stroke = usual;
        }
        _ => {}
    }
}

/// The page as an opaque picture: holes become light grey.
pub(crate) fn flatten(base: &RgbaImage) -> RgbaImage {
    let mut out = RgbaImage::from_fn(base.width(), base.height(), |x, y| HOLE[((x / HOLE_CELL + y / HOLE_CELL) % 2) as usize]);
    image::imageops::overlay(&mut out, base, 0, 0);
    out
}

struct Canvas<'a> {
    img: &'a mut RgbaImage,
    /// Stroke width, scaled to the picture so marks stay visible on 4K shots.
    stroke: i64,
    /// Digit pixel size.
    glyph: i64,
}

impl Canvas<'_> {
    fn new(img: &mut RgbaImage) -> Canvas<'_> {
        let short = img.width().min(img.height()) as i64;
        Canvas { stroke: (short / 300).clamp(2, 8), glyph: (short / 250).clamp(2, 8), img }
    }

    fn fill(&mut self, x: i64, y: i64, w: i64, h: i64, color: Rgba<u8>) {
        let (iw, ih) = (self.img.width() as i64, self.img.height() as i64);
        for yy in y.max(0)..(y + h).min(ih) {
            for xx in x.max(0)..(x + w).min(iw) {
                self.img.put_pixel(xx as u32, yy as u32, color);
            }
        }
    }

    /// Outline drawn just outside `b`, so the marked content stays visible.
    fn outline(&mut self, b: Box, color: Rgba<u8>, dashed: bool) {
        let s = self.stroke;
        let dash = s * 4;
        let (x0, y0, x1, y1) = (b.x - s, b.y - s, b.x + b.w, b.y + b.h);
        let mut t = 0;
        while t < b.w + 2 * s {
            if !dashed || (t / dash) % 2 == 0 {
                self.fill(x0 + t, y0, 1, s, color);
                self.fill(x0 + t, y1, 1, s, color);
            }
            t += 1;
        }
        t = 0;
        while t < b.h + 2 * s {
            if !dashed || (t / dash) % 2 == 0 {
                self.fill(x0, y0 + t, s, 1, color);
                self.fill(x1, y0 + t, s, 1, color);
            }
            t += 1;
        }
    }

    fn line(&mut self, from: (i64, i64), to: (i64, i64), color: Rgba<u8>) {
        let steps = (to.0 - from.0).abs().max((to.1 - from.1).abs()).max(1);
        let s = self.stroke;
        for i in 0..=steps {
            let x = from.0 + (to.0 - from.0) * i / steps;
            let y = from.1 + (to.1 - from.1) * i / steps;
            self.fill(x - s / 2, y - s / 2, s, s, color);
        }
    }

    /// A line ending in an arrowhead at `to`.
    fn arrow(&mut self, from: (i64, i64), to: (i64, i64), color: Rgba<u8>) {
        self.line(from, to, color);
        let (dx, dy) = ((to.0 - from.0) as f64, (to.1 - from.1) as f64);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1.0 {
            return;
        }
        let head = (self.stroke as f64 * 5.0).min(len * 0.6);
        let (ux, uy) = (dx / len, dy / len);
        for side in [-1.0, 1.0] {
            // 28 degrees off the shaft, on each side.
            let (c, s) = (28f64.to_radians().cos(), side * 28f64.to_radians().sin());
            let (bx, by) = (-(ux * c - uy * s), -(ux * s + uy * c));
            let end = (to.0 + (bx * head).round() as i64, to.1 + (by * head).round() as i64);
            self.line(to, end, color);
        }
    }

    fn polyline(&mut self, points: &[(i64, i64)], color: Rgba<u8>) {
        for pair in points.windows(2) {
            self.line(pair[0], pair[1], color);
        }
    }

    fn dot(&mut self, (x, y): (i64, i64), color: Rgba<u8>) {
        let r = self.glyph * 3;
        for dy in -r..=r {
            for dx in -r..=r {
                let d = dx * dx + dy * dy;
                if d <= r * r {
                    let c = if d <= (r - self.stroke).pow(2) && d > (r / 3).pow(2) { WHITE } else { color };
                    self.fill(x + dx, y + dy, 1, 1, c);
                }
            }
        }
    }

    /// The item number on a filled tag, kept inside the picture.
    fn badge(&mut self, n: u64, (x, y): (i64, i64), color: Rgba<u8>) {
        let digits: Vec<usize> = n.to_string().bytes().map(|b| (b - b'0') as usize).collect();
        let g = self.glyph;
        let pad = g * 2;
        let w = digits.len() as i64 * 6 * g - g + 2 * pad;
        let h = 7 * g + 2 * pad;
        let x = x.clamp(0, (self.img.width() as i64 - w).max(0));
        let y = y.clamp(0, (self.img.height() as i64 - h).max(0));
        self.fill(x, y, w, h, color);
        for (i, d) in digits.iter().enumerate() {
            let left = x + pad + i as i64 * 6 * g;
            for (row, bits) in DIGITS[*d].iter().enumerate() {
                for col in 0..5 {
                    if bits & (0b10000 >> col) != 0 {
                        self.fill(left + col * g, y + pad + row as i64 * g, g, g, WHITE);
                    }
                }
            }
        }
    }

    fn badge_height(&self) -> i64 {
        9 * self.glyph + self.stroke
    }
}

/// Draws every item (nested ones too) on a copy of `base`.
pub(crate) fn annotate(base: &RgbaImage, items: &[Value]) -> RgbaImage {
    let mut img = flatten(base);
    let mut canvas = Canvas::new(&mut img);
    // Moves first, so the marks inside them stay on top.
    let mut all = Vec::new();
    collect(items, &mut all);
    all.sort_by_key(|i| i["kind"] != "move");
    for item in all {
        let n = item["n"].as_u64().unwrap_or(0);
        match item["kind"].as_str() {
            Some("region") => {
                if let Some(b) = rect(&item["rect"]) {
                    canvas.outline(b, REGION, false);
                    let above = b.y - canvas.badge_height();
                    canvas.badge(n, (b.x - canvas.stroke, if above >= 0 { above } else { b.y }), REGION);
                }
            }
            Some("point") => {
                if let Some(p) = point(&item["at"]) {
                    canvas.dot(p, REGION);
                    let r = canvas.glyph * 3;
                    canvas.badge(n, (p.0 + r, p.1 - r - canvas.badge_height()), REGION);
                }
            }
            Some("move") => {
                if let (Some(from), Some(to)) = (rect(&item["from"]), rect(&item["to"])) {
                    canvas.outline(from, SOURCE, true);
                    canvas.line((from.x + from.w / 2, from.y + from.h / 2), (to.x + to.w / 2, to.y + to.h / 2), MOVE);
                    canvas.outline(to, MOVE, false);
                    let above = to.y - canvas.badge_height();
                    canvas.badge(n, (to.x - canvas.stroke, if above >= 0 { above } else { to.y }), MOVE);
                }
            }
            Some("arrow" | "stroke") => {
                draw_line_item(&mut canvas, item, (0, 0));
                // The number sits where the line starts.
                let start = point(&item["from"]).or_else(|| points(&item["points"]).first().copied());
                if let Some((x, y)) = start {
                    canvas.badge(n, (x - canvas.badge_height(), y - canvas.badge_height()), REGION);
                }
            }
            _ => {}
        }
    }
    img
}

fn collect<'a>(items: &'a [Value], out: &mut Vec<&'a Value>) {
    for item in items {
        out.push(item);
        if let Some(nested) = item["items"].as_array() {
            collect(nested, out);
        }
    }
}

/// A close-up of one item on `base` (already flattened): the area with a
/// margin, outlined, enlarged when small. `None` for whole-page items.
pub(crate) fn close_up(base: &RgbaImage, item: &Value) -> Option<RgbaImage> {
    let (area, color) = match item["kind"].as_str()? {
        "region" => (rect(&item["rect"])?, REGION),
        "move" => (rect(&item["to"])?, MOVE),
        "arrow" | "stroke" => (rect(&item["rect"])?, REGION),
        "point" => {
            let (x, y) = point(&item["at"])?;
            (Box { x, y, w: 0, h: 0 }, REGION)
        }
        _ => return None,
    };
    let (iw, ih) = (base.width() as i64, base.height() as i64);
    let margin = (area.w.max(area.h) / 3).max(48);
    let x0 = (area.x - margin).clamp(0, iw - 1);
    let y0 = (area.y - margin).clamp(0, ih - 1);
    let x1 = (area.x + area.w + margin).clamp(x0 + 1, iw);
    let y1 = (area.y + area.h + margin).clamp(y0 + 1, ih);
    let mut crop = image::imageops::crop_imm(base, x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32).to_image();
    {
        let mut canvas = Canvas { img: &mut crop, stroke: 2, glyph: 2 };
        let local = Box { x: area.x - x0, y: area.y - y0, w: area.w, h: area.h };
        if item["kind"] == "point" {
            canvas.dot((local.x, local.y), color);
        } else if matches!(item["kind"].as_str(), Some("arrow" | "stroke")) {
            draw_line_item(&mut canvas, item, (x0, y0));
        } else {
            canvas.outline(local, color, false);
        }
    }
    // Small areas are enlarged (pixel-exact) so details survive downscaling.
    let longest = crop.width().max(crop.height());
    let factor = (320 / longest.max(1)).clamp(1, 4);
    if factor > 1 {
        crop = image::imageops::resize(&crop, crop.width() * factor, crop.height() * factor, image::imageops::FilterType::Nearest);
    }
    Some(crop)
}

/// Adds `crop` paths to items (nested too) and returns the close-ups to write.
pub(crate) fn close_ups(base: &RgbaImage, items: &mut [Value], folder: &str, out: &mut Vec<(String, RgbaImage)>) {
    for item in items.iter_mut() {
        if let Some(image) = close_up(base, item) {
            let path = format!("{folder}/{}.png", item["n"].as_u64().unwrap_or(0));
            item["crop"] = Value::String(path.clone());
            out.push((path, image));
        }
        if let Some(nested) = item.get_mut("items").and_then(Value::as_array_mut) {
            close_ups(base, nested, folder, out);
        }
    }
}
