use editstudio_core::follow::*;
use editstudio_core::layout::*;
use editstudio_core::{Candidate, Note, Page, ParentState, Point, Rect, RectF, Shape, Size, Target};
use image::{Rgba, RgbaImage};

const CANVAS: Size = Size::new(160, 120);

fn rf(x: f64, y: f64, w: f64, h: f64) -> RectF {
    RectF::new(x, y, w, h)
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

fn layout(candidates: &[Candidate]) -> LayoutState {
    create_layout(CANVAS, candidates).unwrap()
}

fn moved(state: &LayoutState, label: &str, to: RectF) -> LayoutState {
    let mut next = state.clone();
    let id = group_id(&next, label);
    transform_layout_group(&mut next, &id, to);
    next
}

fn point_of(n: &Note) -> Point {
    match n.shape {
        Shape::Point { at } => at,
        _ => panic!("not a point"),
    }
}

fn rect_of(n: &Note) -> Rect {
    match n.shape {
        Shape::Rect { rect } => rect,
        _ => panic!("not a rect"),
    }
}

fn movement_note(source: RectF, rect: Rect, comment: &str) -> Note {
    Note { movement_source: Some(source), ..Note::rect(rect, comment) }
}

#[test]
fn annotations_follow_visible_content_across_moves_and_manual_cuts() {
    let before = layout(&table_regions());
    let after = moved(&before, "1", rf(90.0, 70.0, 30.0, 20.0));
    let cell = group_id(&after, "1");
    let mut notes =
        remap_notes(&[Note::point(Point::new(20, 20), "p"), Note::rect(Rect::new(10, 10, 30, 20), "r")], &before, &after);
    assert_eq!(point_of(&notes[0]), Point::new(100, 80));
    assert_eq!(rect_of(&notes[1]), Rect::new(90, 70, 30, 20));
    notes.push(Note::point(Point::new(100, 80), "added after moving"));
    let mut again = after.clone();
    transform_layout_group(&mut again, &cell, rf(80.0, 60.0, 60.0, 40.0));
    let notes = remap_notes(&notes, &after, &again);
    assert_eq!(point_of(&notes[0]), Point::new(100, 80));
    assert_eq!(rect_of(&notes[1]), Rect::new(80, 60, 60, 40));
    assert_eq!(point_of(&notes[2]), Point::new(100, 80));

    let mut cut = again.clone();
    let cut_id = add_layout_region(&mut cut, rf(90.0, 70.0, 20.0, 20.0), "manual").unwrap().unwrap();
    assert_eq!(remap_notes(&notes, &again, &cut), notes);
    let mut shifted = cut.clone();
    transform_layout_group(&mut shifted, &cut_id, rf(10.0, 80.0, 20.0, 20.0));
    let remapped = remap_notes(&notes, &cut, &shifted);
    assert_eq!(point_of(&remapped[0]), Point::new(20, 90));
    assert_eq!(point_of(&remapped[2]), Point::new(20, 90));
    // The whole rectangle no longer shares one transform.
    assert_eq!(rect_of(&remapped[1]), rect_of(&notes[1]));

    let overlap = moved(&before, "1", rf(40.0, 10.0, 30.0, 20.0));
    let lifted = moved(&overlap, "1", rf(90.0, 70.0, 30.0, 20.0));
    let p = |x, y| Note::point(Point::new(x, y), "p");
    assert_eq!(point_of(&remap_notes(&[p(50, 20)], &overlap, &lifted)[0]), Point::new(100, 80));
    // A hole has no component to follow.
    assert_eq!(point_of(&remap_notes(&[p(20, 20)], &overlap, &lifted)[0]), Point::new(20, 20));

    let whole = Note::rect(Rect::new(10, 10, 60, 40), "whole");
    let parent_moved = moved(&before, "1234", rf(50.0, 50.0, 90.0, 60.0));
    assert_eq!(rect_of(&remap_notes(std::slice::from_ref(&whole), &before, &parent_moved)[0]), Rect::new(50, 50, 90, 60));
    let partly = moved(&before, "1", rf(90.0, 70.0, 30.0, 20.0));
    assert_eq!(rect_of(&remap_notes(std::slice::from_ref(&whole), &before, &partly)[0]), Rect::new(10, 10, 60, 40));
}

#[test]
fn fractional_component_annotations_follow_without_drift() {
    let mut before = layout(&table_regions());
    let cell = group_id(&before, "1");
    transform_layout_group(&mut before, &cell, rf(80.25, 60.5, 60.5, 40.25));
    add_layout_region(&mut before, rf(90.25, 70.5, 20.5, 15.25), "inner").unwrap().unwrap();
    let frame = Note::rect(aligned_rect(layout_bounds(&before, &cell)), "frame");
    let mut after = before.clone();
    transform_layout_group(&mut after, &cell, rf(75.5, 52.25, 72.75, 48.5));
    let notes = remap_notes(std::slice::from_ref(&frame), &before, &after);
    assert_eq!(rect_of(&notes[0]), aligned_rect(layout_bounds(&after, &cell)));
    let mut next = after.clone();
    transform_layout_group(&mut next, &cell, rf(90.125, 70.875, 31.375, 20.625));
    let notes = remap_notes(&notes, &after, &next);
    assert_eq!(rect_of(&notes[0]), aligned_rect(layout_bounds(&next, &cell)));

    let f = rect_of(&frame);
    let wider = Note::rect(Rect::new(f.x - 1, f.y - 1, f.w + 2, f.h + 2), "wider");
    assert_eq!(rect_of(&remap_notes(std::slice::from_ref(&wider), &before, &after)[0]), rect_of(&wider));
    let arbitrary = Note::rect(Rect::new(70, 50, 80, 55), "arbitrary");
    assert_eq!(rect_of(&remap_notes(&[arbitrary], &before, &after)[0]), Rect::new(70, 50, 80, 55));
    // An outer group enclosing different transforms must not capture a note.
    let mut partly = before.clone();
    let inner = group_id(&partly, "inner");
    transform_layout_group(&mut partly, &inner, rf(10.0, 80.0, 20.5, 15.25));
    assert_eq!(rect_of(&remap_notes(std::slice::from_ref(&frame), &before, &partly)[0]), f);
}

#[test]
fn annotations_use_rendered_layer_order_after_a_component_returns_home() {
    let mut state = layout(&table_regions());
    let (one, two) = (group_id(&state, "1"), group_id(&state, "2"));
    transform_layout_group(&mut state, &two, rf(90.0, 70.0, 30.0, 20.0));
    transform_layout_group(&mut state, &one, rf(40.0, 10.0, 30.0, 20.0));
    transform_layout_group(&mut state, &two, rf(40.0, 10.0, 30.0, 20.0));
    let mut after = state.clone();
    transform_layout_group(&mut after, &one, rf(90.0, 70.0, 30.0, 20.0));
    let notes = remap_notes(
        &[Note::point(Point::new(50, 20), "top red"), Note::rect(Rect::new(40, 10, 30, 20), "top block")],
        &state,
        &after,
    );
    assert_eq!(point_of(&notes[0]), Point::new(100, 80));
    assert_eq!(rect_of(&notes[1]), Rect::new(90, 70, 30, 20));
}

#[test]
fn dismissed_cut_sends_its_movement_note_home() {
    let mut state = layout(&table_regions());
    let parent = group_id(&state, "1234");
    transform_layout_group(&mut state, &parent, rf(20.0, 20.0, 90.0, 60.0));
    let cut = add_layout_region(&mut state, rf(35.0, 35.0, 15.0, 12.0), MANUAL_REGION_LABEL).unwrap().unwrap();
    transform_layout_group(&mut state, &cut, rf(120.0, 90.0, 30.0, 24.0));
    let detached = state.clone();
    let source = layout_movements(&state).last().unwrap().source;
    let text = movement_note(source, Rect::new(120, 90, 30, 24), "keep");
    assert!(dismiss_layout_group(&mut state, &cut));
    assert_eq!(rect_of(&remap_notes(&[text], &detached, &state)[0]), Rect::new(35, 35, 15, 12));
}

fn page() -> Page {
    Page::new(RgbaImage::from_pixel(160, 120, Rgba([200, 200, 200, 255])), "page")
}

#[test]
fn removing_parent_movement_preserves_detached_child() {
    let mut page = page();
    let mut l = create_layout(CANVAS, &[]).unwrap();
    let parent = add_layout_region(&mut l, rf(10.0, 10.0, 80.0, 80.0), "p").unwrap().unwrap();
    let child = add_layout_region(&mut l, rf(10.0, 10.0, 40.0, 80.0), "c").unwrap().unwrap();
    transform_layout_group(&mut l, &parent, rf(80.0, 10.0, 80.0, 80.0));
    transform_layout_group(&mut l, &child, rf(20.0, 10.0, 40.0, 80.0));
    let parent_note = movement_note(rf(10.0, 10.0, 80.0, 80.0), Rect::new(80, 10, 80, 80), "drop parent move");
    let child_note = movement_note(rf(10.0, 10.0, 40.0, 80.0), Rect::new(20, 10, 40, 80), "keep child move");
    page.notes = vec![parent_note.clone(), child_note.clone()];
    page.layout = Some(l.clone());
    page.remove_note(&parent_note.id).unwrap();
    assert_eq!(page.notes.len(), 1);
    assert_eq!(page.notes[0].comment, child_note.comment);
    let members = |id: &str| l.groups.iter().find(|g| g.id == id).unwrap().pieces.clone();
    let after = page.layout.as_ref().unwrap();
    for p in &after.pieces {
        if members(&child).contains(&p.id) {
            let before = l.pieces.iter().find(|q| q.id == p.id).unwrap();
            assert_eq!(p.destination, before.destination);
        }
        if members(&parent).contains(&p.id) {
            assert_eq!(p.destination, p.source);
        }
    }
    assert_eq!(movement_markers(after, &page.notes).len(), 1);
}

#[test]
fn box_inside_a_moved_component_becomes_its_child() {
    let state = moved(&layout(&table_regions()), "1234", rf(80.0, 60.0, 60.0, 40.0));
    let inside = classify_parent(Rect::new(85, 65, 20, 10), Some(&state)).unwrap();
    assert_eq!(inside.state, ParentState::Child);
    assert_eq!(inside.source, rf(10.0, 10.0, 60.0, 40.0));
    let partial = classify_parent(Rect::new(70, 50, 30, 30), Some(&state)).unwrap();
    assert_eq!(partial.state, ParentState::Unknown);
    assert!(classify_parent(Rect::new(0, 0, 5, 5), Some(&state)).is_none());
    assert!(classify_parent(Rect::new(85, 65, 20, 10), None).is_none());
}

#[test]
fn children_are_grouped_below_their_movement_note() {
    let state = moved(&layout(&table_regions()), "1234", rf(80.0, 60.0, 60.0, 40.0));
    let source = rf(10.0, 10.0, 60.0, 40.0);
    let mut child = Note::rect(Rect::new(85, 65, 20, 10), "child");
    child.parent = classify_parent(Rect::new(85, 65, 20, 10), Some(&state));
    let other = Note::point(Point::new(5, 5), "other");
    let parent = movement_note(source, Rect::new(80, 60, 60, 40), "parent");
    let mut notes = vec![child.clone(), other.clone(), parent.clone()];
    normalize_note_parents(&mut notes, Some(&state));
    let ids: Vec<&str> = notes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, [other.id.as_str(), parent.id.as_str(), child.id.as_str()]);
    assert!(unconfirmed_parents(&notes, Some(&state)).is_empty());
    // A parent link without an active movement is released.
    let home = layout(&table_regions());
    normalize_note_parents(&mut notes, Some(&home));
    assert!(notes.iter().all(|n| n.parent.is_none()));
}
