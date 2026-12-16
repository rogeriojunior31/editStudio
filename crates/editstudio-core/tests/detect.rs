use editstudio_core::{detect_blocks, detect_table_blocks, Candidate, Rect};
use image::{DynamicImage, Rgb, RgbImage};
use std::time::Instant;

fn hex(c: u32) -> Rgb<u8> {
    Rgb([(c >> 16) as u8, (c >> 8) as u8, c as u8])
}

const WHITE: u32 = 0xffffff;

fn fill(img: &mut RgbImage, x: i32, y: i32, w: i32, h: i32, c: u32) {
    for yy in y.max(0)..(y + h).min(img.height() as i32) {
        for xx in x.max(0)..(x + w).min(img.width() as i32) {
            img.put_pixel(xx as u32, yy as u32, hex(c));
        }
    }
}

fn blank(w: u32, h: u32, c: u32) -> RgbImage {
    RgbImage::from_pixel(w, h, hex(c))
}

#[allow(clippy::too_many_arguments)]
fn grid(w: u32, h: u32, r: Rect, columns: i32, rows: i32, bg: u32, ink: u32, stroke: i32) -> RgbImage {
    let mut img = blank(w, h, bg);
    for x in 0..=columns {
        fill(&mut img, r.x + x * r.w / columns, r.y, stroke, r.h + stroke, ink);
    }
    for y in 0..=rows {
        fill(&mut img, r.x, r.y + y * r.h / rows, r.w + stroke, stroke, ink);
    }
    img
}

fn has(cs: &[Candidate], r: Rect, method: Option<&str>) -> bool {
    cs.iter().any(|c| {
        method.map_or(true, |m| c.target.method == m)
            && (c.bounds.x - r.x).abs() <= 2
            && (c.bounds.y - r.y).abs() <= 2
            && (c.bounds.w - r.w).abs() <= 3
            && (c.bounds.h - r.h).abs() <= 3
    })
}

fn count(cs: &[Candidate], method: &str) -> usize {
    cs.iter().filter(|c| c.target.method == method).count()
}

fn detect(img: RgbImage) -> Vec<Candidate> {
    detect_blocks(&DynamicImage::ImageRgb8(img))
}

#[test]
fn ignores_oversized_color_regions() {
    let mut img = blank(200, 100, WHITE);
    fill(&mut img, 20, 0, 120, 100, 0);
    assert!(has(&detect(img.clone()), Rect::new(20, 0, 120, 100), Some("color-region")));
    fill(&mut img, 140, 0, 1, 100, 0);
    for c in detect(img) {
        assert!(c.bounds.area() <= 12000, "{c:?}");
    }
}

#[test]
fn lined_tables() {
    for (bg, ink, stroke) in [(0xffffff, 0xf3f3f3, 1), (0x202126, 0x34353a, 1), (0xffffff, 0x404040, 3)] {
        let cs = detect(grid(800, 600, Rect::new(70, 60, 600, 400), 3, 4, bg, ink, stroke));
        assert!(has(&cs, Rect::new(70, 60, 600, 400), Some("table-outer")), "{bg:x}/{ink:x}");
        assert!(has(&cs, Rect::new(270, 160, 200, 100), Some("table-cell")));
        assert!(has(&cs, Rect::new(70, 160, 600, 100), Some("table-row")));
        assert!(has(&cs, Rect::new(270, 60, 200, 400), Some("table-column")));
        assert_eq!(count(&cs, "table-cell"), 12);
    }
}

#[test]
fn text_and_alternating_rows() {
    let mut img = blank(1600, 900, WHITE);
    for row in 0..8 {
        fill(&mut img, 80, 70 + row * 90, 1200, 90, if row % 2 == 1 { 0xf7f8fa } else { WHITE });
        for col in 0..6 {
            for letter in 0..8 {
                let (x, y) = (100 + col * 200 + letter * 12, 102 + row * 90);
                fill(&mut img, x, y, 2, 14, 0x404448);
                fill(&mut img, x, y, 8, 2, 0x404448);
                fill(&mut img, x, y + 7, 7, 2, 0x404448);
            }
        }
    }
    for x in 0..=6 {
        fill(&mut img, 80 + x * 200, 70, 1, 721, 0xe9ebee);
    }
    for y in 0..=8 {
        fill(&mut img, 80, 70 + y * 90, 1201, 1, 0xe9ebee);
    }
    let cs = detect(img);
    assert!(has(&cs, Rect::new(80, 70, 1200, 720), Some("table-outer")));
    assert_eq!(count(&cs, "table-cell"), 48);
}

#[test]
fn dense_table_outer_respects_size_limit() {
    for (side, keep_outer) in [(1300, true), (1200, false)] {
        let cs = detect(grid(side, side, Rect::new(40, 40, 1000, 1000), 20, 20, WHITE, 0xf3f3f3, 1));
        assert_eq!(has(&cs, Rect::new(40, 40, 1000, 1000), Some("table-outer")), keep_outer);
        assert!(count(&cs, "table-row") > 0 && count(&cs, "table-column") > 0);
    }
}

#[test]
fn native_resolution_and_dense_cells() {
    let img = grid(3840, 2160, Rect::new(420, 200, 2880, 1620), 18, 18, WHITE, 0xf3f3f3, 1);
    let start = Instant::now();
    let cs = detect(img);
    eprintln!("4K detection: {:?}", start.elapsed());
    assert!(cs.len() <= 480);
    assert!(has(&cs, Rect::new(420, 200, 2880, 1620), Some("table-outer")));
    assert_eq!(count(&cs, "table-cell"), 324);
    assert!(has(&cs, Rect::new(3140, 1730, 160, 90), Some("table-cell")));
}

#[test]
fn merged_cells_and_broken_rules() {
    let mut img = grid(720, 480, Rect::new(60, 60, 600, 300), 3, 3, WHITE, 0xf3f3f3, 1);
    fill(&mut img, 260, 61, 1, 99, WHITE);
    fill(&mut img, 460, 61, 1, 99, WHITE);
    fill(&mut img, 360, 260, 2, 1, WHITE);
    let cs = detect(img);
    assert!(has(&cs, Rect::new(60, 60, 600, 100), None));
    assert!(!has(&cs, Rect::new(260, 60, 200, 100), None));
    assert!(has(&cs, Rect::new(260, 160, 200, 100), Some("table-cell")));
    assert!(has(&cs, Rect::new(60, 60, 600, 300), Some("table-outer")));
}

#[test]
fn separated_tables_and_framed_image() {
    let mut img = blank(1000, 600, WHITE);
    let g = grid(450, 450, Rect::new(30, 30, 360, 360), 3, 3, WHITE, 0xeeeeee, 1);
    image::imageops::replace(&mut img, &g, 0, 0);
    image::imageops::replace(&mut img, &g, 500, 0);
    fill(&mut img, 40, 480, 200, 80, 0x555555);
    fill(&mut img, 41, 481, 198, 78, 0x999999);
    let cs = detect(img);
    assert!(has(&cs, Rect::new(30, 30, 360, 360), Some("table-outer")));
    assert!(has(&cs, Rect::new(530, 30, 360, 360), Some("table-outer")));
    assert!(!has(&cs, Rect::new(30, 30, 860, 360), None));
    assert!(has(&cs, Rect::new(40, 480, 199, 79), Some("table-frame")));
}

#[test]
fn rejects_non_grid_texture_and_lines() {
    let mut img = blank(800, 600, WHITE);
    let tables = |i: &RgbImage| detect_table_blocks(&DynamicImage::ImageRgb8(i.clone()));
    assert!(tables(&img).is_empty());
    for y in (40..500).step_by(35) {
        fill(&mut img, 40, y, 700, 1, 0xeeeeee);
    }
    assert!(tables(&img).is_empty());
    let mut seed: u32 = 42;
    for p in img.pixels_mut() {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let v = (seed >> 24) as u8;
        *p = Rgb([v, v, v]);
    }
    assert!(tables(&img).is_empty());
}
