use editstudio_core::layout::*;
use editstudio_core::{Candidate, Rect, RectF, Size, Target};
use image::{Rgba, RgbaImage};
use serde_json::{json, Value};
use std::collections::HashSet;

const CANVAS: Size = Size::new(160, 120);

fn rf(x: f64, y: f64, w: f64, h: f64) -> RectF {
    RectF::new(x, y, w, h)
}

#[track_caller]
fn assert_rect(actual: RectF, expected: RectF) {
    assert!(actual.fuzzy_eq(&expected), "{actual:?} != {expected:?}");
}

fn candidate(x: i32, y: i32, w: i32, h: i32, label: &str) -> Candidate {
    Candidate::new(Rect::new(x, y, w, h), Target { label: label.into(), ..Target::manual() })
}

fn table_regions() -> Vec<Candidate> {
    vec![
        candidate(10, 10, 30, 20, "1"),
        candidate(40, 10, 30, 20, "2"),
        candidate(10, 30, 30, 20, "3"),
        candidate(40, 30, 30, 20, "4"),
        candidate(10, 10, 60, 40, "1234"),
    ]
}

fn group_id(state: &LayoutState, label: &str) -> String {
    state.groups.iter().find(|g| g.label == label).map(|g| g.id.clone()).unwrap_or_default()
}

fn members(state: &LayoutState, id: &str) -> Vec<String> {
    state.groups.iter().find(|g| g.id == id).map(|g| g.pieces.clone()).unwrap_or_default()
}

fn piece<'a>(state: &'a LayoutState, id: &str) -> Option<&'a LayoutPiece> {
    state.pieces.iter().find(|p| p.id == id)
}

fn hex(c: u32) -> Rgba<u8> {
    Rgba([(c >> 16) as u8, (c >> 8) as u8, c as u8, 255])
}

const RED: u32 = 0xf04050;
const GREEN: u32 = 0x20a060;
const BLUE: u32 = 0x3070e0;
const AMBER: u32 = 0xf0b030;

fn source_image() -> RgbaImage {
    let mut img = RgbaImage::from_fn(160, 120, |x, y| {
        Rgba([((x * 13) % 256) as u8, ((y * 17) % 256) as u8, ((x + y) % 256) as u8, 255])
    });
    for (x0, y0, c) in [(10, 10, RED), (40, 10, GREEN), (10, 30, BLUE), (40, 30, AMBER)] {
        for y in y0..y0 + 20 {
            for x in x0..x0 + 30 {
                img.put_pixel(x, y, hex(c));
            }
        }
    }
    img
}

fn px(img: &RgbaImage, x: u32, y: u32) -> Rgba<u8> {
    *img.get_pixel(x, y)
}

fn layout(size: Size, candidates: &[Candidate]) -> LayoutState {
    create_layout(size, candidates).unwrap()
}

fn add(state: &mut LayoutState, r: RectF) -> String {
    add_layout_region(state, r, MANUAL_REGION_LABEL).unwrap().expect("region added")
}

fn round_trips(state: &LayoutState) -> bool {
    let json = export_layout(state).unwrap();
    let text = serde_json::to_string(&json).unwrap();
    import_layout(&serde_json::from_str(&text).unwrap(), state.canvas).unwrap() == *state
}

fn render(state: &LayoutState) -> RgbaImage {
    render_layout(&source_image(), state)
}

fn copy(img: &RgbaImage, r: RectF) -> RgbaImage {
    image::imageops::crop_imm(img, r.x as u32, r.y as u32, r.w.ceil() as u32, r.h.ceil() as u32).to_image()
}

fn changes(state: &LayoutState) -> Vec<LayoutChange> {
    export_layout_changes(state).unwrap()
}

#[test]
fn initial_partitions_preserve_every_pixel() {
    let original = source_image();
    let mut regions = table_regions();
    regions.push(candidate(25, 0, 30, 90, "crossing"));
    regions.push(regions[0].clone());
    let state = layout(CANVAS, &regions);
    validate_layout(&state, CANVAS).unwrap();
    assert_eq!(state.groups.len(), 7);
    assert!(state.pieces.len() > 4);
    let mut ids = HashSet::new();
    for p in &state.pieces {
        assert!(ids.insert(p.id.clone()));
        assert_eq!(p.source, p.destination);
    }
    for y in 0..120 {
        for x in 0..160 {
            let (cx, cy) = (x as f64 + 0.5, y as f64 + 0.5);
            assert_eq!(state.pieces.iter().filter(|p| p.source.contains_point(cx, cy)).count(), 1);
        }
    }
    assert_eq!(render_layout(&original, &state), original);
    let empty = layout(CANVAS, &[]);
    assert_eq!(empty.pieces.len(), 1);
    assert_eq!(empty.groups.len(), 1);
    assert_eq!(render_layout(&original, &empty), original);
}

#[test]
fn detection_limit_and_dismissal_preserve_manual_edits() {
    let image = source_image();
    let mut state = layout(CANVAS, &[candidate(0, 0, 96, 120, "60%"), candidate(0, 0, 97, 120, "over")]);
    let detected = group_id(&state, "60%");
    assert!(!detected.is_empty());
    assert!(group_id(&state, "over").is_empty());
    let full = add(&mut state, rf(0.0, 0.0, 160.0, 120.0));
    assert!(dismiss_layout_group(&mut state, &full));
    assert!(layout_bounds(&state, &full).is_empty());
    let canvas_id = state.groups.last().unwrap().id.clone();
    assert!(!dismiss_layout_group(&mut state, &canvas_id));
    assert_eq!(render_layout(&image, &state), image);

    let child = add(&mut state, rf(10.0, 10.0, 30.0, 20.0));
    transform_layout_group(&mut state, &child, rf(100.0, 70.0, 30.0, 20.0));
    let moved = render(&state);
    let before_changes = changes(&state);
    assert!(dismiss_layout_group(&mut state, &detected));
    assert!(layout_bounds(&state, &detected).is_empty());
    assert_rect(layout_bounds(&state, &child), rf(100.0, 70.0, 30.0, 20.0));
    assert_eq!(render(&state), moved);
    assert_eq!(changes(&state), before_changes);
    assert!(round_trips(&state));

    assert!(dismiss_layout_group(&mut state, &child));
    assert_eq!(state.groups.len(), 1);
    assert!(layout_movements(&state).is_empty());
    assert!(changes(&state).is_empty());
    assert_eq!(render_layout(&image, &state), image);
    assert!(round_trips(&state));
}

#[test]
fn dismiss_resized_parent_preserves_detached_cut() {
    let image = source_image();
    let mut state = layout(CANVAS, &[]);
    let parent = add(&mut state, rf(10.0, 10.0, 60.0, 40.0));
    let child = add(&mut state, rf(10.0, 10.0, 20.0, 40.0));
    transform_layout_group(&mut state, &parent, rf(40.0, 30.0, 90.0, 60.0));
    transform_layout_group(&mut state, &child, rf(120.0, 10.0, 30.0, 60.0));
    assert!(dismiss_layout_group(&mut state, &parent));
    assert_rect(layout_bounds(&state, &child), rf(120.0, 10.0, 30.0, 60.0));
    let movements = layout_movements(&state);
    assert_eq!(movements.len(), 1);
    assert_eq!(movements[0].group_id, child);
    let rendered = render(&state);
    assert_eq!(px(&rendered, 40, 20), px(&image, 40, 20));
    assert_eq!(px(&rendered, 20, 20)[3], 0);
    assert!(round_trips(&state));
}

#[test]
fn dismiss_cut_returns_pixels_to_moved_parent() {
    let mut state = layout(CANVAS, &table_regions());
    let parent = group_id(&state, "1234");
    transform_layout_group(&mut state, &parent, rf(20.0, 20.0, 90.0, 60.0));
    let cut = add(&mut state, rf(35.0, 35.0, 15.0, 12.0));
    let cut_pieces = members(&state, &cut);
    let original = render(&state);
    transform_layout_group(&mut state, &cut, rf(120.0, 90.0, 30.0, 24.0));
    assert!(dismiss_layout_group(&mut state, &cut));
    assert_eq!(render(&state), original);
    assert_eq!(layout_movements(&state).len(), 1);
    let parent_members = members(&state, &parent);
    for p in &cut_pieces {
        assert!(parent_members.contains(p));
    }
    assert!(round_trips(&state));
    transform_layout_group(&mut state, &parent, rf(35.0, 30.0, 90.0, 60.0));
    assert_eq!(px(&render(&state), 55, 48), px(&original, 40, 38));
}

#[test]
fn dismiss_nested_cut_keeps_independent_grandchild() {
    let image = source_image();
    let mut state = layout(CANVAS, &table_regions());
    let (parent, child) = (group_id(&state, "1234"), group_id(&state, "1"));
    let grandchild = add(&mut state, rf(15.0, 15.0, 10.0, 10.0));
    transform_layout_group(&mut state, &parent, rf(80.0, 10.0, 60.0, 40.0));
    transform_layout_group(&mut state, &child, rf(15.0, 65.0, 30.0, 20.0));
    transform_layout_group(&mut state, &grandchild, rf(130.0, 90.0, 10.0, 10.0));
    assert!(dismiss_layout_group(&mut state, &child));
    assert_rect(layout_bounds(&state, &grandchild), rf(130.0, 90.0, 10.0, 10.0));
    assert_eq!(layout_movements(&state).len(), 2);
    let parent_members = members(&state, &parent);
    for id in members(&state, &grandchild) {
        assert!(!parent_members.contains(&id));
    }
    let rendered = render(&state);
    assert_eq!(px(&rendered, 82, 12), px(&image, 12, 12));
    assert_eq!(px(&rendered, 135, 95), px(&image, 20, 20));
    assert!(round_trips(&state));
}

#[test]
fn dismiss_overlapping_cut_keeps_other_movement() {
    let mut state = layout(CANVAS, &[]);
    let first = add(&mut state, rf(10.0, 10.0, 40.0, 20.0));
    let second = add(&mut state, rf(30.0, 10.0, 40.0, 20.0));
    transform_layout_group(&mut state, &first, rf(10.0, 50.0, 40.0, 20.0));
    transform_layout_group(&mut state, &second, rf(60.0, 30.0, 40.0, 60.0));
    let before = layout_bounds(&state, &second);
    let expected = copy(&render(&state), before);
    assert!(dismiss_layout_group(&mut state, &first));
    assert_rect(layout_bounds(&state, &second), before);
    assert_eq!(copy(&render(&state), before), expected);
    assert!(round_trips(&state));
    assert!(dismiss_layout_group(&mut state, &second));
    assert!(changes(&state).is_empty());
}

#[test]
fn nested_cuts_keep_detector_membership_and_hit_testing() {
    let mut state = layout(CANVAS, &table_regions());
    let child = add(&mut state, rf(14.0, 12.0, 10.0, 10.0));
    transform_layout_group(&mut state, &child, rf(87.0, 65.0, 20.0, 20.0));
    // A second cut exactly on an existing piece must not rewrite other groups.
    let before = state.clone();
    add(&mut state, rf(40.0, 30.0, 30.0, 20.0));
    assert_eq!(before.pieces, state.pieces);
    assert_eq!(before.groups[..], state.groups[..before.groups.len()]);
    validate_layout(&state, state.canvas).unwrap();
    let bounds = layout_group_bounds(&state, false);
    for (g, b) in state.groups.iter().zip(&bounds) {
        if g.origin == GroupOrigin::Canvas {
            assert!(b.is_empty());
        } else {
            assert_rect(*b, layout_bounds(&state, &g.id));
        }
    }
    assert_eq!(layout_choices(&state, 90.0, 70.0, false).len(), 1);
    assert_eq!(layout_choices(&state, 50.0, 40.0, false).len(), 3);
}

#[test]
fn moving_a_region_leaves_an_empty_hole() {
    let original = source_image();
    let mut state = layout(CANVAS, &table_regions());
    let id = group_id(&state, "1");
    let before = state.pieces.clone();
    transform_layout_group(&mut state, &id, rf(90.0, 70.0, 30.0, 20.0));
    assert_rect(layout_bounds(&state, &id), rf(90.0, 70.0, 30.0, 20.0));
    validate_layout(&state, CANVAS).unwrap();
    for p in &before {
        assert_eq!(piece(&state, &p.id).unwrap().source, p.source);
    }
    let rendered = render_layout(&original, &state);
    assert_eq!(px(&rendered, 20, 20)[3], 0);
    assert_eq!(px(&rendered, 100, 80), hex(RED));
    assert_eq!(px(&rendered, 50, 20), px(&original, 50, 20));
    assert_eq!(px(&rendered, 5, 5), px(&original, 5, 5));
}

#[test]
fn transforming_a_parent_preserves_child_relationships() {
    let mut state = layout(CANVAS, &table_regions());
    let parent = group_id(&state, "1234");
    let before = state.clone();
    let parent_members = members(&state, &parent);
    let (old, new) = (rf(10.0, 10.0, 60.0, 40.0), rf(50.0, 50.0, 90.0, 60.0));
    transform_layout_group(&mut state, &parent, new);
    assert_rect(layout_bounds(&state, &parent), new);
    assert_rect(layout_bounds(&state, &group_id(&state, "1")), rf(50.0, 50.0, 45.0, 30.0));
    assert_rect(layout_bounds(&state, &group_id(&state, "2")), rf(95.0, 50.0, 45.0, 30.0));
    assert_rect(layout_bounds(&state, &group_id(&state, "3")), rf(50.0, 80.0, 45.0, 30.0));
    assert_rect(layout_bounds(&state, &group_id(&state, "4")), rf(95.0, 80.0, 45.0, 30.0));
    for p in &before.pieces {
        let after = piece(&state, &p.id).unwrap();
        assert_eq!(after.source, p.source);
        if !parent_members.contains(&p.id) {
            assert_eq!(after.destination, p.destination);
            continue;
        }
        let d = p.destination;
        assert_rect(
            after.destination,
            rf(new.x + (d.x - old.x) * 1.5, new.y + (d.y - old.y) * 1.5, d.w * 1.5, d.h * 1.5),
        );
    }
    validate_layout(&state, CANVAS).unwrap();
}

#[test]
fn trajectories_track_selected_groups() {
    let mut state = layout(CANVAS, &table_regions());
    let (parent, child) = (group_id(&state, "1234"), group_id(&state, "1"));
    assert!(state.movements.is_some());
    assert!(layout_movements(&state).is_empty());
    let untouched = state.clone();
    let same = layout_bounds(&state, &parent);
    transform_layout_group(&mut state, &parent, same);
    assert_eq!(state, untouched);

    transform_layout_group(&mut state, &parent, rf(50.0, 50.0, 90.0, 60.0));
    let m = layout_movements(&state);
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].group_id, parent);
    assert_rect(m[0].source, rf(10.0, 10.0, 60.0, 40.0));
    assert_rect(m[0].destination, rf(50.0, 50.0, 90.0, 60.0));
    let only_parent = state.clone();

    transform_layout_group(&mut state, &child, rf(10.0, 70.0, 45.0, 30.0));
    let m = layout_movements(&state);
    assert_eq!(m.len(), 2);
    assert_eq!(m[0], layout_movements(&only_parent)[0]);
    assert_eq!(m[1].group_id, child);
    assert_rect(m[1].source, rf(10.0, 10.0, 30.0, 20.0));
    assert_rect(m[1].destination, rf(10.0, 70.0, 45.0, 30.0));
    // The L-shaped parent remainder needs three disjoint pixel rectangles.
    assert_eq!(changes(&state).len(), 3);
    assert_eq!(render(&import_layout_changes(&changes(&state), CANVAS).unwrap()), render(&state));
    assert!(round_trips(&state));
}

#[test]
fn moved_child_stays_independent_of_later_parent_transforms() {
    let mut state = layout(CANVAS, &table_regions());
    let (parent, child) = (group_id(&state, "1234"), group_id(&state, "1"));
    transform_layout_group(&mut state, &parent, rf(50.0, 50.0, 90.0, 60.0));
    transform_layout_group(&mut state, &child, rf(10.0, 70.0, 45.0, 30.0));
    assert_rect(layout_bounds(&state, &parent), rf(50.0, 50.0, 90.0, 60.0));
    let mut scaled = state.clone();
    transform_layout_group(&mut scaled, &parent, rf(20.0, 20.0, 65.0, 30.0));
    let m = layout_movements(&scaled);
    assert_eq!(m.len(), 2);
    assert_rect(m[0].destination, rf(20.0, 20.0, 65.0, 30.0));
    assert_rect(m[1].destination, rf(10.0, 70.0, 45.0, 30.0));
    assert_rect(m[1].destination, layout_bounds(&scaled, &child));
    assert!(round_trips(&scaled));
    transform_layout_group(&mut state, &parent, rf(20.0, 30.0, 130.0, 60.0));
    let m = layout_movements(&state);
    assert_eq!(m.len(), 2);
    assert_rect(m[0].source, rf(10.0, 10.0, 60.0, 40.0));
    assert_rect(m[0].destination, rf(20.0, 30.0, 130.0, 60.0));
    assert_rect(m[1].source, rf(10.0, 10.0, 30.0, 20.0));
    assert_rect(m[1].destination, rf(10.0, 70.0, 45.0, 30.0));
    transform_layout_group(&mut state, &child, rf(20.0, 70.0, 45.0, 30.0));
    let m = layout_movements(&state);
    assert_eq!(m.len(), 2);
    assert_rect(m[0].destination, rf(20.0, 30.0, 130.0, 60.0));
    assert_rect(m[1].destination, rf(20.0, 70.0, 45.0, 30.0));
    let before_noop = state.clone();
    let same = layout_bounds(&state, &child);
    transform_layout_group(&mut state, &child, same);
    transform_layout_group(&mut state, "missing-group", rf(0.0, 0.0, 10.0, 10.0));
    assert_eq!(state, before_noop);
    transform_layout_group(&mut state, &child, rf(10.0, 10.0, 30.0, 20.0));
    let m = layout_movements(&state);
    assert_eq!(m.len(), 2);
    assert_rect(m[1].source, m[1].destination);
    assert!(round_trips(&state));
    validate_layout(&state, CANVAS).unwrap();
}

#[test]
fn manual_cuts_keep_trajectories_and_use_original_pixel_bounds() {
    let mut state = layout(CANVAS, &table_regions());
    let parent = group_id(&state, "1234");
    transform_layout_group(&mut state, &parent, rf(30.0, 30.0, 60.0, 40.0));
    let parent_movement = layout_movements(&state)[0].clone();
    let manual = add_layout_region(&mut state, rf(35.0, 35.0, 10.0, 10.0), "split after move").unwrap().unwrap();
    assert_eq!(layout_movements(&state), vec![parent_movement.clone()]);
    transform_layout_group(&mut state, &manual, rf(5.0, 80.0, 10.0, 10.0));
    let m = layout_movements(&state);
    assert_eq!(m.len(), 2);
    assert_eq!(m[0], parent_movement);
    assert_rect(m[1].source, rf(15.0, 15.0, 10.0, 10.0));
    assert_rect(m[1].destination, rf(5.0, 80.0, 10.0, 10.0));
    assert!(round_trips(&state));
}

#[test]
fn legacy_layouts_retain_their_changes_when_tracking_starts() {
    let mut state = layout(CANVAS, &table_regions());
    let (parent, child) = (group_id(&state, "1234"), group_id(&state, "1"));
    transform_layout_group(&mut state, &parent, rf(50.0, 50.0, 90.0, 60.0));
    let mut legacy_json = export_layout(&state).unwrap();
    legacy_json.as_object_mut().unwrap().remove("movements");
    let mut legacy = import_layout(&legacy_json, CANVAS).unwrap();
    assert!(legacy.movements.is_none());
    assert_eq!(layout_movements(&legacy).len(), 1);
    assert_eq!(layout_movements(&legacy)[0].group_id, parent);
    assert_eq!(export_layout(&legacy).unwrap(), legacy_json);
    let before_noop = legacy.clone();
    let same = layout_bounds(&legacy, &parent);
    transform_layout_group(&mut legacy, &parent, same);
    assert_eq!(legacy, before_noop);
    transform_layout_group(&mut legacy, &child, rf(10.0, 70.0, 45.0, 30.0));
    assert!(legacy.movements.is_some());
    let m = layout_movements(&legacy);
    assert_eq!(m.len(), 2);
    assert_rect(m[0].source, rf(10.0, 10.0, 60.0, 40.0));
    assert_rect(m[0].destination, rf(50.0, 50.0, 90.0, 60.0));
    assert_rect(m[1].source, rf(10.0, 10.0, 30.0, 20.0));
    assert!(round_trips(&legacy));

    let mut feedback = import_layout_changes(&changes(&state), CANVAS).unwrap();
    assert!(feedback.movements.is_none());
    let record = layout_movements(&feedback)[0].clone();
    assert!(!record.group_id.is_empty());
    transform_layout_group(&mut feedback, &record.group_id, rf(20.0, 30.0, 90.0, 60.0));
    let m = layout_movements(&feedback);
    assert_eq!(m.len(), 1);
    assert_rect(m[0].source, record.source);
    assert_rect(m[0].destination, rf(20.0, 30.0, 90.0, 60.0));
}

#[test]
fn trajectory_metadata_rejects_corruption() {
    let mut state = layout(CANVAS, &table_regions());
    let parent = group_id(&state, "1234");
    transform_layout_group(&mut state, &parent, rf(50.0, 50.0, 90.0, 60.0));
    let valid = export_layout(&state).unwrap();
    let rejects = |movements: Value| {
        let mut bad = valid.clone();
        bad["movements"] = movements;
        import_layout(&bad, CANVAS).is_err()
    };
    let movement = valid["movements"][0].clone();
    assert!(rejects(Value::Null));
    assert!(rejects(json!([movement.clone(), movement.clone()])));
    let with = |key: &str, value: Value| {
        let mut m = movement.clone();
        m[key] = value;
        json!([m])
    };
    assert!(rejects(with("groupId", json!("missing-group"))));
    assert!(rejects(with("source", json!({"x1": 10, "y1": 10, "x2": 20, "y2": 20}))));
    assert!(rejects(with("destination", json!({"x1": 50, "y1": 50, "x2": 161, "y2": 110}))));
    assert!(rejects(with("unknown", json!(true))));
}

#[test]
fn choices_include_every_containing_region() {
    let regions = [
        candidate(10, 30, 20, 20, "3"),
        candidate(10, 30, 40, 20, "34"),
        candidate(10, 30, 40, 40, "3456"),
        candidate(10, 10, 40, 60, "123456"),
        candidate(15, 20, 10, 60, "crossing"),
    ];
    let mut state = layout(Size::new(120, 100), &regions);
    let choices = layout_choices(&state, 20.0, 40.0, true);
    let labels: Vec<&str> = choices.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["3", "crossing", "34", "3456", "123456", CANVAS_LABEL]);
    assert!(choices.windows(2).all(|w| w[0].bounds.area() <= w[1].bounds.area()));
    assert!(layout_choices(&state, 120.0, 100.0, true).is_empty());
    assert!(layout_choices(&state, 30.0, 40.0, true).iter().all(|c| c.label != "3"));
    add_layout_region(&mut state, rf(10.0, 30.0, 20.0, 20.0), "manual 3").unwrap().unwrap();
    let same = layout_choices(&state, 20.0, 40.0, true)
        .iter()
        .filter(|c| c.bounds.fuzzy_eq(&rf(10.0, 30.0, 20.0, 20.0)))
        .count();
    assert_eq!(same, 2);
}

fn opposite_corner(r: RectF, handle: usize) -> (f64, f64) {
    (
        if handle == 0 || handle == 6 { r.right() } else { r.left() },
        if handle == 0 || handle == 2 { r.bottom() } else { r.top() },
    )
}

fn close(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
}

#[test]
fn corners_keep_their_aspect_ratio() {
    let before = rf(30.0, 25.0, 60.0, 40.0);
    for handle in [0, 2, 4, 6] {
        for (dx, dy) in [(13.0, 7.0), (-19.0, 11.0), (1000.0, 1000.0), (-1000.0, -1000.0), (1000.0, -1000.0)] {
            let after = resize_layout_rect(before, dx, dy, handle, CANVAS).unwrap();
            assert!(after.w >= 1.0 - 1e-9 && after.h >= 1.0 - 1e-9);
            assert!(after.left() >= -1e-9 && after.top() >= -1e-9);
            assert!(after.right() <= 160.0 + 1e-9 && after.bottom() <= 120.0 + 1e-9);
            assert!((after.w / after.h - 1.5).abs() < 1e-9);
            assert!(close(opposite_corner(after, handle), opposite_corner(before, handle)));
        }
    }
}

#[test]
fn edges_only_change_their_own_dimension() {
    let before = rf(30.0, 25.0, 60.0, 40.0);
    let resize = |dx, dy, h| resize_layout_rect(before, dx, dy, h, CANVAS).unwrap();
    assert_rect(resize(9.0, 7.0, 1), rf(30.0, 32.0, 60.0, 33.0));
    assert_rect(resize(9.0, 7.0, 3), rf(30.0, 25.0, 69.0, 40.0));
    assert_rect(resize(9.0, 7.0, 5), rf(30.0, 25.0, 60.0, 47.0));
    assert_rect(resize(9.0, 7.0, 7), rf(39.0, 25.0, 51.0, 40.0));
    let full = rf(0.0, 0.0, 160.0, 120.0);
    for handle in [1, 3, 5, 7] {
        for (dx, dy) in [(1000.0, 1000.0), (-1000.0, -1000.0)] {
            let after = resize(dx, dy, handle);
            assert!(after.w >= 1.0 && after.h >= 1.0);
            assert!(full.contains_rect(&after));
            if handle == 1 || handle == 5 {
                assert_eq!((after.x, after.w), (before.x, before.w));
                if handle == 1 {
                    assert_eq!(after.bottom(), before.bottom());
                } else {
                    assert_eq!(after.top(), before.top());
                }
            } else {
                assert_eq!((after.y, after.h), (before.y, before.h));
                if handle == 7 {
                    assert_eq!(after.right(), before.right());
                } else {
                    assert_eq!(after.left(), before.left());
                }
            }
        }
    }
}

#[test]
fn wheel_scale_preserves_ratio_and_stays_on_canvas() {
    let before = rf(120.0, 90.0, 30.0, 20.0);
    let full = rf(0.0, 0.0, 160.0, 120.0);
    for factor in [0.01, 0.5, 1.25, 1000.0] {
        let after = scale_layout_rect(before, factor, CANVAS);
        assert!(after.w >= 1.0 - 1e-9 && after.h >= 1.0 - 1e-9);
        assert!(full.contains_rect(&after));
        assert!((after.w / after.h - 1.5).abs() < 1e-9);
    }
    let scaled = scale_layout_rect(rf(30.0, 30.0, 30.0, 20.0), 1.25, CANVAS);
    assert_eq!(scaled.center(), (45.0, 40.0));
    assert_eq!((scaled.w, scaled.h), (37.5, 25.0));
}

#[test]
fn subpixel_children_keep_size_when_moved_or_resized() {
    let mut state = layout(CANVAS, &table_regions());
    let parent = group_id(&state, "1234");
    transform_layout_group(&mut state, &parent, rf(159.0, 118.5, 1.0, 1.5));
    let child = group_id(&state, "4");
    let original = layout_bounds(&state, &child);
    assert_rect(original, rf(159.5, 119.25, 0.5, 0.75));
    let moved = original.translated(-10.0, -10.0);
    transform_layout_group(&mut state, &child, moved);
    assert_rect(layout_bounds(&state, &child), moved);
    assert_rect(constrain_layout_rect(moved, CANVAS), moved);
    let resized = resize_layout_rect(moved, -0.1, -0.15, 0, CANVAS).unwrap();
    assert!(resized.w > moved.w && resized.w < 1.0);
    assert!((resized.w / resized.h - 2.0 / 3.0).abs() < 1e-9);
    transform_layout_group(&mut state, &child, resized);
    assert_rect(layout_bounds(&state, &child), resized);
    validate_layout(&state, CANVAS).unwrap();
    assert!(round_trips(&state));
}

#[test]
fn subpixel_handles_never_jump_or_invert_at_canvas_edges() {
    for before in [
        rf(0.0, 0.0, 0.4, 0.7),
        rf(159.6, 0.0, 0.4, 0.7),
        rf(0.0, 119.3, 0.4, 0.7),
        rf(159.6, 119.3, 0.4, 0.7),
    ] {
        for handle in 0..8 {
            assert_rect(resize_layout_rect(before, 0.0, 0.0, handle, CANVAS).unwrap(), before);
            for (dx, dy) in [(1000.0, 1000.0), (-1000.0, -1000.0), (1000.0, -1000.0), (-1000.0, 1000.0)] {
                let after = resize_layout_rect(before, dx, dy, handle, CANVAS).unwrap();
                assert!(after.w > 0.0 && after.h > 0.0);
                assert!(after.left() >= -1e-9 && after.top() >= -1e-9);
                assert!(after.right() <= 160.0 + 1e-9 && after.bottom() <= 120.0 + 1e-9);
                assert_rect(constrain_layout_rect(after, CANVAS), after);
                if handle % 2 == 0 {
                    assert!((after.w / after.h - before.w / before.h).abs() < 1e-9);
                    assert!(close(opposite_corner(after, handle), opposite_corner(before, handle)));
                } else if handle == 1 || handle == 5 {
                    assert!(close((after.x, after.w), (before.x, before.w)));
                } else {
                    assert!(close((after.y, after.h), (before.y, before.h)));
                }
            }
        }
        assert_rect(scale_layout_rect(before, 1.0, CANVAS), before);
        let grown = scale_layout_rect(before, 1.1, CANVAS);
        assert!((grown.w / before.w - 1.1).abs() < 1e-9);
        assert!((grown.h / before.h - 1.1).abs() < 1e-9);
    }
}

#[test]
fn manual_cut_after_move_and_scale_preserves_existing_groups() {
    let original = source_image();
    let mut state = layout(CANVAS, &table_regions());
    let (cell, parent) = (group_id(&state, "1"), group_id(&state, "1234"));
    transform_layout_group(&mut state, &cell, rf(80.0, 60.0, 60.0, 40.0));
    let before_cut = render(&state);
    let count_before = members(&state, &cell).len();
    let manual = add_layout_region(&mut state, rf(90.0, 70.0, 20.0, 20.0), "fine slice").unwrap().unwrap();
    assert_rect(layout_bounds(&state, &manual), rf(90.0, 70.0, 20.0, 20.0));
    assert_rect(layout_bounds(&state, &cell), rf(80.0, 60.0, 60.0, 40.0));
    assert!(members(&state, &cell).len() > count_before);
    assert_eq!(render(&state), before_cut);
    let (parent_members, manual_members) = (members(&state, &parent), members(&state, &manual));
    let mut found = false;
    for id in members(&state, &cell) {
        assert!(!parent_members.contains(&id));
        let p = piece(&state, &id).unwrap();
        if manual_members.contains(&id) {
            assert_rect(p.source, rf(15.0, 15.0, 10.0, 10.0));
            assert_rect(p.destination, rf(90.0, 70.0, 20.0, 20.0));
            found = true;
        }
    }
    assert!(found);
    transform_layout_group(&mut state, &manual, rf(5.0, 80.0, 20.0, 20.0));
    let rendered = render(&state);
    assert_eq!(px(&rendered, 15, 90), hex(RED));
    // The cut took only the visible foreground; the backdrop stays intact.
    assert_eq!(px(&rendered, 100, 80), px(&original, 100, 80));
    assert_rect(layout_movements(&state).last().unwrap().source, rf(15.0, 15.0, 10.0, 10.0));
    assert!(dismiss_layout_group(&mut state, &manual));
    assert_eq!(render(&state), before_cut);
    assert_rect(layout_bounds(&state, &cell), rf(80.0, 60.0, 60.0, 40.0));
    validate_layout(&state, CANVAS).unwrap();
}

#[test]
fn layout_json_round_trip_rejects_corruption() {
    let mut state = layout(CANVAS, &table_regions());
    let cell = group_id(&state, "1");
    transform_layout_group(&mut state, &cell, rf(85.5, 60.25, 60.5, 40.25));
    add_layout_region(&mut state, rf(90.25, 70.5, 20.5, 15.25), "fractional").unwrap().unwrap();
    assert!(round_trips(&state));
    let valid = export_layout(&state).unwrap();
    let rejects = |v: &Value| import_layout(v, CANVAS).is_err();
    let changed = |index: usize, field: &str, value: Value| {
        let mut v = valid.clone();
        v["pieces"][index][field] = value;
        v
    };
    let p0 = valid["pieces"][0].clone();
    assert!(valid["pieces"].as_array().unwrap().len() >= 2);
    assert!(rejects(&changed(1, "source", p0["source"].clone())));
    assert!(rejects(&changed(1, "id", p0["id"].clone())));
    let mut d = p0["destination"].clone();
    d["x2"] = json!(161);
    assert!(rejects(&changed(0, "destination", d)));
    let mut s = p0["source"].clone();
    s["x1"] = json!(-1);
    assert!(rejects(&changed(0, "source", s)));
    let mut s = p0["source"].clone();
    s["x2"] = s["x1"].clone();
    assert!(rejects(&changed(0, "source", s)));
    let mut s = p0["source"].clone();
    s["x1"] = json!("0");
    assert!(rejects(&changed(0, "source", s)));
    for refs in [json!(["nonexistent"]), json!([p0["id"].clone(), p0["id"].clone()])] {
        let mut bad = valid.clone();
        bad["groups"][0]["pieceIds"] = refs;
        assert!(rejects(&bad));
    }
    let mut bad = valid.clone();
    bad["pieces"].as_array_mut().unwrap().pop();
    assert!(rejects(&bad));
    let mut bad = valid.clone();
    bad["width"] = json!(160.5);
    assert!(rejects(&bad));
    let mut bad = valid.clone();
    bad["unexpected"] = json!(true);
    assert!(rejects(&bad));
}

#[test]
fn minimal_changes_only_keep_actual_transforms() {
    let mut state = layout(CANVAS, &table_regions());
    assert!(changes(&state).is_empty());
    let cell = group_id(&state, "1");
    transform_layout_group(&mut state, &cell, rf(90.0, 70.0, 30.0, 20.0));
    assert_eq!(
        changes(&state),
        vec![LayoutChange { from: rf(10.0, 10.0, 30.0, 20.0), to: rf(90.0, 70.0, 30.0, 20.0) }]
    );
    transform_layout_group(&mut state, &cell, rf(10.0, 10.0, 30.0, 20.0));
    assert!(changes(&state).is_empty());
    assert_eq!(render(&state), source_image());
}

#[test]
fn minimal_changes_merge_a_parent_and_keep_nested_edits_separate() {
    let mut state = layout(CANVAS, &table_regions());
    let parent = group_id(&state, "1234");
    transform_layout_group(&mut state, &parent, rf(50.0, 50.0, 90.0, 60.0));
    let c = changes(&state);
    assert_eq!(c, vec![LayoutChange { from: rf(10.0, 10.0, 60.0, 40.0), to: rf(50.0, 50.0, 90.0, 60.0) }]);
    assert_eq!(render(&import_layout_changes(&c, CANVAS).unwrap()), render(&state));
    let cell = group_id(&state, "1");
    transform_layout_group(&mut state, &cell, rf(10.0, 70.0, 45.0, 30.0));
    let c = changes(&state);
    assert_eq!(c.len(), 3);
    assert_eq!(render(&import_layout_changes(&c, CANVAS).unwrap()), render(&state));
    assert_eq!(c.iter().map(|c| c.from.area()).sum::<f64>(), 2400.0);
    // JSON form round-trips too.
    assert_eq!(changes_from_json(&changes_to_json(&c)).unwrap(), c);
}

#[test]
fn minimal_changes_preserve_layer_order_and_swaps() {
    let mut state = layout(CANVAS, &table_regions());
    for (label, x) in [("1", 80.0), ("3", 90.0), ("2", 110.0)] {
        let id = group_id(&state, label);
        transform_layout_group(&mut state, &id, rf(x, 10.0, 30.0, 20.0));
    }
    let c = changes(&state);
    assert_eq!(c.len(), 3); // Merging adjacent 1 and 2 would cover 3 incorrectly.
    let restored = render(&import_layout_changes(&c, CANVAS).unwrap());
    assert_eq!(restored, render(&state));
    assert_eq!(px(&restored, 100, 20), hex(BLUE));

    let mut state = layout(CANVAS, &table_regions());
    let (one, two) = (group_id(&state, "1"), group_id(&state, "2"));
    transform_layout_group(&mut state, &one, rf(40.0, 10.0, 30.0, 20.0));
    transform_layout_group(&mut state, &two, rf(10.0, 10.0, 30.0, 20.0));
    let restored = render(&import_layout_changes(&changes(&state), CANVAS).unwrap());
    assert_eq!(restored, render(&state));
    assert_eq!(px(&restored, 20, 20), hex(GREEN));
    assert_eq!(px(&restored, 50, 20), hex(RED));
    // Returning a region to its source removes its record even after it was brought to the front.
    transform_layout_group(&mut state, &two, rf(40.0, 10.0, 30.0, 20.0));
    let c = changes(&state);
    assert_eq!(c.len(), 1);
    assert_eq!(render(&import_layout_changes(&c, CANVAS).unwrap()), render(&state));
}

#[test]
fn minimal_changes_collapse_dense_detector_partitions() {
    let mut candidates = Vec::new();
    for y in 0..10 {
        for x in 0..20 {
            candidates.push(candidate(10 + x * 4, 10 + y * 4, 4, 4, &format!("{x}-{y}")));
        }
    }
    candidates.push(candidate(10, 10, 80, 40, "table"));
    let mut state = layout(Size::new(200, 150), &candidates);
    assert!(state.pieces.len() >= 200);
    let table = group_id(&state, "table");
    transform_layout_group(&mut state, &table, rf(100.0, 80.0, 80.0, 40.0));
    let c = changes(&state);
    assert_eq!(c.len(), 1);
    assert_rect(c[0].from, rf(10.0, 10.0, 80.0, 40.0));
}

#[test]
fn detected_tables_survive_layout_and_choices() {
    // Mirrors the detector suite: a detected table renders unchanged and offers the whole table.
    let mut img = RgbaImage::from_pixel(800, 600, Rgba([255, 255, 255, 255]));
    let ink = Rgba([0xf3, 0xf3, 0xf3, 255]);
    for i in 0..=3 {
        for y in 60..=460 {
            img.put_pixel(70 + i * 200, y, ink);
        }
    }
    for j in 0..=4 {
        for x in 70..=670 {
            img.put_pixel(x, 60 + j * 100, ink);
        }
    }
    let candidates = editstudio_core::detect_blocks(&image::DynamicImage::ImageRgba8(img.clone()));
    let state = layout(Size::new(800, 600), &candidates);
    validate_layout(&state, Size::new(800, 600)).unwrap();
    assert_eq!(render_layout(&img, &state), img);
    let whole = layout_choices(&state, 330.0, 210.0, true)
        .iter()
        .any(|c| (c.bounds.w - 600.0).abs() < 3.0 && (c.bounds.h - 400.0).abs() < 3.0);
    assert!(whole);
}
