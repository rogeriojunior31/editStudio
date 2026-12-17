//! Needs the model on disk (the app downloads it on first use):
//! `cargo test -p editstudio-segment -- --ignored`

use editstudio_core::geometry::{Point, Rect};
use editstudio_segment::{model_dir, Segmenter};
use image::{Rgba, RgbaImage};

/// Two sprites on a textured floor, close to each other.
fn scene() -> RgbaImage {
    RgbaImage::from_fn(640, 400, |x, y| {
        let in_circle = |cx: i32, cy: i32, r: i32| (x as i32 - cx).pow(2) + (y as i32 - cy).pow(2) <= r * r;
        if in_circle(250, 200, 30) {
            Rgba([200, 60, 50, 255])
        } else if (320..360).contains(&x) && (170..240).contains(&y) {
            Rgba([60, 90, 210, 255])
        } else if (x / 6 + y / 4) % 2 == 0 {
            Rgba([92, 96, 88, 255])
        } else {
            Rgba([74, 104, 66, 255])
        }
    })
}

fn near(a: Rect, b: Rect) -> bool {
    (a.x - b.x).abs() <= 3 && (a.y - b.y).abs() <= 3 && (a.w - b.w).abs() <= 6 && (a.h - b.h).abs() <= 6
}

#[test]
#[ignore = "needs the downloaded model"]
fn pointing_at_each_sprite_selects_just_that_sprite() {
    let mut segmenter = Segmenter::load(&model_dir().unwrap()).unwrap();
    let page = segmenter.encode(&scene()).unwrap();

    let ball = segmenter.objects_at(&page, Point::new(250, 200)).unwrap();
    assert!(near(ball.rects[ball.best], Rect::new(220, 170, 61, 61)), "{ball:?}");

    let block = segmenter.objects_at(&page, Point::new(340, 200)).unwrap();
    assert!(near(block.rects[block.best], Rect::new(320, 170, 40, 70)), "{block:?}");
}
