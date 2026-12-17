//! Needs the model on disk (the app downloads it on first use):
//! `cargo test -p editstudio-segment -- --ignored`

use editstudio_core::geometry::{Point, Rect};
use editstudio_segment::{model_dir, PageIndex, Segmenter};
use std::sync::Arc;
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

/// A big sprite sheet: a dark bird with spread wings (a pale head on a dark
/// body) on black, among others, so the page needs detail tiles.
fn sheet() -> RgbaImage {
    RgbaImage::from_fn(3000, 2000, |x, y| {
        let (x, y) = (x as i32 % 400, y as i32);
        if (1100..1130).contains(&y) && (100..300).contains(&x) {
            Rgba([46, 44, 54, 255])
        } else if (1060..1100).contains(&y) && (180..220).contains(&x) {
            Rgba([52, 50, 60, 255])
        } else if (1040..1060).contains(&y) && (190..210).contains(&x) {
            Rgba([200, 196, 190, 255])
        } else {
            Rgba([0, 0, 0, 255])
        }
    })
}

#[test]
#[ignore = "needs the downloaded model"]
fn a_loose_box_through_the_wings_keeps_the_whole_bird() {
    let mut segmenter = Segmenter::load(&model_dir().unwrap()).unwrap();
    let mut page = PageIndex::new(&mut segmenter, Arc::new(sheet())).unwrap();
    let drawn = Rect::new(1330, 1020, 140, 130);
    let found = page.object_in(&mut segmenter, drawn).unwrap().expect("an object");
    // Not just the pale head: the body and the wings out to the box.
    assert!(found.w >= 120 && found.h >= 70, "{found:?}");
    assert_eq!(drawn.intersect(&found), found, "stays inside the box");
}
